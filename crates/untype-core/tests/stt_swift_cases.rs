//! Not in the Swift tests: `fixtures/stt_swift_cases.json` holds what the
//! Swift speech-provider code (compiled from Sources/UntypeCore) did for many
//! inputs: every frame it sent, every event it reported, every URL, text and
//! number. The port must give the same.
#![cfg(feature = "stt")]

mod stt_support;

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use bytes::Bytes;
use serde_json::Value;
use sha2::{Digest as _, Sha256};
use stt_support::tone;
use untype_core::eleven_labs_transcriber::{ElevenLabsTranscriber, ElevenLabsTranscriberOptions};
use untype_core::google_transcriber::{GoogleTranscriber, GoogleTranscriberOptions};
use untype_core::soniox_balance::{
    BalanceAlertPreferences, BalanceWarningPolicy, SonioxBalance, SonioxBalanceClient,
};
use untype_core::soniox_transcriber::{
    RealtimeWebSocketClient, RealtimeWebSocketCloseError, RealtimeWebSocketHandlers, SonioxTranscriber,
    SonioxTranscriberOptions,
};
use untype_core::swift_compat;
use untype_core::swift_json;
use untype_core::transcription_session_types::{RuntimeTranscriber, TranscriberEventHandlers};
use untype_core::untype_error::UntypeError;
use untype_core::voice_filter::{
    SonioxVoiceFilterMode, StreamLevelMeter, VoiceFilterEvent, VoiceFilterPreferences, VoiceSample, VoiceSampleStore,
};

static CASES: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("fixtures/stt_swift_cases.json")).unwrap());

fn cases(key: &str) -> &'static Vec<Value> {
    CASES[key].as_array().unwrap()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn string_list(value: &Value) -> Vec<String> {
    value.as_array().unwrap().iter().map(|item| text(item).to_string()).collect()
}

fn describe_untype(error: &UntypeError) -> String {
    format!("{}|{}|{}", error.code, error.message, error.exit_code.raw_value())
}

fn describe(error: &anyhow::Error) -> String {
    match error.downcast_ref::<UntypeError>() {
        Some(error) => describe_untype(error),
        None => format!("other|{}", swift_compat::localized_description(error)),
    }
}

