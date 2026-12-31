//! Port of Sources/UntypeMac/MeetingEchoCanceller.swift

use std::ffi::{CStr, c_char, c_int};
use std::ptr::NonNull;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use dispatch2::{DispatchQueue, DispatchQueueAttr, DispatchRetained};

use crate::av_foundation_audio_source::system_uptime;
use crate::meeting_audio::MeetingAudioRecorder;

/// vendor/UntypeAEC/untype_aec.h
mod ffi {
    use super::{c_char, c_int};

    #[repr(C)]
    pub struct UntypeAEC {
        _private: [u8; 0],
    }

    unsafe extern "C" {
        pub fn untype_aec_create(sample_rate: c_int) -> *mut UntypeAEC;
        pub fn untype_aec_destroy(aec: *mut UntypeAEC);
        pub fn untype_aec_frame_samples(aec: *const UntypeAEC) -> c_int;
        pub fn untype_aec_process_reverse(aec: *mut UntypeAEC, frame: *const i16) -> c_int;
        pub fn untype_aec_process(aec: *mut UntypeAEC, input: *const i16, output: *mut i16) -> c_int;
        pub fn untype_aec_library() -> *const c_char;
    }
}

/// Removes the loudspeakers' sound from microphone audio, 10 ms at a time.
pub trait EchoCancelling: Send + Sync {
    /// Samples in one frame of 10 ms.
    fn frame_samples(&self) -> i64;
    /// How many samples later than it went in the microphone's audio comes
    /// back (the canceller's own delay).
    fn delay_samples(&self) -> i64;
    /// `reference` is what the loudspeakers played and `microphone` what the
    /// microphone heard in the same 10 ms (both `frame_samples` long); the
    /// microphone frame comes back without the reference's echo.
    fn process(&self, reference: &[i16], microphone: &[i16]) -> Vec<i16>;
}

/// WebRTC's echo canceller (AEC3), echo cancellation only.
///
/// PORT-NOTE: the library takes one caller at a time. Swift leaves that to
/// the caller; here a lock makes sure of it.
pub struct WebRTCEchoCanceller {
    frame_samples: i64,
    delay_samples: i64,
    handle: Mutex<Handle>,
}

struct Handle(NonNull<ffi::UntypeAEC>);

// SAFETY: the canceller is not bound to a thread; the lock lets in one caller at a time.
unsafe impl Send for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: made by `untype_aec_create` and destroyed only here.
        unsafe { ffi::untype_aec_destroy(self.0.as_ptr()) }
    }
}

impl WebRTCEchoCanceller {
    /// The library's delay per rate, in samples (measured 2026-11-19 with
    /// webrtc-audio-processing 2.1; a test measures it again).
    pub const DELAYS: [(i64, i64); 4] = [(8_000, 88), (16_000, 128), (32_000, 260), (48_000, 430)];

    /// `None` when the rate is not one the library takes (8, 16, 32, 48 kHz)
    /// or the canceller could not be made.
    pub fn new(sample_rate: i64) -> Option<Self> {
        // SAFETY: any rate may be asked for.
        let handle = Handle(NonNull::new(unsafe { ffi::untype_aec_create(c_int::try_from(sample_rate).ok()?) })?);
        // SAFETY: the handle is live.
        let frame_samples = unsafe { ffi::untype_aec_frame_samples(handle.0.as_ptr()) };
        Some(Self {
            frame_samples: i64::from(frame_samples),
            delay_samples: Self::DELAYS.iter().find(|(rate, _)| *rate == sample_rate).map_or(0, |(_, delay)| *delay),
            handle: Mutex::new(handle),
        })
    }

    /// The library in use, for the log.
    pub fn library() -> String {
        // SAFETY: a constant string of the library.
        unsafe { CStr::from_ptr(ffi::untype_aec_library()) }.to_string_lossy().into_owned()
    }
}

impl EchoCancelling for WebRTCEchoCanceller {
    fn frame_samples(&self) -> i64 {
        self.frame_samples
    }

    fn delay_samples(&self) -> i64 {
        self.delay_samples
    }

