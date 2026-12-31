//! "Remove it from the microphone" (`speaker_remover.rs`), through the real
//! session runtime at the pace of time; only the microphone, the capture of
//! the Mac's sound and the speech provider are stand-ins.
#![cfg(feature = "cli")]

mod runtime_support;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use runtime_support::{all_off, markers, no_renderer};
use untype_core::resolved_config::{InteractionMode, TranslationPolicy};
use untype_core::transcription_session_types::{
    AudioSourceEventHandlers, RuntimeAudioGate, RuntimeAudioSource, RuntimeTranscriber, TranscriberEventHandlers,
};
use untype_mac::av_foundation_audio_source::system_uptime;
use untype_mac::hotkey_session_control::HotkeySessionControl;
use untype_mac::meeting_recorder::{MeetingError, MeetingErrorHandler, MeetingPCMHandler, MeetingSystemAudio};
use untype_mac::speaker_remover::{SpeakerFreeAudioSource, SpeakerRemoverPlace};
use untype_mac::transcription_session_runtime::{TranscriptionSessionRuntime, TranscriptionSessionRuntimeOptions};
use untype_mac::voice_agent_protocol_controller::VoiceAgentProtocolController;

const RATE: f64 = 16_000.0;
const CHUNK: usize = 320;

/// The video: noise that depends on the time alone, so that the microphone
/// and the capture hear the same.
fn video(sample: i64) -> f64 {
    let mut state = (sample as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    state = (state ^ (state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    ((state ^ (state >> 27)) % 20_001) as f64 / 10_000.0 - 1.0
}

/// The user: a tone, so that how much of it is there can be measured.
fn user(sample: i64) -> f64 {
    (sample as f64 * 2.0 * std::f64::consts::PI * 440.0 / RATE).sin()
}

fn pcm(first: i64, value: impl Fn(i64) -> f64) -> Bytes {
    (first..first + CHUNK as i64).flat_map(|at| ((value(at) * 8_000.0) as i16).to_le_bytes()).collect::<Vec<u8>>().into()
}

/// Calls `chunk` every 20 ms with the first sample of the chunk just heard.
fn every_chunk(running: Arc<AtomicBool>, late: f64, chunk: impl Fn(i64) + Send + 'static) {
    let mut next = (system_uptime() * RATE) as i64;
    std::thread::spawn(move || {
        while running.load(Ordering::SeqCst) {
            let ends = (next + CHUNK as i64) as f64 / RATE + late;
            std::thread::sleep(Duration::from_secs_f64((ends - system_uptime()).max(0.0)));
            chunk(next);
            next += CHUNK as i64;
        }
    });
}

#[derive(Default)]
struct Microphone {
    running: Arc<AtomicBool>,
    speaks: Arc<AtomicBool>,
}

#[async_trait::async_trait]
impl RuntimeAudioSource for Microphone {
    async fn start(&self, handlers: AudioSourceEventHandlers) -> anyhow::Result<()> {
        self.running.store(true, Ordering::SeqCst);
        let (speaks, runtime) = (self.speaks.clone(), tokio::runtime::Handle::current());
        every_chunk(self.running.clone(), 0.0, move |first| {
            // The loudspeakers, 10 ms later and at 0.6; and the user.
            let speaks = speaks.load(Ordering::SeqCst);
            let heard = pcm(first, |at| 0.6 * video(at - 160) + if speaks { 0.5 * user(at) } else { 0.0 });
            let at = first as f64 / RATE;
            match &handlers.timed_audio {
                Some(timed) => runtime.block_on(timed(heard, at)),
                None => runtime.block_on((handlers.audio)(heard)),
            }
        });
        Ok(())
    }
    async fn stop(&self) -> anyhow::Result<()> {
        self.running.store(false, Ordering::SeqCst);
        Ok(())
    }
}

/// The capture of the Mac's sound; its audio comes 90 ms late, as ScreenCaptureKit's.
#[derive(Default)]
struct Mac {
    starts: AtomicUsize,
    running: Arc<AtomicBool>,
    refuses: AtomicBool,
    handlers: Mutex<Option<(MeetingPCMHandler, MeetingErrorHandler)>>,
}

struct Capture(Arc<Mac>);

#[async_trait::async_trait]
impl MeetingSystemAudio for Capture {
    async fn start(&self) -> Result<(), MeetingError> {
        if self.0.refuses.load(Ordering::SeqCst) {
            return Err(MeetingError::ScreenRecordingPermission);
        }
        self.0.starts.fetch_add(1, Ordering::SeqCst);
        self.0.running.store(true, Ordering::SeqCst);
        let on_pcm = self.0.handlers.lock().unwrap().as_ref().unwrap().0.clone();
        every_chunk(self.0.running.clone(), 0.09, move |first| on_pcm(pcm(first, video), first as f64 / RATE));
        Ok(())
    }
    async fn stop(&self) {
        self.0.running.store(false, Ordering::SeqCst);
    }
}

/// What reached the provider: the sound, and how much there was at the commit.
#[derive(Default)]
struct Provider {
    heard: Mutex<Vec<i16>>,
    at_commit: Mutex<Option<usize>>,
}

#[async_trait::async_trait]
impl RuntimeTranscriber for Provider {
    fn set_handlers(&self, _: TranscriberEventHandlers) {}
    async fn start(&self) -> anyhow::Result<()> {
        Ok(())
    }
    async fn push_audio(&self, pcm: Bytes) -> anyhow::Result<()> {
        self.heard.lock().unwrap().extend(pcm.chunks_exact(2).map(|pair| i16::from_le_bytes([pair[0], pair[1]])));
        Ok(())
    }
    async fn commit(&self) -> anyhow::Result<()> {
        self.at_commit.lock().unwrap().get_or_insert(self.heard.lock().unwrap().len());
        Ok(())
    }
    async fn stop(&self) -> anyhow::Result<()> {
        Ok(())
    }
}

struct Turn {
    /// What the provider had heard at the commit, without the gate's silence.
    sound: Vec<i16>,
    spoken: f64,
    log: Vec<String>,
}

/// A session: warm for a moment, a turn in which the user speaks from the
/// press or from its middle to the release, and the stop.
async fn turn(mac: &Arc<Mac>, place: &Arc<SpeakerRemoverPlace>, seconds: f64, speaks_at_once: bool, during: impl FnOnce(&Mac)) -> Turn {
    let (log, capture) = (Arc::new(Mutex::new(Vec::new())), mac.clone());
    let lines = log.clone();
    let microphone = Arc::new(Microphone::default());
    let source = SpeakerFreeAudioSource::with_system_audio(
        microphone.clone(),
        RATE as i64,
        Arc::new(move |line| lines.lock().unwrap().push(line)),
        place.clone(),
        Arc::new(move |on_pcm, on_error| {
            *capture.handlers.lock().unwrap() = Some((on_pcm, on_error));
            Arc::new(Capture(capture.clone()))
        }),
        Duration::from_millis(400),
    );
    let provider = Arc::new(Provider::default());
    let gate = Arc::new(HotkeySessionControl::new());
    let controller = VoiceAgentProtocolController::new(
        InteractionMode::Dictation,
        no_renderer(),
        &markers(&[]),
        all_off(),
        TranslationPolicy::Opposite,
    );
    let runtime = TranscriptionSessionRuntime::new(
        Arc::new(source),
        provider.clone(),
        Arc::new(controller),
        TranscriptionSessionRuntimeOptions {
            audio_gate: Some(gate.clone() as Arc<dyn RuntimeAudioGate>),
            final_transcript_wait_nanoseconds: 1_000_000,
            ..Default::default()
        },
    );
    runtime.start().await.unwrap();
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    microphone.speaks.store(speaks_at_once, Ordering::SeqCst);
    gate.open();
    let pressed = system_uptime();
    tokio::time::sleep(Duration::from_secs_f64(seconds / 2.0)).await;
    during(mac);
    microphone.speaks.store(true, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_secs_f64(seconds / 2.0)).await;
    let spoken = system_uptime() - pressed;
    gate.close();
    runtime.stop("ui-hotkey-release", true).await;
    let heard = provider.heard.lock().unwrap()[..provider.at_commit.lock().unwrap().unwrap()].to_vec();
    let from = heard.iter().position(|sample| *sample != 0).unwrap();
    let log = log.lock().unwrap().clone();
    Turn { sound: heard[from..].to_vec(), spoken, log }
}

/// The power of the 440 Hz tone and of everything else, in dB.
fn tone_and_rest(sound: &[i16]) -> (f64, f64) {
    let step = 2.0 * std::f64::consts::PI * 440.0 / RATE;
    let (mut re, mut im, mut all) = (0.0, 0.0, 0.0);
    for (at, sample) in sound.iter().enumerate() {
        let (value, angle) = (f64::from(*sample), at as f64 * step);
        re += value * angle.cos();
        im += value * angle.sin();
        all += value * value;
    }
    let count = sound.len() as f64;
    let tone = 2.0 * (re * re + im * im) / (count * count);
    let db = |power: f64| 10.0 * power.max(1e-3).log10();
    (db(tone), db(all / count - tone))
}

#[tokio::test(flavor = "multi_thread")]
async fn the_video_goes_the_user_stays_and_the_last_word_is_not_cut() {
    let (mac, place) = (Arc::new(Mac::default()), Arc::new(SpeakerRemoverPlace::default()));
    let first = turn(&mac, &place, 2.4, false, |_| {}).await;
    // Everything from the press to the release was there at the commit, but
    // for what the microphone itself had not given yet.
    let missing = first.spoken - first.sound.len() as f64 / RATE;
    assert!(missing < 0.06, "{missing} s of {} s are missing", first.spoken);
    // Unfiltered the video is at 69 dB. While the user is silent hardly
    // anything of it is left; the user, who speaks to the end, is there.
    let half = first.sound.len() / 2;
    let quiet = tone_and_rest(&first.sound[3_200..half - 800]).1;
    let spoken = tone_and_rest(&first.sound[half + 3_200..]).0;
    assert!(quiet < 52.0 && spoken > 62.0, "the video alone {quiet:.1} dB, the user {spoken:.1} dB");
    assert_eq!(first.log[0], "diagnostic.info: [untype] the Mac's sound is removed from the microphone");
    assert!(first.log[1].contains("dB quieter while the Mac had sound"), "{:?}", first.log);

    // The next session finds the canceller at work.
    turn(&mac, &place, 0.4, true, |_| {}).await;
    assert_eq!(mac.starts.load(Ordering::SeqCst), 1);
    // And some time after the last one the Mac is not listened to any more.
    tokio::time::sleep(Duration::from_millis(900)).await;
    assert!(!mac.running.load(Ordering::SeqCst));
}

#[tokio::test(flavor = "multi_thread")]
async fn without_the_macs_sound_the_microphone_goes_on_as_it_is() {
    let (mac, place) = (Arc::new(Mac::default()), Arc::new(SpeakerRemoverPlace::default()));
    mac.refuses.store(true, Ordering::SeqCst);
    let refused = turn(&mac, &place, 0.6, true, |_| {}).await;
    assert!(refused.log[0].contains("cannot be removed from the microphone"), "{:?}", refused.log);
    assert!(refused.spoken - (refused.sound.len() as f64 / RATE) < 0.06);

    // It ends in the middle of a turn: nothing of the user is lost after it.
    mac.refuses.store(false, Ordering::SeqCst);
    let ended = turn(&mac, &place, 1.6, true, |mac| {
        mac.running.store(false, Ordering::SeqCst);
        (mac.handlers.lock().unwrap().as_ref().unwrap().1)(anyhow::anyhow!("ended"));
    })
    .await;
    let missing = ended.spoken - ended.sound.len() as f64 / RATE;
    assert!(missing < 0.2, "{missing} s are missing");
    // The next session starts it again.
    turn(&mac, &place, 0.4, true, |_| {}).await;
    assert_eq!(mac.starts.load(Ordering::SeqCst), 2);
}

#[test]
fn the_gate_goes_by_the_time_of_capture_for_late_audio() {
    let gate = HotkeySessionControl::new();
    let before = system_uptime();
    assert!(!gate.was_open_at(before));
    gate.open();
    let during = system_uptime();
    std::thread::sleep(Duration::from_millis(2));
    gate.close();
    assert!(gate.was_open_at(during) && !gate.is_open());
    assert!(!gate.was_open_at(before - 1.0) && !gate.was_open_at(system_uptime() + 0.001));
}
