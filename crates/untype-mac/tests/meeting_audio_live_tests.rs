//! Port of Tests/UntypeMacTests/MeetingAudioLiveTests.swift
//!
//! Live checks with the real capture paths (ScreenCaptureKit and the
//! microphone): the saved meeting audio's alignment (plan-072 step 2) and the
//! echo cancellation in real time (step 4). They speak a sentence through
//! the loudspeakers with `say`, so they run only when asked:
//!
//!     UNTYPE_LIVE_AUDIO=1 cargo test -p untype-mac --features recorder --test meeting_audio_live_tests -- --ignored --nocapture --test-threads 1
//!
//! Needs Screen Recording and Microphone permission for the terminal, the
//! built-in loudspeakers (no headphones), and no call in progress.
#![cfg(feature = "recorder")]

mod audio_support;

use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use audio_support::{level, open, whole};
use bytes::Bytes;
use untype_core::meeting_transcript::{MeetingFileNames, MeetingSide};
use untype_core::transcription_session_types::{AudioSourceEventHandlers, RuntimeAudioSource as _};
use untype_mac::av_foundation_audio_source::{
    AVFoundationAudioSource, AVFoundationAudioSourceOptions, system_uptime,
};
use untype_mac::meeting_audio::{MeetingAudioLayout, MeetingAudioRecorder, MeetingAudioSettings, MeetingAudioSources};
use untype_mac::meeting_echo_canceller::MeetingEchoCanceller;
use untype_mac::meeting_recorder::{MeetingRecorder, MeetingSystemAudio as _, MeetingSystemAudioCapture};

fn live_audio() -> bool {
    let asked = std::env::var("UNTYPE_LIVE_AUDIO").as_deref() == Ok("1");
    if !asked {
        eprintln!("skipped: set UNTYPE_LIVE_AUDIO=1");
    }
    asked
}

type Deliver = Arc<dyn Fn(Bytes, f64) + Send + Sync>;
type Issues = Arc<Mutex<Vec<String>>>;

struct HeldDelivery {
    state: Mutex<(Vec<(Bytes, f64)>, bool)>,
    until: f64,
    deliver: Deliver,
}

impl HeldDelivery {
    fn new(until: f64, deliver: Deliver) -> Self {
        Self { state: Mutex::default(), until, deliver }
    }

    /// Holds everything until the clock passes `until`, then delivers it in
    /// one burst: audio arriving late, as ScreenCaptureKit did on 2026-11-19.
    fn push(&self, pcm: Bytes, captured_at: f64) {
        let burst = {
            let mut state = self.state.lock().unwrap();
            if !state.1 && system_uptime() < self.until {
                state.0.push((pcm, captured_at));
                return;
            }
            state.1 = true;
            std::mem::take(&mut state.0)
        };
        for (chunk, time) in burst {
            (self.deliver)(chunk, time);
        }
        (self.deliver)(pcm, captured_at);
    }
}

/// Mean absolute value per millisecond.
fn envelope(path: &Path) -> Vec<f64> {
    let file = open(path);
    let buffer = whole(&file);
    let (samples, rate) = unsafe {
        let channel = (*buffer.floatChannelData()).as_ptr();
        (
            std::slice::from_raw_parts(channel, buffer.frameLength() as usize).to_vec(),
            file.processingFormat().sampleRate(),
        )
    };
    let block = (rate / 1_000.0) as usize;
    (0..samples.len().saturating_sub(block))
        .step_by(block)
        .map(|start| {
            samples[start..start + block].iter().map(|sample| f64::from(*sample).abs()).sum::<f64>() / block as f64
        })
        .collect()
}

