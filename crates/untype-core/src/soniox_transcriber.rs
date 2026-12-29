//! Port of Sources/UntypeCore/SonioxTranscriber.swift

use std::sync::{Arc, LazyLock, Mutex, MutexGuard, Weak};
use std::time::Duration;

use bytes::Bytes;
use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Map, Value, json};
use tokio::sync::{mpsc, oneshot, watch};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::handshake::client::generate_key;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, Role, WebSocketConfig};
use tokio_tungstenite::tungstenite::{Error as WebSocketError, Message};

use crate::resolved_config::ResolvedConfig;
use crate::swift_compat::{self, POSIXError, URLError};
use crate::swift_json;
use crate::transcription_session_types::{AsyncAction, AsyncHandler, RuntimeTranscriber, TranscriberEventHandlers};
use crate::untype_app_version::UntypeAppVersion;
use crate::untype_error::UntypeError;
use crate::voice_judge::{self, PhraseJudge, Piece, Verdict};
use crate::voice_filter::{
    SonioxVoiceFilterMode, StreamLevelMeter, UserSpeakerFilter, VoiceFilterEvent, VoiceFilterToken, VoiceSample,
};

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Swift's `catch let error as UntypeError { throw error } catch { throw … }`:
/// an `UntypeError` passes as it is, anything else becomes `map` of its
/// `localizedDescription`.
fn untype_error_or(error: anyhow::Error, map: impl FnOnce(String) -> UntypeError) -> anyhow::Error {
    if error.is::<UntypeError>() {
        return error;
    }
    map(swift_compat::localized_description(&error)).into()
}

#[derive(Clone)]
pub struct RealtimeWebSocketHandlers {
    pub text: AsyncHandler<String>,
    pub error: AsyncHandler<anyhow::Error>,
    pub closed: AsyncAction,
}

impl RealtimeWebSocketHandlers {
    pub fn new(text: AsyncHandler<String>, error: AsyncHandler<anyhow::Error>, closed: AsyncAction) -> Self {
        Self { text, error, closed }
    }
}

/// The Swift initializer with every argument left out: handlers that do
/// nothing.
impl Default for RealtimeWebSocketHandlers {
    fn default() -> Self {
        Self {
            text: Arc::new(|_| Box::pin(async {})),
            error: Arc::new(|_| Box::pin(async {})),
            closed: Arc::new(|| Box::pin(async {})),
        }
    }
}

/// The server closed the socket and gave a reason.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("The server closed the connection ({code}): {reason}")]
pub struct RealtimeWebSocketCloseError {
    pub code: i64,
    pub reason: String,
}

impl RealtimeWebSocketCloseError {
    pub fn new(code: i64, reason: impl Into<String>) -> Self {
        Self { code, reason: reason.into() }
    }
}

#[async_trait::async_trait]
pub trait RealtimeWebSocketClient: Send + Sync {
    fn set_handlers(&self, handlers: RealtimeWebSocketHandlers);
    async fn connect(&self) -> anyhow::Result<()>;
    async fn send_text(&self, text: &str) -> anyhow::Result<()>;
    async fn send_binary(&self, data: Bytes) -> anyhow::Result<()>;
    fn close(&self);
}

/// What the Swift code uses of `URLRequest` for a socket: the URL as
/// `absoluteString` gives it, and the headers that were set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RealtimeWebSocketRequest {
    pub url: String,
    pub headers: Vec<(String, String)>,
}

impl RealtimeWebSocketRequest {
    /// Swift `URLRequest(url:)`.
    pub fn new(url: impl Into<String>) -> Self {
        Self { url: url.into(), headers: Vec::new() }
    }

    /// Swift `setValue(_:forHTTPHeaderField:)`.
    pub fn set_value(&mut self, value: impl Into<String>, field: &str) {
        self.headers.retain(|(name, _)| !name.eq_ignore_ascii_case(field));
        self.headers.push((field.to_string(), value.into()));
    }

    /// Swift `value(forHTTPHeaderField:)`.
    pub fn value(&self, field: &str) -> Option<&str> {
        self.headers.iter().find(|(name, _)| name.eq_ignore_ascii_case(field)).map(|(_, value)| value.as_str())
    }
}

/// `URLRequest.timeoutInterval`: how long the opening may take. An open
/// socket has no idle limit (checked against URLSession: 130 s of silence).
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(60);
/// `URLSessionWebSocketTask.maximumMessageSize`: 1 MiB, for what is received.
const MAXIMUM_MESSAGE_SIZE: usize = 1 << 20;
/// How long a closed socket is kept to finish the closing handshake.
const CLOSING_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
/// URLSession sends a GET again, twice, when the connection is lost before
/// an answer.
const REQUEST_ATTEMPTS: usize = 3;

/// The live client.
///
/// PORT-NOTE: Swift's runs on `URLSessionWebSocketTask`; this one reproduces
/// it on `reqwest` (opening request) and `tokio-tungstenite` (frames). The
/// opening request goes through `reqwest` because, like URLSession, it uses
/// the system's proxies and certificate store and follows redirects, and
/// because `tokio-tungstenite`'s own TLS setup panics when two `rustls`
/// crypto providers are compiled in, as they are in the app. As in Swift:
/// * `connect()` returns at once; what is sent before the socket is open
///   waits, and fails with the opening's error. That error also reaches the
///   error handler, followed by `closed`.
/// * Frames arrive one at a time: the next one waits for the handler.
/// * `close()` lets frames already handed over go out, then sends close code
///   1000, and no handler is called any more.
/// * Errors carry Foundation's texts (the providers' error mapping reads them).
///
/// Different on the wire: `permessage-deflate` is not offered (tungstenite
/// has no compression), `Accept-Language` is not sent, and `User-Agent` is
/// `untype/<build>` without the CFNetwork and Darwin versions.
pub struct URLSessionRealtimeWebSocketClient {
    request: RealtimeWebSocketRequest,
    handlers: Arc<Mutex<RealtimeWebSocketHandlers>>,
    task: Mutex<Option<SocketTask>>,
}

struct SocketTask {
    commands: mpsc::UnboundedSender<SocketCommand>,
    closing: watch::Sender<bool>,
}

enum SocketCommand {
    Send(Message, oneshot::Sender<Result<(), SocketError>>),
    Close(CloseCode),
}

enum SocketEvent {
    Text(String),
    Failed(anyhow::Error),
}

