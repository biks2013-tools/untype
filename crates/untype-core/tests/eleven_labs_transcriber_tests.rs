//! Port of Tests/UntypeCoreTests/ElevenLabsTranscriberTests.swift
#![cfg(feature = "stt")]

mod stt_support;

use std::sync::Arc;

use bytes::Bytes;
use stt_support::{Events, MockRealtimeWebSocket, TestSocketError, json as json_object, strings};
use untype_core::eleven_labs_transcriber::{ElevenLabsTranscriber, ElevenLabsTranscriberOptions};
use untype_core::transcription_session_types::RuntimeTranscriber;
use untype_core::untype_error::UntypeError;

const ENDPOINT: &str = "wss://api.elevenlabs.io/v1/speech-to-text/realtime";

fn options(endpoint: &str, language: &str, sample_rate: i64, endpoint_detection: bool) -> ElevenLabsTranscriberOptions {
    ElevenLabsTranscriberOptions::new(
        "xi-test",
        "scribe_v2_realtime",
        endpoint,
        strings(&[language]),
        sample_rate,
        endpoint_detection,
    )
}

fn query(url: &str) -> (String, Vec<(String, String)>) {
    let url = url::Url::parse(url).unwrap();
    let base = format!("{}://{}{}", url.scheme(), url.host_str().unwrap(), url.path());
    (base, url.query_pairs().into_owned().collect())
}

fn item<'a>(query: &'a [(String, String)], name: &str) -> Option<&'a str> {
    query.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
}

fn make(socket: &Arc<MockRealtimeWebSocket>, previous_text: Option<&str>) -> ElevenLabsTranscriber {
    ElevenLabsTranscriber::new(
        options(ENDPOINT, "auto", 16_000, true)
            .with_previous_text(previous_text.map(str::to_string))
            .with_commit_drain_nanoseconds(0),
        socket.clone(),
    )
}

#[test]
fn eleven_labs_request_builds_realtime_url_and_auth_header() {
    let request = ElevenLabsTranscriber::request(&options(ENDPOINT, "en", 24_000, true)).unwrap();

    let (base, query) = query(&request.url);
    assert_eq!(base, ENDPOINT);
    assert_eq!(item(&query, "model_id"), Some("scribe_v2_realtime"));
    assert_eq!(item(&query, "audio_format"), Some("pcm_24000"));
    assert_eq!(item(&query, "sample_rate"), Some("24000"));
    assert_eq!(item(&query, "commit_strategy"), Some("vad"));
    assert_eq!(item(&query, "include_timestamps"), Some("false"));
    assert_eq!(item(&query, "language_code"), Some("en"));
    assert_eq!(request.value("xi-api-key"), Some("xi-test"));
}

#[test]
fn eleven_labs_request_uses_manual_commit_and_omits_auto_language() {
    let request = ElevenLabsTranscriber::request(&options(ENDPOINT, "auto", 16_000, false)).unwrap();

    let (_, query) = query(&request.url);
    assert_eq!(item(&query, "commit_strategy"), Some("manual"));
    assert_eq!(item(&query, "language_code"), None);
}

#[test]
fn eleven_labs_request_adds_configured_keyterms() {
    let request = ElevenLabsTranscriber::request(
        &options(ENDPOINT, "auto", 16_000, true).with_keyterms(strings(&["Untype", "Swift"])),
    )
    .unwrap();

    let (_, query) = query(&request.url);
    let keyterms: Vec<&str> =
        query.iter().filter(|(name, _)| name == "keyterms").map(|(_, value)| value.as_str()).collect();
    assert_eq!(keyterms, ["Untype", "Swift"]);
}

#[test]
fn eleven_labs_convenience_initializer_rejects_invalid_endpoint() {
    assert!(ElevenLabsTranscriber::with_options(options("https://example.com", "auto", 16_000, true)).is_err());
}

