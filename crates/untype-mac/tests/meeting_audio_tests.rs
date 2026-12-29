//! Port of Tests/UntypeMacTests/MeetingAudioTests.swift
#![cfg(feature = "audio")]

mod audio_support;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use audio_support::{data, file_url, open, whole};
use jiff::Timestamp;
use jiff::civil::date;
use jiff::tz::TimeZone;
use objc2_av_foundation::AVURLAsset;
use objc2_avf_audio::AVAudioTime;
use serde_json::Value;
use untype_core::meeting_transcript::{MeetingFileNames, MeetingSegment, MeetingSide, MeetingSidecarLine};
use untype_core::swift_json::{self, Options};
use untype_mac::av_foundation_audio_source::{AVFoundationAudioSource, system_uptime};
use untype_mac::meeting_audio::{
    MeetingAudioFileWriter, MeetingAudioLayout, MeetingAudioMixer, MeetingAudioRecorder, MeetingAudioSettings,
    MeetingAudioSources, MeetingAudioTimeline, MeetingFileNamesAudio as _,
};
use untype_mac::untype_ui_settings::MeetingPreferences;

fn tone(count: usize) -> Vec<i16> {
    tone_with(count, 8_000)
}

fn tone_with(count: usize, amplitude: i16) -> Vec<i16> {
    (0..count)
        .map(|index| {
            (f64::from(amplitude) * (index as f64 * 2.0 * std::f64::consts::PI * 440.0 / 16_000.0).sin()) as i16
        })
        .collect()
}

fn duration(path: &Path) -> f64 {
    let file = open(path);
    unsafe { file.length() as f64 / file.fileFormat().sampleRate() }
}

fn names_of(urls: &[PathBuf]) -> Vec<&str> {
    urls.iter().map(|url| url.file_name().unwrap().to_str().unwrap()).collect()
}

/// A recorder whose errors are collected.
fn recorder(
    folder: &Path,
    stem: &str,
    settings: MeetingAudioSettings,
    start_uptime: f64,
) -> (MeetingAudioRecorder, Arc<Mutex<Vec<String>>>) {
    let errors: Arc<Mutex<Vec<String>>> = Arc::default();
    let on_error = errors.clone();
    let recorder = MeetingAudioRecorder::new(
        folder,
        &MeetingFileNames::new(stem),
        settings,
        16_000,
        start_uptime,
        Arc::new(move |message| on_error.lock().unwrap().push(message)),
    )
    .unwrap();
    (recorder, errors)
}

#[test]
fn meeting_files_follow_the_ntakker_names() {
    let athens = TimeZone::get("Europe/Athens").unwrap();
    let start = athens.to_timestamp(date(2026, 11, 5).at(9, 7, 0, 0)).unwrap();
    let names = MeetingFileNames::from_start_with(start, &athens);
    assert_eq!(names.stem, "recording-2026-11-05-09-07");
    assert_eq!(names.microphone_audio(), "recording-2026-11-05-09-07.mic.m4a");
    assert_eq!(names.system_audio(), "recording-2026-11-05-09-07.system.m4a");
    assert_eq!(names.mixed_audio(), "recording-2026-11-05-09-07.m4a");
    assert_eq!(names.microphone_transcript(), "recording-2026-11-05-09-07.microphone.transcript.jsonl");
    assert_eq!(names.system_transcript(), "recording-2026-11-05-09-07.system.transcript.jsonl");
    assert_eq!(names.main_transcript(), "recording-2026-11-05-09-07.transcript.txt");
    assert_eq!(names.original_transcript(), "recording-2026-11-05-09-07.transcript.original.txt");
    // untype's own file must not look like an ntakker transcript.
    assert!(!names.segments().ends_with(".transcript.jsonl"));

    let files = |sources, layout| names.audio_files(&MeetingAudioSettings::new(sources, layout));
    assert!(names.audio_files(&MeetingAudioSettings::OFF).is_empty());
    assert_eq!(files(MeetingAudioSources::Microphone, MeetingAudioLayout::Mixed), [names.microphone_audio()]);
    assert_eq!(files(MeetingAudioSources::System, MeetingAudioLayout::Separate), [names.system_audio()]);
    assert_eq!(
        files(MeetingAudioSources::Both, MeetingAudioLayout::Separate),
        [names.microphone_audio(), names.system_audio()]
    );
    assert_eq!(files(MeetingAudioSources::Both, MeetingAudioLayout::Mixed), [names.mixed_audio()]);
    // Mixed needs both sides.
    assert!(!MeetingAudioSettings::new(MeetingAudioSources::Microphone, MeetingAudioLayout::Mixed).is_mixed());
}