    fn process(&self, reference: &[i16], microphone: &[i16]) -> Vec<i16> {
        let frame = self.frame_samples as usize;
        if reference.len() != frame || microphone.len() != frame {
            return microphone.to_vec();
        }
        let mut output = vec![0; frame];
        let handle = self.handle.lock().unwrap();
        // SAFETY: all three buffers are one frame long and the lock is held.
        let failed = unsafe {
            ffi::untype_aec_process_reverse(handle.0.as_ptr(), reference.as_ptr()) != 0
                || ffi::untype_aec_process(handle.0.as_ptr(), microphone.as_ptr(), output.as_mut_ptr()) != 0
        };
        // A frame the library refuses goes through as it came.
        if failed { microphone.to_vec() } else { output }
    }
}

/// What the meeting's echo cancellation did, for the log.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MeetingEchoStatistics {
    /// Microphone frames (10 ms) given back.
    pub frames: i64,
    /// Frames given back without their whole reference: it had not arrived
    /// within the limit, or the recording ended first.
    pub frames_without_reference: i64,
    /// Samples of silence put where the microphone delivered nothing.
    pub filled_samples: i64,
    /// Microphone chunks that arrived after their place had been taken.
    pub late_chunks: i64,
    /// The longest time between a frame's capture and its processing, and
    /// the sum over all frames.
    pub longest_hold: f64,
    pub total_hold: f64,
    /// Frames in which the reference had sound, and the microphone's power
    /// in them before and after.
    pub frames_with_call: i64,
    pub power_before: f64,
    pub power_after: f64,
}

impl MeetingEchoStatistics {
    pub fn average_hold(&self) -> f64 {
        if self.frames > 0 { self.total_hold / self.frames as f64 } else { 0.0 }
    }

    /// How much quieter the microphone is while the call has sound (dB);
    /// `None` when the call never had any.
    pub fn reduction(&self) -> Option<f64> {
        if self.frames_with_call <= 0 || self.power_before <= 0.0 {
            return None;
        }
        Some(10.0 * (self.power_before / self.power_after.max(1e-9)).log10())
    }
}

/// Swift `MeetingEchoAligner.Settings`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeetingEchoAlignerSettings {
    /// How far ahead of a microphone frame its reference is taken. The
    /// echo then comes after its reference in what the canceller sees
    /// (it cannot remove an echo that comes first), also when the two
    /// streams' positions are each off by `tolerance`.
    pub reference_advance: f64,
    /// How far a chunk's capture time may be from where the samples
    /// counted so far put it before the stream is set right. Above the
    /// jitter of the capture times, below half of `reference_advance`.
    pub tolerance: f64,
    /// The longest a microphone frame waits for its reference.
    pub maximum_hold: f64,
    /// The longest gap in the microphone that is filled with silence; a
    /// longer one ends the audio so far and starts again at its own time.
    pub maximum_fill: f64,
    /// How long a microphone chunk waits for one captured before it
    /// (the microphone hands every chunk to a task of its own).
    pub reorder_window: f64,
    /// The cleaned audio is given back in pieces of about this length.
    pub output_chunk: f64,
    /// How much reference is kept.
    pub reference_history: f64,
}

impl Default for MeetingEchoAlignerSettings {
    fn default() -> Self {
        Self {
            reference_advance: 0.040,
            tolerance: 0.015,
            maximum_hold: 3.0,
            maximum_fill: 2.0,
            reorder_window: 0.030,
            output_chunk: 0.1,
            reference_history: 6.0,
        }
    }
}

/// Audio with the time its first sample was captured (Swift `MeetingEchoAligner.Chunk`).
#[derive(Clone, Debug, PartialEq)]
pub struct MeetingEchoChunk {
    pub samples: Vec<i16>,
    pub captured_at: f64,
}

struct Incoming {
    samples: Vec<i16>,
    captured_at: f64,
    arrived_at: f64,
}

/// Brings the meeting's microphone and the system audio (the reference)
/// together for the echo canceller: for every 10 ms of microphone audio, the
/// system audio of the same time.
///
/// Both arrive in chunks with the time their first sample was captured
/// (`ProcessInfo.systemUptime` clock). The system audio can arrive late (by
/// seconds: ScreenCaptureKit, 2026-11-19), so the microphone waits for it:
/// a frame is processed once the reference for its time is there, or after
/// `maximum_hold` with what there is. The microphone's samples come back in
/// the order they were captured, none dropped, each at its capture time
/// (the canceller's own delay is taken out); where the microphone delivered
/// nothing for a moment, silence takes the place.
///
/// A value without threads or clocks of its own: every call says what time
/// it is. `MeetingEchoCanceller` puts it on a queue.
pub struct MeetingEchoAligner {
    pub sample_rate: i64,
    pub settings: MeetingEchoAlignerSettings,
    statistics: MeetingEchoStatistics,
    canceller: Arc<dyn EchoCancelling>,
    frame: i64,
    /// The canceller gives its audio back this many samples late.
    delay: i64,
    advance_samples: i64,
    tolerance_samples: i64,
    maximum_fill_samples: i64,
    history_samples: i64,
    output_samples: i64,

