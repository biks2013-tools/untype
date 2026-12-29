//! Port of Sources/UntypeMac/MeetingAudio.swift
//!
//! The settings types are compiled with the feature `data` (they are what
//! `untype_ui_settings` resolves); everything that handles audio is in
//! `recording`, with the feature `audio`, and re-exported here.

use serde::{Deserialize, Serialize};
use untype_core::meeting_transcript::MeetingSide;

/// Which sides of a meeting are saved as audio next to the transcript.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MeetingAudioSources {
    /// No audio is saved (transcript only).
    None,
    /// The microphone and the system audio.
    Both,
    Microphone,
    System,
}

impl MeetingAudioSources {
    /// Swift `allCases`.
    pub const ALL_CASES: [Self; 4] = [Self::None, Self::Both, Self::Microphone, Self::System];

    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Both => "both",
            Self::Microphone => "microphone",
            Self::System => "system",
        }
    }

    /// Swift `MeetingAudioSources(rawValue:)`.
    pub fn from_raw(raw_value: &str) -> Option<Self> {
        Self::ALL_CASES.into_iter().find(|case| case.as_str() == raw_value)
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::None => "Off",
            Self::Both => "Microphone and system audio",
            Self::Microphone => "Microphone only",
            Self::System => "System audio only",
        }
    }

    #[doc(hidden)]
    pub fn includes(self, side: MeetingSide) -> bool {
        match self {
            Self::None => false,
            Self::Both => true,
            Self::Microphone => side == MeetingSide::You,
            Self::System => side == MeetingSide::Call,
        }
    }
}

/// How the two sides are saved when both are (`MeetingAudioSources::Both`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MeetingAudioLayout {
    /// One file per side.
    Separate,
    /// One file with both sides mixed.
    Mixed,
}

impl MeetingAudioLayout {
    /// Swift `allCases`.
    pub const ALL_CASES: [Self; 2] = [Self::Separate, Self::Mixed];

    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Separate => "separate",
            Self::Mixed => "mixed",
        }
    }

    /// Swift `MeetingAudioLayout(rawValue:)`.
    pub fn from_raw(raw_value: &str) -> Option<Self> {
        Self::ALL_CASES.into_iter().find(|case| case.as_str() == raw_value)
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::Separate => "Separate files",
            Self::Mixed => "One mixed file",
        }
    }
}

/// The audio part of the meeting settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MeetingAudioSettings {
    pub sources: MeetingAudioSources,
    pub layout: MeetingAudioLayout,
}

impl MeetingAudioSettings {
    pub const fn new(sources: MeetingAudioSources, layout: MeetingAudioLayout) -> Self {
        Self { sources, layout }
    }

    pub const OFF: Self = Self::new(MeetingAudioSources::None, MeetingAudioLayout::Separate);

    /// Both sides go into one file.
    pub fn is_mixed(&self) -> bool {
        self.sources == MeetingAudioSources::Both && self.layout == MeetingAudioLayout::Mixed
    }

    pub fn summary(&self) -> &'static str {
        match self.sources {
            MeetingAudioSources::None => "off",
            MeetingAudioSources::Microphone => "microphone",
            MeetingAudioSources::System => "system audio",
            MeetingAudioSources::Both if self.is_mixed() => "microphone and system audio, mixed",
            MeetingAudioSources::Both => "microphone and system audio, separate files",
        }
    }
}

#[cfg(feature = "audio")]
pub use recording::{
    MeetingAudioFileWriter, MeetingAudioMixer, MeetingAudioRecorder, MeetingAudioTimeline, MeetingFileNamesAudio,
};

#[cfg(feature = "audio")]
mod recording {
    use std::ffi::c_void;
    use std::path::{Path, PathBuf};
    use std::ptr::{self, NonNull};
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::Duration;