#[derive(Clone, Debug, thiserror::Error)]
enum SocketError {
    #[error(transparent)]
    Url(#[from] URLError),
    #[error(transparent)]
    Posix(#[from] POSIXError),
}

impl SocketError {
    fn into_anyhow(self) -> anyhow::Error {
        match self {
            SocketError::Url(error) => anyhow::Error::new(error),
            SocketError::Posix(error) => anyhow::Error::new(error),
        }
    }
}

impl URLSessionRealtimeWebSocketClient {
    /// Swift `init(request:session:)`; the session is always `.shared`.
    pub fn new(request: RealtimeWebSocketRequest) -> Self {
        Self { request, handlers: Arc::new(Mutex::new(RealtimeWebSocketHandlers::default())), task: Mutex::new(None) }
    }

    /// Swift `init(url:session:)`.
    pub fn with_url(url: impl Into<String>) -> Self {
        Self::new(RealtimeWebSocketRequest::new(url))
    }

    async fn send(&self, message: Message) -> anyhow::Result<()> {
        let (reply, sent) = oneshot::channel();
        {
            let task = lock(&self.task);
            let Some(task) = task.as_ref() else {
                return Err(UntypeError::soniox_network("WebSocket is not connected.").into());
            };
            let _ = task.commands.send(SocketCommand::Send(message, reply));
        }
        match sent.await {
            Ok(result) => result.map_err(SocketError::into_anyhow),
            Err(_) => Err(URLError::from_session(URLError::CANCELLED).into()),
        }
    }
}

#[async_trait::async_trait]
impl RealtimeWebSocketClient for URLSessionRealtimeWebSocketClient {
    fn set_handlers(&self, handlers: RealtimeWebSocketHandlers) {
        *lock(&self.handlers) = handlers;
    }

    async fn connect(&self) -> anyhow::Result<()> {
        let mut task = lock(&self.task);
        if task.is_some() {
            return Err(UntypeError::soniox_protocol("WebSocket client connect() called more than once.").into());
        }
        let (commands, command_queue) = mpsc::unbounded_channel();
        let (closing, closing_seen) = watch::channel(false);
        let (events, event_queue) = mpsc::unbounded_channel();
        tokio::spawn(run_socket(
            self.request.clone(),
            commands.downgrade(),
            command_queue,
            closing_seen.clone(),
            events,
        ));
        tokio::spawn(receive_loop(event_queue, self.handlers.clone(), closing_seen));
        *task = Some(SocketTask { commands, closing });
        Ok(())
    }

    async fn send_text(&self, text: &str) -> anyhow::Result<()> {
        self.send(Message::text(text)).await
    }

    async fn send_binary(&self, data: Bytes) -> anyhow::Result<()> {
        self.send(Message::binary(data)).await
    }

    fn close(&self) {
        let Some(task) = lock(&self.task).take() else {
            return;
        };
        task.closing.send_replace(true);
        let _ = task.commands.send(SocketCommand::Close(CloseCode::Normal));
    }
}

/// Returns once `close()` was called; never when the client was dropped
/// without it (Swift's receive loop goes on then too).
async fn until_closing(closing: &mut watch::Receiver<bool>) {
    if closing.wait_for(|closing| *closing).await.is_err() {
        std::future::pending::<()>().await;
    }
}

async fn receive_loop(
    mut events: mpsc::UnboundedReceiver<SocketEvent>,
    handlers: Arc<Mutex<RealtimeWebSocketHandlers>>,
    mut closing: watch::Receiver<bool>,
) {
    let is_closing = closing.clone();
    loop {
        let event = tokio::select! {
            biased;
            _ = until_closing(&mut closing) => return,
            event = events.recv() => event,
        };
        let current = lock(&handlers).clone();
        match event {
            Some(SocketEvent::Text(text)) => (current.text)(text).await,
            Some(SocketEvent::Failed(error)) => {
                (current.error)(error).await;
                break;
            }
            None => break,
        }
    }
    if !*is_closing.borrow() {
        let closed = lock(&handlers).closed.clone();
        closed().await;
    }
}

/// Opens the socket, then moves frames both ways until it ends.
async fn run_socket(
    request: RealtimeWebSocketRequest,
    commands: mpsc::WeakUnboundedSender<SocketCommand>,
    mut command_queue: mpsc::UnboundedReceiver<SocketCommand>,
    mut closing: watch::Receiver<bool>,
    events: mpsc::UnboundedSender<SocketEvent>,
) {
    let opened = tokio::select! {
        biased;
        opened = tokio::time::timeout(HANDSHAKE_TIMEOUT, open_socket(&request)) => {
            opened.unwrap_or_else(|_| Err(URLError::from_session(URLError::TIMED_OUT)))
        }
        _ = until_closing(&mut closing) => Err(URLError::from_session(URLError::CANCELLED)),
    };
    let socket = match opened {
        Ok(socket) => socket,
        Err(error) => {
            let _ = events.send(SocketEvent::Failed(error.clone().into()));
            while let Some(command) = command_queue.recv().await {
                if let SocketCommand::Send(_, reply) = command {
                    let _ = reply.send(Err(error.clone().into()));
                }
            }
            return;
        }
    };

    let (mut sink, mut stream) = socket.split();
    // The error the socket ended with: every later send fails with it.
    let ended: Arc<Mutex<Option<SocketError>>> = Arc::new(Mutex::new(None));

    let ended_for_writer = ended.clone();
    tokio::spawn(async move {
        while let Some(command) = command_queue.recv().await {
            match command {
                SocketCommand::Send(message, reply) => {
                    let failed = lock(&ended_for_writer).clone();
                    let result = match failed {
                        Some(error) => Err(error),
                        None => sink.send(message).await.map_err(|error| {
                            lock(&ended_for_writer).clone().unwrap_or_else(|| socket_error(&error).0)
                        }),
                    };
                    let _ = reply.send(result);
                }
                SocketCommand::Close(code) => {
                    let _ = sink.send(Message::Close(Some(CloseFrame { code, reason: "".into() }))).await;
                }
            }
        }
    });

    loop {
        let message = tokio::select! {
            message = stream.next() => message,
            _ = until_closing(&mut closing) => break,
        };
        match message {
            Some(Ok(Message::Text(text))) => {
                let _ = events.send(SocketEvent::Text(text.as_str().to_string()));
            }
            Some(Ok(Message::Binary(data))) => {
                if let Some(text) = swift_compat::string_from_utf8_data(&data) {
                    let _ = events.send(SocketEvent::Text(text));
                }
            }
            Some(Ok(Message::Close(frame))) => {
                let error = SocketError::Posix(POSIXError::new(libc::ENOTCONN));
                *lock(&ended) = Some(error.clone());
                let reported = match frame.as_ref().and_then(close_error) {
                    Some(close) => anyhow::Error::new(close),
                    None => error.into_anyhow(),
                };
                let _ = events.send(SocketEvent::Failed(reported));
                break;
            }
            Some(Ok(_)) => {}
            Some(Err(error)) => {
                let (error, close_code) = socket_error(&error);
                *lock(&ended) = Some(error.clone());
                if let (Some(code), Some(commands)) = (close_code, commands.upgrade()) {
                    let _ = commands.send(SocketCommand::Close(code));
                }
                let _ = events.send(SocketEvent::Failed(error.into_anyhow()));
                break;
            }
            None => {
                let error = SocketError::Posix(POSIXError::new(libc::ENOTCONN));
                *lock(&ended) = Some(error.clone());
                let _ = events.send(SocketEvent::Failed(error.into_anyhow()));
                break;
            }
        }
    }
    // The closing handshake: the answer to the server's close frame goes
    // out, or the server's answer to ours comes in.
    let _ = tokio::time::timeout(CLOSING_HANDSHAKE_TIMEOUT, async {
        while let Some(Ok(_)) = stream.next().await {}
    })
    .await;
}

/// What the server said when it closed the socket, when it said anything:
/// some providers report a wrong key or model only this way.
fn close_error(frame: &CloseFrame) -> Option<RealtimeWebSocketCloseError> {
    let reason = swift_compat::trim_whitespaces_and_newlines(frame.reason.as_str());
    if reason.is_empty() {
        return None;
    }
    Some(RealtimeWebSocketCloseError::new(i64::from(u16::from(frame.code)), reason))
}

/// The error URLSession gives for a failure of an open socket, and the code
/// it closes the socket with when the server broke the protocol.
fn socket_error(error: &WebSocketError) -> (SocketError, Option<CloseCode>) {
    let (code, close_code) = match error {
        WebSocketError::Io(error) => (
            error.raw_os_error().unwrap_or(match error.kind() {
                std::io::ErrorKind::ConnectionReset => libc::ECONNRESET,
                std::io::ErrorKind::BrokenPipe => libc::EPIPE,
                std::io::ErrorKind::TimedOut => libc::ETIMEDOUT,
                _ => libc::ENOTCONN,
            }),
            None,
        ),
        WebSocketError::Capacity(_) => (libc::EMSGSIZE, Some(CloseCode::Size)),
        WebSocketError::Utf8(_) => (libc::EPROTO, Some(CloseCode::Protocol)),
        WebSocketError::Protocol(
            tokio_tungstenite::tungstenite::error::ProtocolError::ResetWithoutClosingHandshake
            | tokio_tungstenite::tungstenite::error::ProtocolError::SendAfterClosing
            | tokio_tungstenite::tungstenite::error::ProtocolError::ReceivedAfterClosing,
        ) => (libc::ENOTCONN, None),
        WebSocketError::Protocol(_) => (libc::EPROTO, Some(CloseCode::Protocol)),
        _ => (libc::ENOTCONN, None),
    };
    (SocketError::Posix(POSIXError::new(code)), close_code)
}

/// The opening handshake.
async fn open_socket(
    request: &RealtimeWebSocketRequest,
) -> Result<WebSocketStream<reqwest::Upgraded>, URLError> {
    /// Connections are not kept: an opened socket leaves the pool anyway.
    static CLIENT: LazyLock<Option<reqwest::Client>> = LazyLock::new(|| {
        reqwest::Client::builder()
            .http1_only()
            .pool_max_idle_per_host(0)
            .redirect(reqwest::redirect::Policy::limited(20))
            .build()
            .ok()
    });
    let client = CLIENT.as_ref().ok_or_else(|| URLError::from_session(URLError::UNKNOWN))?;
    let url = opening_url(&request.url)?;
    let mut attempt = 1;
    let (response, key) = loop {
        let key = generate_key();
        let mut opening = client
            .get(url.clone())
            .header("Connection", "Upgrade")
            .header("Upgrade", "websocket")
            .header("Sec-WebSocket-Version", "13")
            .header("Sec-WebSocket-Key", &key)
            .header("Accept", "*/*")
            .header("Accept-Encoding", "gzip, deflate")
            .header("User-Agent", user_agent());
        for (name, value) in &request.headers {
            if let Some(value) = header_value(value) {
                opening = opening.header(name, value);
            }
        }
        match opening.send().await {
            Ok(response) => break (response, key),
            Err(error) => {
                let error = url_session_error(&error, url.host_str().unwrap_or_default());
                if error.code != URLError::NETWORK_CONNECTION_LOST || attempt == REQUEST_ATTEMPTS {
                    return Err(error);
                }
                attempt += 1;
            }
        }
    };
    let accepted = response.status().as_u16() == 101
        && response.headers().get("sec-websocket-accept").and_then(|value| value.to_str().ok())
            == Some(derive_accept_key(key.as_bytes()).as_str());
    if !accepted {
        return Err(URLError::bad_server_response());
    }
    let upgraded = response.upgrade().await.map_err(|_| URLError::from_session(URLError::NETWORK_CONNECTION_LOST))?;
    let mut config = WebSocketConfig::default();
    config.max_message_size = Some(MAXIMUM_MESSAGE_SIZE);
    config.max_frame_size = Some(MAXIMUM_MESSAGE_SIZE);
    Ok(WebSocketStream::from_raw_socket(upgraded, Role::Client, Some(config)).await)
}

/// The `http(s)` form of a `ws(s)` URL.
///
/// PORT-NOTE: `reqwest` takes the URL through the `url` crate, which writes
/// `'` in the query as `%27` and resolves `..` in the path; Foundation sends
/// both as they are. The server reads the same query values.
fn opening_url(text: &str) -> Result<url::Url, URLError> {
    let (scheme, rest) = text.split_once(':').ok_or_else(|| URLError::from_session(URLError::UNSUPPORTED_URL))?;
    let http = match scheme {
        "wss" => "https",
        "ws" => "http",
        _ => return Err(URLError::from_session(URLError::UNSUPPORTED_URL)),
    };
    let Some(authority) = rest.strip_prefix("//") else {
        return Err(URLError::from_session(URLError::BAD_URL));
    };
    if authority.is_empty() || authority.starts_with(['/', '?', '#']) {
        return Err(URLError::from_session(URLError::CANNOT_CONNECT_TO_HOST));
    }
    let mut url = url::Url::parse(&format!("{http}:{rest}"))
        .map_err(|_| URLError::from_session(URLError::CANNOT_FIND_HOST))?;
    // URLSession does not turn these into an Authorization header unasked.
    let _ = url.set_username("");
    let _ = url.set_password(None);
    Ok(url)
}

/// A header as URLSession sends it: Latin-1, an empty value for text beyond
/// it, and no header at all for a value with a line break.
fn header_value(value: &str) -> Option<reqwest::header::HeaderValue> {
    let latin1: Option<Vec<u8>> = value.chars().map(|scalar| u8::try_from(u32::from(scalar)).ok()).collect();
    reqwest::header::HeaderValue::from_bytes(&latin1.unwrap_or_default()).ok()
}

fn user_agent() -> String {
    match &UntypeAppVersion::current().build {
        Some(build) => format!("untype/{build}"),
        None => "untype (unknown version)".to_string(),
    }
}

/// The `URLError` URLSession raises for the same failure of a request.
///
/// PORT-NOTE: without a network URLSession says "The Internet connection
/// appears to be offline."; here a failed name lookup reads "A server with
/// the specified hostname could not be found." instead.
pub(crate) fn url_session_error(error: &reqwest::Error, host: &str) -> URLError {
    if error.is_timeout() {
        return URLError::from_session(URLError::TIMED_OUT);
    }
    if error.is_builder() {
        return URLError::from_session(URLError::UNSUPPORTED_URL);
    }
    if error.is_redirect() {
        return URLError::from_session(URLError::HTTP_TOO_MANY_REDIRECTS);
    }
    if error.is_dns() {
        return URLError::from_session(URLError::CANNOT_FIND_HOST);
    }
    let mut io_error: Option<&std::io::Error> = None;
    let mut details = String::new();
    let mut source = std::error::Error::source(error);
    while let Some(current) = source {
        details.push_str(&current.to_string());
        details.push('\n');
        if io_error.is_none() {
            io_error = current.downcast_ref::<std::io::Error>();
            // The TLS layer wraps the system's error in another one.
            while let Some(inner) = io_error
                .and_then(std::io::Error::get_ref)
                .and_then(|inner| inner.downcast_ref::<std::io::Error>())
            {
                io_error = Some(inner);
            }
        }
        source = current.source();
    }
    if details.contains("certificate") {
        let mut untrusted = URLError::from_session(URLError::SERVER_CERTIFICATE_UNTRUSTED);
        untrusted.description = Some(format!(
            "The certificate for this server is invalid. You might be connecting to a server that is pretending to be “{host}” which could put your confidential information at risk."
        ));
        return untrusted;
    }
    if error.is_connect() {
        let code = match io_error.map(|error| (error.kind(), error.raw_os_error())) {
            Some((std::io::ErrorKind::NetworkUnreachable | std::io::ErrorKind::NetworkDown, _)) => {
                URLError::NOT_CONNECTED_TO_INTERNET
            }
            Some((std::io::ErrorKind::TimedOut, _)) => URLError::TIMED_OUT,
            Some((std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::HostUnreachable, _)) => {
                URLError::CANNOT_CONNECT_TO_HOST
            }
            // The connection stood, so it was the TLS handshake that failed.
            Some((std::io::ErrorKind::InvalidData | std::io::ErrorKind::UnexpectedEof, _)) => {
                URLError::SECURE_CONNECTION_FAILED
            }
            Some((std::io::ErrorKind::ConnectionReset, _)) => URLError::SECURE_CONNECTION_FAILED,
            _ => URLError::CANNOT_CONNECT_TO_HOST,
        };
        return URLError::from_session(code);
    }
    if details.contains("invalid HTTP") {
        return URLError::from_session(URLError::CANNOT_PARSE_RESPONSE);
    }
    URLError::from_session(URLError::NETWORK_CONNECTION_LOST)
}

#[derive(Clone, Debug, PartialEq)]
pub struct SonioxTranscriberOptions {
    pub api_key: String,
    pub model: String,
    pub endpoint: String,
    pub languages: Vec<String>,
    pub sample_rate: i64,
    pub enable_endpoint_detection: bool,
    pub transcription_context: Option<String>,
    pub verbose: bool,
    pub finalize_drain_nanoseconds: u64,
    /// Keep only the user's voice (or learn a sample of it); nil: everyone's
    /// words are transcribed.
    pub voice_filter: Option<SonioxVoiceFilterMode>,
    /// The user's dictionary words (names, abbreviations, terms), sent as
    /// the context's `terms` so they are recognised and written this way.
    pub terms: Vec<String>,
}

impl SonioxTranscriberOptions {
    /// The Swift initializer with its defaulted parameters left out
    /// (`transcriptionContext: nil`, `verbose: false`,
    /// `finalizeDrainNanoseconds: 250_000_000`, `voiceFilter: nil`,
    /// `terms: []`); set them with the `with_…` functions.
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
            transcription_context: None,
            verbose: false,
            finalize_drain_nanoseconds: 250_000_000,
            voice_filter: None,
            terms: Vec::new(),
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
        .with_transcription_context(config.prompts.soniox_transcription_context.clone())
        .with_verbose(config.verbose)
    }

    pub fn with_transcription_context(mut self, transcription_context: Option<String>) -> Self {
        self.transcription_context = transcription_context;
        self
    }

    pub fn with_verbose(mut self, verbose: bool) -> Self {
        self.verbose = verbose;
        self
    }

    pub fn with_finalize_drain_nanoseconds(mut self, finalize_drain_nanoseconds: u64) -> Self {
        self.finalize_drain_nanoseconds = finalize_drain_nanoseconds;
        self
    }

    pub fn with_voice_filter(mut self, voice_filter: Option<SonioxVoiceFilterMode>) -> Self {
        self.voice_filter = voice_filter;
        self
    }

    pub fn with_terms(mut self, terms: Vec<String>) -> Self {
        self.terms = terms;
        self
    }
}

/// Swift `(@Sendable (VoiceFilterEvent) -> Void)?`.
pub type VoiceFilterEventHandler = Arc<dyn Fn(VoiceFilterEvent) + Send + Sync>;

const FINALIZE_FRAME: &str = r#"{"type":"finalize"}"#;
const LEARN_AUDIO_SECONDS: i64 = 60;
/// For the judge of voices to answer; it takes some milliseconds.
const JUDGE_LIMIT: Duration = Duration::from_millis(1_500);

pub struct SonioxTranscriber {
    inner: Arc<SonioxTranscriberInner>,
}

/// The transcriber itself. The socket's handlers hold it weakly, as
/// Swift's `[weak self]` closures do.
struct SonioxTranscriberInner {
    options: SonioxTranscriberOptions,
    socket: Arc<dyn RealtimeWebSocketClient>,
    /// Never held while a handler runs or a frame is sent.
    state: Mutex<SonioxState>,
    /// Only my voice, judged on the Mac (not in the Swift app).
    phrases: Option<Arc<PhraseJudge>>,
}

struct SonioxState {
    handlers: Option<TranscriberEventHandlers>,
    connected: bool,
    started: bool,
    shutting_down: bool,
    committed_finals: String,
    /// Only my voice: who said what (nil: the filter is not used).
    speaker_filter: Option<UserSpeakerFilter>,
    utterance_tokens: Vec<VoiceFilterToken>,
    /// Only my voice, judged on the Mac: the finished pieces of this utterance.
    utterance_pieces: Vec<Piece>,
    level_meter: StreamLevelMeter,
    /// A piece of the user's own audio was seen in this stream.
    past_sample: bool,
    /// Stream time at which the user's own audio starts: the length of the
    /// voice sample sent ahead of it (0: none was sent).
    sample_lead_ms: i64,
    /// Learning: the audio heard so far, to cut the voice sample from.
    learn_audio: Vec<u8>,
    /// What the voice filter dropped or learned (no dictated text).
    on_voice_filter_event: Option<VoiceFilterEventHandler>,
}

impl SonioxTranscriber {
    /// Swift `init(options:socket:)`.
    pub fn new(options: SonioxTranscriberOptions, socket: Arc<dyn RealtimeWebSocketClient>) -> Self {
        let state = SonioxState {
            handlers: None,
            connected: false,
            started: false,
            shutting_down: false,
            committed_finals: String::new(),
            speaker_filter: options
                .voice_filter
                .clone()
                .filter(|mode| !matches!(mode, SonioxVoiceFilterMode::Judge { .. }))
                .map(UserSpeakerFilter::new),
            utterance_tokens: Vec::new(),
            utterance_pieces: Vec::new(),
            level_meter: StreamLevelMeter::new(options.sample_rate),
            past_sample: false,
            sample_lead_ms: 0,
            learn_audio: Vec::new(),
            on_voice_filter_event: None,
        };
        let phrases = match &options.voice_filter {
            Some(SonioxVoiceFilterMode::Judge { judge, switch, .. }) => {
                Some(Arc::new(PhraseJudge::new(judge.clone()).with_switch(switch.clone())))
            }
            _ => None,
        };
        Self { inner: Arc::new(SonioxTranscriberInner { options, socket, state: Mutex::new(state), phrases }) }
    }

