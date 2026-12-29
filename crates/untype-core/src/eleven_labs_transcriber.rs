//! Port of Sources/UntypeCore/ElevenLabsTranscriber.swift

use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use bytes::Bytes;
use serde_json::{Map, Value, json};

use crate::resolved_config::ResolvedConfig;
use crate::soniox_transcriber::{
    RealtimeWebSocketClient, RealtimeWebSocketHandlers, RealtimeWebSocketRequest, URLSessionRealtimeWebSocketClient,
    lock,
};
use crate::swift_compat::{self, URLQueryItem};
use crate::swift_json;
use crate::transcription_session_types::{RuntimeTranscriber, TranscriberEventHandlers};
use crate::untype_error::UntypeError;

#[derive(Clone, Debug, PartialEq)]
pub struct ElevenLabsTranscriberOptions {
    pub api_key: String,
    pub model: String,
    pub endpoint: String,
    pub languages: Vec<String>,
    pub sample_rate: i64,
    pub enable_endpoint_detection: bool,
    pub previous_text: Option<String>,
    pub keyterms: Vec<String>,
    pub verbose: bool,
    pub commit_drain_nanoseconds: u64,
}

impl ElevenLabsTranscriberOptions {
    /// The Swift initializer with its defaulted parameters left out
    /// (`previousText: nil`, `keyterms: []`, `verbose: false`,
    /// `commitDrainNanoseconds: 250_000_000`); set them with the `with_…`
    /// functions.
    pub fn new(
        api_key: impl Into<String>,
        model: impl Into<String>,
        endpoint: impl Into<String>,
        languages: Vec<String>,
        sample_rate: i64,
        enable_endpoint_detection: bool,
    ) -> Self {
        Self {
            api_key: api_key.into(),
            model: model.into(),
            endpoint: endpoint.into(),
            languages,
            sample_rate,
            enable_endpoint_detection,
            previous_text: None,
            keyterms: Vec::new(),
            verbose: false,
            commit_drain_nanoseconds: 250_000_000,
        }
    }

    pub fn with_previous_text(mut self, previous_text: Option<String>) -> Self {
        self.previous_text = previous_text;
        self
    }

    pub fn with_keyterms(mut self, keyterms: Vec<String>) -> Self {
        self.keyterms = keyterms;
        self
    }

    pub fn with_verbose(mut self, verbose: bool) -> Self {
        self.verbose = verbose;
        self
    }

    pub fn with_commit_drain_nanoseconds(mut self, commit_drain_nanoseconds: u64) -> Self {
        self.commit_drain_nanoseconds = commit_drain_nanoseconds;
        self
    }

    /// ElevenLabs takes up to 50 keyterms of up to 20 characters each.
    pub const MAX_KEYTERMS: usize = 50;
    pub const MAX_KEYTERM_LENGTH: usize = 20;

    /// The keyterms of the prompt file, then the user's dictionary words
    /// that ElevenLabs can take, up to its limit.
    ///
    /// Swift `keyterms(file:dictionary:)`.
    pub fn keyterms(file: &[String], dictionary: &[String]) -> Vec<String> {
        let mut result = file.to_vec();
        for term in dictionary {
            if swift_compat::count(term) > Self::MAX_KEYTERM_LENGTH
                || result.iter().any(|known| swift_compat::strings_equal(known, term))
            {
                continue;
            }
            if result.len() >= Self::MAX_KEYTERMS {
                break;
            }
            result.push(term.clone());
        }
        result
    }

    /// Swift `init(config:dictionaryTerms:)`; pass `&[]` for the default.
    pub fn from_config(config: &ResolvedConfig, dictionary_terms: &[String]) -> Self {
        Self::new(
            config.api_key.clone(),
            config.model.clone(),
            config.endpoint.clone(),
            config.languages.clone(),
            config.sample_rate,
            config.enable_endpoint_detection,
        )
        .with_previous_text(config.prompts.eleven_labs_previous_text.clone())
        .with_keyterms(Self::keyterms(&config.prompts.eleven_labs_keyterms, dictionary_terms))
        .with_verbose(config.verbose)
    }
}

pub struct ElevenLabsTranscriber {
    inner: Arc<ElevenLabsTranscriberInner>,
}

/// The transcriber itself. The socket's handlers hold it weakly, as
/// Swift's `[weak self]` closures do.
struct ElevenLabsTranscriberInner {
    options: ElevenLabsTranscriberOptions,
    socket: Arc<dyn RealtimeWebSocketClient>,
    /// Never held while a handler runs or a frame is sent.
    state: Mutex<ElevenLabsState>,
}

#[derive(Default)]
struct ElevenLabsState {
    handlers: Option<TranscriberEventHandlers>,
    connected: bool,
    started: bool,
    shutting_down: bool,
    sent_first_audio_chunk: bool,
}

impl ElevenLabsTranscriber {
    /// Swift `init(options:socket:)`.
    pub fn new(options: ElevenLabsTranscriberOptions, socket: Arc<dyn RealtimeWebSocketClient>) -> Self {
        Self { inner: Arc::new(ElevenLabsTranscriberInner { options, socket, state: Mutex::default() }) }
    }

