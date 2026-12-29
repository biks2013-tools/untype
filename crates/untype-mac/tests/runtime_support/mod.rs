//! What the tests of the runtime group share: the mocks the Swift test files
//! each declare for themselves, and the reading of protocol events.
#![allow(dead_code)]

use std::sync::{Arc, Mutex};

use futures_util::FutureExt as _;
use futures_util::future::BoxFuture;
use serde_json::Value;
use untype_core::llm_refiners::{
    CompositeRefineTranslateRequest, CompositeRefineTranslateResult, CompositeRefineTranslating, ImageInputRefining,
    LLMImageAttachment, LLMTextRefining, ProgressHandler, StreamingTextRefining,
};
use untype_core::protocol_jsonl_writer::JsonlProtocolWriter;
use untype_core::resolved_config::{MarkerConfig, OperatorState, OutputMode};
use untype_core::stream_writer::MemoryOutput;
use untype_core::text_refining::TextRefining;
use untype_core::transcript_renderer::TranscriptRenderer;
use untype_mac::voice_agent_protocol_controller::{ProtocolControllerDiagnostics, TextDelivery};

pub fn markers(section_end_aliases: &[&str]) -> MarkerConfig {
    MarkerConfig::new(
        "command",
        "command send",
        section_end_aliases.iter().map(|alias| alias.to_string()).collect(),
        "command cancel",
        "literal phrase",
    )
}

pub fn all_off() -> OperatorState {
    OperatorState::new(false, false, false, false)
}

/// `TranscriptRenderer(output:mode: .append, isTTY: false)`.
pub fn renderer(output: &Arc<MemoryOutput>) -> Arc<TranscriptRenderer> {
    Arc::new(TranscriptRenderer::new(output.clone(), OutputMode::Append, false))
}

/// The same with an output nobody reads.
pub fn no_renderer() -> Arc<TranscriptRenderer> {
    renderer(&Arc::new(MemoryOutput::new()))
}

pub fn writer(output: &Arc<MemoryOutput>) -> Option<Arc<JsonlProtocolWriter>> {
    Some(Arc::new(JsonlProtocolWriter::new(output.clone())))
}

pub fn output() -> Arc<MemoryOutput> {
    Arc::new(MemoryOutput::new())
}

/// `ProtocolControllerDiagnostics(write: { line, _ in diagnostics.write(line + "\n") })`.
pub fn diagnostics_to(output: &Arc<MemoryOutput>) -> ProtocolControllerDiagnostics {
    use untype_core::stream_writer::TextOutput as _;
    let output = output.clone();
    ProtocolControllerDiagnostics::new(Arc::new(move |line, _| output.write(&format!("{line}\n"))))
}

/// A list a closure adds to and the test reads.
#[derive(Clone)]
pub struct Collected<T>(Arc<Mutex<Vec<T>>>);

impl<T: Clone + Send + 'static> Collected<T> {
    pub fn new() -> Self {
        Self(Arc::new(Mutex::new(Vec::new())))
    }

    pub fn append(&self, value: T) {
        self.0.lock().unwrap().push(value);
    }

    pub fn values(&self) -> Vec<T> {
        self.0.lock().unwrap().clone()
    }

    pub fn len(&self) -> usize {
        self.0.lock().unwrap().len()
    }
}

/// A `clipboardWriter` or `inputWriter` that keeps what it is given.
pub fn delivery_to(texts: &Collected<String>) -> TextDelivery {
    let texts = texts.clone();
    Arc::new(move |text| {
        texts.append(text);
        async { Ok(()) }.boxed()
    })
}

pub fn protocol_events(text: &str) -> Vec<Value> {
    text.split('\n').filter(|line| !line.is_empty()).map(|line| serde_json::from_str(line).unwrap()).collect()
}

pub fn event_types(events: &[Value]) -> Vec<&str> {
    events.iter().filter_map(|event| event["type"].as_str()).collect()
}

/// `events.first { $0["type"] == type }`.
pub fn first_event(output: &MemoryOutput, kind: &str) -> Value {
    protocol_events(&output.text()).into_iter().find(|event| event["type"] == kind).unwrap_or(Value::Null)
}

/// The `output_text` of the last `section.processed`.
pub fn processed_output(output: &MemoryOutput) -> Option<String> {
    let events = protocol_events(&output.text());
    events
        .iter()
        .rfind(|event| event["type"] == "section.processed")
        .and_then(|event| event["output_text"].as_str())
        .map(str::to_string)
}

type Handler = Box<dyn Fn(&str) -> anyhow::Result<String> + Send + Sync>;

/// A refiner that is neither streaming nor able to send images.
pub struct MockRefiner {
    handler: Handler,
    calls: Collected<String>,
}

