//! Port of Sources/UntypeCore/GoogleTranscriber.swift
//!
//! `GoogleTranscriber::SAMPLE_RATE` is there without the `stt` feature,
//! because `ConfigResolver` reads it; the rest is in `live`.

#[cfg(feature = "stt")]
pub use live::{GoogleTranscriber, GoogleTranscriberOptions, NowHandler, SocketFactory};

#[cfg(not(feature = "stt"))]
pub struct GoogleTranscriber;

impl GoogleTranscriber {
    /// The audio format the live transcription model takes: 16 kHz PCM16 mono.
    pub const SAMPLE_RATE: i64 = 16_000;
}

#[cfg(feature = "stt")]
mod live {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, MutexGuard, Weak};
    use std::time::Duration;

    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD as BASE64;
    use bytes::Bytes;
    use jiff::Timestamp;
    use serde_json::{Map, Value, json};
    use tokio::sync::oneshot;

    use crate::resolved_config::ResolvedConfig;
    use crate::soniox_transcriber::{
        RealtimeWebSocketClient, RealtimeWebSocketCloseError, RealtimeWebSocketHandlers, RealtimeWebSocketRequest,
        URLSessionRealtimeWebSocketClient, lock,
    };
    use crate::swift_compat::{self, CancellationError};
    use crate::swift_json;
    use crate::transcription_session_types::{RuntimeTranscriber, TranscriberEventHandlers};
    use crate::untype_error::UntypeError;

    #[derive(Clone, Debug, PartialEq)]
    pub struct GoogleTranscriberOptions {
        pub api_key: String,
        pub model: String,
        pub endpoint: String,
        pub languages: Vec<String>,
        pub sample_rate: i64,
        pub enable_endpoint_detection: bool,
        pub verbose: bool,
        pub commit_drain_nanoseconds: u64,
        /// How long the server may take to accept the session setup.
        pub setup_timeout_nanoseconds: u64,
        /// A connection this old is replaced at the next quiet moment.
        pub rotate_when_quiet_after_seconds: f64,
        /// A connection this old is replaced even in the middle of speech.
        pub rotate_always_after_seconds: f64,
    }

    impl GoogleTranscriberOptions {
        /// The Swift initializer with its defaulted parameters left out
        /// (`verbose: false`, `commitDrainNanoseconds: 250_000_000`,
        /// `setupTimeoutNanoseconds: 10_000_000_000`,
        /// `rotateWhenQuietAfterSeconds: 420`,
        /// `rotateAlwaysAfterSeconds: 560`); set them with the `with_…`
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
                verbose: false,
                commit_drain_nanoseconds: 250_000_000,
                setup_timeout_nanoseconds: 10_000_000_000,
                rotate_when_quiet_after_seconds: 420.0,
                rotate_always_after_seconds: 560.0,
            }
        }

        /// Swift `init(config:)`.
        pub fn from_config(config: &ResolvedConfig) -> Self {
            Self::new(
                config.api_key.clone(),
                config.model.clone(),
                config.endpoint.clone(),
                config.languages.clone(),
                config.sample_rate,
                config.enable_endpoint_detection,
            )
            .with_verbose(config.verbose)
        }

        pub fn with_verbose(mut self, verbose: bool) -> Self {
            self.verbose = verbose;
            self
        }

        pub fn with_commit_drain_nanoseconds(mut self, commit_drain_nanoseconds: u64) -> Self {
            self.commit_drain_nanoseconds = commit_drain_nanoseconds;
            self
        }

        pub fn with_setup_timeout_nanoseconds(mut self, setup_timeout_nanoseconds: u64) -> Self {
            self.setup_timeout_nanoseconds = setup_timeout_nanoseconds;
            self
        }

        pub fn with_rotate_when_quiet_after_seconds(mut self, seconds: f64) -> Self {
            self.rotate_when_quiet_after_seconds = seconds;
            self
        }

        pub fn with_rotate_always_after_seconds(mut self, seconds: f64) -> Self {
            self.rotate_always_after_seconds = seconds;
            self
        }
    }

    /// Swift `() -> RealtimeWebSocketClient`.
    pub type SocketFactory = Arc<dyn Fn() -> Arc<dyn RealtimeWebSocketClient> + Send + Sync>;

    /// Swift `@Sendable () -> Date`.
    pub type NowHandler = Arc<dyn Fn() -> Timestamp + Send + Sync>;

    /// Realtime transcription with Google's live transcription model
    /// (`gemini-3.5-transcribe-live`) over the Gemini Live API.
    ///
    /// The Live API limits a session to 10 minutes and closes one that receives
    /// no audio for about a minute, while untype keeps its push-to-talk session
    /// warm for hours. So this transcriber replaces its connection on its own
    /// before the limit: at a quiet moment when it can (no speech since the last
    /// finished sentence), otherwise shortly before the server would cut it. The
    /// new connection is opened first and audio moves to it only once it is
    /// ready, so nothing is lost at a quiet moment.
    ///
    /// With endpoint detection on, the server detects the end of speech and
    /// `commit()` (push-to-talk release) ends the audio stream so the sentence is
    /// finalized at once. With endpoint detection off, speech is marked
    /// explicitly: it starts with the first audio that is not silence and ends at
    /// `commit()`.
    pub struct GoogleTranscriber {
        inner: Arc<GoogleTranscriberInner>,
    }

    /// The transcriber itself. Socket handlers and background tasks hold it
    /// weakly, as Swift's `[weak self]` closures do.
    struct GoogleTranscriberInner {
        options: GoogleTranscriberOptions,
        make_socket: SocketFactory,
        now: NowHandler,
        /// Never held while a handler runs or a frame is sent.
        state: Mutex<GoogleState>,
    }

    type SetupResult = Result<(), UntypeError>;

    struct GoogleState {
        handlers: Option<TranscriberEventHandlers>,
        started: bool,
        shutting_down: bool,
        /// The connection audio goes to, and its number: events of an older
        /// connection are recognised by theirs.
        socket: Option<Arc<dyn RealtimeWebSocketClient>>,
        generation: i64,
        connected_at: Timestamp,
        /// Waiters for `setupComplete`, by connection number. A waiter that is
        /// dropped was cancelled.
        setup_waiters: HashMap<i64, oneshot::Sender<SetupResult>>,
        setup_results: HashMap<i64, SetupResult>,
        rotating: bool,
        /// Speech was sent that no finished sentence has answered yet.
        speech_pending: bool,
        /// Endpoint detection off: an explicit activity is open.
        activity_open: bool,
        generation_counter: i64,
    }

    struct Connection {
        socket: Arc<dyn RealtimeWebSocketClient>,
        generation: i64,
    }

    const AUDIO_STREAM_END_FRAME: &str = r#"{"realtimeInput":{"audioStreamEnd":true}}"#;
    const ACTIVITY_START_FRAME: &str = r#"{"realtimeInput":{"activityStart":{}}}"#;
    const ACTIVITY_END_FRAME: &str = r#"{"realtimeInput":{"activityEnd":{}}}"#;

    impl GoogleTranscriber {
        /// Swift `init(options:makeSocket:)`, on the system clock.
        pub fn new(options: GoogleTranscriberOptions, make_socket: SocketFactory) -> Self {
            Self::new_with_now(options, make_socket, Arc::new(Timestamp::now))
        }

        /// Swift `init(options:makeSocket:now:)`.
        pub fn new_with_now(options: GoogleTranscriberOptions, make_socket: SocketFactory, now: NowHandler) -> Self {
            let state = GoogleState {
                handlers: None,
                started: false,
                shutting_down: false,
                socket: None,
                generation: 0,
                connected_at: Timestamp::MIN,
                setup_waiters: HashMap::new(),
                setup_results: HashMap::new(),
                rotating: false,
                speech_pending: false,
                activity_open: false,
                generation_counter: 0,
            };
            Self { inner: Arc::new(GoogleTranscriberInner { options, make_socket, now, state: Mutex::new(state) }) }
        }

        /// Swift `convenience init(options:) throws`.
        pub fn with_options(options: GoogleTranscriberOptions) -> Result<Self, UntypeError> {
            let request = Self::request(&options)?;
            Ok(Self::new(
                options,
                Arc::new(move || Arc::new(URLSessionRealtimeWebSocketClient::new(request.clone()))),
            ))
        }

        /// The key travels in a header, not in the URL, so it stays out of logs
        /// that record request URLs.
        pub fn request(options: &GoogleTranscriberOptions) -> Result<RealtimeWebSocketRequest, UntypeError> {
            let url = swift_compat::url_string(&options.endpoint)
                .filter(|url| url.starts_with("wss://") || url.starts_with("ws://"))
                .ok_or_else(|| {
                    UntypeError::invalid_configuration(format!(
                        "Google speech endpoint must be a ws:// or wss:// URL. Got: '{}'.",
                        options.endpoint
                    ))
                })?;
            if options.sample_rate != Self::SAMPLE_RATE {
                return Err(UntypeError::invalid_configuration(format!(
                    "Google speech-to-text takes {} Hz audio. Got: {}.",
                    Self::SAMPLE_RATE,
                    options.sample_rate
                )));
            }
            let mut request = RealtimeWebSocketRequest::new(url);
            request.set_value(options.api_key.clone(), "x-goog-api-key");
            Ok(request)
        }

        /// For tests: a frame of the current connection.
        pub async fn handle_text_frame(&self, text: &str) {
            let generation = self.inner.state().generation;
            self.inner.handle_text_frame(text, generation).await;
        }

        #[doc(hidden)]
        pub fn setup_frame(&self) -> String {
            self.inner.setup_frame()
        }

        #[doc(hidden)]
        pub fn classify(message: &str) -> UntypeError {
            classify(message)
        }
    }

    #[async_trait::async_trait]
    impl RuntimeTranscriber for GoogleTranscriber {
        fn set_handlers(&self, handlers: TranscriberEventHandlers) {
            self.inner.state().handlers = Some(handlers);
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

    impl GoogleTranscriberInner {
        fn state(&self) -> MutexGuard<'_, GoogleState> {
            lock(&self.state)
        }

        async fn start(self: &Arc<Self>) -> anyhow::Result<()> {
            if std::mem::replace(&mut self.state().started, true) {
                return Err(
                    UntypeError::google_speech_protocol("GoogleTranscriber.start() called more than once.").into()
                );
            }
            let connection = self.open_connection().await?;
            let mut state = self.state();
            state.socket = Some(connection.socket);
            state.generation = connection.generation;
            state.connected_at = (self.now)();
            Ok(())
        }

        async fn push_audio(self: &Arc<Self>, pcm: Bytes) -> anyhow::Result<()> {
            if pcm.is_empty() {
                return Ok(());
            }
            let silent = pcm.iter().all(|byte| *byte == 0);
            let (socket, open_activity, rotate) = {
                let mut state = self.state();
                let Some(socket) = state.socket.clone().filter(|_| !state.shutting_down) else {
                    return Ok(());
                };
                let mut open_activity = false;
                if !silent {
                    state.speech_pending = true;
                    if !self.options.enable_endpoint_detection && !state.activity_open {
                        state.activity_open = true;
                        open_activity = true;
                    }
                }
                let age = (self.now)().duration_since(state.connected_at).as_secs_f64();
                let quiet = silent && !state.speech_pending;
                let due = age >= self.options.rotate_always_after_seconds
                    || (quiet && age >= self.options.rotate_when_quiet_after_seconds);
                let rotate = due && !state.rotating;
                if rotate {
                    state.rotating = true;
                }
                (socket, open_activity, rotate)
            };
            if rotate {
                self.spawn_rotation();
            }
            let sent = async {
                if open_activity {
                    socket.send_text(ACTIVITY_START_FRAME).await?;
                }
                socket.send_text(&self.audio_frame(&pcm)).await
            };
            sent.await.map_err(|error| map_error(error, "audio send").into())
        }

        async fn commit(&self) -> anyhow::Result<()> {
            let (socket, frame) = {
                let mut state = self.state();
                let Some(socket) = state.socket.clone() else {
                    return Ok(());
                };
                // What was spoken is being finished now: the connection counts
                // as quiet again even when no sentence comes back.
                state.speech_pending = false;
                if self.options.enable_endpoint_detection {
                    (socket, AUDIO_STREAM_END_FRAME)
                } else {
                    if !state.activity_open {
                        return Ok(());
                    }
                    state.activity_open = false;
                    (socket, ACTIVITY_END_FRAME)
                }
            };
            socket.send_text(frame).await.map_err(|error| map_error(error, "commit"))?;
            if self.options.commit_drain_nanoseconds > 0 {
                tokio::time::sleep(Duration::from_nanos(self.options.commit_drain_nanoseconds)).await;
            }
            Ok(())
        }

        async fn stop(&self) -> anyhow::Result<()> {
            if std::mem::replace(&mut self.state().shutting_down, true) {
                return Ok(());
            }
            // The final commit is best-effort during shutdown.
            let _ = self.commit().await;
            let current = {
                let mut state = self.state();
                // Waiters that are dropped end with a CancellationError.
                state.setup_waiters.clear();
                state.socket.take()
            };
            if let Some(current) = current {
                current.close();
            }
            Ok(())
        }

        // MARK: Connections

        /// Opens a connection and returns once the server accepted its setup.
        async fn open_connection(self: &Arc<Self>) -> Result<Connection, UntypeError> {
            let socket = (self.make_socket)();
            let number = {
                let mut state = self.state();
                state.generation_counter += 1;
                state.generation_counter
            };
            let weak: Weak<Self> = Arc::downgrade(self);
            let (for_text, for_error, for_closed) = (weak.clone(), weak.clone(), weak);
            socket.set_handlers(RealtimeWebSocketHandlers::new(
                Arc::new(move |text| {
                    let this = for_text.upgrade();
                    Box::pin(async move {
                        if let Some(this) = this {
                            this.handle_text_frame(&text, number).await;
                        }
                    })
                }),
                Arc::new(move |error| {
                    let this = for_error.upgrade();
                    Box::pin(async move {
                        if let Some(this) = this {
                            this.handle_socket_error(error, number).await;
                        }
                    })
                }),
                Arc::new(move || {
                    let this = for_closed.upgrade();
                    Box::pin(async move {
                        if let Some(this) = this {
                            this.handle_socket_closed(number).await;
                        }
                    })
                }),
            ));
            let opened = async {
                socket.connect().await?;
                socket.send_text(&self.setup_frame()).await?;
                self.wait_for_setup(number).await
            };
            if let Err(error) = opened.await {
                socket.close();
                return Err(map_error(error, "connection"));
            }
            Ok(Connection { socket, generation: number })
        }

        async fn wait_for_setup(&self, number: i64) -> anyhow::Result<()> {
            let timeout = self.options.setup_timeout_nanoseconds;
            let waiting = {
                let mut state = self.state();
                if let Some(result) = state.setup_results.remove(&number) {
                    return Ok(result?);
                }
                let (waiter, waiting) = oneshot::channel();
                state.setup_waiters.insert(number, waiter);
                waiting
            };
            match tokio::time::timeout(Duration::from_nanos(timeout), waiting).await {
                Ok(Ok(result)) => Ok(result?),
                Ok(Err(_)) => Err(CancellationError.into()),
                Err(_) => {
                    self.state().setup_waiters.remove(&number);
                    Err(UntypeError::google_speech_network(format!(
                        "Google speech-to-text did not accept the session within {} s.",
                        timeout / 1_000_000_000
                    ))
                    .into())
                }
            }
        }

        fn finish_setup(&self, number: i64, result: SetupResult) {
            let mut state = self.state();
            if let Some(waiter) = state.setup_waiters.remove(&number) {
                let _ = waiter.send(result);
                return;
            }
            state.setup_results.entry(number).or_insert(result);
        }

        fn spawn_rotation(self: &Arc<Self>) {
            let weak = Arc::downgrade(self);
            tokio::spawn(async move {
                if let Some(this) = weak.upgrade() {
                    this.rotate_connection().await;
                    this.state().rotating = false;
                }
            });
        }

        /// Replaces the connection: the new one is opened first, audio moves to
        /// it once it is ready, and the old one stays open a moment longer so a
        /// sentence it was finishing still arrives.
        async fn rotate_connection(self: &Arc<Self>) {
            // When it cannot be opened the old connection still works; the
            // server ends it at its limit and the session is restarted then.
            let Ok(connection) = self.open_connection().await else {
                return;
            };
            let previous = {
                let mut state = self.state();
                if state.shutting_down {
                    None
                } else {
                    let previous = state.socket.replace(connection.socket.clone());
                    state.generation = connection.generation;
                    state.connected_at = (self.now)();
                    Some((previous, state.activity_open))
                }
            };
            let Some((previous, activity_was_open)) = previous else {
                connection.socket.close();
                return;
            };
            // Speech in progress carries over: it ends on the old connection and
            // goes on, on the new one.
            if activity_was_open {
                let _ = connection.socket.send_text(ACTIVITY_START_FRAME).await;
                if let Some(previous) = &previous {
                    let _ = previous.send_text(ACTIVITY_END_FRAME).await;
                }
            } else if self.options.enable_endpoint_detection
                && let Some(previous) = &previous
            {
                let _ = previous.send_text(AUDIO_STREAM_END_FRAME).await;
            }
            tokio::time::sleep(Duration::from_nanos(1_500_000_000)).await;
            if let Some(previous) = previous {
                previous.close();
            }
        }

        // MARK: Frames

        fn setup_frame(&self) -> String {
            let options = &self.options;
            let mut transcription = Map::new();
            if !(options.languages.len() == 1 && options.languages[0] == "auto") {
                transcription.insert("languageCodes".to_string(), json!(options.languages));
            }
            let model = if swift_compat::has_prefix(&options.model, "models/") {
                options.model.clone()
            } else {
                format!("models/{}", options.model)
            };
            let mut setup = json!({
                "model": model,
                "generationConfig": {"responseModalities": ["TEXT"]},
                "inputAudioTranscription": transcription,
            });
            if !options.enable_endpoint_detection {
                setup["realtimeInputConfig"] = json!({"automaticActivityDetection": {"disabled": true}});
            }
            encode(&json!({"setup": setup}))
        }

        fn audio_frame(&self, pcm: &[u8]) -> String {
            encode(&json!({
                "realtimeInput": {
                    "audio": {
                        "data": BASE64.encode(pcm),
                        "mimeType": format!("audio/pcm;rate={}", self.options.sample_rate),
                    }
                }
            }))
        }

        // MARK: Server events

        async fn handle_text_frame(self: &Arc<Self>, text: &str, number: i64) {
            if swift_compat::trim_whitespaces_and_newlines(text).is_empty() {
                return;
            }
            let Some(Value::Object(object)) = swift_compat::json_object(text.as_bytes()) else {
                self.dispatch_error(
                    UntypeError::google_speech_protocol(
                        "Google speech-to-text returned a message that is not a JSON object.",
                    ),
                    number,
                )
                .await;
                return;
            };
            if object.contains_key("setupComplete") {
                self.finish_setup(number, Ok(()));
                return;
            }
            if let Some(Value::Object(error)) = object.get("error") {
                let message = error.get("message").and_then(Value::as_str).unwrap_or("unknown error");
                self.dispatch_error(classify(message), number).await;
                return;
            }
            if object.contains_key("goAway") {
                // The server is about to end this connection: replace it now.
                let rotate = {
                    let mut state = self.state();
                    let rotate = number == state.generation && !state.rotating && !state.shutting_down;
                    if rotate {
                        state.rotating = true;
                    }
                    rotate
                };
                if rotate {
                    self.spawn_rotation();
                }
                return;
            }
            let Some(Value::Object(content)) = object.get("serverContent") else {
                return;
            };
            let transcription =
                |key: &str| content.get(key).and_then(Value::as_object)?.get("text").and_then(Value::as_str);
            // Sentences are taken from an older connection too: after a
            // replacement it may still be finishing one.
            if let Some(interim) = transcription("interimInputTranscription").filter(|text| !text.is_empty()) {
                let handlers = self.state().handlers.clone();
                if let Some(handlers) = handlers {
                    (handlers.partial)(interim.to_string());
                }
            }
            if let Some(finished) = transcription("inputTranscription") {
                let final_text = swift_compat::trim_whitespaces_and_newlines(finished);
                let handlers = {
                    let mut state = self.state();
                    state.speech_pending = false;
                    state.handlers.clone()
                };
                if !final_text.is_empty()
                    && let Some(handlers) = handlers
                {
                    (handlers.r#final)(final_text.to_string()).await;
                }
            }
        }

        async fn handle_socket_error(&self, error: anyhow::Error, number: i64) {
            let mapped = map_error(error, "stream");
            self.finish_setup(number, Err(mapped.clone()));
            self.dispatch_error(mapped, number).await;
        }

        async fn handle_socket_closed(&self, number: i64) {
            let mapped = UntypeError::google_speech_network("Google speech-to-text closed the stream.");
            self.finish_setup(number, Err(mapped.clone()));
            self.dispatch_error(mapped, number).await;
        }

        /// Reports an error of the connection in use; one of a connection that
        /// was replaced, or is still being set up, concerns nobody else.
        async fn dispatch_error(&self, error: UntypeError, number: i64) {
            let handlers = {
                let mut state = self.state();
                if number != state.generation || state.socket.is_none() || state.shutting_down {
                    return;
                }
                // PORT-NOTE: as in Swift the socket is let go, not closed.
                state.socket = None;
                state.handlers.clone()
            };
            if let Some(handlers) = handlers {
                (handlers.error)(error.into()).await;
            }
        }
    }

    fn encode(object: &Value) -> String {
        swift_json::serialize(object, swift_json::Options::SORTED_KEYS_WITHOUT_ESCAPING_SLASHES)
    }

    fn map_error(error: anyhow::Error, phase: &str) -> UntypeError {
        let error = match error.downcast::<UntypeError>() {
            Ok(error) => return error,
            Err(error) => error,
        };
        if let Some(close) = error.downcast_ref::<RealtimeWebSocketCloseError>() {
            return classify(&close.reason);
        }
        UntypeError::google_speech_network(format!(
            "Google speech-to-text {phase} failed: {}",
            swift_compat::localized_description(&error)
        ))
    }

    /// A wrong key and a wrong model need the user, so they are not retried.
    fn classify(message: &str) -> UntypeError {
        let lower = swift_compat::lowercased(message);
        let has = |needles: &[&str]| needles.iter().any(|needle| swift_compat::contains(&lower, needle));
        if has(&["api key", "permission", "unauthenticated", "unauthorized", "forbidden"]) {
            return UntypeError::google_speech_auth(format!("Google speech-to-text authentication failed: {message}"));
        }
        if has(&["is not found", "not supported", "invalid argument"]) {
            return UntypeError::invalid_configuration(format!(
                "Google speech-to-text refused the session: {message}"
            ));
        }
        UntypeError::google_speech_network(format!("Google speech-to-text closed the stream: {message}"))
    }
}
