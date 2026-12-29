//! Not in the Swift tests: `fixtures/runtime_group.json` holds 1707 scripted
//! sessions of the real Swift `VoiceAgentProtocolController` and
//! `TranscriptionSessionRuntime` with mocks, and the one ordered list of all
//! they did: protocol lines, rendered text, diagnostics, events, every call
//! of a model, the clipboard, the focused input, the microphone and the
//! speech provider with its arguments, and the latency records (which
//! durations are set, not their values). The port must do the same in the
//! same order.
#![cfg(feature = "runtime")]

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use bytes::Bytes;
use futures_util::{FutureExt as _, StreamExt as _};
use serde_json::Value;
use untype_core::exit_code::ExitCode;
use untype_core::llm_failure_notice::{LLMIdentity, LLMOperatorFailure, LLMSlot};
use untype_core::llm_refiners::{
    CompositeRefineTranslateRequest, CompositeRefineTranslateResult, CompositeRefineTranslating, ImageInputRefining,
    LLMImageAttachment, LLMRefinementError, LLMRefinementFailureKind, LLMTextRefining, ProgressHandler,
    StreamingTextRefining,
};
use untype_core::protocol_jsonl_writer::{JsonlProtocolWriter, ProtocolLanguage};
use untype_core::protocol_state_machine::{OperatorKey, ProtocolSettingsSnapshot};
use untype_core::resolved_config::{
    InteractionMode, LLMProvider, MarkerConfig, OperatorState, OutputMode, TranslationPolicy,
};
use untype_core::stream_writer::TextOutput;
use untype_core::swift_compat::{self, dispatch_uptime_nanoseconds, localized_description};
use untype_core::swift_json;
use untype_core::text_refining::TextRefining;
use untype_core::transcript_renderer::TranscriptRenderer;
use untype_core::transcription_session_types::{
    AudioSourceEventHandlers, RuntimeAudioGate, RuntimeAudioSource, RuntimeTranscriber, TranscriberEventHandlers,
    TranscriptionSessionEvent,
};
use untype_core::untype_error::UntypeError;
use untype_mac::focused_input_delivery::{FocusedInputDeliveryError, FocusedInputDeliveryResult};
use untype_mac::release_latency_logger::{
    ProtocolSubmissionSummary, ReleaseLatencyFocusedInput, ReleaseLatencyLogRecord, ReleaseLatencyLogWriting,
    ReleaseLatencyReleaseMarker,
};
use untype_mac::sentence_context::SentenceSpan;
use untype_mac::transcription_session_runtime::{TranscriptionSessionRuntime, TranscriptionSessionRuntimeOptions};
use untype_mac::untype_turn_context::{
    AskConversation, AskExchange, SelectionRole, UntypeTurnContext, WindowScreenshot,
};
use untype_mac::voice_agent_protocol_controller::{
    EndProtocolSessionOptions, ProtocolControllerDiagnostics, ProtocolLLMClients, VoiceAgentProtocolController,
    detect_protocol_language, target_language_for,
};
use untype_mac::window_text_capture::WindowText;

static FIXTURE: LazyLock<Value> = LazyLock::new(|| {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/runtime_group.json");
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
});

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<String>>>);

impl Log {
    fn add(&self, line: impl Into<String>) {
        self.0.lock().unwrap().push(line.into());
    }
}

fn text<'a>(object: &'a Value, key: &str) -> Option<&'a str> {
    object.get(key).and_then(Value::as_str)
}

fn owned(object: &Value, key: &str) -> Option<String> {
    text(object, key).map(str::to_string)
}

fn flag(object: &Value, key: &str) -> bool {
    object.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn list<'a>(object: &'a Value, key: &str) -> &'a [Value] {
    object.get(key).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn yes_no(value: bool) -> &'static str {
    if value { "true" } else { "false" }
}

fn w(warning: bool) -> &'static str {
    if warning { "w" } else { "i" }
}

/// `llm:kind:text`, `http:status:body`, `untype:code:text`,
/// `delivery:code:text`, `plain::text`.
fn error(spec: &str) -> anyhow::Error {
    let mut parts = spec.splitn(3, ':');
    let (kind, code, message) = (parts.next().unwrap(), parts.next().unwrap(), parts.next().unwrap());
    match kind {
        "llm" => LLMRefinementError::new(message, LLMRefinementFailureKind::from_raw(code).unwrap()).into(),
        "http" => LLMRefinementError::http(code.parse().unwrap(), message).into(),
        "untype" => UntypeError::new(code, message, ExitCode::ProviderNetwork).into(),
        "delivery" => {
            let mut error = FocusedInputDeliveryError::new(message);
            error.code = (!code.is_empty()).then(|| code.to_string());
            error.into()
        }
        _ => anyhow::anyhow!("{message}"),
    }
}

