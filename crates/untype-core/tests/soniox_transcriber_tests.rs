//! Port of Tests/UntypeCoreTests/SonioxTranscriberTests.swift
#![cfg(feature = "stt")]

mod stt_support;

use std::sync::Arc;

use bytes::Bytes;
use serde_json::json;
use stt_support::{Events, MockRealtimeWebSocket, TestSocketError, is_untype_error, json as json_object, strings};
use untype_core::exit_code::ExitCode;
use untype_core::soniox_transcriber::{SonioxTranscriber, SonioxTranscriberOptions};
use untype_core::transcription_session_types::RuntimeTranscriber;
use untype_core::untype_error::UntypeError;

fn options(languages: &[&str]) -> SonioxTranscriberOptions {
    SonioxTranscriberOptions::new(
        "test-key",
        "stt-rt-v5",
        "wss://stt-rt.soniox.com/transcribe-websocket",
        strings(languages),
        16_000,
        true,
    )
    .with_finalize_drain_nanoseconds(0)
}

fn make_with(socket: &Arc<MockRealtimeWebSocket>, options: SonioxTranscriberOptions) -> SonioxTranscriber {
    SonioxTranscriber::new(options, socket.clone())
}

fn make(socket: &Arc<MockRealtimeWebSocket>) -> SonioxTranscriber {
    make_with(socket, options(&["en"]))
}

async fn started() -> (Arc<MockRealtimeWebSocket>, SonioxTranscriber, Events) {
    let socket = MockRealtimeWebSocket::new();
    let transcriber = make(&socket);
    let events = Events::default();
    transcriber.set_handlers(events.handlers());
    transcriber.start().await.unwrap();
    (socket, transcriber, events)
}

#[tokio::test]
async fn soniox_transcriber_start_sends_config_frame_with_language_hints() {
    let socket = MockRealtimeWebSocket::new();
    let transcriber = make_with(&socket, options(&["el", "en"]));

    transcriber.start().await.unwrap();

    assert!(*socket.connected.lock().unwrap());
    assert_eq!(socket.sent_texts().len(), 1);
    let config = json_object(&socket.sent_texts()[0]);
    assert_eq!(config["api_key"], "test-key");
    assert_eq!(config["model"], "stt-rt-v5");
    assert_eq!(config["audio_format"], "pcm_s16le");
    assert_eq!(config["sample_rate"], 16_000);
    assert_eq!(config["num_channels"], 1);
    assert_eq!(config["enable_endpoint_detection"], true);
    assert_eq!(config["language_hints"], json!(["el", "en"]));
    assert!(config.get("enable_language_identification").is_none());
}

#[tokio::test]
async fn soniox_transcriber_start_sends_language_identification_for_auto_language() {
    let socket = MockRealtimeWebSocket::new();
    make_with(&socket, options(&["auto"])).start().await.unwrap();

    let config = json_object(&socket.sent_texts()[0]);
    assert_eq!(config["enable_language_identification"], true);
    assert!(config.get("language_hints").is_none());
}

#[tokio::test]
async fn soniox_transcriber_start_sends_configured_context_text() {
    let socket = MockRealtimeWebSocket::new();
    let context = "This session is about Swift package maintenance.";
    make_with(&socket, options(&["en"]).with_transcription_context(Some(context.to_string()))).start().await.unwrap();

    let config = json_object(&socket.sent_texts()[0]);
    assert_eq!(config["context"]["text"], context);
}

#[tokio::test]
async fn soniox_transcriber_start_sends_the_dictionary_words_as_context_terms() {
    let socket = MockRealtimeWebSocket::new();
    let options = options(&["en"])
        .with_transcription_context(Some("About a Swift package.".to_string()))
        .with_terms(strings(&["BikS2013", "untype"]));
    make_with(&socket, options).start().await.unwrap();

    let config = json_object(&socket.sent_texts()[0]);
    assert_eq!(config["context"]["terms"], json!(["BikS2013", "untype"]));
    assert_eq!(config["context"]["text"], "About a Swift package.");
}

