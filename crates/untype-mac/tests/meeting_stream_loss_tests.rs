//! Port of Tests/UntypeMacTests/MeetingStreamLossTests.swift
//!
//! A meeting's live transcription that loses its connection (FR-116): the
//! loss is told once, and an ending asked for is not a loss.
#![cfg(feature = "recorder")]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use untype_core::meeting_transcript::{MeetingSide, MeetingTranscriptLanguage};
use untype_core::resolved_config::{LLMConfig, LLMProvider, ProviderConfig};
use untype_core::soniox_transcriber::{RealtimeWebSocketClient, RealtimeWebSocketHandlers};
use untype_mac::meeting_recorder::{
    MeetingReconnectWait, MeetingRecordingOptions, MeetingSonioxStream, MeetingSonioxStreamSetup, MeetingStreamSlot,
};

/// A socket a test plays the service on.
#[derive(Default)]
struct Socket {
    handlers: Mutex<RealtimeWebSocketHandlers>,
    closed_by_us: Mutex<bool>,
}

#[async_trait::async_trait]
impl RealtimeWebSocketClient for Socket {
    fn set_handlers(&self, handlers: RealtimeWebSocketHandlers) {
        *self.handlers.lock().unwrap() = handlers;
    }

    async fn connect(&self) -> anyhow::Result<()> {
        Ok(())
    }

    async fn send_text(&self, _text: &str) -> anyhow::Result<()> {
        Ok(())
    }

    async fn send_binary(&self, _data: Bytes) -> anyhow::Result<()> {
        Ok(())
    }

    fn close(&self) {
        *self.closed_by_us.lock().unwrap() = true;
    }
}

impl Socket {
    fn is_closed(&self) -> bool {
        *self.closed_by_us.lock().unwrap()
    }

    fn handlers(&self) -> RealtimeWebSocketHandlers {
        self.handlers.lock().unwrap().clone()
    }

    async fn service_says(&self, text: &str) {
        (self.handlers().text)(text.to_string()).await;
    }

    async fn service_fails(&self, message: &str) {
        (self.handlers().error)(anyhow::anyhow!(message.to_string())).await;
    }

    async fn service_closes(&self) {
        (self.handlers().closed)().await;
    }
}

type Heard = Arc<Mutex<Vec<String>>>;

fn errors(heard: &Heard) -> Vec<String> {
    heard.lock().unwrap().clone()
}

fn stream(socket: &Arc<Socket>, heard: &Heard) -> Arc<MeetingSonioxStream> {
    let provider_config = ProviderConfig::AzureOpenAI {
        api_key: String::new(),
        endpoint: String::new(),
        deployment: "m".to_string(),
        api_version: "v".to_string(),
    };
    let llm = LLMConfig::new(false, LLMProvider::AzureOpenAI, "m", "", 1_000, provider_config, false);
    let options = MeetingRecordingOptions::new(
        "key",
        "model",
        "wss://example.invalid",
        std::env::temp_dir(),
        0,
        MeetingTranscriptLanguage::Original,
        llm,
    );
    let heard = heard.clone();
    let setup = MeetingSonioxStreamSetup {
        diarize: true,
        ..MeetingSonioxStreamSetup::new(
            MeetingSide::Call,
            Arc::new(|_| {}),
            Arc::new(|| {}),
            Arc::new(move |message| heard.lock().unwrap().push(message)),
        )
    };
    MeetingSonioxStream::new(setup, &options, Some(socket.clone()))
}

const WORDS: &str = r#"{"tokens":[{"text":"Hello ","is_final":true,"start_ms":0,"end_ms":300,"speaker":"1"},{"text":"there","is_final":true,"start_ms":300,"end_ms":600,"speaker":"1"}]}"#;