    /// The time of sample 0 of both streams (the first capture time seen).
    origin: Option<f64>,

    /// The reference, by capture time: `reference[0]` is sample `reference_base`.
    reference: Vec<i16>,
    reference_base: i64,
    /// The first reference sample ever (`None`: none yet).
    reference_start: Option<i64>,

    /// Microphone chunks waiting for one captured before them, by capture time.
    incoming: Vec<Incoming>,
    /// Microphone audio waiting for its reference: `pending[0]` is sample `pending_index`.
    pending: Vec<i16>,
    pending_index: i64,
    microphone_started: bool,

    /// Cleaned audio not yet given back: `ready[0]` is sample `ready_index`.
    ready: Vec<i16>,
    ready_index: i64,
    /// Samples the canceller still gives back from before this stretch of
    /// audio (at the start, and after a gap too long to fill).
    discard: i64,
    /// Audio of this stretch has gone into the canceller.
    stretch_has_audio: bool,
}

/// The reference has sound above this (mean square of PCM16, -50 dBFS).
const CALL_POWER: f64 = 32_768.0 * 32_768.0 * 1e-5;

impl MeetingEchoAligner {
    pub fn new(sample_rate: i64, canceller: Arc<dyn EchoCancelling>) -> Self {
        Self::with_settings(sample_rate, canceller, MeetingEchoAlignerSettings::default())
    }

    /// Swift `init(sampleRate:canceller:settings:)`.
    pub fn with_settings(
        sample_rate: i64,
        canceller: Arc<dyn EchoCancelling>,
        settings: MeetingEchoAlignerSettings,
    ) -> Self {
        let frame = canceller.frame_samples();
        let delay = canceller.delay_samples().max(0);
        let samples = |seconds: f64| (seconds * sample_rate as f64).round() as i64;
        Self {
            sample_rate,
            settings,
            statistics: MeetingEchoStatistics::default(),
            canceller,
            frame,
            delay,
            advance_samples: samples(settings.reference_advance),
            tolerance_samples: samples(settings.tolerance),
            maximum_fill_samples: samples(settings.maximum_fill),
            history_samples: frame.max(samples(settings.reference_history)),
            output_samples: frame.max(samples(settings.output_chunk)),
            origin: None,
            reference: Vec::new(),
            reference_base: 0,
            reference_start: None,
            incoming: Vec::new(),
            pending: Vec::new(),
            pending_index: 0,
            microphone_started: false,
            ready: Vec::new(),
            ready_index: 0,
            discard: delay,
            stretch_has_audio: false,
        }
    }

    pub fn statistics(&self) -> MeetingEchoStatistics {
        self.statistics
    }

    /// System audio whose first sample was captured at `captured_at`; `now` is
    /// the time it arrived. Gives back the microphone audio this completes.
    pub fn push_reference(&mut self, samples: &[i16], captured_at: f64, now: f64) -> Vec<MeetingEchoChunk> {
        if samples.is_empty() {
            return Vec::new();
        }
        let expected = self.index(captured_at);
        if self.reference_start.is_none() {
            self.reference_start = Some(expected);
            self.reference_base = expected;
            self.reference = samples.to_vec();
        } else {
            let deviation = expected - self.reference_end();
            if deviation > self.tolerance_samples {
                // Audio is missing (ScreenCaptureKit drops some when its
                // queue is full): silence in its place.
                if deviation >= self.history_samples {
                    self.reference.clear();
                    self.reference_base = expected;
                } else {
                    append_silence(&mut self.reference, deviation);
                }
            } else if deviation < -self.tolerance_samples {
                // Earlier than the samples counted so far say: the chunk
                // goes where its own time puts it.
                remove_last(&mut self.reference, -deviation);
                if self.reference.is_empty() {
                    self.reference_base = expected;
                }
            }
            self.reference.extend_from_slice(samples);
        }
        let count = self.reference.len() as i64;
        if count > 2 * self.history_samples {
            let extra = count - self.history_samples;
            self.reference.drain(..extra as usize);
            self.reference_base += extra;
        }
        self.advance(now)
    }