impl MockRefiner {
    pub fn new(handler: impl Fn(&str) -> anyhow::Result<String> + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self { handler: Box::new(handler), calls: Collected::new() })
    }

    /// Always the same answer.
    pub fn reply(reply: &str) -> Arc<Self> {
        let reply = reply.to_string();
        Self::new(move |_| Ok(reply.clone()))
    }

    /// Fails the test when called (Swift `Issue.record`).
    pub fn never(message: &'static str) -> Arc<Self> {
        Self::new(move |_| panic!("{message}"))
    }

    pub fn calls(&self) -> Vec<String> {
        self.calls.values()
    }
}

#[async_trait::async_trait]
impl TextRefining for MockRefiner {
    async fn refine(&self, text: &str) -> anyhow::Result<String> {
        self.calls.append(text.to_string());
        (self.handler)(text)
    }
}

impl LLMTextRefining for MockRefiner {}

/// Drives `on_progress` with the chunks, then gives the final result.
pub struct MockStreamingRefiner {
    final_result: String,
    progress_chunks: Vec<String>,
    pub calls: Collected<String>,
    pub streaming_calls: Collected<String>,
}

impl MockStreamingRefiner {
    pub fn new(final_result: &str, progress_chunks: &[&str]) -> Arc<Self> {
        Arc::new(Self {
            final_result: final_result.to_string(),
            progress_chunks: progress_chunks.iter().map(|chunk| chunk.to_string()).collect(),
            calls: Collected::new(),
            streaming_calls: Collected::new(),
        })
    }
}

#[async_trait::async_trait]
impl TextRefining for MockStreamingRefiner {
    async fn refine(&self, text: &str) -> anyhow::Result<String> {
        self.calls.append(text.to_string());
        Ok(self.final_result.clone())
    }
}

#[async_trait::async_trait]
impl StreamingTextRefining for MockStreamingRefiner {
    async fn refine_streaming(&self, text: &str, on_progress: Option<ProgressHandler>) -> anyhow::Result<String> {
        self.streaming_calls.append(text.to_string());
        if let Some(on_progress) = on_progress {
            for chunk in &self.progress_chunks {
                on_progress(chunk.clone());
            }
        }
        Ok(self.final_result.clone())
    }
}

impl LLMTextRefining for MockStreamingRefiner {
    fn as_streaming_text_refining(&self) -> Option<&dyn StreamingTextRefining> {
        Some(self)
    }
}

/// Records each call and the image sent with it.
#[derive(Default)]
pub struct ImageRecordingRefiner {
    calls: Mutex<Vec<(String, Option<LLMImageAttachment>)>>,
}

impl ImageRecordingRefiner {
    pub fn calls(&self) -> Vec<(String, Option<LLMImageAttachment>)> {
        self.calls.lock().unwrap().clone()
    }
}

#[async_trait::async_trait]
impl TextRefining for ImageRecordingRefiner {
    async fn refine(&self, text: &str) -> anyhow::Result<String> {
        self.calls.lock().unwrap().push((text.to_string(), None));
        Ok(format!("out: {text}"))
    }
}

#[async_trait::async_trait]
impl ImageInputRefining for ImageRecordingRefiner {
    async fn refine_image(
        &self,
        text: &str,
        image: &LLMImageAttachment,
        _on_progress: Option<ProgressHandler>,
    ) -> anyhow::Result<String> {
        self.calls.lock().unwrap().push((text.to_string(), Some(image.clone())));
        Ok(format!("out: {text}"))
    }
}

impl LLMTextRefining for ImageRecordingRefiner {
    fn as_image_input_refining(&self) -> Option<&dyn ImageInputRefining> {
        Some(self)
    }
}

type CompositeHandler =
    Box<dyn Fn(&CompositeRefineTranslateRequest) -> anyhow::Result<CompositeRefineTranslateResult> + Send + Sync>;

/// Implements only the base method.
pub struct MockComposite {
    handler: CompositeHandler,
    pub requests: Collected<CompositeRefineTranslateRequest>,
}

impl MockComposite {
    pub fn new(
        handler: impl Fn(&CompositeRefineTranslateRequest) -> anyhow::Result<CompositeRefineTranslateResult>
        + Send
        + Sync
        + 'static,
    ) -> Arc<Self> {
        Arc::new(Self { handler: Box::new(handler), requests: Collected::new() })
    }
}

#[async_trait::async_trait]
impl CompositeRefineTranslating for MockComposite {
    async fn refine_and_translate(
        &self,
        request: &CompositeRefineTranslateRequest,
    ) -> anyhow::Result<CompositeRefineTranslateResult> {
        self.requests.append(request.clone());
        (self.handler)(request)
    }
}

/// A future ready with `value`, for the closures the runtime awaits.
pub fn ready<T: Send + 'static>(value: T) -> BoxFuture<'static, T> {
    async move { value }.boxed()
}
