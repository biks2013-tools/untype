//! Port of Tests/UntypeMacTests/VoiceFilterTests.swift
#![cfg(feature = "stt")]

mod stt_support;

use std::os::unix::fs::PermissionsExt as _;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use stt_support::{Events, MockRealtimeWebSocket, is_untype_error, json as json_object, strings, tone};
use untype_core::resolved_config::STTProvider;
use untype_core::soniox_transcriber::{SonioxTranscriber, SonioxTranscriberOptions};
use untype_core::transcription_session_types::RuntimeTranscriber;
use untype_core::voice_filter::{
    SonioxVoiceFilterMode, StreamLevelMeter, UserSpeakerFilter, VoiceFilterEvent, VoiceFilterPreferences,
    VoiceFilterToken, VoiceSample, VoiceSampleStore,
};

fn piece(text: &str, speaker: Option<&str>, level: Option<f64>, start: i64) -> VoiceFilterToken {
    VoiceFilterToken {
        level_db: level,
        start_ms: Some(start),
        ..VoiceFilterToken::new(text, speaker.map(str::to_string))
    }
}

fn sample_piece(text: &str, speaker: &str, start: i64) -> VoiceFilterToken {
    VoiceFilterToken { from_sample: true, ..piece(text, Some(speaker), None, start) }
}

fn texts(tokens: &[VoiceFilterToken]) -> Vec<&str> {
    tokens.iter().map(|token| token.text.as_str()).collect()
}

/// A sample of one second and its 200 ms of silence: the user's audio starts at 1200 ms.
fn sample() -> VoiceSample {
    VoiceSample::new(tone(0.1, 1_000), 16_000)
}

fn filter_mode() -> SonioxVoiceFilterMode {
    SonioxVoiceFilterMode::Filter { sample: sample() }
}

#[test]
fn level_meter_measures_the_audio_between_two_stream_times() {
    let mut meter = StreamLevelMeter::new(16_000);
    meter.append(&tone(0.1, 1_000)); // -20 dBFS
    meter.append(&tone(0.01, 1_000)); // -40 dBFS
    let loud = meter.level_db(200, 800).unwrap();
    let quiet = meter.level_db(1_200, 1_800).unwrap();
    assert!((loud - -20.0).abs() < 0.5);
    assert!((quiet - -40.0).abs() < 0.5);
    assert_eq!(meter.level_db(5_000, 5_200), None);
    assert_eq!(meter.level_db(300, 300), None);
}

#[test]
fn the_speaker_of_the_voice_sample_is_kept_and_the_others_dropped() {
    let mut filter = UserSpeakerFilter::new(filter_mode());
    let lead = vec![sample_piece(" my", "2", 100), sample_piece(" voice", "2", 500)];
    // Two people at the same loudness: only the label tells them apart.
    let tokens = vec![
        piece(" Send", Some("2"), Some(-26.0), 1_300),
        piece(" the", Some("2"), Some(-27.0), 1_500),
        piece(" report", Some("2"), Some(-25.0), 1_700),
        piece(".", Some("2"), None, 1_900),
        piece(" Did", Some("1"), Some(-26.0), 2_100),
        piece(" you", Some("1"), Some(-25.0), 2_300),
        piece(" see", Some("1"), Some(-27.0), 2_500),
        piece(" today", Some("2"), Some(-26.0), 2_800),
    ];
    let all = [lead.clone(), tokens].concat();
    all.iter().for_each(|token| filter.record(token));
    assert_eq!(filter.user_speaker(&[]).as_deref(), Some("2"));
    assert_eq!(texts(&filter.kept(&all, &[])).concat(), " Send the report. today");
    let summary = filter.summary(&all).unwrap();
    assert!(summary.contains("4 words kept, 3 dropped"));
    assert!(summary.contains("speaker 2 (you) at -26 dB kept"));
    assert!(!summary.contains("Did"));
    // The sample alone is not an utterance.
    assert_eq!(filter.summary(&lead), None);
}

#[test]
fn the_sample_in_progress_already_names_the_user() {
    let filter = UserSpeakerFilter::new(filter_mode());
    let mut pending = vec![
        sample_piece(" my", "1", 100),
        piece(" hello", Some("1"), None, 1_300),
        piece(" over", Some("2"), None, 1_600),
    ];
    assert_eq!(texts(&filter.kept(&[], &pending)), [" hello"]);
    // A piece without a speaker label is kept.
    pending.push(piece(" hi", None, None, 1_900));
    assert_eq!(filter.kept(&[], &pending).len(), 2);
}