#[test]
fn meeting_sidecar_lines_are_in_the_ntakker_format() {
    let start = Timestamp::from_second(1_794_000_000).unwrap();
    let segment = |start_ms, end_ms, side, speaker: Option<&str>, language: &str, text: &str| MeetingSegment {
        start_ms,
        end_ms,
        side,
        speaker: speaker.map(str::to_string),
        language: Some(language.to_string()),
        text: text.to_string(),
        english: None,
    };
    let segments = [
        segment(1_500, 4_000, MeetingSide::You, None, "el", "γεια"),
        segment(5_000, 6_250, MeetingSide::Call, Some("2"), "en", "hello"),
    ];
    let microphone = MeetingSidecarLine::file(&segments, MeetingSide::You, start);
    let system = MeetingSidecarLine::file(&segments, MeetingSide::Call, start);
    assert!(microphone.ends_with('\n') && microphone.lines().count() == 1);

    let mic: Value = serde_json::from_str(&microphone).unwrap();
    let keys: BTreeSet<&str> = mic.as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        BTreeSet::from(["id", "timestamp", "source", "text", "model", "durationSec", "language", "speaker"])
    );
    assert_eq!(mic["source"], "microphone");
    assert_eq!(mic["speaker"], "1");
    assert_eq!(mic["text"], "γεια");
    assert_eq!(mic["durationSec"], 2.5);
    let timestamp: Timestamp = mic["timestamp"].as_str().unwrap().parse().unwrap();
    assert_eq!(timestamp, start + jiff::SignedDuration::from_millis(1_500));

    let call: Value = serde_json::from_str(&system).unwrap();
    assert_eq!(call["source"], "system");
    assert_eq!(call["speaker"], "2");
    assert_eq!(call["language"], "en");
}