    /// Swift `convenience init(options:) throws`.
    pub fn with_options(options: ElevenLabsTranscriberOptions) -> Result<Self, UntypeError> {
        let request = Self::request(&options)?;
        Ok(Self::new(options, Arc::new(URLSessionRealtimeWebSocketClient::new(request))))
    }

    /// PORT-NOTE: Swift has a second error for components that do not make a
    /// URL ("could not be converted to a WebSocket URL"); what gets past the
    /// first check always makes one, there and here.
    pub fn request(options: &ElevenLabsTranscriberOptions) -> Result<RealtimeWebSocketRequest, UntypeError> {
        let endpoint = swift_compat::url_string(&options.endpoint)
            .filter(|url| url.starts_with("wss://") || url.starts_with("ws://"))
            .ok_or_else(|| {
                UntypeError::invalid_configuration(format!(
                    "ElevenLabs endpoint must be a ws:// or wss:// URL. Got: '{}'.",
                    options.endpoint
                ))
            })?;

        let url = swift_compat::url_replacing_query_items(&endpoint, |query_items| {
            let replacement_items = [
                URLQueryItem::new("model_id", options.model.clone()),
                URLQueryItem::new("audio_format", format!("pcm_{}", options.sample_rate)),
                URLQueryItem::new("sample_rate", options.sample_rate.to_string()),
                URLQueryItem::new("commit_strategy", if options.enable_endpoint_detection { "vad" } else { "manual" }),
                URLQueryItem::new("include_timestamps", "false"),
            ];
            query_items.retain(|item| {
                item.name != "language_code" && !replacement_items.iter().any(|replacement| replacement.name == item.name)
            });
            query_items.extend(replacement_items);
            let is_auto = options.languages.len() == 1 && options.languages[0] == "auto";
            if !is_auto && let Some(language_code) = options.languages.first() {
                query_items.push(URLQueryItem::new("language_code", language_code.clone()));
            }
            for keyterm in &options.keyterms {
                query_items.push(URLQueryItem::new("keyterms", keyterm.clone()));
            }
        });

        let mut request = RealtimeWebSocketRequest::new(url);
        request.set_value(options.api_key.clone(), "xi-api-key");
        Ok(request)
    }

    pub async fn handle_text_frame(&self, text: &str) {
        self.inner.handle_text_frame(text).await;
    }
}

#[async_trait::async_trait]
impl RuntimeTranscriber for ElevenLabsTranscriber {
    fn set_handlers(&self, handlers: TranscriberEventHandlers) {
        lock(&self.inner.state).handlers = Some(handlers);
    }

    async fn start(&self) -> anyhow::Result<()> {
        self.inner.start().await
    }

    async fn push_audio(&self, pcm: Bytes) -> anyhow::Result<()> {
        self.inner.push_audio(pcm).await
    }

    async fn commit(&self) -> anyhow::Result<()> {
        self.inner.commit().await
    }

    async fn stop(&self) -> anyhow::Result<()> {
        self.inner.stop().await
    }
}