/// The lag (ms) at which `later` best matches `earlier`, within ±`range` ms,
/// and the normalised correlation there.
fn lag(later: &[f64], earlier: &[f64], range: i64) -> (i64, f64) {
    let count = later.len().min(earlier.len());
    let centred = |values: &[f64]| -> Vec<f64> {
        let mean = values[..count].iter().sum::<f64>() / count as f64;
        values[..count].iter().map(|value| value - mean).collect()
    };
    let (a, b) = (centred(later), centred(earlier));
    let power = |values: &[f64]| values.iter().map(|value| value * value).sum::<f64>();
    let norm = (power(&a) * power(&b)).sqrt() + 1e-12;
    let mut best = (0, -1.0);
    let count = count as i64;
    for shift in -range..=range {
        let sum: f64 =
            (shift.max(0)..count.min(count + shift)).map(|index| a[index as usize] * b[(index - shift) as usize]).sum();
        if sum / norm > best.1 {
            best = (shift, sum / norm);
        }
    }
    best
}

fn system_audio(issues: &Issues, on_pcm: Deliver) -> MeetingSystemAudioCapture {
    let issues = issues.clone();
    MeetingSystemAudioCapture::new(
        16_000,
        on_pcm,
        Arc::new(move |error| issues.lock().unwrap().push(format!("system audio: {error}"))),
    )
}

async fn start_microphone(issues: &Issues, deliver: Deliver) -> AVFoundationAudioSource {
    let microphone = AVFoundationAudioSource::new(AVFoundationAudioSourceOptions::new(16_000));
    let (untimed, failed) = (issues.clone(), issues.clone());
    let mut handlers = AudioSourceEventHandlers::new(
        Arc::new(move |_| {
            untimed.lock().unwrap().push("the microphone gave audio without a capture time".to_string());
            Box::pin(async {})
        }),
        Arc::new(move |error| {
            failed.lock().unwrap().push(format!("microphone: {error}"));
            Box::pin(async {})
        }),
        Arc::new(|| Box::pin(async {})),
    );
    handlers.timed_audio = Some(Arc::new(move |pcm, time| {
        deliver(pcm, time);
        Box::pin(async {})
    }));
    microphone.start(handlers).await.unwrap();
    microphone
}

async fn say(rate: &str, text: &str) {
    let mut command = Command::new("/usr/bin/say");
    command.args(["-r", rate, text]);
    tokio::task::spawn_blocking(move || command.status()).await.unwrap().unwrap();
}

async fn pause(milliseconds: u64) {
    tokio::time::sleep(Duration::from_millis(milliseconds)).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "speaks through the loudspeakers and records; needs UNTYPE_LIVE_AUDIO=1"]
async fn meeting_audio_files_stay_in_step_when_the_calls_audio_arrives_late() {
    if !live_audio() {
        return;
    }
    let folder = tempfile::tempdir().unwrap();
    let issues = Issues::default();
    let start = system_uptime();
    let failed = issues.clone();
    let recorder = Arc::new(
        MeetingAudioRecorder::new(
            folder.path(),
            &MeetingFileNames::new("live"),
            MeetingAudioSettings::new(MeetingAudioSources::Both, MeetingAudioLayout::Separate),
            16_000,
            start,
            Arc::new(move |message| failed.lock().unwrap().push(format!("audio error: {message}"))),
        )
        .unwrap(),
    );
    let saved = recorder.clone();
    let call =
        HeldDelivery::new(start + 2.5, Arc::new(move |pcm, time| saved.push(pcm, MeetingSide::Call, time)));
    let system = system_audio(&issues, Arc::new(move |pcm, time| call.push(pcm, time)));
    system.start().await.unwrap();
    let saved = recorder.clone();
    let microphone =
        start_microphone(&issues, Arc::new(move |pcm, time| saved.push(pcm, MeetingSide::You, time))).await;

    pause(700).await;
    say("190", "Testing the meeting audio. One, two, three, four, five, six, seven. The quick brown fox jumps over the lazy dog.").await;
    pause(700).await;

    microphone.stop().await.unwrap();
    system.stop().await;
    let urls = recorder.finish();
    let named = |name: &str| envelope(urls.iter().find(|url| url.file_name().unwrap() == name).unwrap());
    let mic = named("live.mic.m4a");
    let sys = named("live.system.m4a");

    // The microphone hears the loudspeakers a little after the system audio
    // has them; with arrival-time placement the late burst would put the
    // system audio about 2.5 s behind instead.
    let (ms, correlation) = lag(&mic, &sys, 3_000);
    println!("live audio: microphone behind system audio by {ms} ms (correlation {correlation:.2})");
    assert_eq!(*issues.lock().unwrap(), Vec::<String>::new());
    assert!(correlation > 0.3, "the speech was not found in both files");
    assert!((-20..=200).contains(&ms), "microphone behind system audio by {ms} ms");
}