#[tokio::test]
async fn eleven_labs_push_audio_sends_base64_input_audio_chunk() {
    let socket = MockRealtimeWebSocket::new();
    let transcriber = make(&socket, None);

    transcriber.push_audio(Bytes::from_static(&[0x00])).await.unwrap();
    transcriber.start().await.unwrap();
    transcriber.push_audio(Bytes::from_static(&[0x01, 0x02, 0x03])).await.unwrap();

    assert_eq!(socket.sent_texts().len(), 1);
    let chunk = json_object(&socket.sent_texts()[0]);
    assert_eq!(chunk["message_type"], "input_audio_chunk");
    assert_eq!(chunk["audio_base_64"], "AQID");
    assert_eq!(chunk["sample_rate"], 16_000);
    assert!(chunk.get("commit").is_none());
}

#[tokio::test]
async fn eleven_labs_push_audio_sends_previous_text_only_on_first_audio_chunk() {
    let socket = MockRealtimeWebSocket::new();
    let transcriber = make(&socket, Some("Swift dictation"));

    transcriber.start().await.unwrap();
    transcriber.push_audio(Bytes::from_static(&[0x01])).await.unwrap();
    transcriber.push_audio(Bytes::from_static(&[0x02])).await.unwrap();
    transcriber.commit().await.unwrap();

    let texts = socket.sent_texts();
    assert_eq!(json_object(&texts[0])["previous_text"], "Swift dictation");
    assert!(json_object(&texts[1]).get("previous_text").is_none());
    assert!(json_object(&texts[2]).get("previous_text").is_none());
}

#[tokio::test]
async fn eleven_labs_commit_and_stop_send_commit_frame_and_close_once() {
    let socket = MockRealtimeWebSocket::new();
    let transcriber = make(&socket, None);

    transcriber.start().await.unwrap();
    transcriber.commit().await.unwrap();
    transcriber.stop().await.unwrap();
    transcriber.stop().await.unwrap();

    let commit_frames: Vec<_> =
        socket.sent_texts().iter().map(|text| json_object(text)).filter(|frame| frame["commit"] == true).collect();
    assert_eq!(commit_frames.len(), 2);
    assert!(commit_frames.iter().all(|frame| frame["message_type"] == "input_audio_chunk"));
    assert!(commit_frames.iter().all(|frame| frame["audio_base_64"] == ""));
    assert!(commit_frames.iter().all(|frame| frame["sample_rate"] == 16_000));
    assert_eq!(socket.close_count(), 1);
}

#[tokio::test]
async fn eleven_labs_emits_partials_and_trimmed_finals() {
    let socket = MockRealtimeWebSocket::new();
    let transcriber = make(&socket, None);
    let events = Events::default();
    transcriber.set_handlers(events.handlers());

    transcriber.start().await.unwrap();
    transcriber.handle_text_frame(r#"{"message_type":"partial_transcript","text":"hel"}"#).await;
    transcriber.handle_text_frame(r#"{"message_type":"committed_transcript","text":"hello "}"#).await;
    transcriber
        .handle_text_frame(r#"{"message_type":"committed_transcript_with_timestamps","text":" world\n"}"#)
        .await;

    assert_eq!(events.partials(), ["hel"]);
    assert_eq!(events.finals(), ["hello", "world"]);
}

#[tokio::test]
async fn eleven_labs_maps_server_auth_errors_to_typed_error() {
    let socket = MockRealtimeWebSocket::new();
    let transcriber = make(&socket, None);
    let events = Events::default();
    transcriber.set_handlers(events.handlers());

    transcriber.start().await.unwrap();
    transcriber
        .handle_text_frame(r#"{"message_type":"error","error_type":"auth_error","message":"bad key"}"#)
        .await;

    assert_eq!(events.errors(), [UntypeError::eleven_labs_auth("ElevenLabs authentication failed: bad key")]);
}

#[tokio::test]
async fn eleven_labs_maps_protocol_and_network_errors() {
    let socket = MockRealtimeWebSocket::new();
    let transcriber = make(&socket, None);
    let events = Events::default();
    transcriber.set_handlers(events.handlers());

    transcriber.start().await.unwrap();
    transcriber.handle_text_frame("not json").await;
    (socket.current_handlers().error)(TestSocketError.into()).await;

    let errors = events.errors();
    assert_eq!(errors.len(), 2);
    assert_eq!(errors[0].code, "elevenlabs_protocol");
    assert_eq!(errors[1].code, "elevenlabs_network");
}