    /// Swift `convenience init(options:) throws`.
    pub fn with_options(options: SonioxTranscriberOptions) -> Result<Self, UntypeError> {
        let url = swift_compat::url_string(&options.endpoint)
            .filter(|url| url.starts_with("wss:") || url.starts_with("ws:"))
            .ok_or_else(|| {
                UntypeError::invalid_configuration(format!(
                    "Soniox endpoint must be a ws:// or wss:// URL. Got: '{}'.",
                    options.endpoint
                ))
            })?;
        Ok(Self::new(options, Arc::new(URLSessionRealtimeWebSocketClient::with_url(url))))
    }

    /// Swift `onVoiceFilterEvent = …`.
    pub fn set_on_voice_filter_event(&self, handler: Option<VoiceFilterEventHandler>) {
        lock(&self.inner.state).on_voice_filter_event = handler;
    }

    pub async fn handle_text_frame(&self, text: &str) {
        self.inner.handle_text_frame(text).await;
    }
}

#[async_trait::async_trait]
impl RuntimeTranscriber for SonioxTranscriber {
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

impl SonioxTranscriberInner {
    fn state(&self) -> MutexGuard<'_, SonioxState> {
        lock(&self.state)
    }

    async fn start(self: &Arc<Self>) -> anyhow::Result<()> {
        if std::mem::replace(&mut self.state().started, true) {
            return Err(UntypeError::soniox_protocol("SonioxTranscriber.start() called more than once.").into());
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

        if self.phrases.is_some() && self.options.sample_rate != voice_judge::SAMPLE_RATE {
            return Err(UntypeError::invalid_configuration(format!(
                "Only my voice needs audio at {} Hz but the stream is at {} Hz (Settings → Speech → Sample rate).",
                voice_judge::SAMPLE_RATE,
                self.options.sample_rate
            ))
            .into());
        }
        let opened = async {
            self.socket.connect().await?;
            self.socket.send_text(&self.config_frame()).await?;
            self.send_voice_sample().await
        };
        opened.await.map_err(|error| {
            untype_error_or(error, |text| UntypeError::soniox_network(format!("Soniox connection failed: {text}")))
        })?;
        self.state().connected = true;
        Ok(())
    }

    async fn push_audio(&self, pcm: Bytes) -> anyhow::Result<()> {
        {
            let mut state = self.state();
            if !state.connected || state.shutting_down {
                return Ok(());
            }
            if state.speaker_filter.is_some() {
                self.measure(&mut state, &pcm);
            }
            if let Some(phrases) = &self.phrases {
                phrases.append(&pcm);
            }
        }
        self.socket.send_binary(pcm).await.map_err(|error| {
            untype_error_or(error, |text| UntypeError::soniox_network(format!("Soniox audio send failed: {text}")))
        })
    }

    /// Only my voice: the user's voice sample goes first and is finished at
    /// once, so its speaker label is known before the user's audio starts.
    async fn send_voice_sample(&self) -> anyhow::Result<()> {
        let Some(SonioxVoiceFilterMode::Filter { sample }) = &self.options.voice_filter else {
            return Ok(());
        };
        if sample.sample_rate != self.options.sample_rate {
            return Err(UntypeError::invalid_configuration(format!(
                "The saved voice sample is at {} Hz but the stream is at {} Hz. Learn your voice again (Settings → Speech → Learn).",
                sample.sample_rate, self.options.sample_rate
            ))
            .into());
        }
        let lead = sample.lead();
        {
            let mut state = self.state();
            self.measure(&mut state, &lead);
            state.sample_lead_ms = sample.lead_ms();
        }
        self.socket.send_binary(Bytes::from(lead)).await?;
        self.socket.send_text(FINALIZE_FRAME).await
    }

    async fn commit(&self) -> anyhow::Result<()> {
        if !self.state().connected {
            return Ok(());
        }
        self.socket.send_text(FINALIZE_FRAME).await.map_err(|error| {
            untype_error_or(error, |text| UntypeError::soniox_protocol(format!("Soniox finalize failed: {text}")))
        })?;
        if self.options.finalize_drain_nanoseconds > 0 {
            tokio::time::sleep(Duration::from_nanos(self.options.finalize_drain_nanoseconds)).await;
        }
        Ok(())
    }

    async fn stop(&self) -> anyhow::Result<()> {
        if std::mem::replace(&mut self.state().shutting_down, true) {
            return Ok(());
        }
        self.report_learned_voice_sample();
        if !self.state().connected {
            self.socket.close();
            return Ok(());
        }
        // An error does not end the shutdown: finish and close stay
        // best-effort.
        let _ = self.commit().await;
        // The empty finish sentinel is best-effort during shutdown.
        let _ = self.socket.send_text("").await;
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
                self.dispatch_error(UntypeError::soniox_protocol("Unexpected Soniox message shape.")).await;
                return;
            }
            None => {
                // The one text `localizedDescription` has for JSON that
                // cannot be read.
                self.dispatch_error(UntypeError::soniox_protocol(
                    "Failed to parse Soniox message JSON: The data couldn’t be read because it isn’t in the correct format.",
                ))
                .await;
                return;
            }
        };

