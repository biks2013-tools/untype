//! Port of Sources/UntypeCore/LLMRefiners.swift

use std::collections::HashMap;
use std::io::Write as _;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, Weak};
use std::time::Duration;

use base64::Engine as _;
use bytes::Bytes;
use futures_util::StreamExt as _;
use futures_util::stream::BoxStream;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::sync::{mpsc, oneshot};

use crate::prompt_config::{PromptConfig, UntypePromptDefaults};
use crate::resolved_config::{LLMConfig, LLMProvider, ProviderConfig};
use crate::swift_compat::{self, URLError};
use crate::swift_json;
use crate::text_refining::TextRefining;
use crate::untype_error::UntypeError;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LLMRefinementFailureKind {
    Auth,
    Network,
    Timeout,
    Server,
    Shape,
}

impl LLMRefinementFailureKind {
    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auth => "auth",
            Self::Network => "network",
            Self::Timeout => "timeout",
            Self::Server => "server",
            Self::Shape => "shape",
        }
    }

    /// Swift `LLMRefinementFailureKind(rawValue:)`.
    pub fn from_raw(raw_value: &str) -> Option<Self> {
        [Self::Auth, Self::Network, Self::Timeout, Self::Server, Self::Shape]
            .into_iter()
            .find(|kind| kind.as_str() == raw_value)
    }
}

/// `Display` is the message, as Swift's `errorDescription`.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct LLMRefinementError {
    pub kind: LLMRefinementFailureKind,
    pub message: String,
    /// The provider's HTTP status when it answered with an error (401 and
    /// 404 need different advice); None for transport and shape failures.
    pub status_code: Option<i64>,
}

impl LLMRefinementError {
    /// The Swift initializer with `statusCode` at its default, nil.
    pub fn new(message: impl Into<String>, kind: LLMRefinementFailureKind) -> Self {
        Self { kind, message: message.into(), status_code: None }
    }

    pub fn with_status_code(mut self, status_code: i64) -> Self {
        self.status_code = Some(status_code);
        self
    }

    /// The error an HTTP error answer of an LLM provider becomes.
    #[doc(hidden)]
    pub fn http(status: i64, body: &str) -> Self {
        Self::new(
            format!("LLM HTTP {status}: {}", truncate(body, 200)),
            if [401, 403].contains(&status) { LLMRefinementFailureKind::Auth } else { LLMRefinementFailureKind::Server },
        )
        .with_status_code(status)
    }
}

/// Swift `((String) -> Void)?` progress sinks: called with the whole text
/// so far after every piece.
pub type ProgressHandler = Arc<dyn Fn(String) + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompositeRefineTranslateRequest {
    pub raw_text: String,
    pub target_language_name: String,
    /// Sent with the prompt (the Screenshot operator).
    pub image: Option<LLMImageAttachment>,
}

impl CompositeRefineTranslateRequest {
    /// The Swift initializer with `image` at its default, nil.
    pub fn new(raw_text: impl Into<String>, target_language_name: impl Into<String>) -> Self {
        Self { raw_text: raw_text.into(), target_language_name: target_language_name.into(), image: None }
    }

    pub fn with_image(mut self, image: Option<LLMImageAttachment>) -> Self {
        self.image = image;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompositeRefineTranslateResult {
    pub refined_text: String,
    pub translated_text: String,
}

impl CompositeRefineTranslateResult {
    pub fn new(refined_text: impl Into<String>, translated_text: impl Into<String>) -> Self {
        Self { refined_text: refined_text.into(), translated_text: translated_text.into() }
    }
}

/// As in Swift, each of the two calls defaults to the other: a type
/// implements at least one of them. One that implements only
/// `refine_and_translate` does not stream and ignores the progress sink.
#[async_trait::async_trait]
pub trait CompositeRefineTranslating: Send + Sync {
    async fn refine_and_translate(
        &self,
        request: &CompositeRefineTranslateRequest,
    ) -> anyhow::Result<CompositeRefineTranslateResult> {
        self.refine_and_translate_with(request, None).await
    }

    /// Swift `refineAndTranslate(_:onProgress:)`.
    async fn refine_and_translate_with(
        &self,
        request: &CompositeRefineTranslateRequest,
        on_progress: Option<ProgressHandler>,
    ) -> anyhow::Result<CompositeRefineTranslateResult> {
        // No streaming for a type that only implements the base method.
        let _ = on_progress;
        self.refine_and_translate(request).await
    }

    fn dispose(&self) {}
}

/// Streaming-capable refine surface.
#[async_trait::async_trait]
pub trait StreamingTextRefining: Send + Sync {
    /// Swift `refine(_:onProgress:)`.
    async fn refine_streaming(&self, text: &str, on_progress: Option<ProgressHandler>) -> anyhow::Result<String>;
}

/// An image sent with the text (the Screenshot operator).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LLMImageAttachment {
    pub data: Bytes,
    pub media_type: String,
    pub pixel_width: i64,
    pub pixel_height: i64,
}

impl LLMImageAttachment {
    pub fn new(data: impl Into<Bytes>, media_type: impl Into<String>, pixel_width: i64, pixel_height: i64) -> Self {
        Self { data: data.into(), media_type: media_type.into(), pixel_width, pixel_height }
    }

    fn base64(&self) -> String {
        base64::engine::general_purpose::STANDARD.encode(&self.data)
    }
}

/// A refiner that can send an image along with the text. Streams like
/// `StreamingTextRefining` when streaming is enabled.
#[async_trait::async_trait]
pub trait ImageInputRefining: Send + Sync {
    /// Swift `refine(_:image:onProgress:)`.
    async fn refine_image(
        &self,
        text: &str,
        image: &LLMImageAttachment,
        on_progress: Option<ProgressHandler>,
    ) -> anyhow::Result<String>;
}

/// A `TextRefining` that can be asked what else it can do.
///
/// PORT-NOTE: Swift asks `refiner as? StreamingTextRefining` and
/// `refiner as? ImageInputRefining`. Rust cannot cast one trait object to
/// another, so the factory hands out this trait, whose two methods answer
/// the question; `Arc<dyn LLMTextRefining>` converts to
/// `Arc<dyn TextRefining>`. A type with neither ability (a test mock) needs
/// only `impl LLMTextRefining for X {}`.
pub trait LLMTextRefining: TextRefining {
    /// `self as? StreamingTextRefining`.
    fn as_streaming_text_refining(&self) -> Option<&dyn StreamingTextRefining> {
        None
    }

    /// `self as? ImageInputRefining`.
    fn as_image_input_refining(&self) -> Option<&dyn ImageInputRefining> {
        None
    }

    /// Stands for `self is SomeRefiner` in tests.
    #[doc(hidden)]
    fn concrete_type_name(&self) -> &'static str {
        std::any::type_name::<Self>()
    }
}

/// What the refiners use of Foundation's `URLRequest`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LLMHTTPRequest {
    /// `url.absoluteString`.
    pub url: String,
    pub http_method: String,
    pub headers: Vec<(String, String)>,
    pub http_body: Option<Bytes>,
}

impl LLMHTTPRequest {
    /// `URLRequest(url:)`: a GET without a body.
    pub fn new(url: impl Into<String>) -> Self {
        Self { url: url.into(), http_method: "GET".to_string(), headers: Vec::new(), http_body: None }
    }

    /// `setValue(_:forHTTPHeaderField:)`. As in Foundation, a value with a
    /// line break leaves the header out.
    pub fn set_value(&mut self, value: &str, field: &str) {
        self.headers.retain(|(name, _)| !name.eq_ignore_ascii_case(field));
        if !value.contains(['\n', '\r']) {
            self.headers.push((field.to_string(), value.to_string()));
        }
    }