#[tokio::test]
async fn a_lost_connection_is_told_once_and_the_line_being_spoken_is_kept() {
    let (socket, heard) = (Arc::new(Socket::default()), Heard::default());
    let stream = stream(&socket, &heard);
    stream.start().await.unwrap();
    socket.service_says(WORDS).await;
    // The network goes: an error, and then the closing.
    socket.service_fails("Socket is not connected").await;
    socket.service_closes().await;
    socket.service_fails("Socket is not connected").await;
    assert_eq!(errors(&heard), ["Socket is not connected"]);

    let pending = stream.abandon().unwrap();
    assert!(pending.text == "Hello there" && pending.side == MeetingSide::Call);
    assert!(socket.is_closed());
    // Nothing more goes out on it, and giving it up twice gives nothing twice.
    stream.push(Bytes::from(vec![0; 3_200]));
    assert_eq!(stream.abandon(), None);
}

#[tokio::test]
async fn a_stream_closed_or_ended_by_the_service_during_the_meeting_is_a_loss_too() {
    let (closed, heard_closed) = (Arc::new(Socket::default()), Heard::default());
    let first = stream(&closed, &heard_closed);
    first.start().await.unwrap();
    closed.service_closes().await;
    assert_eq!(errors(&heard_closed), ["the connection was closed"]);

    let (ended, heard_ended) = (Arc::new(Socket::default()), Heard::default());
    let second = stream(&ended, &heard_ended);
    second.start().await.unwrap();
    ended.service_says(r#"{"tokens":[],"finished":true}"#).await;
    ended.service_closes().await;
    assert_eq!(errors(&heard_ended), ["the service ended the stream"]);
}

#[tokio::test]
async fn an_ending_that_was_asked_for_is_not_a_loss() {
    let (socket, heard) = (Arc::new(Socket::default()), Heard::default());
    let stream = stream(&socket, &heard);
    stream.start().await.unwrap();
    socket.service_says(WORDS).await;
    let (rest, ()) = tokio::join!(stream.finish(), async {
        // The service answers the end of the audio, and closes.
        tokio::time::sleep(Duration::from_millis(100)).await;
        socket.service_says(r#"{"tokens":[],"finished":true}"#).await;
        socket.service_closes().await;
    });
    assert_eq!(rest.iter().map(|segment| segment.text.as_str()).collect::<Vec<_>>(), ["Hello there"]);
    assert!(errors(&heard).is_empty());

    // The stream in use changes hands through its slot.
    let slot = MeetingStreamSlot::default();
    assert!(slot.current().is_none());
    slot.push(Bytes::from(vec![0; 10]));
    assert!(slot.replace(Some(stream.clone())).is_none());
    assert!(Arc::ptr_eq(&slot.replace(None).unwrap(), &stream) && slot.current().is_none());
}

#[test]
fn the_wait_before_connecting_again_grows_unless_the_stream_held() {
    let mut wait = MeetingReconnectWait::default();
    // A stream that held for the meeting so far is replaced at once; failed tries wait longer and longer.
    assert_eq!(wait.next(Some(4_000.0)), 0);
    assert_eq!((0..7).map(|_| wait.next(None)).collect::<Vec<_>>(), [1, 2, 4, 8, 16, 30, 30]);
    // A service that takes the connection and gives the stream up at once does not start the waits again.
    assert_eq!(wait.next(Some(2.0)), 30);
    // After a stream that held, the next loss is answered at once again.
    assert_eq!(wait.next(Some(600.0)), 0);
    assert_eq!(wait.next(Some(0.5)), 1);
}

#[tokio::test]
async fn a_stream_the_service_refuses_is_known_as_lost_even_when_nobody_listens() {
    let (socket, heard) = (Arc::new(Socket::default()), Heard::default());
    let refused = stream(&socket, &heard);
    refused.start().await.unwrap();
    assert!(!refused.is_lost());
    socket.service_says(r#"{"error_code":401,"error_message":"Invalid API key."}"#).await;
    socket.service_closes().await;
    assert!(refused.is_lost());
    assert_eq!(errors(&heard), ["Invalid API key."]);
    // An ending asked for is not a loss.
    let other = Arc::new(Socket::default());
    let asked = stream(&other, &Heard::default());
    asked.start().await.unwrap();
    tokio::join!(asked.finish(), async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        other.service_closes().await;
    });
    assert!(!asked.is_lost());
}