        if let Some(server_error) = server_error(&object) {
            self.dispatch_error(server_error).await;
            return;
        }

        if let Some(tokens) = object.get("tokens").and_then(array_of_objects) {
            let saw_utterance_boundary_marker = match self.phrases.clone() {
                Some(phrases) => self.handle_tokens_judging_each_phrase(&tokens, phrases).await,
                None => self.handle_tokens(&tokens),
            };
            if saw_utterance_boundary_marker {
                self.flush_committed_finals().await;
            }
        }

        if swift_compat::json_as_bool(object.get("finished")) == Some(true) {
            self.flush_committed_finals().await;
            self.state().connected = false;
            self.socket.close();
        }
    }

    fn config_frame(&self) -> String {
        let options = &self.options;
        let mut object = json!({
            "api_key": options.api_key,
            "model": options.model,
            "audio_format": "pcm_s16le",
            "sample_rate": options.sample_rate,
            "num_channels": 1,
            "enable_endpoint_detection": options.enable_endpoint_detection,
        });

        if !matches!(options.voice_filter, None | Some(SonioxVoiceFilterMode::Judge { labels: false, .. })) {
            object["enable_speaker_diarization"] = json!(true);
        }
        if options.languages.len() == 1 && options.languages[0] == "auto" {
            object["enable_language_identification"] = json!(true);
        } else {
            object["language_hints"] = json!(options.languages);
        }
        let mut context = Map::new();
        if let Some(transcription_context) = &options.transcription_context
            && !swift_compat::trim_whitespaces_and_newlines(transcription_context).is_empty()
        {
            context.insert("text".to_string(), json!(transcription_context));
        }
        if !options.terms.is_empty() {
            context.insert("terms".to_string(), json!(options.terms));
        }
        if !context.is_empty() {
            object["context"] = Value::Object(context);
        }

        swift_json::serialize(&object, swift_json::Options::SORTED_KEYS_WITHOUT_ESCAPING_SLASHES)
    }