#[test]
fn nothing_is_dropped_while_the_sample_was_not_recognised() {
    let mut filter = UserSpeakerFilter::new(filter_mode());
    let tokens = [piece(" one", Some("1"), None, 1_300), piece(" two", Some("2"), None, 1_600)];
    tokens.iter().for_each(|token| filter.record(token));
    assert_eq!(filter.user_speaker(&[]), None);
    assert_eq!(filter.kept(&tokens, &[]).len(), 2);
    assert!(filter.summary(&tokens).unwrap().contains("was not recognised"));
}

#[test]
fn learning_takes_the_speaker_who_says_the_most_as_the_user() {
    let mut filter = UserSpeakerFilter::new(SonioxVoiceFilterMode::Learn);
    let tokens = [
        piece(" one", Some("2"), None, 100),
        piece(" two", Some("1"), None, 600),
        piece(" three", Some("1"), None, 900),
        piece(" four", Some("1"), None, 1_200),
    ];
    tokens.iter().for_each(|token| filter.record(token));
    assert_eq!(texts(&filter.kept(&tokens, &[])), [" two", " three", " four"]);
    assert_eq!(filter.learned(), Some((3, 600)));
}

#[test]
fn the_voice_sample_survives_saving_and_loading() {
    let temp = tempfile::tempdir().unwrap();
    let url = temp.path().join("untype-voice").join("voice-sample.wav");
    let sample = sample();
    assert_eq!(VoiceSampleStore::load_with(&url).unwrap(), None);
    VoiceSampleStore::save_with(&sample, &url).unwrap();
    assert_eq!(VoiceSampleStore::load_with(&url).unwrap(), Some(sample.clone()));
    assert!((sample.seconds() - 1.0).abs() < 0.001);
    let mode = std::fs::metadata(&url).unwrap().permissions().mode() & 0o7777;
    assert_eq!(mode, 0o600);
    std::fs::write(&url, "not a wav file, but long enough to be looked at closely.").unwrap();
    assert!(is_untype_error(VoiceSampleStore::load_with(&url)));
}

#[tokio::test]
async fn soniox_asks_for_speakers_only_when_the_voice_filter_is_used() {
    let plain = MockRealtimeWebSocket::new();
    make(&plain, None).start().await.unwrap();
    assert!(config_of(&plain).get("enable_speaker_diarization").is_none());
    assert!(plain.sent_binaries().is_empty());

    let filtered = MockRealtimeWebSocket::new();
    make(&filtered, Some(filter_mode())).start().await.unwrap();
    assert_eq!(config_of(&filtered)["enable_speaker_diarization"], true);
}