    /// `value(forHTTPHeaderField:)`.
    pub fn value_for_header(&self, field: &str) -> Option<&str> {
        self.headers.iter().find(|(name, _)| name.eq_ignore_ascii_case(field)).map(|(_, value)| value.as_str())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LLMHTTPResponse {
    pub status_code: i64,
    pub body: Bytes,
}

impl LLMHTTPResponse {
    pub fn new(status_code: i64, body: impl Into<Bytes>) -> Self {
        Self { status_code, body: body.into() }
    }
}

/// Errors are `URLError` for transport failures and `LLMRefinementError`
/// for the client's own (Swift `any Error`).
#[async_trait::async_trait]
pub trait LLMHTTPClient: Send + Sync {
    async fn perform(&self, request: LLMHTTPRequest, timeout_ms: i64) -> anyhow::Result<LLMHTTPResponse>;

    /// Streams the SSE response body for `request`. Each yielded `String` is ONE SSE
    /// `data:` payload with the `data:` prefix stripped and trimmed. The `[DONE]` sentinel
    /// is consumed internally and simply ends the stream (never yielded); Gemini's EOF
    /// (no sentinel) also ends the stream. Status is validated on the up-front
    /// response BEFORE the body is consumed. Cancellation finishes the stream silently.
    fn stream(&self, request: LLMHTTPRequest, timeout_ms: i64) -> BoxStream<'static, anyhow::Result<String>> {
        let _ = (request, timeout_ms);
        futures_util::stream::iter([Err(anyhow::Error::new(LLMRefinementError::new(
            "streaming not supported",
            LLMRefinementFailureKind::Shape,
        )))])
        .boxed()
    }

    fn cancel_all(&self) {}
}

/// The live client, on `reqwest`.
///
/// PORT-NOTE: `URLSession` adds `User-Agent: untype/… CFNetwork/…`,
/// `Accept-Language` and `Accept-Encoding: gzip, deflate` by itself;
/// `reqwest` sends none of them (`Accept: */*` is the same), so answers
/// arrive uncompressed. `App Transport Security`, which blocks plain
/// `http://` in an app bundle, has no counterpart.
#[derive(Default)]
pub struct URLSessionLLMHTTPClient {
    active: Arc<ActiveTasks>,
}

#[derive(Default)]
struct ActiveTasks {
    next_identifier: AtomicU64,
    tasks: Mutex<HashMap<u64, oneshot::Sender<()>>>,
    // Streaming requests are tracked by the task that drives them.
    // cancel_all() cancels every entry so a new push-to-talk session aborts
    // an in-flight stream.
    stream_tasks: Mutex<HashMap<u64, tokio::task::AbortHandle>>,
}

// One process-wide session so TCP+TLS connections are kept alive and
// reused across refiner instances and recycled push-to-talk sessions.
// Cache and cookies stay disabled. Redirects are followed in `send`.
static SHARED_SESSION: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("the HTTP client starts")
});

struct ActiveTaskEntry<'a> {
    active: &'a ActiveTasks,
    identifier: u64,
}

impl Drop for ActiveTaskEntry<'_> {
    fn drop(&mut self) {
        self.active.tasks.lock().unwrap().remove(&self.identifier);
    }
}

/// Swift `continuation.onTermination`.
struct ActiveStreamEntry {
    active: Weak<ActiveTasks>,
    identifier: u64,
    work: tokio::task::AbortHandle,
}

impl Drop for ActiveStreamEntry {
    fn drop(&mut self) {
        self.work.abort();
        if let Some(active) = self.active.upgrade() {
            active.stream_tasks.lock().unwrap().remove(&self.identifier);
        }
    }
}

impl URLSessionLLMHTTPClient {
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait::async_trait]
impl LLMHTTPClient for URLSessionLLMHTTPClient {
    async fn perform(&self, request: LLMHTTPRequest, timeout_ms: i64) -> anyhow::Result<LLMHTTPResponse> {
        let identifier = self.active.next_identifier.fetch_add(1, Ordering::Relaxed);
        let (cancel, cancelled) = oneshot::channel();
        self.active.tasks.lock().unwrap().insert(identifier, cancel);
        let _entry = ActiveTaskEntry { active: &self.active, identifier };
        tokio::select! {
            biased;
            _ = cancelled => Err(URLError::from_session(URLError::CANCELLED).into()),
            response = load(request, timeout_ms) => Ok(response?),
        }
    }

    fn stream(&self, request: LLMHTTPRequest, timeout_ms: i64) -> BoxStream<'static, anyhow::Result<String>> {
        let (sender, receiver) = mpsc::unbounded_channel();
        let identifier = self.active.next_identifier.fetch_add(1, Ordering::Relaxed);
        // An aborted task drops `sender`: the stream ends without an error.
        let work = tokio::spawn(async move {
            if let Err(error) = stream_payloads(request, timeout_ms, &sender).await {
                let _ = sender.send(Err(refinement_error(error).into()));
            }
        })
        .abort_handle();
        self.active.stream_tasks.lock().unwrap().insert(identifier, work.clone());
        let entry = ActiveStreamEntry { active: Arc::downgrade(&self.active), identifier, work };
        futures_util::stream::unfold((receiver, entry), |(mut receiver, entry)| async move {
            receiver.recv().await.map(|item| (item, (receiver, entry)))
        })
        .boxed()
    }

    fn cancel_all(&self) {
        // The session is shared; cancel only this client's tasks so disposing
        // one refiner cannot abort another refiner's in-flight request.
        let tasks: Vec<_> = self.active.tasks.lock().unwrap().drain().map(|(_, task)| task).collect();
        let stream_tasks: Vec<_> = self.active.stream_tasks.lock().unwrap().drain().map(|(_, task)| task).collect();
        for task in tasks {
            let _ = task.send(());
        }
        for task in stream_tasks {
            task.abort();
        }
    }
}

async fn stream_payloads(
    request: LLMHTTPRequest,
    timeout_ms: i64,
    sender: &mpsc::UnboundedSender<anyhow::Result<String>>,
) -> anyhow::Result<()> {
    let mut response = send(request, timeout_ms).await?;
    // Validate status BEFORE consuming the body. On non-2xx the body is a
    // regular JSON error object (not SSE); drain it for the message.
    let status = i64::from(response.status().as_u16());
    if !(200..300).contains(&status) {
        let body = read_body(response, timeout_ms).await?;
        return Err(LLMRefinementError::http(status, &utf8_text(&body)).into());
    }
    let mut lines = LineDecoder::default();
    while let Some(chunk) = next_chunk(&mut response, timeout_ms).await? {
        for byte in chunk {
            if let Some(line) = lines.push(byte)
                && !yield_payload(&line, sender)
            {
                return Ok(());
            }
        }
    }
    // Gemini has no [DONE]; the end of the body also lands here.
    if let Some(line) = lines.finish() {
        yield_payload(&line, sender);
    }
    Ok(())
}

/// Sends the payload of one line, if it has any; false at `[DONE]`.
fn yield_payload(line: &str, sender: &mpsc::UnboundedSender<anyhow::Result<String>>) -> bool {
    let trimmed = swift_compat::trim_whitespaces(line);
    let Some(rest) = swift_compat::strip_prefix(trimmed, "data:") else {
        return true; // ignore comments/keepalives/blank lines
    };
    let payload = swift_compat::trim_whitespaces(rest);
    if payload == "[DONE]" {
        return false; // OpenAI/Azure terminal sentinel: end the stream.
    }
    if !payload.is_empty() {
        let _ = sender.send(Ok(payload.to_string()));
    }
    true
}

/// `URLSession.AsyncBytes.lines` (`AsyncLineSequence`), byte by byte: a line
/// ends at LF, VT, FF, CR, CR LF, U+0085, U+2028 or U+2029; empty lines are
/// left out and invalid UTF-8 is repaired.
#[doc(hidden)]
#[derive(Default)]
pub struct LineDecoder {
    buffer: Vec<u8>,
    state: LineDecoderState,
}

#[derive(Default)]
enum LineDecoderState {
    #[default]
    Start,
    /// After a CR, with the line it ended: given out once it is known
    /// whether an LF follows.
    AfterCarriageReturn(Option<String>),
    AfterC2,
    AfterE2,
    AfterE280,
}

impl LineDecoder {
    fn take_line(&mut self) -> Option<String> {
        if self.buffer.is_empty() {
            return None;
        }
        Some(String::from_utf8_lossy(&std::mem::take(&mut self.buffer)).into_owned())
    }

    pub fn push(&mut self, byte: u8) -> Option<String> {
        match std::mem::take(&mut self.state) {
            LineDecoderState::Start => self.start(byte),
            LineDecoderState::AfterCarriageReturn(line) => {
                if byte != b'\n' {
                    // The buffer is empty, so this never ends a line.
                    self.start(byte);
                }
                line
            }
            LineDecoderState::AfterC2 => {
                if byte == 0x85 {
                    return self.take_line();
                }
                self.buffer.extend([0xC2, byte]);
                None
            }
            LineDecoderState::AfterE2 => {
                if byte == 0x80 {
                    self.state = LineDecoderState::AfterE280;
                } else {
                    self.buffer.extend([0xE2, byte]);
                }
                None
            }
            LineDecoderState::AfterE280 => {
                if byte == 0xA8 || byte == 0xA9 {
                    return self.take_line();
                }
                self.buffer.extend([0xE2, 0x80, byte]);
                None
            }
        }
    }

    fn start(&mut self, byte: u8) -> Option<String> {
        match byte {
            b'\r' => {
                let line = self.take_line();
                self.state = LineDecoderState::AfterCarriageReturn(line);
                None
            }
            0x0A..=0x0C => self.take_line(),
            0xC2 => {
                self.state = LineDecoderState::AfterC2;
                None
            }
            0xE2 => {
                self.state = LineDecoderState::AfterE2;
                None
            }
            _ => {
                self.buffer.push(byte);
                None
            }
        }
    }

    /// The end of the bytes.
    pub fn finish(&mut self) -> Option<String> {
        match std::mem::take(&mut self.state) {
            LineDecoderState::Start => {}
            LineDecoderState::AfterCarriageReturn(line) => return line,
            LineDecoderState::AfterC2 => self.buffer.push(0xC2),
            LineDecoderState::AfterE2 => self.buffer.push(0xE2),
            LineDecoderState::AfterE280 => self.buffer.extend([0xE2, 0x80]),
        }
        self.take_line()
    }
}