fn fail_if(spec: &Value, key: &str) -> anyhow::Result<()> {
    text(spec, key).map_or(Ok(()), |spec| Err(error(spec)))
}

async fn pause(spec: &Value, key: &str) {
    if let Some(milliseconds) = spec.get(key).and_then(Value::as_u64) {
        tokio::time::sleep(Duration::from_millis(milliseconds)).await;
    }
}

struct Out {
    log: Log,
    tag: &'static str,
}

impl TextOutput for Out {
    fn write(&self, text: &str) {
        self.log.add(format!("{} {text}", self.tag));
    }
}

fn image_text(image: Option<&LLMImageAttachment>) -> String {
    image.map_or("none".to_string(), |image| {
        format!("{}/{}/{}x{}", image.data.len(), image.media_type, image.pixel_width, image.pixel_height)
    })
}

struct Mock {
    log: Log,
    name: String,
    spec: Value,
}

impl Mock {
    async fn answer(&self, text_in: &str, progress: Option<ProgressHandler>) -> anyhow::Result<String> {
        pause(&self.spec, "delay").await;
        if let Some(progress) = progress {
            for chunk in list(&self.spec, "chunks") {
                progress(chunk.as_str().unwrap().to_string());
            }
        }
        fail_if(&self.spec, "error")?;
        Ok(text(&self.spec, "reply").unwrap().replace("{in}", text_in))
    }
}

#[async_trait::async_trait]
impl TextRefining for Mock {
    async fn refine(&self, text: &str) -> anyhow::Result<String> {
        self.log.add(format!("{}.refine {text}", self.name));
        self.answer(text, None).await
    }

    fn dispose(&self) {
        self.log.add(format!("{}.dispose", self.name));
    }
}

#[async_trait::async_trait]
impl StreamingTextRefining for Mock {
    async fn refine_streaming(&self, text: &str, progress: Option<ProgressHandler>) -> anyhow::Result<String> {
        self.log.add(format!("{}.stream {text}", self.name));
        self.answer(text, progress).await
    }
}

#[async_trait::async_trait]
impl ImageInputRefining for Mock {
    async fn refine_image(
        &self,
        text: &str,
        image: &LLMImageAttachment,
        progress: Option<ProgressHandler>,
    ) -> anyhow::Result<String> {
        self.log.add(format!("{}.image {} {text}", self.name, image_text(Some(image))));
        self.answer(text, progress).await
    }
}

impl LLMTextRefining for Mock {
    fn as_streaming_text_refining(&self) -> Option<&dyn StreamingTextRefining> {
        matches!(text(&self.spec, "kind"), Some("stream" | "both")).then_some(self as _)
    }

    fn as_image_input_refining(&self) -> Option<&dyn ImageInputRefining> {
        matches!(text(&self.spec, "kind"), Some("image" | "both")).then_some(self as _)
    }
}

fn mock(log: &Log, name: &str, spec: Option<&Value>) -> Option<Arc<dyn LLMTextRefining>> {
    Some(Arc::new(Mock { log: log.clone(), name: name.to_string(), spec: spec?.clone() }))
}

impl Mock {
    fn combined(
        &self,
        how: &str,
        request: &CompositeRefineTranslateRequest,
        progress: Option<ProgressHandler>,
    ) -> anyhow::Result<CompositeRefineTranslateResult> {
        self.log.add(format!(
            "{}.{how} [{}] {} {}",
            self.name,
            request.target_language_name,
            image_text(request.image.as_ref()),
            request.raw_text
        ));
        if let Some(progress) = progress {
            for chunk in list(&self.spec, "chunks") {
                progress(chunk.as_str().unwrap().to_string());
            }
        }
        fail_if(&self.spec, "error")?;
        Ok(CompositeRefineTranslateResult::new(
            text(&self.spec, "refined").unwrap(),
            text(&self.spec, "reply").unwrap(),
        ))
    }
}

/// Implements only the base method.
struct CompositePlain(Mock);

#[async_trait::async_trait]
impl CompositeRefineTranslating for CompositePlain {
    async fn refine_and_translate(
        &self,
        request: &CompositeRefineTranslateRequest,
    ) -> anyhow::Result<CompositeRefineTranslateResult> {
        self.0.combined("base", request, None)
    }

    fn dispose(&self) {
        TextRefining::dispose(&self.0);
    }
}

struct CompositeStream(Mock);

#[async_trait::async_trait]
impl CompositeRefineTranslating for CompositeStream {
    async fn refine_and_translate_with(
        &self,
        request: &CompositeRefineTranslateRequest,
        progress: Option<ProgressHandler>,
    ) -> anyhow::Result<CompositeRefineTranslateResult> {
        self.0.combined("stream", request, progress)
    }