#[tokio::test]
async fn soniox_sends_the_voice_sample_first_and_finishes_it() {
    let sample = sample();
    let socket = MockRealtimeWebSocket::new();
    make(&socket, Some(filter_mode())).start().await.unwrap();
    // The sample and 200 ms of silence, then a request to finish it.
    let binaries = socket.sent_binaries();
    assert_eq!(binaries.len(), 1);
    assert_eq!(binaries[0].len(), (16_000 + 3_200) * 2);
    assert_eq!(binaries[0][..sample.pcm.len()], sample.pcm[..]);
    assert_eq!(socket.sent_texts().last().map(String::as_str), Some(r#"{"type":"finalize"}"#));

    let other = MockRealtimeWebSocket::new();
    let wrong_rate = VoiceSample::new(sample.pcm, 8_000);
    let mode = SonioxVoiceFilterMode::Filter { sample: wrong_rate };
    assert!(is_untype_error(make(&other, Some(mode)).start().await));
}

#[tokio::test]
async fn soniox_drops_the_words_of_another_speaker_at_the_same_loudness() {
    let socket = MockRealtimeWebSocket::new();
    let transcriber = make(&socket, Some(filter_mode()));
    let voice_events = record_voice_events(&transcriber);
    let events = Events::default();
    transcriber.set_handlers(events.handlers());
    transcriber.start().await.unwrap();
    // The sample is recognised and finished: nothing is written, nothing logged.
    transcriber.handle_text_frame(r#"{"tokens":[{"text":" my","start_ms":100,"end_ms":400,"speaker":"1","is_final":true},{"text":" voice","start_ms":450,"end_ms":900,"speaker":"1","is_final":true},{"text":".","is_final":true},{"text":"<fin>","is_final":true}]}"#).await;
    assert!(events.partials().is_empty() && events.finals().is_empty() && voice_events.lock().unwrap().is_empty());

    // The user, then someone just as loud.
    transcriber.push_audio(Bytes::from(tone(0.1, 2_000))).await.unwrap();
    transcriber.handle_text_frame(r#"{"tokens":[{"text":" Send","start_ms":1300,"end_ms":1600,"speaker":"1","is_final":true},{"text":" it","start_ms":1650,"end_ms":2000,"speaker":"1","is_final":true},{"text":" nice","start_ms":2300,"end_ms":2600,"speaker":"2","is_final":false}]}"#).await;
    assert_eq!(events.partials().last().map(String::as_str), Some(" Send it"));
    transcriber.handle_text_frame(r#"{"tokens":[{"text":" nice","start_ms":2300,"end_ms":2600,"speaker":"2","is_final":true},{"text":" weather","start_ms":2650,"end_ms":3100,"speaker":"2","is_final":true},{"text":"<end>","is_final":true}]}"#).await;

    assert_eq!(events.finals(), ["Send it"]);
    assert_eq!(
        *voice_events.lock().unwrap(),
        [VoiceFilterEvent::Summary(
            "only my voice: about 2 words kept, 2 dropped (speaker 1 (you) at -20 dB kept; speaker 2 at -20 dB dropped)"
                .to_string()
        )]
    );
}

fn learning_tokens(first: usize, step: usize, length: usize) -> String {
    let tokens: Vec<String> = (0..6)
        .map(|index| {
            let start = first + index * step;
            format!(r#"{{"text":" w","start_ms":{start},"end_ms":{},"speaker":"1","is_final":true}}"#, start + length)
        })
        .collect();
    format!(r#"{{"tokens":[{}]}}"#, tokens.join(","))
}

#[tokio::test]
async fn soniox_reports_a_sample_of_the_users_voice_when_learning_stops() {
    let socket = MockRealtimeWebSocket::new();
    let transcriber = make(&socket, Some(SonioxVoiceFilterMode::Learn));
    let voice_events = record_voice_events(&transcriber);
    transcriber.set_handlers(Events::default().handlers());
    transcriber.start().await.unwrap();
    assert!(socket.sent_binaries().is_empty());
    // One second of quiet, then six seconds of speech.
    transcriber.push_audio(Bytes::from(tone(0.001, 1_000))).await.unwrap();
    transcriber.push_audio(Bytes::from(tone(0.1, 6_000))).await.unwrap();
    transcriber.handle_text_frame(&learning_tokens(1_100, 300, 250)).await;
    transcriber.stop().await.unwrap();

    let voice_events = voice_events.lock().unwrap();
    let Some(VoiceFilterEvent::Learned { sample: learned, words }) = voice_events.last() else {
        panic!("no voice sample was learned");
    };
    assert_eq!(*words, 6);
    assert_eq!(learned.sample_rate, 16_000);
    // Four seconds from just before the first word (1100 ms - 100 ms).
    assert!((learned.seconds() - 4.0).abs() < 0.001);
    assert!(learned.pcm == tone(0.1, 4_000));
}

#[tokio::test]
async fn soniox_does_not_learn_from_too_little_speech() {
    let socket = MockRealtimeWebSocket::new();
    let transcriber = make(&socket, Some(SonioxVoiceFilterMode::Learn));
    let voice_events = record_voice_events(&transcriber);
    transcriber.start().await.unwrap();
    transcriber.push_audio(Bytes::from(tone(0.1, 1_500))).await.unwrap();
    transcriber.handle_text_frame(&learning_tokens(0, 200, 150)).await;
    transcriber.stop().await.unwrap();
    assert_eq!(voice_events.lock().unwrap().last(), Some(&VoiceFilterEvent::NotLearned { words: 6 }));
}

/// Without the two lines of the Swift test about `UntypeUISettings`
/// (UntypeMac), which is not ported yet.
#[test]
fn voice_filter_preferences_default_to_off() {
    assert!(!VoiceFilterPreferences::default().is_on());
    // Settings written before the voice sample existed still load.
    let old: VoiceFilterPreferences = serde_json::from_str(r#"{"enabled":true,"voiceLevelDb":-31.6}"#).unwrap();
    assert!(old.is_on());
}

fn record_voice_events(transcriber: &SonioxTranscriber) -> Arc<Mutex<Vec<VoiceFilterEvent>>> {
    let events: Arc<Mutex<Vec<VoiceFilterEvent>>> = Arc::default();
    let recorded = events.clone();
    transcriber.set_on_voice_filter_event(Some(Arc::new(move |event| recorded.lock().unwrap().push(event))));
    events
}

fn make(socket: &Arc<MockRealtimeWebSocket>, mode: Option<SonioxVoiceFilterMode>) -> SonioxTranscriber {
    SonioxTranscriber::new(
        SonioxTranscriberOptions::new(
            "test-key",
            "stt-rt-v6",
            STTProvider::Soniox.default_endpoint(),
            strings(&["el", "en"]),
            16_000,
            true,
        )
        .with_finalize_drain_nanoseconds(0)
        .with_voice_filter(mode),
        socket.clone(),
    )
}

fn config_of(socket: &MockRealtimeWebSocket) -> serde_json::Value {
    json_object(&socket.sent_texts()[0])
}