    /// Microphone audio whose first sample was captured at `captured_at`;
    /// `now` is the time it arrived. Gives back the audio that is ready.
    pub fn push_microphone(&mut self, samples: &[i16], captured_at: f64, now: f64) -> Vec<MeetingEchoChunk> {
        if samples.is_empty() {
            return Vec::new();
        }
        self.index(captured_at);
        let position =
            self.incoming.iter().position(|chunk| chunk.captured_at > captured_at).unwrap_or(self.incoming.len());
        self.incoming.insert(position, Incoming { samples: samples.to_vec(), captured_at, arrived_at: now });
        self.advance(now)
    }

    /// The end of the recording: everything still held, with the reference
    /// that is there.
    pub fn finish(&mut self, now: f64) -> Vec<MeetingEchoChunk> {
        let mut chunks = Vec::new();
        self.release(self.incoming.len(), now, &mut chunks);
        self.drain(now, &mut chunks);
        self.flush(&mut chunks);
        chunks
    }

    // MARK: - Internals

    fn reference_end(&self) -> i64 {
        self.reference_base + self.reference.len() as i64
    }

    fn pending_count(&self) -> i64 {
        self.pending.len() as i64
    }

    /// The first time asked for becomes the time of sample 0.
    fn index(&mut self, time: f64) -> i64 {
        let start = *self.origin.get_or_insert(time);
        ((time - start) * self.sample_rate as f64).round() as i64
    }

    fn time(&self, index: i64) -> f64 {
        self.origin.unwrap_or(0.0) + index as f64 / self.sample_rate as f64
    }

    fn advance(&mut self, now: f64) -> Vec<MeetingEchoChunk> {
        let mut chunks = Vec::new();
        // A chunk that has waited the reorder window goes on, with every
        // chunk captured before it.
        let window = self.settings.reorder_window;
        if let Some(last) = self.incoming.iter().rposition(|chunk| now - chunk.arrived_at >= window) {
            self.release(last + 1, now, &mut chunks);
        }
        self.process(now, false, &mut chunks);
        if self.ready.len() as i64 >= self.output_samples {
            self.flush(&mut chunks);
        }
        chunks
    }

    /// Moves the first `count` waiting chunks, in capture order, to the
    /// audio that waits for its reference.
    fn release(&mut self, count: usize, now: f64, chunks: &mut Vec<MeetingEchoChunk>) {
        let released: Vec<Incoming> = self.incoming.drain(..count).collect();
        for chunk in released {
            self.place(chunk, now, chunks);
        }
    }

    fn place(&mut self, chunk: Incoming, now: f64, chunks: &mut Vec<MeetingEchoChunk>) {
        let expected = self.index(chunk.captured_at);
        if !self.microphone_started {
            self.microphone_started = true;
            self.pending_index = expected;
            self.pending = chunk.samples;
            return;
        }
        let deviation = expected - (self.pending_index + self.pending_count());
        if deviation > self.tolerance_samples {
            if deviation <= self.maximum_fill_samples {
                // The microphone delivered nothing for a moment: silence,
                // so that what follows stays at its own time.
                append_silence(&mut self.pending, deviation);
                self.statistics.filled_samples += deviation;
            } else {
                // Too long to fill: the audio so far ends here and the
                // microphone starts again at its own time.
                self.drain(now, chunks);
                self.flush(chunks);
                self.pending_index = expected;
            }
        } else if deviation < -self.tolerance_samples {
            if -deviation >= chunk.samples.len() as i64 {
                // Wholly before audio already placed: it came after the
                // reorder window and its place has been taken.
                self.statistics.late_chunks += 1;
                return;
            }
            // Earlier than the samples counted so far say: the audio is
            // kept, and the times of what is still held move back with it.
            self.pending_index += deviation;
        }
        self.pending.extend_from_slice(&chunk.samples);
    }