impl ElevenLabsTranscriberInner {
    fn state(&self) -> MutexGuard<'_, ElevenLabsState> {
        lock(&self.state)
    }

    async fn start(self: &Arc<Self>) -> anyhow::Result<()> {
        if std::mem::replace(&mut self.state().started, true) {
            return Err(
                UntypeError::eleven_labs_protocol("ElevenLabsTranscriber.start() called more than once.").into()
            );
        }
        let weak: Weak<Self> = Arc::downgrade(self);
        let (for_text, for_error, for_closed) = (weak.clone(), weak.clone(), weak);
        self.socket.set_handlers(RealtimeWebSocketHandlers::new(
            Arc::new(move |text| {
                let this = for_text.upgrade();
                Box::pin(async move {
                    if let Some(this) = this {
                        this.handle_text_frame(&text).await;
                    }
                })
            }),
            Arc::new(move |error| {
                let this = for_error.upgrade();
                Box::pin(async move {
                    if let Some(this) = this {
                        this.handle_socket_error(error).await;
                    }
                })
            }),
            Arc::new(move || {
                let this = for_closed.upgrade();
                Box::pin(async move {
                    if let Some(this) = this {
                        this.state().connected = false;
                    }
                })
            }),
        ));

        self.socket.connect().await.map_err(map_eleven_labs_connection_error)?;
        self.state().connected = true;
        Ok(())
    }

    async fn push_audio(&self, pcm: Bytes) -> anyhow::Result<()> {
        let include_previous_text = {
            let state = self.state();
            if !state.connected || state.shutting_down {
                return Ok(());
            }
            !state.sent_first_audio_chunk && !pcm.is_empty()
        };
        self.socket
            .send_text(&self.input_audio_chunk(&pcm, None, include_previous_text))
            .await
            .map_err(map_eleven_labs_connection_error)?;
        if !pcm.is_empty() {
            self.state().sent_first_audio_chunk = true;
        }
        Ok(())
    }

    async fn commit(&self) -> anyhow::Result<()> {
        if !self.state().connected {
            return Ok(());
        }
        self.socket
            .send_text(&self.input_audio_chunk(&[], Some(true), false))
            .await
            .map_err(map_eleven_labs_connection_error)?;
        if self.options.commit_drain_nanoseconds > 0 {
            tokio::time::sleep(Duration::from_nanos(self.options.commit_drain_nanoseconds)).await;
        }
        Ok(())
    }

    async fn stop(&self) -> anyhow::Result<()> {
        if std::mem::replace(&mut self.state().shutting_down, true) {
            return Ok(());
        }
        if !self.state().connected {
            self.socket.close();
            return Ok(());
        }
        // Final commit is best-effort during shutdown.
        let _ = self.commit().await;
        self.socket.close();
        self.state().connected = false;
        Ok(())
    }

    async fn handle_text_frame(&self, text: &str) {
        if swift_compat::trim_whitespaces_and_newlines(text).is_empty() {
            return;
        }

        let object = match swift_compat::json_object(text.as_bytes()) {
            Some(Value::Object(object)) => object,
            Some(_) => {
                self.dispatch_error(UntypeError::eleven_labs_protocol("Unexpected ElevenLabs message shape.")).await;
                return;
            }
            None => {
                self.dispatch_error(UntypeError::eleven_labs_protocol("ElevenLabs returned non-JSON message.")).await;
                return;
            }
        };

        if let Some(server_error) = server_error(&object) {
            self.dispatch_error(server_error).await;
            return;
        }

        let text = object.get("text").and_then(Value::as_str);
        let handlers = self.state().handlers.clone();
        match (message_type(&object), text, handlers) {
            (Some("partial_transcript"), Some(text), Some(handlers)) if !text.is_empty() => {
                (handlers.partial)(text.to_string());
            }
            (
                Some("committed_transcript" | "committed_transcript_with_timestamps"),
                Some(text),
                Some(handlers),
            ) => {
                let final_text = swift_compat::trim_whitespaces_and_newlines(text);
                if !final_text.is_empty() {
                    (handlers.r#final)(final_text.to_string()).await;
                }
            }
            _ => {}
        }
    }

    fn input_audio_chunk(&self, audio: &[u8], commit: Option<bool>, include_previous_text: bool) -> String {
        let mut object = json!({
            "message_type": "input_audio_chunk",
            "audio_base_64": BASE64.encode(audio),
            "sample_rate": self.options.sample_rate,
        });
        if let Some(commit) = commit {
            object["commit"] = json!(commit);
        }
        if include_previous_text && let Some(previous_text) = &self.options.previous_text {
            object["previous_text"] = json!(previous_text);
        }

        swift_json::serialize(&object, swift_json::Options::SORTED_KEYS_WITHOUT_ESCAPING_SLASHES)
    }

    async fn dispatch_error(&self, error: UntypeError) {
        let handlers = self.state().handlers.clone();
        if let Some(handlers) = handlers {
            (handlers.error)(error.into()).await;
        }
    }

    async fn handle_socket_error(&self, error: anyhow::Error) {
        self.dispatch_error(map_eleven_labs_connection_error(error)).await;
        self.state().connected = false;
    }
}

fn server_error(object: &Map<String, Value>) -> Option<UntypeError> {
    if message_type(object) != Some("error") {
        return None;
    }
    let string = |key: &str| object.get(key).and_then(Value::as_str);
    let r#type = string("error_type").or_else(|| string("error")).unwrap_or("error");
    let message = string("message").or_else(|| string("detail")).unwrap_or(r#type);
    let normalized = swift_compat::lowercased(&format!("{type} {message}", type = r#type));
    if is_eleven_labs_auth_like(&normalized) {
        return Some(UntypeError::eleven_labs_auth(format!("ElevenLabs authentication failed: {message}")));
    }
    Some(UntypeError::eleven_labs_protocol(format!("ElevenLabs {type}: {message}", type = r#type)))
}

fn message_type(object: &Map<String, Value>) -> Option<&str> {
    let string = |key: &str| object.get(key).and_then(Value::as_str);
    string("message_type").or_else(|| string("type"))
}

/// An `UntypeError` passes as it is, as in Swift's `catch let error as
/// UntypeError` before each call.
fn map_eleven_labs_connection_error(error: anyhow::Error) -> UntypeError {
    let error = match error.downcast::<UntypeError>() {
        Ok(error) => return error,
        Err(error) => error,
    };
    let message = swift_compat::localized_description(&error);
    if is_eleven_labs_auth_like(&swift_compat::lowercased(&message)) {
        return UntypeError::eleven_labs_auth(format!("ElevenLabs authentication failed: {message}"));
    }
    UntypeError::eleven_labs_network(format!("ElevenLabs WebSocket failed: {message}"))
}

fn is_eleven_labs_auth_like(text: &str) -> bool {
    ["401", "403", "auth", "unauthorized", "unauthorised", "forbidden", "api key"]
        .iter()
        .any(|needle| swift_compat::contains(text, needle))
}