    use block2::RcBlock;
    use bytes::Bytes;
    use dispatch2::{DispatchQueue, DispatchQueueAttr, DispatchRetained};
    use objc2::AnyThread;
    use objc2::rc::{Retained, autoreleasepool};
    use objc2::runtime::AnyObject;
    use objc2_av_foundation::{
        AVAssetWriter, AVAssetWriterInput, AVAssetWriterStatus, AVFileTypeAppleM4A, AVMediaTypeAudio,
    };
    use objc2_avf_audio::{AVEncoderBitRateKey, AVFormatIDKey, AVNumberOfChannelsKey, AVSampleRateKey};
    use objc2_core_audio_types::{
        AudioStreamBasicDescription, kAudioFormatFlagIsPacked, kAudioFormatFlagIsSignedInteger, kAudioFormatLinearPCM,
        kAudioFormatMPEG4AAC,
    };
    use objc2_core_foundation::CFRetained;
    use objc2_core_media::{
        CMAudioFormatDescriptionCreate, CMAudioSampleBufferCreateReadyWithPacketDescriptions, CMBlockBuffer,
        CMFormatDescription, CMSampleBuffer, CMTime, kCMTimeZero,
    };
    use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL};
    use untype_core::meeting_transcript::{MeetingFileNames, MeetingSide};
    use untype_core::swift_compat::{self, CocoaError};

    use crate::meeting_recorder::MeetingError;
    use super::{MeetingAudioSettings, MeetingAudioSources};

    /// Places the chunks of one audio source on the meeting's clock, so the
    /// saved audio lines up with the transcript and with the other side: the
    /// time before the first chunk, and any gap of half a second or more
    /// between chunks, becomes silence.
    #[derive(Clone, Debug)]
    pub struct MeetingAudioTimeline {
        pub sample_rate: i64,
        pub start: f64,
        position: i64,
        started: bool,
    }

    impl MeetingAudioTimeline {
        pub fn new(sample_rate: i64, start: f64) -> Self {
            Self { sample_rate, start, position: 0, started: false }
        }

        /// Samples placed so far (silence included).
        pub fn position(&self) -> i64 {
            self.position
        }

        /// The silence (in samples) that goes before a chunk of `sample_count`
        /// samples that arrived at `uptime`; the chunk is then counted as placed.
        pub fn place(&mut self, sample_count: i64, uptime: f64) -> i64 {
            let expected =
                (((uptime - self.start) * self.sample_rate as f64).round() as i64 - sample_count).max(0);
            let mut gap = expected - self.position;
            if self.started && gap < self.sample_rate / 2 {
                gap = 0;
            }
            gap = gap.max(0);
            self.started = true;
            self.position += gap + sample_count;
            gap
        }
    }

    /// Mixes two sources that arrive in chunks at their own pace. Each chunk is
    /// added at its place on the meeting's clock; samples are released once both
    /// sources have passed them, or when one source is more than `max_lag`
    /// samples behind the other.
    #[derive(Clone, Debug)]
    pub struct MeetingAudioMixer {
        pub max_lag: i64,
        base: i64,
        buffer: Vec<i32>,
        ends: [i64; 2],
    }

    impl MeetingAudioMixer {
        pub fn new(max_lag: i64) -> Self {
            Self { max_lag, base: 0, buffer: Vec::new(), ends: [0, 0] }
        }

        /// Adds `samples` of `source` (0 or 1) at `position` and returns the
        /// mixed samples that are complete.
        pub fn add(&mut self, samples: &[i16], position: i64, source: usize) -> Vec<i16> {
            let end = position + samples.len() as i64;
            if end > self.base + self.buffer.len() as i64 {
                self.buffer.resize((end - self.base) as usize, 0);
            }
            for (offset, sample) in samples.iter().enumerate() {
                let index = position + offset as i64 - self.base;
                // Before `base`: already released (the source was too far behind).
                if index >= 0 {
                    self.buffer[index as usize] += i32::from(*sample);
                }
            }
            self.ends[source] = self.ends[source].max(end);
            let latest = self.ends[0].max(self.ends[1]);
            let ready = self.ends[0].min(self.ends[1]).max(latest - self.max_lag);
            self.release(ready)
        }

        /// Everything still held.
        pub fn finish(&mut self) -> Vec<i16> {
            self.release(self.base + self.buffer.len() as i64)
        }

        fn release(&mut self, position: i64) -> Vec<i16> {
            let count = (self.buffer.len() as i64).min(position - self.base);
            if count <= 0 {
                return Vec::new();
            }
            let mixed = self
                .buffer
                .drain(..count as usize)
                .map(|sample| sample.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16)
                .collect();
            self.base += count;
            mixed
        }
    }

    /// Writes PCM16 mono samples to an AAC `.m4a` file as they arrive. The file
    /// is written in fragments of two seconds (as the ntakker recorder does), so
    /// it grows during the meeting and what is on disk plays even when the
    /// recording never gets to close it.
    pub struct MeetingAudioFileWriter {
        pub url: PathBuf,
        sample_rate: i64,
        writer: Retained<AVAssetWriter>,
        input: Retained<AVAssetWriterInput>,
        format_description: CFRetained<CMFormatDescription>,
        written: i64,
        closed: bool,
    }

    // SAFETY: the writer is used by one caller at a time (`&mut self`), on
    // whatever thread that is, which AVAssetWriter and its input allow.
    unsafe impl Send for MeetingAudioFileWriter {}

    impl MeetingAudioFileWriter {
        /// Seconds of audio per fragment on disk.
        pub const FRAGMENT_SECONDS: i64 = 2;

        pub fn new(url: &Path, sample_rate: i64) -> anyhow::Result<Self> {
            autoreleasepool(|_| Self::make(url, sample_rate))
        }

        fn make(url: &Path, sample_rate: i64) -> anyhow::Result<Self> {
            let mut description = AudioStreamBasicDescription {
                mSampleRate: sample_rate as f64,
                mFormatID: kAudioFormatLinearPCM,
                mFormatFlags: kAudioFormatFlagIsSignedInteger | kAudioFormatFlagIsPacked,
                mBytesPerPacket: 2,
                mFramesPerPacket: 1,
                mBytesPerFrame: 2,
                mChannelsPerFrame: 1,
                mBitsPerChannel: 16,
                mReserved: 0,
            };
            let mut format: *const CMFormatDescription = ptr::null();
            // SAFETY: both pointers are to live variables; there is no layout,
            // cookie or extension.
            let status = unsafe {
                CMAudioFormatDescriptionCreate(
                    None,
                    NonNull::from(&mut description),
                    0,
                    ptr::null(),
                    0,
                    ptr::null(),
                    None,
                    NonNull::from(&mut format),
                )
            };
            let format_description = match NonNull::new(format.cast_mut()) {
                // SAFETY: a "Create" function gives a retained object.
                Some(format) if status == 0 => unsafe { CFRetained::from_raw(format) },
                _ => return Err(capture(format!("the audio format could not be made ({status})"))),
            };
            remove_item(url);
            let file_url = NSURL::fileURLWithPath(&NSString::from_str(&swift_compat::path_string(url)));
            let file_type = unsafe { AVFileTypeAppleM4A }.expect("AVFileTypeAppleM4A");
            // SAFETY: a file URL and a file type the writer knows.
            let writer = unsafe { AVAssetWriter::initWithURL_fileType_error(AVAssetWriter::alloc(), &file_url, file_type) }
                .map_err(|error| CocoaError { description: error.localizedDescription().to_string(), source: None })?;
            // Not optimised for network use: that makes AVAssetWriter keep the
            // audio in a temporary file and leave this one empty until the end
            // (measured 2026-11-12), which defeats writing as it arrives.
            unsafe {
                writer.setShouldOptimizeForNetworkUse(false);
                writer.setMovieFragmentInterval(CMTime::new(Self::FRAGMENT_SECONDS, 1));
            }
            // SAFETY: the keys and the types of their values are those of AVAudioSettings.h.
            let input = unsafe {
                let keys = [AVFormatIDKey, AVSampleRateKey, AVNumberOfChannelsKey, AVEncoderBitRateKey]
                    .map(|key| key.expect("AVAudioSettings key"));
                let values: [Retained<AnyObject>; 4] = [
                    NSNumber::new_u32(kAudioFormatMPEG4AAC).into(),
                    NSNumber::new_i64(sample_rate).into(),
                    NSNumber::new_i64(1).into(),
                    NSNumber::new_i64(32_000).into(),
                ];
                let settings = NSDictionary::from_retained_objects(&keys, &values);
                AVAssetWriterInput::initWithMediaType_outputSettings(
                    AVAssetWriterInput::alloc(),
                    AVMediaTypeAudio.expect("AVMediaTypeAudio"),
                    Some(&settings),
                )
            };
            unsafe {
                input.setExpectsMediaDataInRealTime(true);
                if !writer.canAddInput(&input) {
                    return Err(capture("the audio file does not take AAC audio"));
                }
                writer.addInput(&input);
                if !writer.startWriting() {
                    return Err(writer_error(&writer, "the audio file could not be started"));
                }
                writer.startSessionAtSourceTime(kCMTimeZero);
            }
            Ok(Self { url: url.to_path_buf(), sample_rate, writer, input, format_description, written: 0, closed: false })
        }

        pub fn write(&mut self, samples: &[i16]) -> anyhow::Result<()> {
            if self.closed || samples.is_empty() {
                return Ok(());
            }
            autoreleasepool(|_| self.append(samples))
        }

        fn append(&mut self, samples: &[i16]) -> anyhow::Result<()> {
            let byte_count = size_of_val(samples);
            let mut block: *mut CMBlockBuffer = ptr::null_mut();
            // SAFETY: no memory block is given, so Core Media allocates one of
            // `byte_count` bytes; the out pointer is to a live variable.
            let mut status = unsafe {
                CMBlockBuffer::create_with_memory_block(
                    None,
                    ptr::null_mut(),
                    byte_count,
                    None,
                    ptr::null(),
                    0,
                    byte_count,
                    0,
                    NonNull::from(&mut block),
                )
            };
            let block = match NonNull::new(block) {
                // SAFETY: a "Create" function gives a retained object.
                Some(block) if status == 0 => unsafe { CFRetained::from_raw(block) },
                _ => return Err(capture(format!("the audio buffer could not be made ({status})"))),
            };
            // SAFETY: `samples` is `byte_count` bytes, as the block is.
            status = unsafe {
                CMBlockBuffer::replace_data_bytes(NonNull::from(samples).cast::<c_void>(), &block, 0, byte_count)
            };
            if status != 0 {
                return Err(capture(format!("the audio buffer could not be filled ({status})")));
            }
            let mut sample_buffer: *mut CMSampleBuffer = ptr::null_mut();
            // SAFETY: the block holds `samples.len()` samples of the format; PCM
            // needs no packet descriptions.
            status = unsafe {
                CMAudioSampleBufferCreateReadyWithPacketDescriptions(
                    None,
                    &block,
                    &self.format_description,
                    samples.len() as isize,
                    CMTime::new(self.written, self.sample_rate as i32),
                    ptr::null(),
                    NonNull::from(&mut sample_buffer),
                )
            };
            let sample_buffer = match NonNull::new(sample_buffer) {
                // SAFETY: a "Create" function gives a retained object.
                Some(buffer) if status == 0 => unsafe { CFRetained::from_raw(buffer) },
                _ => return Err(capture(format!("the audio sample could not be made ({status})"))),
            };
            // SAFETY: the input belongs to the writer, whose session is started.
            unsafe {
                // The encoder is briefly busy when a lot arrives at once (a long
                // silence being filled in); this runs on the audio file's own queue.
                let mut waited = 0;
                while !self.input.isReadyForMoreMediaData()
                    && self.writer.status() == AVAssetWriterStatus::Writing
                    && waited < 2_000
                {
                    std::thread::sleep(Duration::from_micros(1_000));
                    waited += 1;
                }
                if !(self.writer.status() == AVAssetWriterStatus::Writing
                    && self.input.isReadyForMoreMediaData()
                    && self.input.appendSampleBuffer(&sample_buffer))
                {
                    return Err(writer_error(&self.writer, "the audio file stopped taking audio"));
                }
            }
            self.written += samples.len() as i64;
            Ok(())
        }

        pub fn write_silence(&mut self, count: i64) -> anyhow::Result<()> {
            let mut left = count;
            while left > 0 {
                let step = left.min(16_000);
                self.write(&vec![0; step as usize])?;
                left -= step;
            }
            Ok(())
        }

        /// Finishes the file.
        pub fn close(&mut self) {
            if self.closed {
                return;
            }
            self.closed = true;
            autoreleasepool(|_| {
                // SAFETY: the writer is still writing when it is finished.
                unsafe {
                    if self.writer.status() != AVAssetWriterStatus::Writing {
                        return;
                    }
                    self.input.markAsFinished();
                    let (done, finished) = mpsc::channel();
                    self.writer.finishWritingWithCompletionHandler(&RcBlock::new(move || {
                        let _ = done.send(());
                    }));
                    let _ = finished.recv_timeout(Duration::from_secs(10));
                }
            });
        }
    }

    fn capture(message: impl Into<String>) -> anyhow::Error {
        MeetingError::Capture(message.into()).into()
    }

    /// `MeetingError.capture(writer.error?.localizedDescription ?? otherwise)`.
    fn writer_error(writer: &AVAssetWriter, otherwise: &str) -> anyhow::Error {
        // SAFETY: a thread-safe property.
        let error = unsafe { writer.error() };
        capture(error.map_or_else(|| otherwise.to_string(), |error| error.localizedDescription().to_string()))
    }

    /// `try? FileManager.default.removeItem(at:)`.
    fn remove_item(path: &Path) {
        let is_folder = std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_dir());
        let _ = if is_folder { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
    }

    /// Saves the audio of a meeting next to its transcript, as the settings ask:
    /// one side, both sides in separate files, or both mixed in one file. Audio
    /// arrives from the two capture threads; the work is done on one queue. A
    /// write error stops the audio (reported once) and never the meeting.
    pub struct MeetingAudioRecorder {
        pub settings: MeetingAudioSettings,
        sample_rate: i64,
        queue: DispatchRetained<DispatchQueue>,
        /// Touched only on `queue`, so the lock is never contended.
        state: Arc<Mutex<RecorderState>>,
    }

    struct RecorderState {
        on_error: Arc<dyn Fn(String) + Send + Sync>,
        /// By `side_index`.
        timelines: [MeetingAudioTimeline; 2],
        writers: [Option<MeetingAudioFileWriter>; 2],
        mixed_writer: Option<MeetingAudioFileWriter>,
        mixer: MeetingAudioMixer,
        failed: bool,
    }

    fn side_index(side: MeetingSide) -> usize {
        match side {
            MeetingSide::You => 0,
            MeetingSide::Call => 1,
        }
    }

    impl MeetingAudioRecorder {
        pub fn new(
            folder: &Path,
            names: &MeetingFileNames,
            settings: MeetingAudioSettings,
            sample_rate: i64,
            start_uptime: f64,
            on_error: Arc<dyn Fn(String) + Send + Sync>,
        ) -> anyhow::Result<Self> {
            let writer = |name: String| {
                MeetingAudioFileWriter::new(&swift_compat::appending_path_component(folder, &name), sample_rate)
            };
            let mut mixed_writer = None;
            let mut writers = [None, None];
            if settings.is_mixed() {
                mixed_writer = Some(writer(names.mixed_audio())?);
            } else {
                if settings.sources.includes(MeetingSide::You) {
                    writers[0] = Some(writer(names.microphone_audio())?);
                }
                if settings.sources.includes(MeetingSide::Call) {
                    writers[1] = Some(writer(names.system_audio())?);
                }
            }
            let timeline = MeetingAudioTimeline::new(sample_rate, start_uptime);
            Ok(Self {
                settings,
                sample_rate,
                queue: DispatchQueue::new("untype.meeting.audio-file", DispatchQueueAttr::SERIAL),
                state: Arc::new(Mutex::new(RecorderState {
                    on_error,
                    timelines: [timeline.clone(), timeline],
                    writers,
                    mixed_writer,
                    mixer: MeetingAudioMixer::new(sample_rate * 2),
                    failed: false,
                })),
            })
        }

        /// PCM16 mono audio of one side whose first sample was captured at
        /// `captured_at` (`ProcessInfo.systemUptime` clock). Placing by capture
        /// time, not arrival, keeps the sides in step when one is delivered late
        /// (2026-11-19: system audio delivered 2 s late left `.system.m4a` 1.96 s
        /// behind `.mic.m4a` for a whole recording).
        pub fn push(&self, pcm: Bytes, side: MeetingSide, captured_at: f64) {
            if !self.settings.sources.includes(side) {
                return;
            }
            let sample_rate = self.sample_rate;
            let state = self.state.clone();
            self.queue.exec_async(move || {
                let mut state = state.lock().unwrap();
                if state.failed {
                    return;
                }
                let samples = Self::samples(&pcm);
                if samples.is_empty() {
                    return;
                }
                if let Err(error) = state.write(&samples, side, captured_at, sample_rate) {
                    state.fail(&error);
                }
            });
        }

        /// Ends the files and returns the ones that were written.
        pub fn finish(&self) -> Vec<PathBuf> {
            let mut urls = Vec::new();
            self.queue.exec_sync(|| {
                let mut state = self.state.lock().unwrap();
                if let Some(mut mixed_writer) = state.mixed_writer.take() {
                    if !state.failed {
                        let rest = state.mixer.finish();
                        if let Err(error) = mixed_writer.write(&rest) {
                            state.fail(&error);
                        }
                    }
                    mixed_writer.close();
                    urls.push(mixed_writer.url.clone());
                }
                for side in [MeetingSide::You, MeetingSide::Call] {
                    if let Some(mut writer) = state.writers[side_index(side)].take() {
                        writer.close();
                        urls.push(writer.url.clone());
                    }
                }
            });
            urls
        }

        /// The length of PCM16 mono audio in seconds.
        pub fn seconds(pcm: &[u8], sample_rate: i64) -> f64 {
            (pcm.len() / size_of::<i16>()) as f64 / sample_rate.max(1) as f64
        }

        pub fn samples(pcm: &[u8]) -> Vec<i16> {
            pcm.as_chunks::<2>().0.iter().map(|bytes| i16::from_le_bytes(*bytes)).collect()
        }
    }

    impl RecorderState {
        fn write(&mut self, samples: &[i16], side: MeetingSide, captured_at: f64, sample_rate: i64) -> anyhow::Result<()> {
            let index = side_index(side);
            let count = samples.len() as i64;
            // The timeline takes the time the chunk ends.
            let gap = self.timelines[index].place(count, captured_at + count as f64 / sample_rate as f64);
            if let Some(mixed_writer) = &mut self.mixed_writer {
                let position = self.timelines[index].position() - count;
                mixed_writer.write(&self.mixer.add(samples, position, index))?;
            } else if let Some(writer) = &mut self.writers[index] {
                writer.write_silence(gap)?;
                writer.write(samples)?;
            }
            Ok(())
        }

        fn fail(&mut self, error: &anyhow::Error) {
            if self.failed {
                return;
            }
            self.failed = true;
            (self.on_error)(swift_compat::localized_description(error));
        }
    }

    /// Swift's `extension MeetingFileNames` of this file.
    pub trait MeetingFileNamesAudio {
        /// The audio files a recording with `audio` writes.
        fn audio_files(&self, audio: &MeetingAudioSettings) -> Vec<String>;
    }

    impl MeetingFileNamesAudio for MeetingFileNames {
        fn audio_files(&self, audio: &MeetingAudioSettings) -> Vec<String> {
            match audio.sources {
                MeetingAudioSources::None => vec![],
                MeetingAudioSources::Microphone => vec![self.microphone_audio()],
                MeetingAudioSources::System => vec![self.system_audio()],
                MeetingAudioSources::Both if audio.is_mixed() => vec![self.mixed_audio()],
                MeetingAudioSources::Both => vec![self.microphone_audio(), self.system_audio()],
            }
        }
    }
}