    // Soniox does not send standalone endpoint/finalized frames; the `<end>`
    // (endpoint detected) and `<fin>` (manual finalize complete) markers arrive
    // as tokens inside a regular tokens frame. Returns true when the frame
    // carried such a marker so the caller can flush committed finals — the same
    // event synthesis the official @soniox/node SDK performs.
    fn handle_tokens(&self, tokens: &[&Map<String, Value>]) -> bool {
        let mut state = self.state();
        if state.speaker_filter.is_some() {
            drop(state);
            return self.handle_tokens_keeping_one_voice(tokens);
        }
        let mut new_finals = String::new();
        let mut current_non_finals = String::new();
        let mut saw_utterance_boundary_marker = false;

        for token in tokens {
            let Some(text) = token.get("text").and_then(Value::as_str) else {
                continue;
            };
            if text == "<end>" || text == "<fin>" {
                saw_utterance_boundary_marker = true;
                continue;
            }
            if swift_compat::json_as_bool(token.get("is_final")) == Some(true) {
                new_finals.push_str(text);
            } else {
                current_non_finals.push_str(text);
            }
        }

        if !new_finals.is_empty() {
            state.committed_finals = merge_final_text(&state.committed_finals, &new_finals);
        }

        let display = format!("{}{current_non_finals}", state.committed_finals);
        let handlers = state.handlers.clone();
        drop(state);
        if !display.is_empty()
            && let Some(handlers) = handlers
        {
            (handlers.partial)(display);
        }

        saw_utterance_boundary_marker
    }