fn hash(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Writes down everything in the order it happens.
#[derive(Default)]
struct RecordingSocket {
    log: Mutex<Vec<String>>,
    handlers: Mutex<RealtimeWebSocketHandlers>,
    accepts_setup: bool,
}

impl RecordingSocket {
    fn note(&self, line: String) {
        self.log.lock().unwrap().push(line);
    }
}

#[async_trait::async_trait]
impl RealtimeWebSocketClient for RecordingSocket {
    fn set_handlers(&self, handlers: RealtimeWebSocketHandlers) {
        *self.handlers.lock().unwrap() = handlers;
    }

    async fn connect(&self) -> anyhow::Result<()> {
        self.note("connect".to_string());
        Ok(())
    }

    async fn send_text(&self, text: &str) -> anyhow::Result<()> {
        self.note(format!("send:{text}"));
        if self.accepts_setup && text.contains("\"setup\"") {
            let handler = self.handlers.lock().unwrap().text.clone();
            handler(r#"{"setupComplete":{}}"#.to_string()).await;
        }
        Ok(())
    }

    async fn send_binary(&self, data: Bytes) -> anyhow::Result<()> {
        self.note(format!("bin:{}:{}", data.len(), hash(&data)));
        Ok(())
    }

    fn close(&self) {
        self.note("close".to_string());
    }
}

fn recording_handlers(socket: &Arc<RecordingSocket>) -> TranscriberEventHandlers {
    let (partial, finals, errors) = (socket.clone(), socket.clone(), socket.clone());
    TranscriberEventHandlers::new(
        Arc::new(move |text| partial.note(format!("partial:{text}"))),
        Arc::new(move |text| {
            finals.note(format!("final:{text}"));
            Box::pin(async {})
        }),
        Arc::new(move |error| {
            errors.note(format!("error:{}", describe(&error)));
            Box::pin(async {})
        }),
    )
}

/// A text frame goes through the socket's handler, as in the app, once the
/// transcriber has set one.
async fn run(transcriber: &dyn RuntimeTranscriber, socket: &Arc<RecordingSocket>, steps: &Value) -> Vec<String> {
    #[derive(Debug, thiserror::Error)]
    #[error("{0}")]
    struct Plain(String);

    transcriber.set_handlers(recording_handlers(socket));
    for step in steps.as_array().unwrap() {
        let (key, value) = step.as_object().unwrap().iter().next().unwrap();
        let handlers = socket.handlers.lock().unwrap().clone();
        let result = match key.as_str() {
            "start" => transcriber.start().await,
            "audio" => {
                let pcm = tone(value[0].as_f64().unwrap(), value[1].as_f64().unwrap() as usize);
                transcriber.push_audio(pcm.into()).await
            }
            "raw" => transcriber.push_audio(BASE64.decode(text(value)).unwrap().into()).await,
            "commit" => transcriber.commit().await,
            "stop" => transcriber.stop().await,
            "text" => {
                (handlers.text)(text(value).to_string()).await;
                Ok(())
            }
            "socketError" => {
                (handlers.error)(Plain(text(value).to_string()).into()).await;
                Ok(())
            }
            "closeError" => {
                (handlers.error)(RealtimeWebSocketCloseError::new(1008, text(value)).into()).await;
                Ok(())
            }
            "untypeError" => {
                (handlers.error)(UntypeError::soniox_protocol(text(value)).into()).await;
                Ok(())
            }
            "closed" => {
                (handlers.closed)().await;
                Ok(())
            }
            other => panic!("unknown step {other}"),
        };
        if let Err(error) = result {
            socket.note(format!("threw:{}", describe(&error)));
        }
    }
    socket.log.lock().unwrap().clone()
}

#[tokio::test]
async fn soniox_does_what_swift_did() {
    let sample = VoiceSample::new(tone(0.1, 1_000), 16_000);
    for (index, case) in cases("soniox").iter().enumerate() {
        let voice_filter = match text(&case["voiceFilter"]) {
            "none" => None,
            "learn" => Some(SonioxVoiceFilterMode::Learn),
            "wrong" => Some(SonioxVoiceFilterMode::Filter { sample: VoiceSample::new(sample.pcm.clone(), 8_000) }),
            _ => Some(SonioxVoiceFilterMode::Filter { sample: sample.clone() }),
        };
        let given = &case["options"];
        let options = SonioxTranscriberOptions::new(
            "k/é\"",
            "stt-rt-v6",
            "wss://x/",
            string_list(&given["languages"]),
            16_000,
            given["endpointDetection"].as_bool().unwrap(),
        )
        .with_transcription_context(given["context"].as_str().map(str::to_string))
        .with_terms(string_list(&given["terms"]))
        .with_finalize_drain_nanoseconds(0)
        .with_voice_filter(voice_filter);
        let socket = Arc::new(RecordingSocket::default());
        let transcriber = SonioxTranscriber::new(options, socket.clone());
        let events = socket.clone();
        transcriber.set_on_voice_filter_event(Some(Arc::new(move |event| {
            events.note(match event {
                VoiceFilterEvent::Summary(summary) => format!("vf:{summary}"),
                VoiceFilterEvent::Learned { sample, words } => {
                    format!("learned:{words}:{}:{}:{}", sample.sample_rate, sample.pcm.len(), hash(&sample.pcm))
                }
                VoiceFilterEvent::NotLearned { words } => format!("notLearned:{words}"),
                // Not in Swift.
                _ => return,
            });
        })));
        let log = run(&transcriber, &socket, &case["steps"]).await;
        assert_eq!(log, string_list(&case["log"]), "case {index}: {}", case["steps"]);
    }
}

#[tokio::test]
async fn eleven_labs_does_what_swift_did() {
    for (index, case) in cases("elevenLabs").iter().enumerate() {
        let options =
            ElevenLabsTranscriberOptions::new("k", "m", "wss://x", vec!["en".to_string()], 16_000, true)
                .with_previous_text(case["previousText"].as_str().map(str::to_string))
                .with_commit_drain_nanoseconds(0);
        let socket = Arc::new(RecordingSocket::default());
        let transcriber = ElevenLabsTranscriber::new(options, socket.clone());
        let log = run(&transcriber, &socket, &case["steps"]).await;
        assert_eq!(log, string_list(&case["log"]), "case {index}: {}", case["steps"]);
    }
}

#[tokio::test]
async fn google_does_what_swift_did() {
    for (index, case) in cases("google").iter().enumerate() {
        let options = GoogleTranscriberOptions::new(
            "k",
            text(&case["model"]),
            "wss://x",
            string_list(&case["languages"]),
            16_000,
            case["endpointDetection"].as_bool().unwrap(),
        )
        .with_commit_drain_nanoseconds(0);
        let socket = Arc::new(RecordingSocket { accepts_setup: true, ..RecordingSocket::default() });
        let made = socket.clone();
        let transcriber = GoogleTranscriber::new_with_now(
            options,
            Arc::new(move || made.clone()),
            Arc::new(|| jiff::Timestamp::UNIX_EPOCH),
        );
        let log = run(&transcriber, &socket, &case["steps"]).await;
        assert_eq!(log, string_list(&case["log"]), "case {index}: {}", case["steps"]);
    }
    for case in cases("classify") {
        assert_eq!(describe_untype(&GoogleTranscriber::classify(text(&case[0]))), text(&case[1]));
    }
}

#[test]
fn requests_are_those_swift_builds() {
    let shown = |result: Result<String, UntypeError>| match result {
        Ok(url) => url,
        Err(error) => format!("ERR {}", describe_untype(&error)),
    };
    for case in cases("requests") {
        let endpoint = text(&case["endpoint"]);
        let languages = string_list(&case["languages"]);
        let endpoint_detection = case["endpointDetection"].as_bool().unwrap();
        let options =
            ElevenLabsTranscriberOptions::new("k", "m odel/1", endpoint, languages.clone(), 24_000, endpoint_detection)
                .with_keyterms(string_list(&case["keyterms"]));
        let built = ElevenLabsTranscriber::request(&options).map(|request| request.url);
        assert_eq!(shown(built), text(&case["elevenLabs"]), "ElevenLabs {endpoint:?}");

        let options =
            GoogleTranscriberOptions::new("k", "m", endpoint, languages.clone(), 16_000, endpoint_detection);
        let built = GoogleTranscriber::request(&options).map(|request| request.url);
        assert_eq!(shown(built), text(&case["google"]), "Google {endpoint:?}");

        let options = SonioxTranscriberOptions::new("k", "m", endpoint, languages, 16_000, endpoint_detection);
        let built =
            SonioxTranscriber::with_options(options).map(|_| swift_compat::url_string(endpoint).unwrap());
        assert_eq!(shown(built), text(&case["soniox"]), "Soniox {endpoint:?}");
    }
    let options = GoogleTranscriberOptions::new("k", "m", "wss://h", Vec::new(), 24_000, true);
    assert_eq!(describe_untype(&GoogleTranscriber::request(&options).unwrap_err()), text(&CASES["googleRate"]));
}

#[test]
fn keyterms_are_those_swift_takes() {
    for case in cases("keyterms") {
        assert_eq!(
            ElevenLabsTranscriberOptions::keyterms(&string_list(&case["file"]), &string_list(&case["dictionary"])),
            string_list(&case["result"])
        );
    }
}

#[test]
fn balances_read_and_shown_as_in_swift() {
    for case in cases("balance") {
        match SonioxBalance::parse(text(&case["in"]).as_bytes()) {
            Ok(balance) => {
                assert_eq!(swift_compat::double_description(balance.available_usd), text(&case["available"]), "{case}");
                assert_eq!(balance.exhausted, case["exhausted"], "{case}");
                assert_eq!(balance.autopay_enabled, case["autopay"], "{case}");
            }
            Err(error) => assert_eq!(describe_untype(&error), case["error"].as_str().unwrap_or("read"), "{case}"),
        }
    }
    for case in cases("usd") {
        assert_eq!(BalanceWarningPolicy::format_usd(case["value"].as_f64().unwrap()), text(&case["text"]));
    }
    for case in cases("notices") {
        let balance = SonioxBalance::new(case["available"].as_f64().unwrap(), case["exhausted"].as_bool().unwrap())
            .with_autopay_enabled(case["autopay"].as_bool().unwrap());
        assert_eq!(
            BalanceWarningPolicy::low_balance_notice(&balance, case["threshold"].as_f64()).as_deref(),
            case["notice"].as_str(),
            "{case}"
        );
    }
    let texts = string_list(&CASES["balanceTexts"]);
    assert_eq!(
        texts,
        [SonioxBalanceClient::ENDPOINT, SonioxBalanceClient::ORGANIZATION_KEY_NAME, SonioxBalanceClient::HOW_TO_GET_KEY]
    );
}

#[test]
fn preferences_decode_and_encode_as_in_swift() {
    for case in cases("balancePrefs") {
        let read = serde_json::from_str::<BalanceAlertPreferences>(text(&case["in"])).ok();
        assert_eq!(read.map(|preferences| preferences.is_on()), case["on"].as_bool(), "{case}");
        let written = read.map(|preferences| swift_json::encode(&preferences, swift_json::Options::NONE).unwrap());
        assert_eq!(written.as_deref(), case["out"].as_str(), "{case}");
    }
    for case in cases("voicePrefs") {
        let read = serde_json::from_str::<VoiceFilterPreferences>(text(&case["in"])).ok();
        assert_eq!(read.map(|preferences| preferences.is_on()), case["on"].as_bool(), "{case}");
        let written = read.map(|preferences| swift_json::encode(&preferences, swift_json::Options::NONE).unwrap());
        assert_eq!(written.as_deref(), case["out"].as_str(), "{case}");
    }
}

#[test]
fn voice_samples_are_measured_and_stored_as_in_swift() {
    for case in cases("samples") {
        let sample = VoiceSample::new(vec![0; case["bytes"].as_u64().unwrap() as usize], case["rate"].as_i64().unwrap());
        assert_eq!(swift_compat::double_description(sample.seconds()), text(&case["seconds"]), "{case}");
        assert_eq!(sample.lead().len() as u64, case["lead"], "{case}");
        assert_eq!(sample.lead_ms(), case["leadMs"], "{case}");
    }
    assert_eq!(
        VoiceSampleStore::path_with(Path::new("/h/x")),
        Path::new(text(&CASES["samplePath"]))
    );

    let temp = tempfile::tempdir().unwrap();
    let wav = temp.path().join("a").join("voice-sample.wav");
    VoiceSampleStore::save_with(&VoiceSample::new(vec![1, 2, 3, 4, 5], 44_100), &wav).unwrap();
    assert_eq!(BASE64.encode(std::fs::read(&wav).unwrap()), text(&CASES["wav"]));
    for case in cases("loads") {
        std::fs::write(&wav, BASE64.decode(text(&case["data"])).unwrap()).unwrap();
        match VoiceSampleStore::load_with(&wav) {
            Ok(sample) => {
                let sample = sample.unwrap();
                assert_eq!(BASE64.encode(&sample.pcm), text(&case["pcm"]));
                assert_eq!(sample.sample_rate, case["rate"]);
            }
            Err(error) => {
                assert_eq!(describe(&error).replace(wav.to_str().unwrap(), "<P>"), text(&case["error"]));
            }
        }
    }
    std::fs::set_permissions(&wav, std::fs::Permissions::from_mode(0)).unwrap();
    assert_eq!(describe(&VoiceSampleStore::load_with(&wav).unwrap_err()), text(&CASES["loadDenied"]));
    std::fs::set_permissions(&wav, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(
        describe(&VoiceSampleStore::load_with(&temp.path().join("a")).unwrap_err()),
        text(&CASES["loadFolder"])
    );
    let under_file = wav.join("x").join("y.wav");
    let sample = VoiceSample::new(vec![0, 0], 16_000);
    assert_eq!(
        describe(&VoiceSampleStore::save_with(&sample, &under_file).unwrap_err()),
        text(&CASES["saveUnderFile"])
    );
}

fn check_levels(meter: &StreamLevelMeter, queries: &Value) {
    for query in queries.as_array().unwrap() {
        let level = meter.level_db(query["from"].as_i64().unwrap(), query["to"].as_i64().unwrap());
        assert_eq!(level.map(swift_compat::double_description).as_deref(), query["db"].as_str(), "{query}");
    }
}

#[test]
fn levels_are_those_swift_measures() {
    for case in cases("meters") {
        let mut meter = StreamLevelMeter::new(case["rate"].as_i64().unwrap());
        for audio in case["audio"].as_array().unwrap() {
            meter.append(&tone(audio[0].as_f64().unwrap(), audio[1].as_f64().unwrap() as usize));
        }
        meter.append(&[1]);
        meter.append(&[1, 2, 3]);
        check_levels(&meter, &case["queries"]);
    }
    let mut meter = StreamLevelMeter::new(100);
    let audio: Vec<u8> = (0..34_000i32).flat_map(|value| (value as i16).to_le_bytes()).collect();
    meter.append(&audio);
    check_levels(&meter, &CASES["longMeter"]);
}

/// `Character.isLetter || .isNumber` for every scalar that Swift's Unicode
/// version knows, but for private use.
#[test]
fn letters_and_numbers_are_those_of_swift() {
    let members = |key: &str| -> Vec<bool> {
        let mut members = vec![false; 0x11_0000];
        for range in cases(key) {
            members[range[0].as_u64().unwrap() as usize..=range[1].as_u64().unwrap() as usize].fill(true);
        }
        members
    };
    let (spoken, assigned) = (members("spokenRanges"), members("assignedRanges"));
    let mut different = Vec::new();
    for scalar in '\0'..=char::MAX {
        let code = scalar as usize;
        let found = swift_compat::contains_letter_or_number(scalar.encode_utf8(&mut [0; 4]));
        if found != spoken[code] && assigned[code] && !('\u{E000}'..='\u{F8FF}').contains(&scalar) {
            different.push(code);
        }
    }
    assert!(different.is_empty(), "{} scalars differ: {:X?}", different.len(), &different[..different.len().min(40)]);
}