    fn dispose(&self) {
        TextRefining::dispose(&self.0);
    }
}

fn composite(log: &Log, name: &str, spec: Option<&Value>) -> Option<Arc<dyn CompositeRefineTranslating>> {
    let mock = Mock { log: log.clone(), name: name.to_string(), spec: spec?.clone() };
    if text(&mock.spec, "kind") == Some("stream") {
        Some(Arc::new(CompositeStream(mock)))
    } else {
        Some(Arc::new(CompositePlain(mock)))
    }
}

fn durations(values: &[(&str, Option<f64>)]) -> String {
    values
        .iter()
        .filter_map(|(name, value)| {
            value.map(|value| {
                if value == 0.0 {
                    format!("{name}=0")
                } else if value > 0.0 {
                    name.to_string()
                } else {
                    format!("{name}<0")
                }
            })
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn focused(focused: Option<&ReleaseLatencyFocusedInput>) -> String {
    focused.map_or("nil".to_string(), |focused| {
        swift_json::encode(focused, swift_json::Options::SORTED_KEYS_WITHOUT_ESCAPING_SLASHES).unwrap()
    })
}

fn describe_summary(summary: &ProtocolSubmissionSummary) -> String {
    format!(
        "sections={} ms={} focused={}",
        summary.sections_processed,
        durations(&[
            ("operators", summary.operator_processing_ms),
            ("refine", summary.refine_ms),
            ("translate", summary.translate_ms),
            ("ask", summary.ask_ms),
            ("clipboard", summary.clipboard_ms),
            ("input", summary.focused_input_ms),
        ]),
        focused(summary.focused_input.as_ref())
    )
}

fn describe_snapshot(snapshot: &ProtocolSettingsSnapshot) -> String {
    let on: Vec<&str> = OperatorKey::ALL_CASES
        .into_iter()
        .filter(|key| snapshot.operators.value(*key))
        .map(OperatorKey::as_str)
        .collect();
    format!("{} {}", on.join(","), snapshot.translation_policy.as_str())
}

fn describe_failure(failure: &LLMOperatorFailure) -> String {
    let llm = failure.llm.as_ref().map_or("nil".to_string(), |llm| {
        format!("{}/{}/{}", llm.slot.as_str(), llm.provider.as_str(), llm.model)
    });
    format!("steps={} llm={llm} cause={} detail={}", failure.steps.raw_value, failure.cause.tag(), failure.detail)
}

struct Logger {
    log: Log,
    fails: Option<String>,
}

impl ReleaseLatencyLogWriting for Logger {
    fn append(&self, record: &ReleaseLatencyLogRecord) -> anyhow::Result<()> {
        let id_ok = record.turn_id.len() == 36 && record.turn_id == record.turn_id.to_uppercase();
        let stamp = if record.release_timestamp == "MARK" {
            "MARK".to_string()
        } else {
            format!("len{}", record.release_timestamp.len())
        };
        let ms = &record.durations_ms;
        self.log.add(format!(
            "latency v{} id={} at={stamp} trigger={} stt={} quick={} source={} outcome={} total={} ms={} sections={} focused={} error={}|{}",
            record.schema_version,
            yes_no(id_ok),
            record.trigger,
            record.stt_provider,
            yes_no(record.quick_close),
            record.text_source,
            record.outcome,
            yes_no(record.total_ms >= 0.0),
            durations(&[
                ("commit", ms.provider_commit_request_ms),
                ("final_wait", ms.provider_final_wait_ms),
                ("scheduling", ms.runtime_scheduling_ms),
                ("submission", ms.protocol_submission_ms),
                ("operators", ms.protocol_operator_processing_ms),
                ("refine", ms.refine_ms),
                ("translate", ms.translate_ms),
                ("ask", ms.ask_ms),
                ("clipboard", ms.clipboard_ms),
                ("input", ms.focused_input_ms),
            ]),
            record.sections_processed,
            focused(Some(&record.focused_input)),
            record.error_code.as_deref().unwrap_or("nil"),
            record.error_message.as_deref().unwrap_or("nil"),
        ));
        self.fails.as_deref().map_or(Ok(()), |spec| Err(error(spec)))
    }
}

struct Audio {
    log: Log,
    spec: Value,
    handlers: Mutex<Option<AudioSourceEventHandlers>>,
}

#[async_trait::async_trait]
impl RuntimeAudioSource for Audio {
    async fn start(&self, handlers: AudioSourceEventHandlers) -> anyhow::Result<()> {
        self.log.add("audio.start");
        *self.handlers.lock().unwrap() = Some(handlers);
        pause(&self.spec, "start_delay").await;
        fail_if(&self.spec, "start_error")?;
        self.log.add("audio.started");
        Ok(())
    }

    async fn stop(&self) -> anyhow::Result<()> {
        self.log.add("audio.stop");
        fail_if(&self.spec, "stop_error")
    }
}

struct Stt {
    log: Log,
    spec: Value,
    handlers: Mutex<Option<TranscriberEventHandlers>>,
}

impl Stt {
    fn handlers(&self) -> Option<TranscriberEventHandlers> {
        self.handlers.lock().unwrap().clone()
    }

    /// Runs `report` with the text under `key` after the delay, as a task.
    fn later<F>(&self, key: &str, delay_key: &str, report: impl FnOnce(TranscriberEventHandlers, String) -> F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let (Some(value), Some(handlers)) = (owned(&self.spec, key), self.handlers()) else { return };
        let delay = self.spec.get(delay_key).and_then(Value::as_u64).unwrap_or(0);
        let report = report(handlers, value);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(delay)).await;
            report.await;
        });
    }
}