    /// The same as `handle_tokens`, but the pieces of speakers who are not
    /// the user never reach the text.
    fn handle_tokens_keeping_one_voice(&self, tokens: &[&Map<String, Value>]) -> bool {
        let mut guard = self.state();
        let state = &mut *guard;
        let mut pending: Vec<VoiceFilterToken> = Vec::new();
        let mut saw_utterance_boundary_marker = false;
        let mut previous_from_sample: Option<bool> = None;
        for token in tokens {
            let Some(text) = token.get("text").and_then(Value::as_str) else {
                continue;
            };
            if text == "<end>" || text == "<fin>" {
                saw_utterance_boundary_marker = true;
                continue;
            }
            let mut level: Option<f64> = None;
            let start = swift_compat::json_as_int(token.get("start_ms"));
            if swift_compat::contains_letter_or_number(text)
                && let Some(start) = start
                && let Some(end) = swift_compat::json_as_int(token.get("end_ms"))
            {
                level = state.level_meter.level_db(start, end);
            }
            // A piece without a time belongs with the piece before it.
            let from_sample = match start {
                Some(start) => start < state.sample_lead_ms,
                None => previous_from_sample.unwrap_or(
                    state.sample_lead_ms > 0 && state.utterance_tokens.is_empty() && !state.past_sample,
                ),
            };
            previous_from_sample = Some(from_sample);
            if !from_sample {
                state.past_sample = true;
            }
            let piece = VoiceFilterToken {
                text: text.to_string(),
                speaker: speaker_label(token.get("speaker")),
                level_db: level,
                start_ms: start,
                from_sample,
            };
            if swift_compat::json_as_bool(token.get("is_final")) == Some(true) {
                if let Some(filter) = &mut state.speaker_filter {
                    filter.record(&piece);
                }
                state.utterance_tokens.push(piece);
            } else {
                pending.push(piece);
            }
        }
        let mut display = String::new();
        if let Some(filter) = &state.speaker_filter {
            state.committed_finals = joined(&filter.kept(&state.utterance_tokens, &[]));
            display = joined(&filter.kept(&state.utterance_tokens, &pending));
        }
        let handlers = state.handlers.clone();
        drop(guard);
        if !swift_compat::trim_whitespaces_and_newlines(&display).is_empty()
            && let Some(handlers) = handlers
        {
            (handlers.partial)(display);
        }
        saw_utterance_boundary_marker
    }