/// `URLRequest.timeoutInterval` limits the wait for the next bytes, not the
/// whole exchange, so every wait has its own limit.
///
/// PORT-NOTE: connecting, sending the body and waiting for the headers count
/// as one wait here; `URLSession` starts over whenever body bytes leave.
async fn within<T>(timeout_ms: i64, work: impl Future<Output = Result<T, reqwest::Error>>) -> Result<T, URLError> {
    let limit = Duration::from_millis(timeout_ms.max(0) as u64);
    match tokio::time::timeout(limit, work).await {
        Ok(result) => result.map_err(|error| session_error(&error)),
        Err(_) => Err(URLError::from_session(URLError::TIMED_OUT)),
    }
}

async fn load(request: LLMHTTPRequest, timeout_ms: i64) -> Result<LLMHTTPResponse, URLError> {
    let response = send(request, timeout_ms).await?;
    let status_code = i64::from(response.status().as_u16());
    Ok(LLMHTTPResponse::new(status_code, read_body(response, timeout_ms).await?))
}

async fn next_chunk(response: &mut reqwest::Response, timeout_ms: i64) -> Result<Option<Bytes>, URLError> {
    within(timeout_ms, async {
        match response.chunk().await {
            // `URLSession` takes a chunked body whose connection closes
            // between two chunks as complete.
            // PORT-NOTE: `reqwest` reports a connection that closes within
            // the line of a chunk's size in the same words; `URLSession`
            // fails there with "cannot parse response".
            Err(error) if error_texts(&error).contains("unexpected eof during chunk size line") => Ok(None),
            chunk => chunk,
        }
    })
    .await
}

/// The messages of an error and of its causes, in lower case.
fn error_texts(error: &reqwest::Error) -> String {
    let mut texts = String::new();
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(current) = source {
        texts.push_str(&current.to_string().to_lowercase());
        texts.push('\n');
        source = current.source();
    }
    texts
}