#[tokio::test]
async fn soniox_transcriber_sends_no_context_without_text_or_terms() {
    let socket = MockRealtimeWebSocket::new();
    make(&socket).start().await.unwrap();

    assert!(json_object(&socket.sent_texts()[0]).get("context").is_none());
}

#[test]
fn soniox_transcriber_convenience_initializer_rejects_invalid_endpoint() {
    let result = SonioxTranscriber::with_options(SonioxTranscriberOptions::new(
        "test-key",
        "stt-rt-v5",
        "https://example.com",
        strings(&["en"]),
        16_000,
        true,
    ));
    assert!(result.is_err());
}

#[tokio::test]
async fn soniox_transcriber_push_audio_only_when_connected() {
    let socket = MockRealtimeWebSocket::new();
    let transcriber = make(&socket);

    transcriber.push_audio(Bytes::from_static(&[0x00])).await.unwrap();
    transcriber.start().await.unwrap();
    transcriber.push_audio(Bytes::from_static(&[0x01, 0x02])).await.unwrap();

    assert_eq!(socket.sent_binaries(), vec![Bytes::from_static(&[0x01, 0x02])]);
}

#[tokio::test]
async fn soniox_transcriber_filters_marker_tokens() {
    let (_socket, transcriber, events) = started().await;
    transcriber
        .handle_text_frame(r#"{"tokens":[{"text":"<end>","is_final":true},{"text":"<fin>","is_final":false}]}"#)
        .await;

    assert!(events.partials().is_empty());
    assert!(events.finals().is_empty());
}

#[tokio::test]
async fn soniox_transcriber_accumulates_partials_and_commits_on_endpoint() {
    let (_socket, transcriber, events) = started().await;
    transcriber.handle_text_frame(r#"{"tokens":[{"text":"hi ","is_final":false}]}"#).await;
    transcriber
        .handle_text_frame(r#"{"tokens":[{"text":"hi ","is_final":true},{"text":"there","is_final":false}]}"#)
        .await;
    transcriber.handle_text_frame(r#"{"tokens":[{"text":"<end>","is_final":true}]}"#).await;

    // The marker-carrying frame re-emits the committed snapshot as a partial
    // (same as the official SDK's result-then-endpoint event order).
    assert_eq!(events.partials(), ["hi ", "hi there", "hi "]);
    assert_eq!(events.finals(), ["hi"]);
}

#[tokio::test]
async fn soniox_transcriber_flushes_committed_finals_on_end_marker_token() {
    let (_socket, transcriber, events) = started().await;
    transcriber
        .handle_text_frame(r#"{"tokens":[{"text":"command status","is_final":true},{"text":"<end>","is_final":true}]}"#)
        .await;

    assert_eq!(events.finals(), ["command status"]);
}

#[tokio::test]
async fn soniox_transcriber_flushes_committed_finals_on_fin_marker_token() {
    let (_socket, transcriber, events) = started().await;
    transcriber
        .handle_text_frame(r#"{"tokens":[{"text":"hello ","is_final":true},{"text":"world","is_final":false}]}"#)
        .await;
    transcriber
        .handle_text_frame(
            r#"{"tokens":[{"text":"hello world command send","is_final":true},{"text":"<fin>","is_final":true}]}"#,
        )
        .await;

    assert_eq!(events.finals(), ["hello world command send"]);
}

#[tokio::test]
async fn soniox_transcriber_commits_tokens_on_combined_finalized_frame() {
    let (_socket, transcriber, events) = started().await;
    transcriber
        .handle_text_frame(r#"{"tokens":[{"text":"final text","is_final":true},{"text":"<fin>","is_final":true}]}"#)
        .await;

    assert_eq!(events.partials(), ["final text"]);
    assert_eq!(events.finals(), ["final text"]);
}

#[tokio::test]
async fn soniox_transcriber_does_not_duplicate_repeated_final_prefixes() {
    let (_socket, transcriber, events) = started().await;
    for frame in [
        r#"{"tokens":[{"text":"Εσύ ","is_final":true},{"text":"ρε","is_final":false}]}"#,
        r#"{"tokens":[{"text":"Εσύ ","is_final":true},{"text":"ρε","is_final":false}]}"#,
        r#"{"tokens":[{"text":"Εσύ ρε παιδί μου","is_final":true}]}"#,
        r#"{"tokens":[{"text":"<end>","is_final":true}]}"#,
    ] {
        transcriber.handle_text_frame(frame).await;
    }

    assert_eq!(events.partials(), ["Εσύ ρε", "Εσύ ρε", "Εσύ ρε παιδί μου", "Εσύ ρε παιδί μου"]);
    assert!(!events.partials().join("\n").contains("Εσύ Εσύ"));
    assert_eq!(events.finals(), ["Εσύ ρε παιδί μου"]);
}

#[tokio::test]
async fn soniox_transcriber_commit_and_stop_send_finalize_and_finish_frames() {
    let socket = MockRealtimeWebSocket::new();
    let transcriber = make(&socket);

    transcriber.start().await.unwrap();
    transcriber.commit().await.unwrap();
    transcriber.stop().await.unwrap();
    transcriber.stop().await.unwrap();

    let texts = socket.sent_texts();
    assert!(texts.iter().any(|text| text == r#"{"type":"finalize"}"#));
    assert_eq!(texts.last().map(String::as_str), Some(""));
    assert_eq!(socket.close_count(), 1);
    assert_eq!(texts.iter().filter(|text| text.is_empty()).count(), 1);
}

#[tokio::test]
async fn soniox_transcriber_maps_server_auth_errors_to_typed_error() {
    let (_socket, transcriber, events) = started().await;
    transcriber.handle_text_frame(r#"{"error_code":401,"error_message":"bad key"}"#).await;

    assert_eq!(events.errors(), [UntypeError::soniox_auth("Soniox authentication failed: bad key")]);
}

#[tokio::test]
async fn soniox_transcriber_maps_server_protocol_and_network_error_codes() {
    let (_socket, transcriber, events) = started().await;
    transcriber.handle_text_frame(r#"{"error_code":400,"error_message":"invalid audio format"}"#).await;
    transcriber.handle_text_frame(r#"{"error_code":429,"error_message":"quota exceeded"}"#).await;
    transcriber.handle_text_frame(r#"{"error_code":503,"error_message":"service unavailable"}"#).await;

    let errors = events.errors();
    assert_eq!(errors.len(), 3);
    assert_eq!(errors[0].code, "soniox_protocol");
    assert_eq!(errors[0].message, "invalid audio format");
    assert_eq!(errors[1].code, "soniox_protocol");
    assert_eq!(errors[2].code, "soniox_network");
}

#[tokio::test]
async fn soniox_transcriber_maps_exhausted_balance_to_billing_error() {
    let (_socket, transcriber, events) = started().await;
    transcriber.handle_text_frame(r#"{"error_code":402,"error_message":"Payment required"}"#).await;
    transcriber
        .handle_text_frame(
            r#"{"error_code":400,"error_message":"Organization balance exhausted. Please either add funds manually or enable autopay."}"#,
        )
        .await;

    let errors = events.errors();
    assert_eq!(errors.len(), 2);
    assert!(errors.iter().all(|error| error.code == "soniox_billing" && error.exit_code == ExitCode::ProviderAuth));
}

#[tokio::test]
async fn soniox_transcriber_maps_connect_failures_to_network_error() {
    let socket = MockRealtimeWebSocket::new();
    *socket.fails_to_connect.lock().unwrap() = true;
    assert!(is_untype_error(make(&socket).start().await));
}

#[tokio::test]
async fn soniox_transcriber_routes_socket_receive_frames_and_errors() {
    let (socket, _transcriber, events) = started().await;
    let handlers = socket.current_handlers();
    (handlers.text)(r#"{"tokens":[{"text":"socket text","is_final":false}]}"#.to_string()).await;
    (handlers.error)(TestSocketError.into()).await;

    assert_eq!(events.partials(), ["socket text"]);
    let errors = events.errors();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].code, "soniox_network");
    assert!(errors[0].message.starts_with("Soniox WebSocket receive failed:"));
}