    /// The same as `handle_tokens`, but a phrase reaches the text once it was
    /// judged to be the user's. Until then it is only shown.
    async fn handle_tokens_judging_each_phrase(
        &self,
        tokens: &[&Map<String, Value>],
        phrases: Arc<PhraseJudge>,
    ) -> bool {
        let mut saw_utterance_boundary_marker = false;
        let pieces = {
            let mut state = self.state();
            let mut pending = Vec::new();
            for token in tokens {
                let Some(text) = token.get("text").and_then(Value::as_str) else {
                    continue;
                };
                if text == "<end>" || text == "<fin>" {
                    saw_utterance_boundary_marker = true;
                    continue;
                }
                let start = swift_compat::json_as_int(token.get("start_ms"));
                let time = start
                    .zip(swift_compat::json_as_int(token.get("end_ms")))
                    .filter(|_| swift_compat::contains_letter_or_number(text));
                let piece = Piece { text: text.to_string(), speaker: speaker_label(token.get("speaker")), time };
                if swift_compat::json_as_bool(token.get("is_final")) == Some(true) {
                    state.utterance_pieces.push(piece);
                } else {
                    pending.push(piece);
                }
            }
            [state.utterance_pieces.as_slice(), &pending].concat()
        };
        if pieces.is_empty() {
            return saw_utterance_boundary_marker;
        }
        let verdicts = self.verdicts(phrases, pieces.clone(), false).await;
        let text = |keeps: fn(&Verdict) -> bool, stops: fn(&Verdict) -> bool| -> String {
            let judged = pieces.iter().zip(&verdicts).take_while(|(_, verdict)| !stops(verdict));
            judged.filter(|(_, verdict)| keeps(verdict)).map(|(piece, _)| piece.text.as_str()).collect()
        };
        let preview = text(|verdict| *verdict != Verdict::NotMine, |_| false);
        // Nothing after a phrase that is still open: the text only grows.
        let judged = text(|verdict| *verdict != Verdict::NotMine, |verdict| *verdict == Verdict::Open);
        let (handlers, events) = {
            let state = self.state();
            (state.handlers.clone(), state.on_voice_filter_event.clone())
        };
        if let Some(events) = events {
            events(VoiceFilterEvent::Preview(preview));
        }
        if !swift_compat::trim_whitespaces_and_newlines(&judged).is_empty()
            && let Some(handlers) = handlers
        {
            (handlers.partial)(judged);
        }
        saw_utterance_boundary_marker
    }

    /// The judge's answer, or doubt when it takes too long: the user's words
    /// never wait for it, and are never lost to it.
    async fn verdicts(&self, phrases: Arc<PhraseJudge>, pieces: Vec<Piece>, is_over: bool) -> Vec<Verdict> {
        let count = pieces.len();
        let judging = phrases.clone();
        let work = tokio::task::spawn_blocking(move || judging.verdicts(&pieces, is_over));
        let (verdicts, failure) = match tokio::time::timeout(JUDGE_LIMIT, work).await {
            Ok(Ok(verdicts)) => (verdicts, phrases.take_failure()),
            Ok(Err(_)) => (vec![Verdict::Doubtful; count], Some("the judge ended unexpectedly".to_string())),
            Err(_) => (vec![Verdict::Doubtful; count], Some("the judge took too long".to_string())),
        };
        if let Some(failure) = failure {
            let events = self.state().on_voice_filter_event.clone();
            if let Some(events) = events {
                events(VoiceFilterEvent::JudgeFailed(failure));
            }
        }
        verdicts
    }

    /// The end of an utterance: every phrase is judged, and what is the
    /// user's becomes the final text.
    async fn judge_utterance(&self) {
        let Some(phrases) = self.phrases.clone() else {
            return;
        };
        let pieces = std::mem::take(&mut self.state().utterance_pieces);
        if pieces.is_empty() {
            return;
        }
        let verdicts = self.verdicts(phrases, pieces.clone(), true).await;
        let words = |wanted: Verdict| {
            let of = pieces.iter().zip(&verdicts).filter(|(piece, verdict)| **verdict == wanted && piece.time.is_some());
            // The first piece of a stream has no space before it.
            of.filter(|(piece, _)| piece.text.starts_with(char::is_whitespace) || std::ptr::eq(*piece, &pieces[0])).count()
        };
        let event = VoiceFilterEvent::Judged {
            mine: words(Verdict::Mine),
            doubtful: words(Verdict::Doubtful),
            dropped: words(Verdict::NotMine),
        };
        let kept = pieces.iter().zip(&verdicts).filter(|(_, verdict)| **verdict != Verdict::NotMine);
        let committed: String = kept.map(|(piece, _)| piece.text.as_str()).collect();
        let events = {
            let mut state = self.state();
            state.committed_finals = committed;
            state.on_voice_filter_event.clone()
        };
        if let Some(events) = events {
            events(VoiceFilterEvent::Preview(String::new()));
            events(event);
        }
    }

    fn measure(&self, state: &mut SonioxState, pcm: &[u8]) {
        state.level_meter.append(pcm);
        if self.options.voice_filter == Some(SonioxVoiceFilterMode::Learn)
            && (state.learn_audio.len() as i64) < LEARN_AUDIO_SECONDS * self.options.sample_rate * 2
        {
            state.learn_audio.extend_from_slice(pcm);
        }
    }

    /// The first seconds of the user's speech in the audio heard while learning.
    fn learned_sample(&self, audio: &[u8], first_start_ms: i64) -> Option<VoiceSample> {
        let sample_rate = self.options.sample_rate;
        let count = audio.len() as i64;
        let bytes_per_second = sample_rate * 2;
        let from = count.min((first_start_ms - 100).max(0) * sample_rate / 1000 * 2);
        let to = count.min(from + (VoiceSample::WANTED_SECONDS * bytes_per_second as f64) as i64);
        if ((to - from) as f64) < VoiceSample::MINIMUM_SECONDS * bytes_per_second as f64 {
            return None;
        }
        Some(VoiceSample::new(audio[from as usize..to as usize].to_vec(), sample_rate))
    }