    /// Processes the frames whose reference is there (all full frames when
    /// `forced`).
    fn process(&mut self, now: f64, forced: bool, chunks: &mut Vec<MeetingEchoChunk>) {
        let mut offset = 0;
        while self.pending_count() - offset >= self.frame {
            let index = self.pending_index + offset;
            // One past the last reference sample this frame is given.
            let needed = index + self.advance_samples + self.frame;
            let covered = self.reference_start.is_some() && self.reference_end() >= needed;
            // Before the system audio began: nothing will come for it.
            let never_comes = self.reference_start.is_some_and(|start| needed <= start);
            let held = now - self.time(index + self.frame);
            if !(forced || covered || never_comes || held >= self.settings.maximum_hold) {
                break;
            }
            let microphone = self.pending[offset as usize..(offset + self.frame) as usize].to_vec();
            let call = self.reference_frame(index + self.advance_samples);
            let cleaned = self.canceller.process(&call, &microphone);
            self.stretch_has_audio = true;

            self.statistics.frames += 1;
            if !covered && !never_comes {
                self.statistics.frames_without_reference += 1;
            }
            self.statistics.longest_hold = self.statistics.longest_hold.max(held);
            self.statistics.total_hold += held.max(0.0);
            if power(&call) > CALL_POWER {
                self.statistics.frames_with_call += 1;
                self.statistics.power_before += power(&microphone);
                self.statistics.power_after += power(&cleaned);
            }
            // What comes back is the audio of `delay` samples earlier.
            self.append(&cleaned, index - self.delay, chunks);
            offset += self.frame;
        }
        if offset > 0 {
            self.pending.drain(..offset as usize);
            self.pending_index += offset;
        }
    }

    /// Everything held goes out now, with the reference that is there, and
    /// this stretch of audio ends: exactly the samples that came in.
    fn drain(&mut self, now: f64, chunks: &mut Vec<MeetingEchoChunk>) {
        self.process(now, true, chunks);
        let mut padding = 0;
        if !self.pending.is_empty() {
            // The last part of a frame: processed with silence after it.
            padding = self.frame - self.pending_count();
            append_silence(&mut self.pending, padding);
            self.process(now, true, chunks);
        }
        if !self.stretch_has_audio {
            return;
        }
        self.stretch_has_audio = false;
        if padding >= self.delay {
            // More came back than came in: the silence after it goes again.
            remove_last(&mut self.ready, padding - self.delay);
        } else {
            // The canceller still holds the last of the audio: silence
            // pushes it out.
            let mut missing = self.delay - padding;
            let mut index = self.pending_index - self.delay;
            let silence = vec![0; self.frame as usize];
            while missing > 0 {
                let tail = self.canceller.process(&silence, &silence);
                let count = missing.min(tail.len() as i64);
                if count <= 0 {
                    break;
                }
                self.append(&tail[..count as usize], index, chunks);
                index += tail.len() as i64;
                missing -= count;
            }
        }
        // What the canceller holds now is silence: the next stretch's first
        // output is not its own.
        self.discard = self.delay;
    }

    /// The reference for one frame; silence where there is none.
    fn reference_frame(&self, start: i64) -> Vec<i16> {
        let mut result = vec![0; self.frame as usize];
        let lower = start.max(self.reference_base);
        let upper = (start + self.frame).min(self.reference_end());
        if lower < upper {
            result[(lower - start) as usize..(upper - start) as usize].copy_from_slice(
                &self.reference[(lower - self.reference_base) as usize..(upper - self.reference_base) as usize],
            );
        }
        result
    }

    fn append(&mut self, samples: &[i16], index: i64, chunks: &mut Vec<MeetingEchoChunk>) {
        let mut samples = samples;
        let mut index = index;
        if self.discard > 0 {
            let dropped = self.discard.min(samples.len() as i64);
            samples = &samples[dropped as usize..];
            index += dropped;
            self.discard -= dropped;
            if samples.is_empty() {
                return;
            }
        }
        if !self.ready.is_empty()
            && (index - (self.ready_index + self.ready.len() as i64)).abs() > self.tolerance_samples
        {
            self.flush(chunks);
        }
        if self.ready.is_empty() {
            self.ready_index = index;
        }
        self.ready.extend_from_slice(samples);
    }

    fn flush(&mut self, chunks: &mut Vec<MeetingEchoChunk>) {
        if self.ready.is_empty() {
            return;
        }
        let captured_at = self.time(self.ready_index);
        chunks.push(MeetingEchoChunk { samples: std::mem::take(&mut self.ready), captured_at });
    }
}

/// `append(contentsOf: repeatElement(0, count: count))`.
fn append_silence(samples: &mut Vec<i16>, count: i64) {
    samples.resize(samples.len() + count as usize, 0);
}

/// `removeLast(min(count, samples.count))`.
fn remove_last(samples: &mut Vec<i16>, count: i64) {
    samples.truncate(samples.len().saturating_sub(count as usize));
}

fn power(samples: &[i16]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    samples.iter().fold(0.0, |sum, sample| sum + f64::from(*sample) * f64::from(*sample)) / samples.len() as f64
}

