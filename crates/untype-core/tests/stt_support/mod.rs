//! Shared by the tests of the speech providers: the mock socket and a
//! recorder for what the transcriber reports.
#![allow(dead_code)]

use std::sync::{Arc, Mutex};

use bytes::Bytes;
use serde_json::Value;
use untype_core::soniox_transcriber::{RealtimeWebSocketClient, RealtimeWebSocketHandlers};
use untype_core::transcription_session_types::TranscriberEventHandlers;
use untype_core::untype_error::UntypeError;

/// An error that is not an `UntypeError`, as Swift's `TestSonioxSocketError`.
#[derive(Debug, thiserror::Error)]
#[error("test socket error")]
pub struct TestSocketError;

#[derive(Default)]
pub struct MockRealtimeWebSocket {
    pub handlers: Mutex<RealtimeWebSocketHandlers>,
    pub connected: Mutex<bool>,
    pub fails_to_connect: Mutex<bool>,
    pub texts: Mutex<Vec<String>>,
    pub binaries: Mutex<Vec<Bytes>>,
    pub closes: Mutex<usize>,
}

impl MockRealtimeWebSocket {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn sent_texts(&self) -> Vec<String> {
        self.texts.lock().unwrap().clone()
    }

    pub fn sent_binaries(&self) -> Vec<Bytes> {
        self.binaries.lock().unwrap().clone()
    }

    pub fn close_count(&self) -> usize {
        *self.closes.lock().unwrap()
    }

    pub fn current_handlers(&self) -> RealtimeWebSocketHandlers {
        self.handlers.lock().unwrap().clone()
    }
}

#[async_trait::async_trait]
impl RealtimeWebSocketClient for MockRealtimeWebSocket {
    fn set_handlers(&self, handlers: RealtimeWebSocketHandlers) {
        *self.handlers.lock().unwrap() = handlers;
    }

    async fn connect(&self) -> anyhow::Result<()> {
        if *self.fails_to_connect.lock().unwrap() {
            return Err(TestSocketError.into());
        }
        *self.connected.lock().unwrap() = true;
        Ok(())
    }

    async fn send_text(&self, text: &str) -> anyhow::Result<()> {
        self.texts.lock().unwrap().push(text.to_string());
        Ok(())
    }

    async fn send_binary(&self, data: Bytes) -> anyhow::Result<()> {
        self.binaries.lock().unwrap().push(data);
        Ok(())
    }

    fn close(&self) {
        *self.closes.lock().unwrap() += 1;
    }
}

/// Collects partials, finals and the errors that are `UntypeError`s.
#[derive(Clone, Default)]
pub struct Events {
    partials: Arc<Mutex<Vec<String>>>,
    finals: Arc<Mutex<Vec<String>>>,
    errors: Arc<Mutex<Vec<UntypeError>>>,
}

impl Events {
    pub fn handlers(&self) -> TranscriberEventHandlers {
        let (partials, finals, errors) = (self.partials.clone(), self.finals.clone(), self.errors.clone());
        TranscriberEventHandlers::new(
            Arc::new(move |text| partials.lock().unwrap().push(text)),
            Arc::new(move |text| {
                finals.lock().unwrap().push(text);
                Box::pin(async {})
            }),
            Arc::new(move |error| {
                if let Ok(error) = error.downcast::<UntypeError>() {
                    errors.lock().unwrap().push(error);
                }
                Box::pin(async {})
            }),
        )
    }

    pub fn partials(&self) -> Vec<String> {
        self.partials.lock().unwrap().clone()
    }

    pub fn finals(&self) -> Vec<String> {
        self.finals.lock().unwrap().clone()
    }

    pub fn errors(&self) -> Vec<UntypeError> {
        self.errors.lock().unwrap().clone()
    }
}

pub fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

pub fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

/// 16 kHz PCM16 of a constant amplitude (0...1) for `ms` milliseconds.
pub fn tone(amplitude: f64, ms: usize) -> Vec<u8> {
    (0..16 * ms)
        .flat_map(|index| {
            let sign = if index % 2 == 0 { 1.0 } else { -1.0 };
            ((sign * amplitude * 32767.0) as i16).to_le_bytes()
        })
        .collect()
}

pub fn is_untype_error<T>(result: anyhow::Result<T>) -> bool {
    result.err().is_some_and(|error| error.is::<UntypeError>())
}