#[test]
fn meeting_preferences_audio_defaults_to_both_sides_and_rejects_unknown_values() {
    let preferences = |sources: &str, layout: Option<&str>| MeetingPreferences {
        audio_sources: Some(sources.to_string()),
        audio_layout: layout.map(str::to_string),
        ..Default::default()
    };
    let both = MeetingAudioSettings::new(MeetingAudioSources::Both, MeetingAudioLayout::Separate);
    assert_eq!(MeetingPreferences::default().audio_settings().unwrap(), both);
    assert_eq!(preferences("none", None).audio_settings().unwrap(), MeetingAudioSettings::OFF);
    let chosen = preferences("both", Some("mixed"));
    assert_eq!(
        chosen.audio_settings().unwrap(),
        MeetingAudioSettings::new(MeetingAudioSources::Both, MeetingAudioLayout::Mixed)
    );
    assert!(preferences("everything", None).audio_settings().is_err());
    assert!(preferences("both", Some("stereo")).audio_settings().is_err());

    // Preferences saved before the audio settings load with the default.
    let legacy: MeetingPreferences = serde_json::from_str(r#"{"language":"en","silenceMinutes":3}"#).unwrap();
    assert_eq!(legacy.audio_settings().unwrap(), both);
    let saved: MeetingPreferences =
        serde_json::from_str(&swift_json::encode(&chosen, Options::NONE).unwrap()).unwrap();
    assert_eq!(saved, chosen);
}

#[test]
fn meeting_audio_timeline_puts_silence_before_late_audio() {
    let mut timeline = MeetingAudioTimeline::new(16_000, 100.0);
    // First chunk (0.1 s long) arrives 1.1 s in: one second of silence first.
    assert_eq!(timeline.place(1_600, 101.1), 16_000);
    // Back to back: no silence, also with a little jitter.
    assert_eq!(timeline.place(1_600, 101.2), 0);
    assert_eq!(timeline.place(1_600, 101.35), 0);
    assert_eq!(timeline.position(), 16_000 + 3 * 1_600);
    // A two-second hole becomes silence.
    assert_eq!(timeline.place(1_600, 103.5), (3.4 * 16_000.0) as i64 - (16_000 + 3 * 1_600));
    assert_eq!(timeline.position(), (3.5 * 16_000.0) as i64);
}

#[test]
fn meeting_audio_mixer_adds_both_sides_in_place() {
    let mut mixer = MeetingAudioMixer::new(100);
    // Source 0 alone: nothing is complete until source 1 passes it.
    assert!(mixer.add(&[10, 10, 10, 10], 0, 0).is_empty());
    assert_eq!(mixer.add(&[1, 2], 0, 1), [11, 12]);
    assert_eq!(mixer.add(&[5, 5, 5], 2, 1), [15, 15]);
    assert_eq!(mixer.finish(), [5]);
}

#[test]
fn meeting_audio_mixer_clamps_and_does_not_wait_for_a_silent_side() {
    let mut mixer = MeetingAudioMixer::new(4);
    // Source 1 never speaks: everything older than maxLag is released.
    assert_eq!(mixer.add(&[7; 10], 0, 0), [7; 6]);
    // Late audio for released samples is dropped, the rest is mixed.
    // (position 5 is gone; 6 and 7 are now passed by both sides and clamp).
    assert_eq!(mixer.add(&[i16::MAX, i16::MAX, i16::MAX], 5, 1), [i16::MAX, i16::MAX]);
    assert_eq!(mixer.finish(), [7, 7]);
}

#[test]
fn meeting_audio_recorder_writes_separate_playable_files() {
    let folder = tempfile::tempdir().unwrap();
    let settings = MeetingAudioSettings::new(MeetingAudioSources::Both, MeetingAudioLayout::Separate);
    let (recorder, errors) = recorder(folder.path(), "recording-2026-11-05-09-07", settings, 0.0);
    // Two seconds of microphone from the start; one second of call from 1 s.
    for index in 0..20 {
        recorder.push(data(&tone(1_600)), MeetingSide::You, f64::from(index) * 0.1);
    }
    for index in 10..20 {
        recorder.push(data(&tone(1_600)), MeetingSide::Call, f64::from(index) * 0.1);
    }
    let urls = recorder.finish();
    assert_eq!(
        names_of(&urls),
        ["recording-2026-11-05-09-07.mic.m4a", "recording-2026-11-05-09-07.system.m4a"]
    );
    // Both files are as long as the meeting: the call's first second is silence.
    for url in &urls {
        assert!((duration(url) - 2.0).abs() < 0.2);
    }
    assert!(errors.lock().unwrap().is_empty());
}

#[test]
fn meeting_audio_recorder_writes_one_mixed_file() {
    let folder = tempfile::tempdir().unwrap();
    let settings = MeetingAudioSettings::new(MeetingAudioSources::Both, MeetingAudioLayout::Mixed);
    let (recorder, errors) = recorder(folder.path(), "recording-2026-11-05-09-07", settings, 0.0);
    for index in 0..30 {
        recorder.push(data(&tone(1_600)), MeetingSide::You, f64::from(index) * 0.1);
        if index < 10 {
            recorder.push(data(&tone_with(1_600, 4_000)), MeetingSide::Call, f64::from(index) * 0.1);
        }
    }
    let urls = recorder.finish();
    assert_eq!(names_of(&urls), ["recording-2026-11-05-09-07.m4a"]);
    assert!((duration(&urls[0]) - 3.0).abs() < 0.2);
    let contents: Vec<_> = std::fs::read_dir(folder.path()).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    assert_eq!(contents, ["recording-2026-11-05-09-07.m4a"]);
    assert!(errors.lock().unwrap().is_empty());
}

#[test]
fn meeting_audio_recorder_saves_only_the_chosen_side() {
    let folder = tempfile::tempdir().unwrap();
    let settings = MeetingAudioSettings::new(MeetingAudioSources::System, MeetingAudioLayout::Mixed);
    let (recorder, errors) = recorder(folder.path(), "recording-2026-11-05-09-07", settings, 0.0);
    for index in 0..10 {
        recorder.push(data(&tone(1_600)), MeetingSide::You, f64::from(index) * 0.1);
        recorder.push(data(&tone(1_600)), MeetingSide::Call, f64::from(index) * 0.1);
    }
    let urls = recorder.finish();
    assert_eq!(names_of(&urls), ["recording-2026-11-05-09-07.system.m4a"]);
    assert!((duration(&urls[0]) - 1.0).abs() < 0.2);
    assert!(errors.lock().unwrap().is_empty());
}

/// `AVURLAsset(url:).load(.duration).seconds`.
fn asset_seconds(path: &Path) -> f64 {
    unsafe { AVURLAsset::URLAssetWithURL_options(&file_url(path), None).duration().seconds() }
}

#[test]
fn meeting_audio_is_on_disk_and_playable_while_recording() {
    let folder = tempfile::tempdir().unwrap();
    let url = folder.path().join("recording-2026-11-05-09-07.mic.m4a");
    let mut writer = MeetingAudioFileWriter::new(&url, 16_000).unwrap();
    // Ten seconds of audio, never closed: what a killed recording leaves.
    for _ in 0..100 {
        writer.write(&tone(1_600)).unwrap();
    }
    std::thread::sleep(Duration::from_millis(500));
    assert!(std::fs::metadata(&url).unwrap().len() > 10_000);
    let copy = folder.path().join("copy.m4a");
    std::fs::copy(&url, &copy).unwrap();
    let seconds = asset_seconds(&copy);
    // All but the fragment still being filled.
    assert!((6.0..=10.2).contains(&seconds), "{seconds} s");
    writer.close();
    assert!((asset_seconds(&url) - 10.0).abs() < 0.2);
}

/// The level (dBFS) of a saved file between two times.
fn level(path: &Path, start: f64, end: f64) -> f64 {
    let file = open(path);
    let buffer = whole(&file);
    unsafe {
        let rate = file.processingFormat().sampleRate();
        let samples =
            std::slice::from_raw_parts((*buffer.floatChannelData()).as_ptr(), buffer.frameLength() as usize);
        let first = (start * rate) as usize;
        let last = samples.len().min((end * rate) as usize);
        if last <= first {
            return -120.0;
        }
        let power: f64 = samples[first..last].iter().map(|sample| f64::from(*sample) * f64::from(*sample)).sum();
        10.0 * (power / (last - first) as f64 + 1e-12).log10()
    }
}

#[test]
fn meeting_audio_is_placed_by_capture_time_when_one_side_is_delivered_late() {
    let folder = tempfile::tempdir().unwrap();
    let settings = MeetingAudioSettings::new(MeetingAudioSources::Both, MeetingAudioLayout::Separate);
    let (recorder, errors) = recorder(folder.path(), "recording-2026-11-19-16-11", settings, 1_000.0);
    // The microphone: four seconds from the start, delivered on time.
    for index in 0..40 {
        recorder.push(data(&tone(1_600)), MeetingSide::You, 1_000.0 + f64::from(index) * 0.1);
    }
    // The call: captured from 0.5 s to 3.5 s but delivered only after the
    // microphone's audio, in one burst (as ScreenCaptureKit did on
    // 2026-11-19, 2 s late).
    for index in 5..35 {
        recorder.push(data(&tone(1_600)), MeetingSide::Call, 1_000.0 + f64::from(index) * 0.1);
    }
    let urls = recorder.finish();
    let call = urls.iter().find(|url| url.to_str().unwrap().ends_with(".system.m4a")).unwrap();
    // Silent before 0.5 s, sound from 0.5 s on: where it was captured, not where it arrived.
    assert!(level(call, 0.05, 0.4) < -60.0);
    assert!(level(call, 0.65, 3.3) > -30.0);
    // A separate file ends with its last audio.
    assert!((duration(call) - 3.5).abs() < 0.2);
    assert!(errors.lock().unwrap().is_empty());
}

#[test]
fn the_microphones_capture_time_is_the_buffers_host_time() {
    #[allow(deprecated)]
    let mach_absolute_time = || unsafe { libc::mach_absolute_time() };
    let host_time = mach_absolute_time();
    unsafe {
        let valid = AVAudioTime::timeWithHostTime(host_time);
        assert_eq!(
            AVFoundationAudioSource::capture_time(&valid, 4_800, 48_000.0, 0.0),
            AVAudioTime::secondsForHostTime(host_time)
        );
        // Same clock as ProcessInfo.systemUptime.
        assert!((AVAudioTime::secondsForHostTime(mach_absolute_time()) - system_uptime()).abs() < 0.01);
        // Without a host time: it ended when it arrived.
        let no_host_time = AVAudioTime::timeWithSampleTime_atRate(0, 48_000.0);
        assert_eq!(AVFoundationAudioSource::capture_time(&no_host_time, 4_800, 48_000.0, 50.0), 49.9);
    }
}

// Not in the Swift tests: the text of a failure, which the meeting shows.
#[test]
fn a_file_that_cannot_be_made_says_why() {
    let folder = tempfile::tempdir().unwrap();
    let error = MeetingAudioFileWriter::new(&folder.path().join("missing/x.m4a"), 16_000).err().unwrap();
    assert!(error.to_string().starts_with("Meeting audio capture failed: "), "{error}");
}

#[cfg(feature = "recorder")]
#[test]
fn meeting_text_files_are_written_as_segments_arrive() {
    use untype_core::meeting_transcript::MeetingTranscriptLanguage;
    use untype_mac::meeting_recorder::MeetingLiveFiles;

    let folder = tempfile::tempdir().unwrap();
    let names = MeetingFileNames::new("recording-2026-11-05-09-07");
    let start = Timestamp::from_second(1_794_000_000).unwrap();
    let mut live = MeetingLiveFiles::new(folder.path(), &names, start, MeetingTranscriptLanguage::English).unwrap();
    let lines = |name: String| std::fs::read_to_string(folder.path().join(name)).unwrap().lines().count();
    // Every file exists from the start, empty.
    for name in [
        names.main_transcript(),
        names.original_transcript(),
        names.microphone_transcript(),
        names.system_transcript(),
        names.segments(),
    ] {
        assert_eq!(lines(name), 0);
    }
    live.append(&MeetingSegment::new(1_000, 2_000, MeetingSide::You, None, Some("el".to_string()), "γεια"));
    // On disk at once, before the files are closed.
    assert_eq!(lines(names.original_transcript()), 1);
    assert_eq!(lines(names.main_transcript()), 1);
    assert_eq!(lines(names.microphone_transcript()), 1);
    assert_eq!(lines(names.system_transcript()), 0);
    assert_eq!(lines(names.segments()), 1);
    live.append(&MeetingSegment::new(
        3_000,
        4_000,
        MeetingSide::Call,
        Some("1".to_string()),
        Some("en".to_string()),
        "hello",
    ));
    assert_eq!(lines(names.main_transcript()), 2);
    assert_eq!(lines(names.system_transcript()), 1);
    assert_eq!(lines(names.segments()), 2);
    live.close();
}

#[cfg(feature = "recorder")]
#[test]
fn the_system_audios_capture_time_is_the_presentation_time() {
    use objc2_core_media::{CMTime, kCMTimeInvalid};
    use untype_mac::meeting_recorder::MeetingSystemAudioCapture;

    let presentation = unsafe { CMTime::with_seconds(1_856_600.668, 48_000) };
    let captured_at = MeetingSystemAudioCapture::capture_time(presentation, 960, 48_000.0, 0.0);
    assert!((captured_at - 1_856_600.668).abs() < 0.0001);
    // Without a presentation time: it ended when it arrived.
    let invalid = unsafe { kCMTimeInvalid };
    assert_eq!(MeetingSystemAudioCapture::capture_time(invalid, 960, 48_000.0, 10.0), 9.98);
}