#[async_trait::async_trait]
impl RuntimeTranscriber for Stt {
    fn set_handlers(&self, handlers: TranscriberEventHandlers) {
        self.log.add("stt.handlers");
        *self.handlers.lock().unwrap() = Some(handlers);
    }

    async fn start(&self) -> anyhow::Result<()> {
        self.log.add("stt.start");
        pause(&self.spec, "start_delay").await;
        fail_if(&self.spec, "start_error")?;
        self.log.add("stt.started");
        Ok(())
    }

    async fn push_audio(&self, pcm: Bytes) -> anyhow::Result<()> {
        let hex: String = pcm.iter().map(|byte| format!("{byte:02x}")).collect();
        self.log.add(format!("stt.push {hex}"));
        fail_if(&self.spec, "push_error")
    }

    async fn commit(&self) -> anyhow::Result<()> {
        self.log.add("stt.commit");
        fail_if(&self.spec, "commit_error")?;
        self.later("partial_after_commit", "partial_delay", |h, value| async move { (h.partial)(value) });
        self.later("final_after_commit", "final_delay", |h, value| async move { (h.r#final)(value).await });
        self.later("error_after_commit", "final_delay", |h, value| async move { (h.error)(error(&value)).await });
        Ok(())
    }

    async fn stop(&self) -> anyhow::Result<()> {
        self.log.add("stt.stop");
        fail_if(&self.spec, "stop_error")
    }
}

struct Gate {
    log: Log,
    open: Mutex<bool>,
}

impl RuntimeAudioGate for Gate {
    fn is_open(&self) -> bool {
        *self.open.lock().unwrap()
    }

    fn observe_audio_samples(&self, pcm: &[u8]) {
        self.log.add(format!("gate.observe {}", pcm.len()));
    }
}

fn describe_event(event: &TranscriptionSessionEvent) -> String {
    match event {
        TranscriptionSessionEvent::StateChanged(state, reason) => {
            format!("state {} {}", state.as_str(), reason.as_deref().unwrap_or("nil"))
        }
        TranscriptionSessionEvent::Ready { message } => format!("ready {message}"),
        TranscriptionSessionEvent::Diagnostic { message, warning } => format!("diagnostic {} {message}", w(*warning)),
        TranscriptionSessionEvent::AudioActivity(activity) => format!(
            "audio {} {} {}",
            (activity.peak * 1_000_000.0).round() as i64,
            activity.byte_count,
            yes_no(activity.muted_by_gate)
        ),
        TranscriptionSessionEvent::LlmFailure(failure) => format!("llm {}", describe_failure(failure)),
    }
}

struct Session {
    log: Log,
    controller: Arc<VoiceAgentProtocolController>,
    runtime: Option<Arc<TranscriptionSessionRuntime>>,
    audio: Arc<Audio>,
    stt: Arc<Stt>,
    gate: Arc<Gate>,
    clock: Arc<Mutex<jiff::Timestamp>>,
    context: Option<Arc<UntypeTurnContext>>,
    conversation: Option<Arc<AskConversation>>,
}

fn turn_context(log: &Log, spec: &Value) -> Arc<UntypeTurnContext> {
    let context = UntypeTurnContext::with(
        owned(spec, "selection"),
        SelectionRole::from_raw(text(spec, "role").unwrap_or("material")).unwrap(),
        text(spec, "screenshot").map(|app| {
            WindowScreenshot::new(LLMImageAttachment::new(Bytes::from_static(&[1, 2, 3]), "image/png", 3, 1), app)
        }),
        text(spec, "window").map(|window| WindowText::new(window, "Mail")),
    );
    if let Some(sentence) = spec.get("sentence") {
        context.set_sentence(Some(SentenceSpan::new(
            sentence["location"].as_i64().unwrap(),
            text(sentence, "before").unwrap(),
            text(sentence, "after").unwrap(),
        )));
    }
    if flag(spec, "reader") {
        let (log, edited) = (log.clone(), owned(spec, "edited"));
        context.set_field_text_reader(Some(Arc::new(move || {
            log.add("field.read");
            let edited = edited.clone();
            async move { edited }.boxed()
        })));
    }
    Arc::new(context)
}

fn controller(
    log: &Log,
    case: &Value,
    context: &Option<Arc<UntypeTurnContext>>,
    conversation: &Option<Arc<AskConversation>>,
) -> VoiceAgentProtocolController {
    let m = &case["markers"];
    let mut markers = MarkerConfig::new(
        text(m, "command").unwrap(),
        text(m, "end").unwrap(),
        list(m, "aliases").iter().map(|alias| alias.as_str().unwrap().to_string()).collect(),
        text(m, "cancel").unwrap(),
        text(m, "literal").unwrap(),
    );
    markers.voice_commands_enabled = !flag(m, "disabled");
    let mut operators = OperatorState::new(false, false, false, false);
    for name in list(case, "operators") {
        operators = operators.setting(OperatorKey::from_raw(name.as_str().unwrap()).unwrap(), true);
    }
    let alternative = case.get("alternative").map(|spec| {
        ProtocolLLMClients::new(
            mock(log, "alt.refiner", spec.get("refiner")),
            mock(log, "alt.translator", spec.get("translator")),
            composite(log, "alt.composite", spec.get("composite")),
            mock(log, "alt.asker", spec.get("asker")),
        )
        .with_identity(
            flag(spec, "identity")
                .then(|| LLMIdentity::new(LLMSlot::Alternative, LLMProvider::Anthropic, "claude-x")),
        )
    });
    let write = {
        let log = log.clone();
        Arc::new(move |line: &str, warning: bool| log.add(format!("diag {} {line}", w(warning))))
    };
    let mut diagnostics = ProtocolControllerDiagnostics::new(write);
    if !flag(case, "no_llm_sink") {
        let log = log.clone();
        diagnostics = diagnostics.with_llm_failure(Some(Arc::new(move |failure| {
            log.add(format!("llmfailure {}", describe_failure(&failure)));
        })));
    }
    let renderer = TranscriptRenderer::new(
        Arc::new(Out { log: log.clone(), tag: "render" }),
        OutputMode::from_raw(text(&case["renderer"], "mode").unwrap()).unwrap(),
        flag(&case["renderer"], "tty"),
    );
    let clipboard_error = owned(case, "clipboard_error");
    let input = case.get("input").cloned().unwrap_or(Value::Null);
    let clipboard_log = log.clone();
    let input_log = log.clone();
    let input_error = owned(&input, "error");
    let mut controller = VoiceAgentProtocolController::new(
        InteractionMode::from_raw(text(case, "mode").unwrap()).unwrap(),
        Arc::new(renderer),
        &markers,
        operators,
        TranslationPolicy::from_raw(text(case, "policy").unwrap()).unwrap(),
    )
    .with_verbose(flag(case, "verbose"))
    .with_visible_operator_diagnostics(flag(case, "visible"))
    .with_refiner(mock(log, "refiner", case.get("refiner")))
    .with_translator(mock(log, "translator", case.get("translator")))
    .with_composite_refine_translator(composite(log, "composite", case.get("composite")))
    .with_asker(mock(log, "asker", case.get("asker")))
    .with_alternative_llm(alternative)
    .with_primary_llm(
        flag(case, "primary").then(|| LLMIdentity::new(LLMSlot::Primary, LLMProvider::AzureOpenAI, "gpt-4.1")),
    )
    .with_turn_context(context.clone())
    .with_ask_conversation(conversation.clone())
    .with_diagnostics(diagnostics)
    .with_clipboard_writer(Arc::new(move |copied| {
        clipboard_log.add(format!("clipboard {copied}"));
        let result = clipboard_error.as_deref().map_or(Ok(()), |spec| Err(error(spec)));
        async move { result }.boxed()
    }))
    .with_input_writer(Arc::new(move |typed| {
        input_log.add(format!("input {typed}"));
        let result = input_error.as_deref().map_or(Ok(()), |spec| Err(error(spec)));
        async move { result }.boxed()
    }));
    if !flag(case, "no_writer") {
        let output = Arc::new(Out { log: log.clone(), tag: "jsonl" });
        controller = controller.with_writer(Some(Arc::new(JsonlProtocolWriter::new(output))));
    }
    if flag(case, "progress") {
        let log = log.clone();
        controller = controller
            .with_streaming_progress(Some(Arc::new(move |text: String| log.add(format!("progress {text}")))));
    }
    if input.get("ok").is_some() {
        let log = log.clone();
        controller = controller.with_focused_input_writer(Some(Arc::new(move |delivered| {
            log.add(format!("focused {delivered}"));
            let result = text(&input, "error").map_or_else(
                || {
                    let mut result = FocusedInputDeliveryResult::new(flag(&input, "ok"));
                    result.method = owned(&input, "method");
                    result.code = owned(&input, "code");
                    result.message = owned(&input, "message");
                    result.target_role = owned(&input, "role");
                    result.accessibility_trusted = input.get("trusted").and_then(Value::as_bool);
                    result.target_kind = owned(&input, "target_kind");
                    Ok(result)
                },
                |spec| Err(error(spec)),
            );
            async move { result }.boxed()
        })));
    }
    if !flag(case, "default_templates") {
        controller = controller
            .with_translation_user_prompt_template("T[{target_language}|{text}]")
            .with_ask_user_prompt_template("A[{text}]")
            .with_ask_translated_user_prompt_template("AT[{target_language}|{text}]")
            .with_selection_context_template("REF[{selection}]")
            .with_ask_selection_template("SEL[{selection}]")
            .with_ask_conversation_template("HIST[{history}]")
            .with_screenshot_context_template("SHOT[{app}]")
            .with_ask_screenshot_template("ASHOT[{app}]")
            .with_window_text_context_template("WIN[{app}|{text}]")
            .with_ask_window_text_template("AWIN[{app}|{text}]");
    }
    controller
}

impl Session {
    fn new(case: &Value) -> Self {
        let log = Log::default();
        let context = case.get("context").map(|spec| turn_context(&log, spec));
        let conversation = case.get("conversation").map(|exchanges| {
            let conversation = AskConversation::new();
            for exchange in exchanges.as_array().unwrap() {
                conversation
                    .append(AskExchange::new(exchange[0].as_str().unwrap(), exchange[1].as_str().unwrap()));
            }
            Arc::new(conversation)
        });
        let controller = Arc::new(controller(&log, case, &context, &conversation));
        let spec = case.get("runtime").cloned().unwrap_or(Value::Null);
        let part = |key: &str| spec.get(key).cloned().unwrap_or(Value::Null);
        let audio = Arc::new(Audio { log: log.clone(), spec: part("audio"), handlers: Mutex::new(None) });
        let stt = Arc::new(Stt { log: log.clone(), spec: part("stt"), handlers: Mutex::new(None) });
        let gate = Arc::new(Gate { log: log.clone(), open: Mutex::new(true) });
        let clock = Arc::new(Mutex::new(jiff::Timestamp::from_second(1_700_000_000).unwrap()));
        let runtime = (!spec.is_null()).then(|| {
            TranscriptionSessionRuntime::new(
                audio.clone(),
                stt.clone(),
                controller.clone(),
                Self::options(&log, &spec, &gate, &clock),
            )
        });
        Self { log, controller, runtime, audio, stt, gate, clock, context, conversation }
    }

    fn options(
        log: &Log,
        spec: &Value,
        gate: &Arc<Gate>,
        clock: &Arc<Mutex<jiff::Timestamp>>,
    ) -> TranscriptionSessionRuntimeOptions {
        let mut options = TranscriptionSessionRuntimeOptions {
            verbose: flag(spec, "verbose"),
            quick_close: flag(spec, "quick"),
            submission_diagnostics_enabled: flag(spec, "submission"),
            ..TranscriptionSessionRuntimeOptions::default()
        };
        if let Some(label) = owned(spec, "label") {
            options.stt_provider_label = label;
        }
        if let Some(wait) = spec.get("wait_ms").and_then(Value::as_u64) {
            options.final_transcript_wait_nanoseconds = wait * 1_000_000;
        }
        if let Some(interval) = spec.get("interval").and_then(Value::as_f64) {
            options.audio_activity_interval = interval;
        }
        if flag(spec, "gate") {
            options.audio_gate = Some(gate.clone());
        }
        if flag(spec, "logger") {
            options.release_latency_logger =
                Some(Arc::new(Logger { log: log.clone(), fails: owned(spec, "logger_error") }));
        }
        if let [from, to] = list(spec, "corrector") {
            let (from, to) = (from.as_str().unwrap().to_string(), to.as_str().unwrap().to_string());
            options.text_corrector = Some(Arc::new(move |text| text.replace(&from, &to)));
        }
        let diagnostics_log = log.clone();
        options.diagnostics = ProtocolControllerDiagnostics::new(Arc::new(move |line, warning| {
            diagnostics_log.add(format!("rdiag {} {line}", w(warning)));
        }));
        let clock = clock.clone();
        options.audio_activity_now = Arc::new(move || *clock.lock().unwrap());
        let emit_log = log.clone();
        options.emit = Arc::new(move |event| emit_log.add(format!("event {}", describe_event(&event))));
        let (save_log, save_error) = (log.clone(), owned(spec, "save_error"));
        options.save_protocol_settings = Arc::new(move |snapshot| {
            save_log.add(format!("save {}", describe_snapshot(&snapshot)));
            save_error.as_deref().map_or(Ok(()), |spec| Err(error(spec)))
        });
        options
    }

    fn result(&self, name: &str, result: Result<String, String>) {
        self.log.add(match result {
            Ok(value) => format!("< {name} {value}"),
            Err(error) => format!("! {name} {error}"),
        });
    }

    fn done(&self, name: &str, result: anyhow::Result<()>) {
        self.result(name, result.map(|()| String::new()).map_err(|error| localized_description(&error)));
    }

    async fn step(&self, step: &[Value]) {
        let name = step[0].as_str().unwrap();
        let argument = |index: usize| step[index].as_str().unwrap();
        let operator = || OperatorKey::from_raw(argument(1)).unwrap();
        match name {
            "wait" => tokio::time::sleep(Duration::from_millis(step[1].as_u64().unwrap())).await,
            "actionable" => self.log.add(format!(
                "< actionable {}",
                yes_no(self.controller.partial_contains_actionable_command(argument(1)))
            )),
            "pending" => self.log.add(format!("< pending {}", yes_no(self.controller.has_pending_content()))),
            "snapshot" => {
                self.log.add(format!("< snapshot {}", describe_snapshot(&self.controller.settings_snapshot())));
            }
            "conversation" => self.log.add(format!(
                "< conversation {}",
                self.conversation.as_ref().map_or("nil".to_string(), |conversation| conversation.rendered())
            )),
            "delivery" => self.log.add(format!(
                "< delivery {}",
                self.context.as_ref().and_then(|context| context.take_sentence_delivery()).as_deref().unwrap_or("nil")
            )),
            _ => match &self.runtime {
                Some(runtime) => self.runtime_step(runtime, name, step).await,
                None => match name {
                    "start" => self.done(name, self.controller.start_session()),
                    "partial" => self.controller.partial(argument(1)),
                    "final" => self.done(name, self.controller.r#final(argument(1)).await),
                    "submit" => self.result(
                        name,
                        self.controller
                            .submit_pending()
                            .await
                            .map(|summary| describe_summary(&summary))
                            .map_err(|error| localized_description(&error)),
                    ),
                    "submit_without" => self.result(
                        name,
                        self.controller
                            .submit_without_dictation()
                            .await
                            .map(|summary| {
                                summary.map_or("nil".to_string(), |summary| describe_summary(&summary))
                            })
                            .map_err(|error| localized_description(&error)),
                    ),
                    "end" => self.done(
                        name,
                        self.controller
                            .end_session(argument(1), EndProtocolSessionOptions::new(step[2].as_bool().unwrap()))
                            .await,
                    ),
                    "toggle" => self.done(name, self.controller.toggle_operator(operator()).await),
                    "dispose" => self.controller.dispose(),
                    _ => panic!("{name}"),
                },
            },
        }
    }

    async fn runtime_step(&self, runtime: &Arc<TranscriptionSessionRuntime>, name: &str, step: &[Value]) {
        let argument = |index: usize| step[index].as_str().unwrap();
        let audio = self.audio.handlers.lock().unwrap().clone();
        let stt = self.stt.handlers();
        match name {
            "start" => self.result(
                name,
                runtime.start().await.map(|()| String::new()).map_err(|error| localized_description(&error)),
            ),
            "partial" => {
                if let Some(handlers) = stt {
                    (handlers.partial)(argument(1).to_string());
                }
            }
            "final" => {
                if let Some(handlers) = stt {
                    (handlers.r#final)(argument(1).to_string()).await;
                }
            }
            "stt_error" => {
                if let Some(handlers) = stt {
                    (handlers.error)(error(argument(1))).await;
                }
            }
            "mic_error" => {
                if let Some(handlers) = audio {
                    (handlers.error)(error(argument(1))).await;
                }
            }
            "mic_end" => {
                if let Some(handlers) = audio {
                    (handlers.end)().await;
                }
            }
            "audio" => {
                let hex = argument(1);
                let pcm: Vec<u8> = (0..hex.len())
                    .step_by(2)
                    .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
                    .collect();
                if let Some(handlers) = audio {
                    (handlers.audio)(pcm.into()).await;
                }
            }
            "submit" => self.done(name, runtime.submit_pending().await),
            "toggle" => {
                self.done(name, runtime.toggle_operator(OperatorKey::from_raw(argument(1)).unwrap()).await);
            }
            "stop" => {
                let submit_pending = step[2].as_bool().unwrap();
                if step.get(3).and_then(Value::as_bool) == Some(true) {
                    let marker = ReleaseLatencyReleaseMarker::new("MARK", dispatch_uptime_nanoseconds());
                    runtime.stop_with_release_marker(argument(1), submit_pending, Some(marker)).await;
                } else {
                    runtime.stop(argument(1), submit_pending).await;
                }
                self.log.add("< stop");
            }
            "gate_open" => *self.gate.open.lock().unwrap() = true,
            "gate_close" => *self.gate.open.lock().unwrap() = false,
            "advance" => {
                let mut now = self.clock.lock().unwrap();
                *now += Duration::from_millis(step[1].as_u64().unwrap());
            }
            "failure" => self.log.add(format!(
                "< failure {}",
                runtime.recorded_failure().map_or("nil".to_string(), |error| localized_description(&error))
            )),
            _ => panic!("{name}"),
        }
    }
}

async fn run(case: &'static Value) -> Vec<String> {
    let session = Arc::new(Session::new(case));
    let mut tasks = HashMap::new();
    for step in list(case, "steps") {
        let step = step.as_array().unwrap();
        match step[0].as_str().unwrap() {
            // ["spawn", name, step…] runs a step beside the others.
            "spawn" => {
                let session = session.clone();
                tasks.insert(
                    step[1].as_str().unwrap(),
                    tokio::spawn(async move { session.step(&step[2..]).await }),
                );
            }
            "join" => tasks.remove(step[1].as_str().unwrap()).unwrap().await.unwrap(),
            _ => session.step(step).await,
        }
    }
    let lines = session.log.0.lock().unwrap().clone();
    lines
}

/// Swift's text of a case beside the port's, from the first difference.
fn difference(index: usize, expected: &[Value], actual: &[String]) -> Option<String> {
    let same = expected.iter().zip(actual).take_while(|(left, right)| left.as_str() == Some(right)).count();
    if same == expected.len() && same == actual.len() {
        return None;
    }
    let swift: Vec<_> = expected.iter().skip(same).take(3).map(|line| line.as_str().unwrap()).collect();
    let rust: Vec<_> = actual.iter().skip(same).take(3).collect();
    Some(format!("#{index} at line {same}\n  swift {swift:#?}\n  rust  {rust:#?}\n  steps {}", FIXTURE["cases"][index]["steps"]))
}

async fn check(range: std::ops::Range<usize>, at_once: usize) {
    let outputs = list(&FIXTURE, "outputs");
    let count = range.len();
    let mut wrong: Vec<String> = futures_util::stream::iter(range)
        .map(|index| async move {
            let actual = tokio::spawn(run(&FIXTURE["cases"][index])).await.unwrap();
            difference(index, outputs[index].as_array().unwrap(), &actual)
        })
        .buffered(at_once)
        .filter_map(|wrong| async { wrong })
        .collect()
        .await;
    let differ = wrong.len();
    wrong.truncate(5);
    assert!(wrong.is_empty(), "{differ} of {count} differ:\n{}", wrong.join("\n"));
}

fn controller_cases() -> usize {
    FIXTURE["controller_cases"].as_u64().unwrap() as usize
}

#[tokio::test(flavor = "multi_thread")]
async fn the_controller_does_what_swift_does() {
    check(0..controller_cases(), 8).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_runtime_does_what_swift_does() {
    check(controller_cases()..list(&FIXTURE, "cases").len(), 8).await;
}

#[test]
fn languages_are_detected_as_in_swift() {
    for (input, expected) in list(&FIXTURE, "languages").iter().zip(list(&FIXTURE, "languages_out")) {
        assert_eq!(detect_protocol_language(input.as_str().unwrap()).as_str(), expected, "{input}");
    }
    let mut targets = Vec::new();
    for source in [ProtocolLanguage::Greek, ProtocolLanguage::English] {
        for policy in [TranslationPolicy::ToEnglish, TranslationPolicy::ToGreek, TranslationPolicy::Opposite] {
            targets.push(Value::from(target_language_for(source, policy).as_str()));
        }
    }
    assert_eq!(targets, list(&FIXTURE, "targets_out"));
    assert_eq!(swift_compat::count("👩‍👩‍👧"), 1);
}