/// `(pcm, captured_at)`: cleaned microphone audio (PCM16 mono) with the time
/// its first sample was captured (Swift `MeetingEchoCanceller.Output`).
pub type MeetingEchoOutput = Arc<dyn Fn(Bytes, f64) + Send + Sync>;

/// The meeting's echo cancellation: takes the microphone and the system
/// audio as they arrive (from their own threads) and gives back the
/// microphone without the call's sound, in capture order, on one queue.
pub struct MeetingEchoCanceller {
    queue: DispatchRetained<DispatchQueue>,
    /// Touched only on `queue`, so the lock is never contended.
    state: Arc<Mutex<CancellerState>>,
}

struct CancellerState {
    aligner: MeetingEchoAligner,
    finished: bool,
    on_output: MeetingEchoOutput,
}

impl MeetingEchoCanceller {
    /// `on_output` gets the cleaned microphone audio on this canceller's queue.
    pub fn new(sample_rate: i64, canceller: Arc<dyn EchoCancelling>, on_output: MeetingEchoOutput) -> Self {
        Self::with_settings(sample_rate, canceller, MeetingEchoAlignerSettings::default(), on_output)
    }

    /// Swift `init(sampleRate:canceller:settings:onOutput:)`.
    pub fn with_settings(
        sample_rate: i64,
        canceller: Arc<dyn EchoCancelling>,
        settings: MeetingEchoAlignerSettings,
        on_output: MeetingEchoOutput,
    ) -> Self {
        Self {
            queue: DispatchQueue::new("untype.meeting.echo-canceller", DispatchQueueAttr::SERIAL),
            state: Arc::new(Mutex::new(CancellerState {
                aligner: MeetingEchoAligner::with_settings(sample_rate, canceller, settings),
                finished: false,
                on_output,
            })),
        }
    }

    /// With WebRTC's canceller; `None` when it cannot be made for this rate.
    pub fn make(sample_rate: i64, on_output: MeetingEchoOutput) -> Option<Self> {
        let canceller = WebRTCEchoCanceller::new(sample_rate)?;
        Some(Self::new(sample_rate, Arc::new(canceller), on_output))
    }

    /// System audio (PCM16 mono) whose first sample was captured at `captured_at`.
    pub fn push_reference(&self, pcm: Bytes, captured_at: f64) {
        let now = system_uptime();
        self.on_queue(move |aligner| {
            aligner.push_reference(&MeetingAudioRecorder::samples(&pcm), captured_at, now)
        });
    }

    /// Microphone audio (PCM16 mono) whose first sample was captured at `captured_at`.
    pub fn push_microphone(&self, pcm: Bytes, captured_at: f64) {
        let now = system_uptime();
        self.on_queue(move |aligner| {
            aligner.push_microphone(&MeetingAudioRecorder::samples(&pcm), captured_at, now)
        });
    }

    fn on_queue(&self, work: impl FnOnce(&mut MeetingEchoAligner) -> Vec<MeetingEchoChunk> + Send + 'static) {
        let state = self.state.clone();
        self.queue.exec_async(move || {
            let mut state = state.lock().unwrap();
            if state.finished {
                return;
            }
            let chunks = work(&mut state.aligner);
            state.deliver(chunks);
        });
    }

    /// What was done so far.
    pub fn statistics(&self) -> MeetingEchoStatistics {
        let mut statistics = MeetingEchoStatistics::default();
        self.queue.exec_sync(|| statistics = self.state.lock().unwrap().aligner.statistics());
        statistics
    }

    /// Gives back everything still held and says what was done. Audio
    /// pushed afterwards is ignored.
    pub fn finish(&self) -> MeetingEchoStatistics {
        let mut statistics = MeetingEchoStatistics::default();
        self.queue.exec_sync(|| {
            let mut state = self.state.lock().unwrap();
            if !state.finished {
                state.finished = true;
                let chunks = state.aligner.finish(system_uptime());
                state.deliver(chunks);
            }
            statistics = state.aligner.statistics();
        });
        statistics
    }
}

impl CancellerState {
    fn deliver(&self, chunks: Vec<MeetingEchoChunk>) {
        for chunk in chunks {
            let pcm: Vec<u8> = chunk.samples.iter().flat_map(|sample| sample.to_le_bytes()).collect();
            (self.on_output)(Bytes::from(pcm), chunk.captured_at);
        }
    }
}