struct Timeline {
    start: f64,
    samples: Mutex<Vec<i16>>,
}

impl Timeline {
    fn new(start: f64, seconds: usize) -> Arc<Self> {
        Arc::new(Self { start, samples: Mutex::new(vec![0; seconds * 16_000]) })
    }

    /// Puts audio where its capture time says.
    fn put(&self, pcm: &[u8], captured_at: f64) {
        let index = ((captured_at - self.start) * 16_000.0).round() as i64;
        let mut samples = self.samples.lock().unwrap();
        for (offset, sample) in MeetingAudioRecorder::samples(pcm).into_iter().enumerate() {
            if let Some(place) = usize::try_from(index + offset as i64).ok().and_then(|place| samples.get_mut(place)) {
                *place = sample;
            }
        }
    }

    fn all(&self) -> Vec<i16> {
        self.samples.lock().unwrap().clone()
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "speaks through the loudspeakers and records; needs UNTYPE_LIVE_AUDIO=1"]
async fn meeting_echo_cancellation_removes_the_loudspeakers_in_real_time() {
    if !live_audio() {
        return;
    }
    let issues = Issues::default();
    let start = system_uptime();
    let raw = Timeline::new(start, 30);
    let cleaned = Timeline::new(start, 30);
    let call = Timeline::new(start, 30);
    let output = cleaned.clone();
    let canceller =
        Arc::new(MeetingEchoCanceller::make(16_000, Arc::new(move |pcm, time| output.put(&pcm, time))).unwrap());
    // As in the recorder, with the call's audio arriving 1.5 s late in one burst.
    let (heard, reference) = (call.clone(), canceller.clone());
    let late = HeldDelivery::new(
        start + 1.5,
        Arc::new(move |pcm, time| {
            heard.put(&pcm, time);
            reference.push_reference(pcm, time);
        }),
    );
    let system = system_audio(&issues, Arc::new(move |pcm, time| late.push(pcm, time)));
    system.start().await.unwrap();
    let (heard, input) = (raw.clone(), canceller.clone());
    let microphone = start_microphone(
        &issues,
        Arc::new(move |pcm, time| {
            heard.put(&pcm, time);
            input.push_microphone(pcm, time);
        }),
    )
    .await;

    // The canceller learns the room for a few seconds, then is measured.
    pause(500).await;
    let spoken = system_uptime();
    say("180", "This is the call speaking through the loudspeakers. The canceller has to learn the room first. One, two, three, four, five. The microphone should keep the user, and not this voice. Six, seven, eight, nine, ten. The quick brown fox jumps over the lazy dog, again and again.").await;
    let ended = system_uptime();
    pause(500).await;
    microphone.stop().await.unwrap();
    system.stop().await;
    let statistics = canceller.finish();

    // From 5 s after the voice began to its end.
    let from = ((spoken - start + 5.0) * 16_000.0) as usize;
    let to = (((ended - start) * 16_000.0) as usize).min(raw.all().len());
    assert!(to > from + 3 * 16_000, "the sentence was too short");
    let before = level(&raw.all()[from..to]);
    let after = level(&cleaned.all()[from..to]);
    let reference = level(&call.all()[from..to]);
    println!(
        "live echo: call {reference:.1} dB; microphone {before:.1} dB -> {after:.1} dB after the canceller ({:.1} dB less)",
        before - after
    );
    println!("live echo: {}", MeetingRecorder::describe_echo(&statistics));
    assert_eq!(*issues.lock().unwrap(), Vec::<String>::new());
    assert!(reference > -50.0, "the system audio did not have the voice");
    assert!(before > -60.0, "the microphone did not hear the loudspeakers");
    assert!(before - after > 10.0, "microphone {before} dB -> {after} dB");
    assert!(statistics.frames_without_reference < 50);
    assert!(statistics.longest_hold < 2.5);
}