    fn report_learned_voice_sample(&self) {
        let (event, handler) = {
            let state = self.state();
            let Some(filter) = state.speaker_filter.as_ref().filter(|filter| filter.mode == SonioxVoiceFilterMode::Learn)
            else {
                return;
            };
            let learned = filter.learned();
            let sample = learned
                .filter(|(words, _)| *words >= UserSpeakerFilter::WORDS_TO_LEARN)
                .and_then(|(words, start)| Some((self.learned_sample(&state.learn_audio, start)?, words)));
            let event = match sample {
                Some((sample, words)) => VoiceFilterEvent::Learned { sample, words },
                None => VoiceFilterEvent::NotLearned { words: learned.map_or(0, |(words, _)| words) },
            };
            let audio = VoiceFilterEvent::LearnAudio {
                pcm: state.learn_audio.clone(),
                sample_rate: self.options.sample_rate,
            };
            ([audio, event], state.on_voice_filter_event.clone())
        };
        if let Some(handler) = handler {
            event.into_iter().for_each(|event| handler(event));
        }
    }

    async fn flush_committed_finals(&self) {
        self.judge_utterance().await;
        let (summary, committed, on_voice_filter_event, handlers) = {
            let mut guard = self.state();
            let state = &mut *guard;
            let mut summary = None;
            if let Some(filter) = &state.speaker_filter {
                // Decided again with everything heard so far in this stream.
                state.committed_finals = joined(&filter.kept(&state.utterance_tokens, &[]));
                summary = filter.summary(&state.utterance_tokens);
                state.utterance_tokens.clear();
            }
            let committed = std::mem::take(&mut state.committed_finals);
            (summary, committed, state.on_voice_filter_event.clone(), state.handlers.clone())
        };
        if let (Some(summary), Some(handler)) = (summary, on_voice_filter_event) {
            handler(VoiceFilterEvent::Summary(summary));
        }
        let text = swift_compat::trim_whitespaces_and_newlines(&committed);
        if !text.is_empty()
            && let Some(handlers) = handlers
        {
            (handlers.r#final)(text.to_string()).await;
        }
    }

    async fn dispatch_error(&self, error: UntypeError) {
        let handlers = self.state().handlers.clone();
        if let Some(handlers) = handlers {
            (handlers.error)(error.into()).await;
        }
    }

    async fn handle_socket_error(&self, error: anyhow::Error) {
        let error = match error.downcast::<UntypeError>() {
            Ok(error) => error,
            Err(error) => UntypeError::soniox_network(format!(
                "Soniox WebSocket receive failed: {}",
                swift_compat::localized_description(&error)
            )),
        };
        self.dispatch_error(error).await;
        self.state().connected = false;
    }
}

/// Swift `value as? [[String: Any]]`: nil when one element is something else.
fn array_of_objects(value: &Value) -> Option<Vec<&Map<String, Value>>> {
    value.as_array()?.iter().map(Value::as_object).collect()
}

fn joined(tokens: &[VoiceFilterToken]) -> String {
    tokens.iter().map(|token| token.text.as_str()).collect()
}

fn speaker_label(value: Option<&Value>) -> Option<String> {
    if let Some(label) = value.and_then(Value::as_str) {
        return Some(label.to_string());
    }
    swift_compat::json_as_int(value).map(|label| label.to_string())
}

// Real Soniox realtime error frames carry a numeric `error_code` plus an
// `error_message` string (the same shape the official @soniox/node SDK's
// mapErrorResponse consumes). There is no `type`/`error_type` field in the
// live protocol.
//
// PORT-NOTE: a key that is there with `null` counts as an error too, as in
// Swift (`NSNull` is not nil).
fn server_error(object: &Map<String, Value>) -> Option<UntypeError> {
    if !object.contains_key("error_code") && !object.contains_key("error_message") {
        return None;
    }

    let code = swift_compat::json_as_int(object.get("error_code"));
    let message = match object.get("error_message").and_then(Value::as_str) {
        Some(message) => message.to_string(),
        None => format!(
            "Soniox server returned error code {}.",
            code.map_or_else(|| "unknown".to_string(), |code| code.to_string())
        ),
    };
    if code == Some(402) || is_soniox_billing_message(&message) {
        return Some(UntypeError::soniox_billing(format!("Soniox account cannot pay for transcription: {message}")));
    }
    Some(match code {
        Some(401 | 403) => UntypeError::soniox_auth(format!("Soniox authentication failed: {message}")),
        Some(503) => UntypeError::soniox_network(message),
        _ => UntypeError::soniox_protocol(message),
    })
}

/// Soniox has been seen to report an empty balance with a non-402 code
/// ("Organization balance exhausted. Please either add funds manually or
/// enable autopay."), so the message is checked too.
pub fn is_soniox_billing_message(message: &str) -> bool {
    let lowered = swift_compat::lowercased(message);
    ["balance exhausted", "add funds", "insufficient funds", "payment required"]
        .iter()
        .any(|needle| swift_compat::contains(&lowered, needle))
}

fn merge_final_text(committed: &str, incoming_finals: &str) -> String {
    if committed.is_empty() {
        return incoming_finals.to_string();
    }
    if incoming_finals.is_empty() {
        return committed.to_string();
    }
    if swift_compat::has_prefix(incoming_finals, committed) {
        return incoming_finals.to_string();
    }
    if swift_compat::has_suffix(committed, incoming_finals) {
        return committed.to_string();
    }
    let overlap = longest_suffix_prefix_overlap(committed, incoming_finals);
    format!("{committed}{}", &incoming_finals[overlap..])
}

/// The length in bytes of the overlap in `b` (Swift returns the number of
/// characters and drops that many).
fn longest_suffix_prefix_overlap(a: &str, b: &str) -> usize {
    use unicode_segmentation::UnicodeSegmentation as _;
    // Start of every character of `a`, end of every character of `b`.
    let starts: Vec<usize> = a.grapheme_indices(true).map(|(offset, _)| offset).collect();
    let ends: Vec<usize> = b.grapheme_indices(true).map(|(offset, character)| offset + character.len()).collect();
    for length in (1..=starts.len().min(ends.len())).rev() {
        let end = ends[length - 1];
        if swift_compat::strings_equal(&a[starts[starts.len() - length]..], &b[..end]) {
            return end;
        }
    }
    0
}