async fn read_body(mut response: reqwest::Response, timeout_ms: i64) -> Result<Vec<u8>, URLError> {
    let mut body = Vec::new();
    while let Some(chunk) = next_chunk(&mut response, timeout_ms).await? {
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// Sends the request and follows redirects as `URLSession` does (checked
/// against a local server): at most 20; `Authorization` is dropped even on
/// the same host; 301, 302 and 303 turn a POST into a GET without a body.
async fn send(request: LLMHTTPRequest, timeout_ms: i64) -> Result<reqwest::Response, URLError> {
    let LLMHTTPRequest { url, http_method, mut headers, http_body: mut body } = request;
    let mut url = session_url(&url)?;
    let mut method = reqwest::Method::from_bytes(http_method.as_bytes())
        .map_err(|_| URLError::from_session(URLError::BAD_URL))?;
    for _ in 0..=20 {
        let mut builder = SHARED_SESSION.request(method.clone(), url.clone());
        for (name, value) in &headers {
            // `URLSession` sends UTF-8 and cuts a value off before its first
            // character beyond Latin-1 (seen on the wire).
            // PORT-NOTE: it also sends control characters, which `reqwest`
            // cannot; such a header is left out.
            let value: String = value.chars().take_while(|scalar| u32::from(*scalar) <= 0xFF).collect();
            if let Ok(value) = reqwest::header::HeaderValue::from_bytes(value.as_bytes()) {
                builder = builder.header(name, value);
            }
        }
        if let Some(body) = &body {
            builder = builder.body(body.clone());
        }
        let response = within(timeout_ms, builder.send()).await?;
        let status = response.status().as_u16();
        let location = response.headers().get(reqwest::header::LOCATION).and_then(|value| value.to_str().ok());
        let (301 | 302 | 303 | 307 | 308, Some(location)) = (status, location) else {
            return Ok(response);
        };
        let next = url.join(location).map_err(|_| URLError::from_session(URLError::BAD_URL))?;
        url = session_url(next.as_str())?;
        headers.retain(|(name, _)| !name.eq_ignore_ascii_case("Authorization"));
        if status <= 303 && method != reqwest::Method::GET && method != reqwest::Method::HEAD {
            method = reqwest::Method::GET;
            body = None;
            headers.retain(|(name, _)| !name.eq_ignore_ascii_case("Content-Type"));
        }
    }
    Err(URLError::from_session(URLError::HTTP_TOO_MANY_REDIRECTS))
}

/// PORT-NOTE: `url::Url` resolves `..` in the path and lowercases the host
/// before the request is sent; the text in `LLMHTTPRequest.url` is Swift's.
fn session_url(text: &str) -> Result<reqwest::Url, URLError> {
    let scheme = text.split_once(':').map(|(scheme, _)| scheme.to_ascii_lowercase()).unwrap_or_default();
    if scheme == "ftp" {
        return Err(URLError::from_session(URLError::UNKNOWN));
    }
    if scheme != "http" && scheme != "https" {
        return Err(URLError::from_session(URLError::UNSUPPORTED_URL));
    }
    let Some(after) = text[scheme.len() + 1..].strip_prefix("//") else {
        return Err(URLError::from_session(URLError::CANNOT_FIND_HOST));
    };
    if after.is_empty() || after.starts_with(['/', '?', '#', ':']) {
        return Err(URLError::from_session(URLError::CANNOT_CONNECT_TO_HOST));
    }
    reqwest::Url::parse(text).map_err(|_| URLError::from_session(URLError::CANNOT_CONNECT_TO_HOST))
}

/// The `URLError` `URLSession` raises for the same failure.
///
/// PORT-NOTE: approximate for the rarer failures. A machine without a
/// network usually fails to resolve the name and gets "A server with the
/// specified hostname could not be found." where `URLSession` says "The
/// Internet connection appears to be offline."; both are `.network`.
fn session_error(error: &reqwest::Error) -> URLError {
    use std::io::ErrorKind;
    let texts = error_texts(error);
    let mut io_kind = None;
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(current) = source {
        if let Some(io) = current.downcast_ref::<std::io::Error>() {
            io_kind = Some(io.kind());
        }
        source = current.source();
    }
    let code = if error.is_timeout() || io_kind == Some(ErrorKind::TimedOut) {
        URLError::TIMED_OUT
    } else if matches!(io_kind, Some(ErrorKind::NetworkUnreachable | ErrorKind::NetworkDown)) {
        URLError::NOT_CONNECTED_TO_INTERNET
    } else if error.is_connect() {
        if texts.contains("dns error") || texts.contains("failed to lookup address") {
            URLError::CANNOT_FIND_HOST
        } else if texts.contains("certificate") {
            URLError::SERVER_CERTIFICATE_UNTRUSTED
        } else if texts.contains("tls") || texts.contains("ssl") || texts.contains("handshake") || texts.contains("invalidcontenttype") {
            URLError::SECURE_CONNECTION_FAILED
        } else {
            URLError::CANNOT_CONNECT_TO_HOST
        }
    } else if texts.contains("invalid http") || texts.contains("invalid chunk") {
        URLError::CANNOT_PARSE_RESPONSE
    } else {
        URLError::NETWORK_CONNECTION_LOST
    };
    URLError::from_session(code)
}

/// Chat Completions refiner for Azure OpenAI deployments and for
/// OpenAI-compatible APIs (`deepseek`).
pub struct AzureOpenAIRefiner {
    route: Route,
    api_key: String,
    provider_label: String,
    system_prompt: String,
    request_timeout_ms: i64,
    max_output_tokens: Option<i64>,
    reasoning_effort: Option<String>,
    verbose: bool,
    streaming_enabled: bool,
    thinking: bool,
    http_client: Arc<dyn LLMHTTPClient>,
    disposed: AtomicBool,
}

enum Route {
    Azure { endpoint: String, deployment: String, api_version: String },
    OpenAICompatible { base_url: String, model: String },
}

const CHAT_CONTENT_MISSING: &str = "LLM response did not contain a non-empty choices[0].message.content";
const CHAT_TRUNCATED: &str = "LLM output was truncated (finish_reason length)";

impl AzureOpenAIRefiner {
    /// The Swift initializer with its defaults: `thinking: true` and the
    /// live HTTP client.
    pub fn new(config: &LLMConfig) -> Result<Self, UntypeError> {
        let (route, api_key, provider_label) = match &config.provider_config {
            ProviderConfig::AzureOpenAI { api_key, endpoint, deployment, api_version } => (
                Route::Azure {
                    endpoint: trimming_trailing_slashes(endpoint),
                    deployment: deployment.clone(),
                    api_version: api_version.clone(),
                },
                api_key.clone(),
                format!("azure-openai/{deployment}"),
            ),
            ProviderConfig::OpenAICompatible { api_key, base_url } => (
                Route::OpenAICompatible { base_url: trimming_trailing_slashes(base_url), model: config.model.clone() },
                api_key.clone(),
                format!("{}/{}", config.provider.as_str(), config.model),
            ),
            _ => {
                return Err(UntypeError::invalid_configuration(
                    "AzureOpenAIRefiner requires azure-openai or OpenAI-compatible provider configuration.",
                ));
            }
        };
        Ok(Self {
            route,
            api_key,
            provider_label,
            system_prompt: config.system_prompt.clone(),
            request_timeout_ms: config.request_timeout_ms,
            max_output_tokens: config.max_output_tokens,
            reasoning_effort: config.reasoning_effort.clone(),
            verbose: config.verbose,
            streaming_enabled: config.streaming_enabled,
            thinking: true,
            http_client: Arc::new(URLSessionLLMHTTPClient::new()),
            disposed: AtomicBool::new(false),
        })
    }

    /// `false` turns DeepSeek's thinking mode off (refine and translate are
    /// rewrites; the reasoning tokens would count against `max_tokens` and
    /// can leave the answer empty). Ignored on Azure.
    pub fn with_thinking(mut self, thinking: bool) -> Self {
        self.thinking = thinking;
        self
    }

    pub fn with_http_client(mut self, http_client: Arc<dyn LLMHTTPClient>) -> Self {
        self.http_client = http_client;
        self
    }

    fn check_disposed(&self) -> Result<(), LLMRefinementError> {
        check_disposed(&self.disposed, "Azure OpenAI refiner has been disposed")
    }

    async fn one_shot(&self, text: &str, image: Option<&LLMImageAttachment>) -> Result<String, LLMRefinementError> {
        self.check_disposed()?;
        let request = self.make_request(text, image, false)?;
        if self.verbose {
            write_verbose("refining", text, &self.provider_label);
        }
        let body = perform(&*self.http_client, request, self.request_timeout_ms).await?;
        Self::parse_content(&body)
    }

    async fn streamed(
        &self,
        text: &str,
        image: Option<&LLMImageAttachment>,
        on_progress: Option<ProgressHandler>,
    ) -> Result<String, LLMRefinementError> {
        // Streaming is silently inert unless explicitly enabled: delegate to the
        // one-shot path and NEVER invoke on_progress when disabled.
        if !self.streaming_enabled {
            return self.one_shot(text, image).await;
        }
        self.check_disposed()?;
        let request = self.make_request(text, image, true)?;
        if self.verbose {
            write_verbose("streaming", text, &self.provider_label);
        }
        let mut accumulated = String::new();
        let mut payloads = self.http_client.stream(request, self.request_timeout_ms);
        while let Some(payload) = payloads.next().await {
            let payload = payload.map_err(refinement_error)?;
            let Some(chunk) = decode::<ChatCompletionChunk>(&payload) else {
                continue; // tolerate the (rare) non-chunk line / usage-only chunk defensively
            };
            if let Some(delta) = chunk.choices.into_iter().next().and_then(|choice| choice.delta.content)
                && !delta.is_empty()
            {
                accumulated.push_str(&delta);
                report(&on_progress, &accumulated);
            }
        }
        let trimmed = swift_compat::trim_whitespaces_and_newlines(&accumulated);
        if trimmed.is_empty() {
            return Err(shape_error(CHAT_CONTENT_MISSING));
        }
        Ok(trimmed.to_string())
    }

    fn make_request(
        &self,
        text: &str,
        image: Option<&LLMImageAttachment>,
        stream: bool,
    ) -> Result<LLMHTTPRequest, LLMRefinementError> {
        let raw_url = match &self.route {
            Route::Azure { endpoint, deployment, api_version } => format!(
                "{endpoint}/openai/deployments/{}/chat/completions?api-version={}",
                percent_encode_path_component(deployment),
                percent_encode_query_value(api_version)
            ),
            Route::OpenAICompatible { base_url, .. } => format!("{base_url}/chat/completions"),
        };
        let mut request = post_request(&raw_url, "Chat Completions URL is invalid")?;
        let user_content = match image {
            // A model that cannot read images answers with an HTTP error.
            Some(image) => json!([
                {"type": "text", "text": text},
                {"type": "image_url", "image_url": {"url": format!("data:{};base64,{}", image.media_type, image.base64())}},
            ]),
            None => json!(text),
        };
        request.set_value("application/json", "Content-Type");
        let mut body = json!({
            "messages": [
                {"role": "system", "content": self.system_prompt},
                {"role": "user", "content": user_content},
            ],
        });
        match &self.route {
            Route::Azure { .. } => {
                request.set_value(&self.api_key, "api-key");
                if let Some(max_output_tokens) = self.max_output_tokens {
                    body["max_completion_tokens"] = json!(max_output_tokens);
                }
                if let Some(reasoning_effort) = &self.reasoning_effort {
                    body["reasoning_effort"] = json!(reasoning_effort);
                }
            }
            Route::OpenAICompatible { model, .. } => {
                // DeepSeek takes `max_tokens`, which also covers its reasoning tokens.
                request.set_value(&format!("Bearer {}", self.api_key), "Authorization");
                body["model"] = json!(model);
                if let Some(max_output_tokens) = self.max_output_tokens {
                    body["max_tokens"] = json!(max_output_tokens);
                }
                if !self.thinking {
                    body["thinking"] = json!({"type": "disabled"});
                }
            }
        }
        if stream {
            // Only switch the response to SSE; no stream_options/usage telemetry in v1.
            body["stream"] = json!(true);
        }
        // Reasoning-capable deployments reject sampling parameters unless
        // reasoning is off; send temperature only when no reasoning effort is
        // configured (non-reasoning deployments) or it is explicitly "none".
        if matches!(self.reasoning_effort.as_deref(), None | Some("none")) {
            body["temperature"] = json!(0.2);
        }
        request.http_body = Some(json_body(&body));
        Ok(request)
    }

    fn parse_content(data: &[u8]) -> Result<String, LLMRefinementError> {
        let json = response_json(data, "LLM response")?;
        let choices = dictionaries(json.get("choices")).unwrap_or_default();
        let first = choices.first().copied();
        let is_cut_off = first.and_then(|first| string_field(first, "finish_reason")) == Some("length");
        let content = first
            .and_then(|first| first.get("message"))
            .and_then(Value::as_object)
            .and_then(|message| string_field(message, "content"))
            .map(swift_compat::trim_whitespaces_and_newlines)
            .unwrap_or_default();
        if !content.is_empty() {
            return Ok(content.to_string());
        }
        if is_cut_off {
            return Err(LLMRefinementError::new(CHAT_TRUNCATED, LLMRefinementFailureKind::Server));
        }
        Err(shape_error(CHAT_CONTENT_MISSING))
    }
}

#[derive(Deserialize)]
struct ChatCompletionChunk {
    choices: Vec<ChatCompletionChoice>,
}

#[derive(Deserialize)]
struct ChatCompletionChoice {
    delta: ChatCompletionDelta,
    // Read as in Swift: a value of another type makes the chunk unreadable.
    #[serde(rename = "finish_reason")]
    _finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct ChatCompletionDelta {
    #[serde(rename = "role")]
    _role: Option<String>,
    content: Option<String>,
}

pub struct GoogleRefiner {
    api_key: String,
    model: String,
    system_prompt: String,
    request_timeout_ms: i64,
    max_output_tokens: Option<i64>,
    verbose: bool,
    streaming_enabled: bool,
    thinking: bool,
    http_client: Arc<dyn LLMHTTPClient>,
    disposed: AtomicBool,
}

const GEMINI_TEXT_MISSING: &str = "LLM response did not contain non-empty candidates[0].content.parts[].text";
const GEMINI_TRUNCATED: &str = "LLM output was truncated: finishReason MAX_TOKENS (raise UNTYPE_LLM_MAX_OUTPUT_TOKENS or pick a model that thinks less)";

impl GoogleRefiner {
    const BASE_URL: &str = "https://generativelanguage.googleapis.com/v1beta";

    /// The Swift initializer with its defaults: `thinking: true` and the
    /// live HTTP client.
    pub fn new(config: &LLMConfig) -> Result<Self, UntypeError> {
        let ProviderConfig::Google { api_key } = &config.provider_config else {
            return Err(UntypeError::invalid_configuration("GoogleRefiner requires google provider configuration."));
        };
        Ok(Self {
            api_key: api_key.clone(),
            model: config.model.clone(),
            system_prompt: config.system_prompt.clone(),
            request_timeout_ms: config.request_timeout_ms,
            max_output_tokens: config.max_output_tokens,
            verbose: config.verbose,
            streaming_enabled: config.streaming_enabled,
            thinking: true,
            http_client: Arc::new(URLSessionLLMHTTPClient::new()),
            disposed: AtomicBool::new(false),
        })
    }

    /// `false` (refine, translate, combined call) asks for
    /// `thinkingLevel: low`: current Flash models then answer without
    /// thinking, and thinking tokens, which count against `maxOutputTokens`,
    /// cannot cut the rewrite short. `thinkingBudget: 0` is not used because
    /// Pro models reject it ("only works in thinking mode"). Ask keeps the
    /// model's default thinking.
    pub fn with_thinking(mut self, thinking: bool) -> Self {
        self.thinking = thinking;
        self
    }

    pub fn with_http_client(mut self, http_client: Arc<dyn LLMHTTPClient>) -> Self {
        self.http_client = http_client;
        self
    }

    fn check_disposed(&self) -> Result<(), LLMRefinementError> {
        check_disposed(&self.disposed, "Google refiner has been disposed")
    }

    async fn one_shot(&self, text: &str, image: Option<&LLMImageAttachment>) -> Result<String, LLMRefinementError> {
        self.check_disposed()?;
        let request = self.make_request(text, image, false)?;
        if self.verbose {
            write_verbose("refining", text, &format!("google/{}", self.model));
        }
        let body = perform(&*self.http_client, request, self.request_timeout_ms).await?;
        Self::parse_content(&body)
    }

    async fn streamed(
        &self,
        text: &str,
        image: Option<&LLMImageAttachment>,
        on_progress: Option<ProgressHandler>,
    ) -> Result<String, LLMRefinementError> {
        // Streaming is silently inert unless explicitly enabled: delegate to the
        // one-shot path and NEVER invoke on_progress when disabled.
        if !self.streaming_enabled {
            return self.one_shot(text, image).await;
        }
        self.check_disposed()?;
        let request = self.make_request(text, image, true)?;
        if self.verbose {
            write_verbose("streaming", text, &format!("google/{}", self.model));
        }
        let mut accumulated = String::new();
        let mut last_finish_reason: Option<String> = None;
        let mut payloads = self.http_client.stream(request, self.request_timeout_ms);
        while let Some(payload) = payloads.next().await {
            let payload = payload.map_err(refinement_error)?;
            let Some(chunk) = decode::<GeminiStreamChunk>(&payload) else {
                continue; // each data: line is a complete object; skip an unexpected malformed line
            };
            if let Some(reason) = chunk.prompt_feedback.and_then(|feedback| feedback.block_reason) {
                return Err(LLMRefinementError::new(
                    format!("LLM prompt was blocked: {reason}"),
                    LLMRefinementFailureKind::Server,
                ));
            }
            let Some(candidate) = chunk.candidates.and_then(|candidates| candidates.into_iter().next()) else {
                continue; // usage-only / metadata-only chunk, nothing to render
            };
            for part in candidate.content.and_then(|content| content.parts).unwrap_or_default() {
                if part.thought == Some(true) {
                    continue;
                }
                if let Some(text) = part.text
                    && !text.is_empty()
                {
                    accumulated.push_str(&text);
                    report(&on_progress, &accumulated);
                }
            }
            if candidate.finish_reason.is_some() {
                last_finish_reason = candidate.finish_reason;
            }
        }
        // The end was reached (Gemini has no [DONE]): classify the result.
        if last_finish_reason.as_deref() == Some("MAX_TOKENS") {
            return Err(LLMRefinementError::new(GEMINI_TRUNCATED, LLMRefinementFailureKind::Server));
        }
        let trimmed = swift_compat::trim_whitespaces_and_newlines(&accumulated);
        if trimmed.is_empty() {
            if let Some(reason) = last_finish_reason
                && reason != "STOP"
            {
                return Err(LLMRefinementError::new(
                    format!("LLM output was blocked or truncated: {reason}"),
                    LLMRefinementFailureKind::Server,
                ));
            }
            return Err(shape_error(GEMINI_TEXT_MISSING));
        }
        Ok(trimmed.to_string())
    }

    fn make_request(
        &self,
        text: &str,
        image: Option<&LLMImageAttachment>,
        stream: bool,
    ) -> Result<LLMHTTPRequest, LLMRefinementError> {
        let model = percent_encode_path_component(&self.model);
        let api_key = percent_encode_query_value(&self.api_key);
        // The streaming endpoint differs only in the method name and the alt=sse query;
        // the request body is the same as for :generateContent.
        let raw_url = if stream {
            format!("{}/models/{model}:streamGenerateContent?alt=sse&key={api_key}", Self::BASE_URL)
        } else {
            format!("{}/models/{model}:generateContent?key={api_key}", Self::BASE_URL)
        };
        let mut request = post_request(&raw_url, "Google Gemini URL is invalid")?;
        request.set_value("application/json", "Content-Type");
        request.http_body = Some(json_body(&json!({
            "systemInstruction": {"parts": [{"text": self.system_prompt}]},
            "contents": [{"role": "user", "parts": Self::parts(text, image)}],
            "generationConfig": self.generation_config(),
        })));
        Ok(request)
    }

    fn parts(text: &str, image: Option<&LLMImageAttachment>) -> Value {
        let mut parts = vec![json!({"text": text})];
        if let Some(image) = image {
            parts.push(json!({"inlineData": {"mimeType": image.media_type, "data": image.base64()}}));
        }
        Value::Array(parts)
    }

    fn generation_config(&self) -> Value {
        let mut config = json!({"temperature": 0.2});
        if let Some(max_output_tokens) = self.max_output_tokens {
            config["maxOutputTokens"] = json!(max_output_tokens);
        }
        if !self.thinking {
            config["thinkingConfig"] = json!({"thinkingLevel": "low"});
        }
        config
    }

    fn parse_content(data: &[u8]) -> Result<String, LLMRefinementError> {
        let json = response_json(data, "LLM response")?;
        let candidates = dictionaries(json.get("candidates")).unwrap_or_default();
        let first = candidates.first().copied();
        let parts = first
            .and_then(|first| first.get("content"))
            .and_then(Value::as_object)
            .and_then(|content| dictionaries(content.get("parts")));
        let (Some(first), Some(parts)) = (first, parts) else {
            return Err(shape_error(GEMINI_TEXT_MISSING));
        };
        // A part marked `thought` is the model's reasoning, never the answer.
        let joined: String = parts
            .iter()
            .filter(|part| !is_true(part.get("thought")))
            .filter_map(|part| string_field(part, "text"))
            .collect();
        // MAX_TOKENS: the answer was cut off (thinking tokens count against
        // maxOutputTokens). Delivering it would paste half a sentence.
        if string_field(first, "finishReason") == Some("MAX_TOKENS") {
            return Err(LLMRefinementError::new(GEMINI_TRUNCATED, LLMRefinementFailureKind::Server));
        }
        let joined = swift_compat::trim_whitespaces_and_newlines(&joined);
        if joined.is_empty() {
            return Err(shape_error(GEMINI_TEXT_MISSING));
        }
        Ok(joined.to_string())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GeminiStreamChunk {
    candidates: Option<Vec<GeminiCandidate>>,
    prompt_feedback: Option<GeminiPromptFeedback>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GeminiCandidate {
    content: Option<GeminiContent>,
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct GeminiContent {
    parts: Option<Vec<GeminiPart>>,
}

#[derive(Deserialize)]
struct GeminiPart {
    text: Option<String>,
    thought: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GeminiPromptFeedback {
    block_reason: Option<String>,
}

/// Claude through the Anthropic Messages API: `anthropic` (api.anthropic.com)
/// or `azure-anthropic` (Microsoft Foundry,
/// `https://{resource}.services.ai.azure.com/anthropic`). Foundry accepts the
/// resource key in `x-api-key` (verified 2026-10-24; `api-key` returned 401 on
/// that endpoint), so the key always travels in `x-api-key`.
///
/// Current Claude models reject `temperature` and cannot disable thinking, so
/// latency is controlled with `output_config.effort`: dictation cleanup is
/// short, so the default is `low`; `UNTYPE_LLM_REASONING_EFFORT` maps
/// `none`/`minimal` to `low` and passes `low`/`medium`/`high` through.
pub struct AnthropicMessagesRefiner {
    api_key: String,
    base_url: String,
    model: String,
    provider_name: &'static str,
    system_prompt: String,
    request_timeout_ms: i64,
    max_tokens: i64,
    effort: String,
    verbose: bool,
    streaming_enabled: bool,
    http_client: Arc<dyn LLMHTTPClient>,
    disposed: AtomicBool,
}

const CLAUDE_TEXT_MISSING: &str = "LLM response did not contain a non-empty text block";

impl AnthropicMessagesRefiner {
    #[doc(hidden)]
    pub const DEFAULT_MAX_TOKENS: i64 = 4096;
    #[doc(hidden)]
    pub const DEFAULT_EFFORT: &str = "low";
    const API_VERSION: &str = "2023-06-01";

    /// The Swift initializer with the live HTTP client.
    pub fn new(config: &LLMConfig) -> Result<Self, UntypeError> {
        let ProviderConfig::Anthropic { api_key, base_url } = &config.provider_config else {
            return Err(UntypeError::invalid_configuration(
                "AnthropicMessagesRefiner requires anthropic provider configuration.",
            ));
        };
        Ok(Self {
            api_key: api_key.clone(),
            base_url: trimming_trailing_slashes(base_url),
            model: config.model.clone(),
            provider_name: config.provider.as_str(),
            system_prompt: config.system_prompt.clone(),
            request_timeout_ms: config.request_timeout_ms,
            max_tokens: config.max_output_tokens.unwrap_or(Self::DEFAULT_MAX_TOKENS),
            effort: Self::claude_effort(config.reasoning_effort.as_deref()).to_string(),
            verbose: config.verbose,
            streaming_enabled: config.streaming_enabled,
            http_client: Arc::new(URLSessionLLMHTTPClient::new()),
            disposed: AtomicBool::new(false),
        })
    }

    pub fn with_http_client(mut self, http_client: Arc<dyn LLMHTTPClient>) -> Self {
        self.http_client = http_client;
        self
    }

    #[doc(hidden)]
    pub fn claude_effort(reasoning_effort: Option<&str>) -> &str {
        match reasoning_effort {
            None | Some("none" | "minimal") => Self::DEFAULT_EFFORT,
            Some(value) => value,
        }
    }

    fn check_disposed(&self) -> Result<(), LLMRefinementError> {
        check_disposed(&self.disposed, "Anthropic refiner has been disposed")
    }

    async fn one_shot(&self, text: &str, image: Option<&LLMImageAttachment>) -> Result<String, LLMRefinementError> {
        self.check_disposed()?;
        let request = self.make_request(text, image, false)?;
        if self.verbose {
            write_verbose("refining", text, &format!("{}/{}", self.provider_name, self.model));
        }
        let body = perform(&*self.http_client, request, self.request_timeout_ms).await?;
        Self::parse_content(&body)
    }

    async fn streamed(
        &self,
        text: &str,
        image: Option<&LLMImageAttachment>,
        on_progress: Option<ProgressHandler>,
    ) -> Result<String, LLMRefinementError> {
        // Streaming is silently inert unless explicitly enabled: delegate to the
        // one-shot path and NEVER invoke on_progress when disabled.
        if !self.streaming_enabled {
            return self.one_shot(text, image).await;
        }
        self.check_disposed()?;
        let request = self.make_request(text, image, true)?;
        if self.verbose {
            write_verbose("streaming", text, &format!("{}/{}", self.provider_name, self.model));
        }
        let mut accumulated = String::new();
        let mut stop_reason: Option<String> = None;
        let mut payloads = self.http_client.stream(request, self.request_timeout_ms);
        while let Some(payload) = payloads.next().await {
            let payload = payload.map_err(refinement_error)?;
            let Some(event) = decode::<ClaudeStreamEvent>(&payload) else {
                continue;
            };
            match event.r#type.as_str() {
                "content_block_delta" => {
                    if let Some(ClaudeDelta { r#type: Some(kind), text: Some(delta), .. }) = event.delta
                        && kind == "text_delta"
                        && !delta.is_empty()
                    {
                        accumulated.push_str(&delta);
                        report(&on_progress, &accumulated);
                    }
                }
                "message_delta" => {
                    if let Some(reason) = event.delta.and_then(|delta| delta.stop_reason) {
                        stop_reason = Some(reason);
                    }
                }
                "error" => {
                    let (kind, message) =
                        event.error.map(|error| (error.r#type, error.message)).unwrap_or_default();
                    return Err(LLMRefinementError::new(
                        format!(
                            "LLM stream error: {}: {}",
                            kind.as_deref().unwrap_or("unknown"),
                            message.unwrap_or_default()
                        ),
                        LLMRefinementFailureKind::Server,
                    ));
                }
                _ => {} // message_start, content_block_start/stop, ping, message_stop
            }
        }
        Self::check_stop_reason(stop_reason.as_deref())?;
        let trimmed = swift_compat::trim_whitespaces_and_newlines(&accumulated);
        if trimmed.is_empty() {
            return Err(shape_error(CLAUDE_TEXT_MISSING));
        }
        Ok(trimmed.to_string())
    }

    fn make_request(
        &self,
        text: &str,
        image: Option<&LLMImageAttachment>,
        stream: bool,
    ) -> Result<LLMHTTPRequest, LLMRefinementError> {
        let raw_url = format!("{}/v1/messages", self.base_url);
        let mut request = post_request(&raw_url, "Anthropic Messages URL is invalid")?;
        request.set_value(&self.api_key, "x-api-key");
        request.set_value(Self::API_VERSION, "anthropic-version");
        request.set_value("application/json", "Content-Type");
        let content = match image {
            Some(image) => json!([
                {"type": "image", "source": {"type": "base64", "media_type": image.media_type, "data": image.base64()}},
                {"type": "text", "text": text},
            ]),
            None => json!(text),
        };
        let mut body = json!({
            "model": self.model,
            "max_tokens": self.max_tokens,
            "system": self.system_prompt,
            "messages": [{"role": "user", "content": content}],
            "output_config": {"effort": self.effort},
        });
        if stream {
            body["stream"] = json!(true);
        }
        request.http_body = Some(json_body(&body));
        Ok(request)
    }

    /// `refusal` (safety decline) and `max_tokens` (cut off) are not usable
    /// cleanups; delivering them would replace the user's words with a
    /// fragment.
    fn check_stop_reason(stop_reason: Option<&str>) -> Result<(), LLMRefinementError> {
        let message = match stop_reason {
            Some("refusal") => "LLM declined the request (stop_reason refusal)",
            Some("max_tokens") => "LLM output was truncated (stop_reason max_tokens)",
            _ => return Ok(()),
        };
        Err(LLMRefinementError::new(message, LLMRefinementFailureKind::Server))
    }

    fn parse_content(data: &[u8]) -> Result<String, LLMRefinementError> {
        let json = response_json(data, "LLM response")?;
        let Some(content) = dictionaries(json.get("content")) else {
            return Err(shape_error("LLM response did not contain a content array"));
        };
        Self::check_stop_reason(json.get("stop_reason").and_then(Value::as_str))?;
        // Thinking blocks (empty by default) precede the answer; keep text only.
        let joined: String = content
            .iter()
            .filter(|block| string_field(block, "type") == Some("text"))
            .filter_map(|block| string_field(block, "text"))
            .collect();
        let joined = swift_compat::trim_whitespaces_and_newlines(&joined);
        if joined.is_empty() {
            return Err(shape_error(CLAUDE_TEXT_MISSING));
        }
        Ok(joined.to_string())
    }
}

#[derive(Deserialize)]
struct ClaudeStreamEvent {
    r#type: String,
    delta: Option<ClaudeDelta>,
    error: Option<ClaudeStreamError>,
}

#[derive(Deserialize)]
struct ClaudeDelta {
    r#type: Option<String>,
    text: Option<String>,
    stop_reason: Option<String>,
}

#[derive(Deserialize)]
struct ClaudeStreamError {
    r#type: Option<String>,
    message: Option<String>,
}

/// The three protocols every provider's refiner conforms to, and `dispose`.
macro_rules! impl_refiner_traits {
    ($refiner:ty) => {
        #[async_trait::async_trait]
        impl TextRefining for $refiner {
            async fn refine(&self, text: &str) -> anyhow::Result<String> {
                Ok(self.one_shot(text, None).await?)
            }

            fn dispose(&self) {
                if !self.disposed.swap(true, Ordering::SeqCst) {
                    self.http_client.cancel_all();
                }
            }
        }

        #[async_trait::async_trait]
        impl StreamingTextRefining for $refiner {
            async fn refine_streaming(
                &self,
                text: &str,
                on_progress: Option<ProgressHandler>,
            ) -> anyhow::Result<String> {
                Ok(self.streamed(text, None, on_progress).await?)
            }
        }

        #[async_trait::async_trait]
        impl ImageInputRefining for $refiner {
            async fn refine_image(
                &self,
                text: &str,
                image: &LLMImageAttachment,
                on_progress: Option<ProgressHandler>,
            ) -> anyhow::Result<String> {
                Ok(self.streamed(text, Some(image), on_progress).await?)
            }
        }

        impl LLMTextRefining for $refiner {
            fn as_streaming_text_refining(&self) -> Option<&dyn StreamingTextRefining> {
                Some(self)
            }

            fn as_image_input_refining(&self) -> Option<&dyn ImageInputRefining> {
                Some(self)
            }
        }
    };
}

impl_refiner_traits!(AzureOpenAIRefiner);
impl_refiner_traits!(GoogleRefiner);
impl_refiner_traits!(AnthropicMessagesRefiner);

pub struct LLMCompositeRefineTranslator {
    refiner: Arc<dyn LLMTextRefining>,
    refinement_prompt_template: String,
    translation_prompt_template: String,
}

impl LLMCompositeRefineTranslator {
    pub fn new(
        refiner: Arc<dyn LLMTextRefining>,
        refinement_prompt_template: impl Into<String>,
        translation_prompt_template: impl Into<String>,
    ) -> Self {
        Self {
            refiner,
            refinement_prompt_template: refinement_prompt_template.into(),
            translation_prompt_template: translation_prompt_template.into(),
        }
    }

    pub fn parse_response(text: &str) -> Result<CompositeRefineTranslateResult, LLMRefinementError> {
        let json = response_json(extract_json_object_text(text).as_bytes(), "Composite LLM response")?;
        let (Some(refined), Some(translated)) = (
            json.get("refined_text").and_then(Value::as_str),
            json.get("translated_text").and_then(Value::as_str),
        ) else {
            return Err(shape_error(
                "Composite LLM response must contain string fields refined_text and translated_text",
            ));
        };
        let refined = swift_compat::trim_whitespaces_and_newlines(refined);
        let translated = swift_compat::trim_whitespaces_and_newlines(translated);
        if refined.is_empty() || translated.is_empty() {
            return Err(shape_error(
                "Composite LLM response fields refined_text and translated_text must not be empty",
            ));
        }
        Ok(CompositeRefineTranslateResult::new(refined, translated))
    }

    fn render_prompt(&self, request: &CompositeRefineTranslateRequest) -> String {
        let raw_text = &request.raw_text;
        let refinement_prompt =
            swift_compat::replacing_occurrences(&self.refinement_prompt_template, "{text}", raw_text);
        let translation_prompt = swift_compat::replacing_occurrences(
            &swift_compat::replacing_occurrences(
                &self.translation_prompt_template,
                "{target_language}",
                &request.target_language_name,
            ),
            "{text}",
            raw_text,
        );
        format!(
            "Source transcript:\n{raw_text}\n\nRefinement prompt:\n{refinement_prompt}\n\nTranslation prompt:\n{translation_prompt}\n\nReturn only JSON with refined_text and translated_text."
        )
    }
}

fn extract_json_object_text(text: &str) -> &str {
    let trimmed = swift_compat::trim_whitespaces_and_newlines(text);
    if swift_compat::has_prefix(trimmed, "{") && swift_compat::has_suffix(trimmed, "}") {
        return trimmed;
    }
    use unicode_segmentation::UnicodeSegmentation as _;
    let start = swift_compat::first_index_of(trimmed, "{");
    let end = trimmed.grapheme_indices(true).rev().find(|(_, character)| *character == "}").map(|(offset, _)| offset);
    match (start, end) {
        (Some(start), Some(end)) if start <= end => &trimmed[start..=end],
        _ => trimmed,
    }
}

#[async_trait::async_trait]
impl CompositeRefineTranslating for LLMCompositeRefineTranslator {
    async fn refine_and_translate_with(
        &self,
        request: &CompositeRefineTranslateRequest,
        on_progress: Option<ProgressHandler>,
    ) -> anyhow::Result<CompositeRefineTranslateResult> {
        let prompt = self.render_prompt(request);
        // Drives progress with the accumulated raw JSON-in-progress; extracts
        // refined_text/translated_text best-effort for DISPLAY ONLY. The committed
        // result is ALWAYS parsed strictly from the complete assembled response below.
        // Prefers the translated value once it begins, otherwise the refined value, and
        // the raw accumulated text when neither field has started yet.
        let display_progress: Option<ProgressHandler> = on_progress.map(|on_progress| {
            Arc::new(move |accumulated: String| {
                let display = partial_string_value("translated_text", &accumulated)
                    .or_else(|| partial_string_value("refined_text", &accumulated))
                    .unwrap_or(accumulated);
                on_progress(display);
            }) as ProgressHandler
        });
        let response = if let Some(image) = &request.image {
            let Some(image_refiner) = self.refiner.as_image_input_refining() else {
                return Err(shape_error(
                    "This LLM client cannot send images, so the screenshot cannot be sent.",
                )
                .into());
            };
            image_refiner.refine_image(&prompt, image, display_progress).await?
        } else {
            // Stream only when a progress sink is provided AND the underlying refiner
            // supports streaming. The streaming call is silently inert when
            // `streaming_enabled` is false (it delegates to the one-shot path).
            match (display_progress, self.refiner.as_streaming_text_refining()) {
                (Some(display_progress), Some(streaming_refiner)) => {
                    streaming_refiner.refine_streaming(&prompt, Some(display_progress)).await?
                }
                _ => self.refiner.refine(&prompt).await?,
            }
        };
        Ok(Self::parse_response(&response)?)
    }

    fn dispose(&self) {
        self.refiner.dispose();
    }
}

pub enum LLMRefinerFactory {}

impl LLMRefinerFactory {
    pub fn make_refiner(config: &LLMConfig) -> Result<Option<Arc<dyn LLMTextRefining>>, UntypeError> {
        Self::make(config, false)
    }

    /// Swift `makeTranslator(config:)` with the default system prompt.
    pub fn make_translator(config: &LLMConfig) -> Result<Option<Arc<dyn LLMTextRefining>>, UntypeError> {
        Self::make_translator_with(config, UntypePromptDefaults::TRANSLATION_SYSTEM_PROMPT)
    }

    /// Swift `makeTranslator(config:systemPrompt:)`.
    pub fn make_translator_with(
        config: &LLMConfig,
        system_prompt: &str,
    ) -> Result<Option<Arc<dyn LLMTextRefining>>, UntypeError> {
        Self::make(&with_system_prompt(config, system_prompt), false)
    }

    /// The LLM that answers a dictated request (the ask operator), with the
    /// default system prompt.
    pub fn make_asker(config: &LLMConfig) -> Result<Option<Arc<dyn LLMTextRefining>>, UntypeError> {
        Self::make_asker_with(config, UntypePromptDefaults::ASK_SYSTEM_PROMPT)
    }

    /// Swift `makeAsker(config:systemPrompt:)`.
    pub fn make_asker_with(
        config: &LLMConfig,
        system_prompt: &str,
    ) -> Result<Option<Arc<dyn LLMTextRefining>>, UntypeError> {
        let mut ask_config = with_system_prompt(config, system_prompt);
        ask_config.request_timeout_ms = config.ask_request_timeout_ms;
        ask_config.max_output_tokens = Some(config.ask_max_output_tokens);
        Self::make(&ask_config, true)
    }

    pub fn make_composite_refine_translator(
        config: &LLMConfig,
        prompts: &PromptConfig,
    ) -> Result<Option<Arc<dyn CompositeRefineTranslating>>, UntypeError> {
        let composite_config = with_system_prompt(config, &prompts.composite_system_prompt);
        let Some(refiner) = Self::make(&composite_config, false)? else {
            return Ok(None);
        };
        Ok(Some(Arc::new(LLMCompositeRefineTranslator::new(
            refiner,
            prompts.composite_refinement_prompt_template.clone(),
            prompts.composite_translation_prompt_template.clone(),
        ))))
    }

    /// `thinking`: whether a DeepSeek or Gemini client keeps its thinking
    /// on (Ask) or turns it off / low (refine, translate, combined call).
    /// None when the language model is switched off.
    fn make(config: &LLMConfig, thinking: bool) -> Result<Option<Arc<dyn LLMTextRefining>>, UntypeError> {
        if !config.enabled {
            return Ok(None);
        }
        Ok(Some(match &config.provider_config {
            ProviderConfig::AzureOpenAI { .. } | ProviderConfig::OpenAICompatible { .. } => {
                Arc::new(AzureOpenAIRefiner::new(config)?.with_thinking(thinking))
            }
            ProviderConfig::Google { .. } => Arc::new(GoogleRefiner::new(config)?.with_thinking(thinking)),
            ProviderConfig::Anthropic { .. } => Arc::new(AnthropicMessagesRefiner::new(config)?),
            ProviderConfig::Unimplemented { provider } => {
                return Err(UntypeError::invalid_configuration(not_implemented_hint(*provider)));
            }
        }))
    }
}

/// The copy the factory makes of a configuration. Swift leaves the two Ask
/// settings of the copy at their defaults; no refiner reads them.
fn with_system_prompt(config: &LLMConfig, system_prompt: &str) -> LLMConfig {
    LLMConfig {
        system_prompt: system_prompt.to_string(),
        ask_max_output_tokens: LLMConfig::DEFAULT_ASK_MAX_OUTPUT_TOKENS,
        ask_request_timeout_ms: LLMConfig::DEFAULT_ASK_REQUEST_TIMEOUT_MS,
        ..config.clone()
    }
}

fn not_implemented_hint(provider: LLMProvider) -> String {
    match provider {
        LLMProvider::OpenAI => "Provider 'openai' is not implemented in v1. To enable, set OPENAI_API_KEY and add the OpenAI refiner. Use --llm-provider azure-openai for now.".to_string(),
        LLMProvider::AzureAIInference => "Provider 'azure-ai-inference' is not implemented in v1. To enable, set AZURE_AI_INFERENCE_ENDPOINT and AZURE_AI_INFERENCE_API_KEY and add the refiner.".to_string(),
        LLMProvider::Ollama => "Provider 'ollama' is not implemented in v1. To enable, set OLLAMA_HOST and add the Ollama refiner.".to_string(),
        LLMProvider::Litellm => "Provider 'litellm' is not implemented in v1. To enable, set LITELLM_BASE_URL and LITELLM_API_KEY and add the refiner.".to_string(),
        LLMProvider::OpenAICompat => "Provider 'openai-compat' is not implemented in v1. To enable, set OPENAI_COMPAT_BASE_URL and OPENAI_COMPAT_API_KEY and add the refiner.".to_string(),
        LLMProvider::AzureOpenAI
        | LLMProvider::Google
        | LLMProvider::Anthropic
        | LLMProvider::AzureAnthropic
        | LLMProvider::Deepseek => {
            format!("Provider '{}' is implemented but was resolved as an unimplemented provider.", provider.as_str())
        }
    }
}

// What the three refiners share; in Swift each has its own copy of the first
// four, word for word the same.

fn check_disposed(disposed: &AtomicBool, message: &str) -> Result<(), LLMRefinementError> {
    if disposed.load(Ordering::SeqCst) {
        return Err(LLMRefinementError::new(message, LLMRefinementFailureKind::Network));
    }
    Ok(())
}

fn write_verbose(action: &str, text: &str, provider_label: &str) {
    let _ = std::io::stderr().write_all(
        format!("[untype] llm: {action} {} chars via {provider_label}\n", swift_compat::count(text)).as_bytes(),
    );
}

/// `perform` and `validateHTTP`: the body of a 2xx answer.
async fn perform(
    http_client: &dyn LLMHTTPClient,
    request: LLMHTTPRequest,
    timeout_ms: i64,
) -> Result<Bytes, LLMRefinementError> {
    let response = http_client.perform(request, timeout_ms).await.map_err(refinement_error)?;
    if !(200..300).contains(&response.status_code) {
        return Err(LLMRefinementError::http(response.status_code, &utf8_text(&response.body)));
    }
    Ok(response.body)
}

fn post_request(raw_url: &str, invalid_message: &str) -> Result<LLMHTTPRequest, LLMRefinementError> {
    let Some(url) = swift_compat::url_string(raw_url) else {
        return Err(LLMRefinementError::new(
            format!("{invalid_message}: {raw_url}"),
            LLMRefinementFailureKind::Network,
        ));
    };
    let mut request = LLMHTTPRequest::new(url);
    request.http_method = "POST".to_string();
    Ok(request)
}

/// `JSONSerialization.data(withJSONObject:)` without options.
///
/// PORT-NOTE: Swift writes the keys in the order of its dictionaries, which
/// changes from run to run; here they are in the order the code sets them.
fn json_body(body: &Value) -> Bytes {
    Bytes::from(swift_json::serialize(body, swift_json::Options::NONE))
}

fn response_json(data: &[u8], subject: &str) -> Result<Value, LLMRefinementError> {
    swift_compat::json_object(data).ok_or_else(|| {
        shape_error(format!(
            "{subject} was not valid JSON: The data couldn’t be read because it isn’t in the correct format."
        ))
    })
}

/// `try? JSONDecoder().decode(T.self, from: Data(payload.utf8))`.
fn decode<T: serde::de::DeserializeOwned>(payload: &str) -> Option<T> {
    // A `serde_json::Value` array would also fill a struct; Swift wants an object.
    let value = swift_compat::parse_json(payload.as_bytes()).filter(Value::is_object)?;
    serde_json::from_value(value).ok()
}

fn report(on_progress: &Option<ProgressHandler>, accumulated: &str) {
    if let Some(on_progress) = on_progress {
        on_progress(accumulated.to_string());
    }
}

fn shape_error(message: impl Into<String>) -> LLMRefinementError {
    LLMRefinementError::new(message, LLMRefinementFailureKind::Shape)
}

/// `value as? [[String: Any]]`: None when one element is not an object.
fn dictionaries(value: Option<&Value>) -> Option<Vec<&Map<String, Value>>> {
    value?.as_array()?.iter().map(Value::as_object).collect()
}

fn string_field<'a>(object: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    object.get(key)?.as_str()
}

/// `(value as? Bool) == true`; the number 1 bridges to `true`.
fn is_true(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(value)) => *value,
        Some(Value::Number(number)) => number.as_f64() == Some(1.0),
        _ => false,
    }
}

/// `catch let error as LLMRefinementError { throw error } catch { throw
/// mapTransportError(error) }`.
fn refinement_error(error: anyhow::Error) -> LLMRefinementError {
    error.downcast::<LLMRefinementError>().unwrap_or_else(|error| map_transport_error(&error))
}

fn map_transport_error(error: &anyhow::Error) -> LLMRefinementError {
    let description = swift_compat::localized_description(error);
    let timed_out = match error.downcast_ref::<URLError>() {
        Some(url_error) => url_error.code == URLError::TIMED_OUT || url_error.code == URLError::CANCELLED,
        // PORT-NOTE: `localizedCaseInsensitiveContains`, for an English needle.
        None => description.to_lowercase().contains("timed out"),
    };
    if timed_out {
        return LLMRefinementError::new(
            format!("LLM request timeout: {description}"),
            LLMRefinementFailureKind::Timeout,
        );
    }
    LLMRefinementError::new(format!("LLM request network: {description}"), LLMRefinementFailureKind::Network)
}

/// Best-effort: returns the current (possibly partial) string value of `key` from an
/// in-progress JSON object. Returns None if the key/value has not started yet. Escape-aware:
/// handles `\" \\ \/ \n \t \r \b \f` and complete `\uXXXX`; defers an incomplete `\uXXXX`
/// at the buffer tail; returns the decoded-so-far value for an unterminated string.
/// DISPLAY ONLY: must never feed the final committed result.
#[doc(hidden)]
pub fn partial_string_value(key: &str, json: &str) -> Option<String> {
    let scalars: Vec<char> = json.chars().collect();
    let n = scalars.len();
    let mut i = 0;

    fn skip_whitespace(scalars: &[char], i: &mut usize) {
        while matches!(scalars.get(*i), Some(' ' | '\n' | '\t' | '\r')) {
            *i += 1;
        }
    }

    // Reads a JSON string starting at the opening quote scalars[i] == '"'.
    // `allow_unterminated` returns what has streamed so far if the closing quote
    // (or a complete escape) has not yet arrived.
    fn read_string(scalars: &[char], i: &mut usize, allow_unterminated: bool) -> Option<String> {
        let n = scalars.len();
        if scalars.get(*i) != Some(&'"') {
            return None;
        }
        *i += 1;
        let mut out = String::new();
        while *i < n {
            let c = scalars[*i];
            if c == '\\' {
                *i += 1;
                if *i >= n {
                    return allow_unterminated.then_some(out); // dangling backslash mid-stream
                }
                match scalars[*i] {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'r' => out.push('\r'),
                    'b' => out.push('\u{08}'),
                    'f' => out.push('\u{0C}'),
                    'u' => {
                        // Need 4 hex digits; if not all arrived yet, stop best-effort.
                        if *i + 4 >= n {
                            return allow_unterminated.then_some(out);
                        }
                        let hex: String = scalars[*i + 1..=*i + 4].iter().collect();
                        out.extend(uint32_from_hex(&hex).and_then(char::from_u32));
                        *i += 4;
                    }
                    other => out.push(other), // `"`, `\`, `/`; unknown escape: keep literal
                }
                *i += 1;
            } else if c == '"' {
                *i += 1; // advance past the closing quote
                return Some(out); // closed
            } else {
                out.push(c);
                *i += 1;
            }
        }
        allow_unterminated.then_some(out) // ran out of text mid-value
    }

    // Walk the buffer looking for the `"key"` token immediately followed by `:`.
    while i < n {
        if scalars[i] != '"' {
            i += 1;
            continue;
        }
        // `read_string` always moves past the opening quote.
        let found = read_string(&scalars, &mut i, false)
            .is_some_and(|name| swift_compat::compare_strings(&name, key).is_eq());
        if found {
            skip_whitespace(&scalars, &mut i);
            if scalars.get(i) != Some(&':') {
                continue;
            }
            i += 1;
            skip_whitespace(&scalars, &mut i);
            return read_string(&scalars, &mut i, true);
        }
    }
    None
}

/// `UInt32(text, radix: 16)`: like Rust's, but `-0` is also 0.
fn uint32_from_hex(text: &str) -> Option<u32> {
    match text.strip_prefix('-') {
        Some(digits) => u32::from_str_radix(digits, 16).ok().filter(|value| *value == 0 && !digits.starts_with('+')),
        None => u32::from_str_radix(text, 16).ok(),
    }
}

/// `CharacterSet.urlPathAllowed` without `/`.
fn percent_encode_path_component(value: &str) -> String {
    swift_compat::adding_percent_encoding(value, |byte| {
        swift_compat::is_url_query_allowed(byte) && byte != b'?' && byte != b'/'
    })
}

fn percent_encode_query_value(value: &str) -> String {
    swift_compat::adding_percent_encoding(value, swift_compat::is_url_query_allowed)
}

fn truncate(value: &str, max: usize) -> String {
    if swift_compat::count(value) <= max {
        return value.to_string();
    }
    format!("{}...", swift_compat::prefix(value, max))
}

fn trimming_trailing_slashes(value: &str) -> String {
    let mut result = value;
    while let Some(shorter) = swift_compat::strip_suffix(result, "/") {
        result = shorter;
    }
    result.to_string()
}

fn utf8_text(data: &[u8]) -> String {
    swift_compat::string_from_utf8_data(data).unwrap_or_else(|| "<unreadable body>".to_string())
}
