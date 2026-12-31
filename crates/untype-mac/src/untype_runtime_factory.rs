//! Port of Sources/UntypeMac/UntypeRuntimeFactory.swift

use std::sync::{Arc, Mutex, PoisonError};

use futures_util::FutureExt as _;
use futures_util::future::BoxFuture;
use untype_core::eleven_labs_transcriber::{ElevenLabsTranscriber, ElevenLabsTranscriberOptions};
use untype_core::google_transcriber::{GoogleTranscriber, GoogleTranscriberOptions};
use untype_core::llm_failure_notice::{LLMIdentity, LLMSlot};
use untype_core::llm_refiners::{LLMRefinerFactory, ProgressHandler};
use untype_core::protocol_jsonl_writer::JsonlProtocolWriter;
use untype_core::protocol_settings_store::{
    ProtocolSettingsStoreOptions, apply_persisted_protocol_settings, load_persisted_protocol_settings,
    save_persisted_protocol_settings,
};
use untype_core::protocol_state_machine::OperatorKey;
use untype_core::release_latency_logging_config::ReleaseLatencyLoggingConfig;
use untype_core::resolved_config::{
    InteractionMode, OperatorState, ProtocolRuntimeConfig, ResolvedConfig, STTProvider, TranslationPolicy,
};
use untype_core::soniox_transcriber::{SonioxTranscriber, SonioxTranscriberOptions, VoiceFilterEventHandler};
use untype_core::stream_writer::{FileTextOutput, TextOutput};
use untype_core::swift_compat::{
    self, dispatch_uptime_nanoseconds, iso8601_internet_date_time, localized_description, replacing_occurrences,
};
use untype_core::transcript_renderer::{TranscriptRenderer, TranscriptRendering};
use untype_core::transcription_session_types::{
    AsyncAction, AsyncHandler, RuntimeAudioGate, RuntimeAudioSource, RuntimeTranscriber, TranscriptionSessionEvent,
    UITranscriptEvent,
};
use untype_core::untype_error::UntypeError;
use untype_core::user_dictionary::{DictionaryCorrector, UserDictionary};
use untype_core::voice_filter::SonioxVoiceFilterMode;

use crate::speaker_remover::{SpeakerFreeAudioSource, SpeakerRemoverLog};
use crate::local_speech::{LocalTranscriber, LocalTranscriberOptions};
use crate::av_foundation_audio_source::{AVFoundationAudioSource, AVFoundationAudioSourceOptions};
use crate::focused_input_delivery::{FocusedInputDelivery, FocusedInputDeliveryMethod, FocusedInputDeliveryResult};
use crate::live_focused_input_typer::LiveInputReconciliation;
use crate::mac_os_clipboard_writer::MacOSClipboardWriter;
use crate::release_latency_logger::{
    ProtocolSubmissionSummary, ReleaseLatencyDurations, ReleaseLatencyFocusedInput, ReleaseLatencyJsonlLogger,
    ReleaseLatencyLogRecord, ReleaseLatencyLogWriting, release_latency_milliseconds,
};
use crate::selection_hotkey::SelectionHotkeyPlan;
use crate::sentence_context::SentenceDeliveryPlan;
use crate::transcription_session_runtime::{
    SaveProtocolSettings, SessionEventSink, TranscriptionSessionRuntime, TranscriptionSessionRuntimeOptions,
};
use crate::untype_turn_context::{AskConversation, UntypeTurnContext, WindowScreenshot};
use crate::voice_agent_protocol_controller::{
    DiagnosticWriter, EndProtocolSessionOptions, FocusedInputTextDelivery, LLMFailureHandler,
    ProtocolControllerDiagnostics, ProtocolLLMClients, TextDelivery, VoiceAgentProtocolController,
};

/// The session a caller runs, whatever made it. `start` and
/// `recorded_failure` share the error, as in `TranscriptionSessionRuntime`.
#[async_trait::async_trait]
pub trait UntypeRuntimeSession: Send + Sync {
    async fn start(&self) -> Result<(), Arc<anyhow::Error>>;
    async fn submit_pending(&self) -> anyhow::Result<()>;
    async fn stop(&self, reason: &str, submit_pending: bool);
    fn recorded_failure(&self) -> Option<Arc<anyhow::Error>>;
    async fn toggle_operator(&self, key: OperatorKey) -> anyhow::Result<()>;

    /// Stands for `Task.cancel()` on the Swift task that runs `start()`
    /// (see [`TranscriptionSessionRuntime::cancel_start`]).
    fn cancel_start(&self) {}

    /// Swift `session as? TranscriptionSessionRuntime`.
    fn as_transcription_session_runtime(&self) -> Option<&TranscriptionSessionRuntime> {
        None
    }
}

#[async_trait::async_trait]
impl UntypeRuntimeSession for TranscriptionSessionRuntime {
    async fn start(&self) -> Result<(), Arc<anyhow::Error>> {
        self.start().await
    }

    async fn submit_pending(&self) -> anyhow::Result<()> {
        self.submit_pending().await
    }

    async fn stop(&self, reason: &str, submit_pending: bool) {
        self.stop(reason, submit_pending).await;
    }

    fn recorded_failure(&self) -> Option<Arc<anyhow::Error>> {
        self.recorded_failure()
    }

    async fn toggle_operator(&self, key: OperatorKey) -> anyhow::Result<()> {
        self.toggle_operator(key).await
    }

    fn cancel_start(&self) {
        self.cancel_start();
    }

    fn as_transcription_session_runtime(&self) -> Option<&TranscriptionSessionRuntime> {
        Some(self)
    }
}

/// Swift `(_ event: UITranscriptEvent) -> Void`.
pub type UITranscriptSink = Arc<dyn Fn(UITranscriptEvent) + Send + Sync>;

/// Swift `(_ text: String) async -> LiveInputReconciliation`.
pub type FocusedInputReconciliation =
    Arc<dyn Fn(String) -> BoxFuture<'static, LiveInputReconciliation> + Send + Sync>;

/// Swift `(_ text: String) async -> SentenceDeliveryPlan`.
pub type FocusedInputSentenceDelivery = Arc<dyn Fn(String) -> BoxFuture<'static, SentenceDeliveryPlan> + Send + Sync>;

/// Swift `(String) async -> FocusedInputDeliveryResult?`.
pub type SelectionReplacer =
    Arc<dyn Fn(String) -> BoxFuture<'static, Option<FocusedInputDeliveryResult>> + Send + Sync>;

/// The arguments of `UntypeRuntimeFactory::make_for_ui` after the configuration.
#[derive(Clone)]
pub struct UIRuntimeOptions {
    pub audio_gate: Option<Arc<dyn RuntimeAudioGate>>,
    pub audio_source: Option<Arc<dyn RuntimeAudioSource>>,
    /// What the Mac plays is removed from the microphone (not in the Swift
    /// app); gets the lines for the event log.
    pub speaker_remover: Option<SpeakerRemoverLog>,
    pub transcript: UITranscriptSink,
    pub protocol_output: Arc<dyn TextOutput>,
    pub diagnostics_output: Arc<dyn TextOutput>,
    pub event_sink: SessionEventSink,
    pub focused_input_preparation: AsyncAction,
    /// Whether the text was delivered.
    pub focused_input_completion: AsyncHandler<bool>,
    pub focused_input_reconciliation: FocusedInputReconciliation,
    pub focused_input_sentence_delivery: FocusedInputSentenceDelivery,
    pub streaming_progress: Option<ProgressHandler>,
    pub turn_context: Option<Arc<UntypeTurnContext>>,
    pub ask_conversation: Arc<AskConversation>,
    pub voice_filter: Option<SonioxVoiceFilterMode>,
    pub voice_filter_events: Option<VoiceFilterEventHandler>,
    pub dictionary: UserDictionary,
}

impl UIRuntimeOptions {
    /// The arguments without a default in Swift; the others are at theirs.
    pub fn new(
        transcript: UITranscriptSink,
        protocol_output: Arc<dyn TextOutput>,
        diagnostics_output: Arc<dyn TextOutput>,
        event_sink: SessionEventSink,
    ) -> Self {
        Self {
            audio_gate: None,
            audio_source: None,
            speaker_remover: None,
            transcript,
            protocol_output,
            diagnostics_output,
            event_sink,
            focused_input_preparation: Arc::new(|| async {}.boxed()),
            focused_input_completion: Arc::new(|_| async {}.boxed()),
            focused_input_reconciliation: Arc::new(|_| async { LiveInputReconciliation::NotLive }.boxed()),
            focused_input_sentence_delivery: Arc::new(|_| async { SentenceDeliveryPlan::NotUsed }.boxed()),
            streaming_progress: None,
            turn_context: None,
            ask_conversation: Arc::new(AskConversation::new()),
            voice_filter: None,
            voice_filter_events: None,
            dictionary: UserDictionary::default(),
        }
    }
}

/// The arguments of `UntypeRuntimeFactory::run_selection_hotkey` after the configuration.
#[derive(Clone)]
pub struct SelectionHotkeyRun {
    pub operators: OperatorState,
    pub translation_policy: Option<TranslationPolicy>,
    pub second_alternative: bool,
    pub selected_text: String,
    pub screenshot: Option<WindowScreenshot>,
    pub ask_conversation: Arc<AskConversation>,
    pub protocol_output: Arc<dyn TextOutput>,
    pub diagnostics: DiagnosticWriter,
    pub llm_failure: LLMFailureHandler,
    pub selection_replacer: Option<SelectionReplacer>,
    pub focused_input_preparation: AsyncAction,
    pub streaming_progress: Option<ProgressHandler>,
}

impl SelectionHotkeyRun {
    /// The arguments without a default in Swift; the others are at theirs.
    pub fn new(
        operators: OperatorState,
        selected_text: impl Into<String>,
        ask_conversation: Arc<AskConversation>,
        protocol_output: Arc<dyn TextOutput>,
        diagnostics: DiagnosticWriter,
    ) -> Self {
        Self {
            operators,
            translation_policy: None,
            second_alternative: false,
            selected_text: selected_text.into(),
            screenshot: None,
            ask_conversation,
            protocol_output,
            diagnostics,
            llm_failure: Arc::new(|_| {}),
            selection_replacer: None,
            focused_input_preparation: Arc::new(|| async {}.boxed()),
            streaming_progress: None,
        }
    }
}

/// Swift's `defer { controller.dispose() }`.
struct DisposedAtEnd(VoiceAgentProtocolController);

impl Drop for DisposedAtEnd {
    fn drop(&mut self) {
        self.0.dispose();
    }
}

/// `output.write(line.hasSuffix("\n") ? line : "\(line)\n")`.
fn write_line(output: &dyn TextOutput, line: &str) {
    if swift_compat::has_suffix(line, "\n") {
        output.write(line);
    } else {
        output.write(&format!("{line}\n"));
    }
}

pub enum UntypeRuntimeFactory {}

impl UntypeRuntimeFactory {
    /// The delivery failure for a turn whose text the user edited in the
    /// field and that could not be replaced there (plan-071).
    #[doc(hidden)]
    pub fn edited_text_not_replaced(reason: &str) -> String {
        format!(
            "The text was edited in the field during the dictation and could not be replaced with the processed text ({reason}). The field was left as it is."
        )
    }

    /// An alternative LLM's clients with the same prompts as the primary
    /// LLM; None when that alternative LLM is not configured. `second`: the
    /// second alternative slot (Push-to-Act) instead of the first.
    pub fn make_alternative_llm_clients(
        config: &ResolvedConfig,
        second: bool,
    ) -> Result<Option<ProtocolLLMClients>, UntypeError> {
        let Some(llm) = (if second { &config.alternative_llm2 } else { &config.alternative_llm }) else {
            return Ok(None);
        };
        let clients = ProtocolLLMClients::new(
            LLMRefinerFactory::make_refiner(llm)?,
            LLMRefinerFactory::make_translator_with(llm, &config.prompts.translation_system_prompt)?,
            LLMRefinerFactory::make_composite_refine_translator(llm, &config.prompts)?,
            LLMRefinerFactory::make_asker_with(llm, &config.prompts.ask_system_prompt)?,
        );
        let slot = if second { LLMSlot::Alternative2 } else { LLMSlot::Alternative };
        Ok(Some(clients.with_identity(Some(LLMIdentity::from_config(llm, slot)))))
    }

    /// The session of the command line. Its errors are `UntypeError`s,
    /// except those of the latency log's file.
    pub fn make(
        config: &ResolvedConfig,
        stdout: Arc<dyn TextOutput>,
        stderr: Arc<dyn TextOutput>,
        stdout_is_tty: bool,
    ) -> anyhow::Result<Arc<dyn UntypeRuntimeSession>> {
        let protocol_config = Self::resolved_protocol_config(&config.protocol_config)?;
        let lines = stderr.clone();
        let diagnostics = ProtocolControllerDiagnostics::new(Arc::new(move |line, _| write_line(&*lines, line)));
        let renderer = Arc::new(TranscriptRenderer::new(stdout.clone(), config.output_mode, stdout_is_tty));
        let protocol_writer = Self::make_protocol_writer(&protocol_config, stdout)?;
        let llm = PrimaryClients::make(config)?;
        let alternative_llm = Self::make_alternative_llm_clients(config, false)?;
        let focused_input_delivery = Arc::new(FocusedInputDelivery::new());
        let release_latency_logger = Self::make_release_latency_logger(&config.release_latency_logging)?;
        let controller = llm
            .controller(config, &protocol_config, renderer, protocol_config.initial_operators, protocol_config.translation_policy)
            .with_writer(protocol_writer)
            .with_alternative_llm(alternative_llm)
            .with_ask_conversation(Some(Arc::new(AskConversation::new())))
            .with_focused_input_writer(Some(Arc::new(move |text| {
                let delivery = focused_input_delivery.clone();
                async move { delivery.deliver(&text).await }.boxed()
            })))
            .with_diagnostics(diagnostics.clone());
        let audio_source =
            Arc::new(AVFoundationAudioSource::new(AVFoundationAudioSourceOptions::from_config(config)));
        let transcriber: Arc<dyn RuntimeTranscriber> = match config.stt_provider {
            STTProvider::Soniox => {
                Arc::new(SonioxTranscriber::with_options(SonioxTranscriberOptions::from_config(config))?)
            }
            STTProvider::Elevenlabs => {
                Arc::new(ElevenLabsTranscriber::with_options(ElevenLabsTranscriberOptions::from_config(config, &[]))?)
            }
            STTProvider::Google => {
                Arc::new(GoogleTranscriber::with_options(GoogleTranscriberOptions::from_config(config))?)
            }
            STTProvider::Local => Arc::new(LocalTranscriber::new(LocalTranscriberOptions::from_config(config))),
        };

        let verbose = config.verbose;
        Ok(TranscriptionSessionRuntime::new(
            audio_source,
            transcriber,
            Arc::new(controller),
            TranscriptionSessionRuntimeOptions {
                verbose,
                stt_provider_label: config.stt_provider.as_str().to_string(),
                diagnostics,
                quick_close: config.quick_close,
                release_latency_logger,
                emit: Arc::new(move |event| match event {
                    TranscriptionSessionEvent::Ready { message } => write_line(&*stderr, &message),
                    TranscriptionSessionEvent::StateChanged(state, reason) => {
                        if !verbose {
                            return;
                        }
                        let detail = reason.map(|reason| format!(" ({reason})")).unwrap_or_default();
                        stderr.write(&format!("[untype] session state: {}{detail}\n", state.as_str()));
                    }
                    TranscriptionSessionEvent::Diagnostic { .. }
                    | TranscriptionSessionEvent::AudioActivity(_)
                    // The warning line was written to stderr already.
                    | TranscriptionSessionEvent::LlmFailure(_) => {}
                }),
                save_protocol_settings: Self::save_protocol_settings(),
                ..TranscriptionSessionRuntimeOptions::default()
            },
        ))
    }

    /// The session of the native UI. Errors as [`make`](Self::make).
    pub fn make_for_ui(
        config: &ResolvedConfig,
        options: UIRuntimeOptions,
    ) -> anyhow::Result<Arc<dyn UntypeRuntimeSession>> {
        let UIRuntimeOptions {
            audio_gate,
            audio_source: supplied_audio_source,
            speaker_remover,
            transcript,
            protocol_output,
            diagnostics_output,
            event_sink,
            focused_input_preparation,
            focused_input_completion,
            focused_input_reconciliation,
            focused_input_sentence_delivery,
            streaming_progress,
            turn_context,
            ask_conversation,
            voice_filter,
            voice_filter_events,
            dictionary,
        } = options;
        let protocol_config = Self::resolved_protocol_config(&config.protocol_config)?;
        let (lines, sink, failures) = (diagnostics_output.clone(), event_sink.clone(), event_sink.clone());
        let controller_diagnostics = ProtocolControllerDiagnostics::new(Arc::new(move |line, warning| {
            write_line(&*lines, line);
            sink(TranscriptionSessionEvent::Diagnostic { message: line.to_string(), warning });
        }))
        .with_llm_failure(Some(Arc::new(move |failure| failures(TranscriptionSessionEvent::LlmFailure(failure)))));
        let runtime_diagnostics =
            ProtocolControllerDiagnostics::new(Arc::new(move |line, _| write_line(&*diagnostics_output, line)));
        let renderer = Arc::new(UITranscriptRenderer::new(transcript));
        let protocol_writer = Self::make_ui_protocol_writer(&protocol_config, protocol_output)?;
        let llm = PrimaryClients::make(config)?;
        let alternative_llm = Self::make_alternative_llm_clients(config, false)?;
        let release_latency_logger = Self::make_release_latency_logger(&config.release_latency_logging)?;
        let focused_input = Arc::new(UIFocusedInput {
            delivery: FocusedInputDelivery::new().with_force_in_process(true),
            live_paste_delivery: FocusedInputDelivery::new()
                .with_method(FocusedInputDeliveryMethod::PasteKeycode)
                .with_force_in_process(true),
            preparation: focused_input_preparation,
            completion: focused_input_completion,
            reconciliation: focused_input_reconciliation,
            sentence_delivery: focused_input_sentence_delivery,
        });
        let focused_input_writer: FocusedInputTextDelivery = Arc::new(move |text| {
            let focused_input = focused_input.clone();
            async move { focused_input.write(text).await }.boxed()
        });
        let controller = llm
            .controller(config, &protocol_config, renderer, protocol_config.initial_operators, protocol_config.translation_policy)
            .with_writer(protocol_writer)
            .with_alternative_llm(alternative_llm)
            .with_turn_context(turn_context)
            .with_ask_conversation(Some(ask_conversation))
            .with_focused_input_writer(Some(focused_input_writer))
            .with_diagnostics(controller_diagnostics)
            .with_visible_operator_diagnostics(true)
            .with_streaming_progress(streaming_progress);
        let audio_source = supplied_audio_source.unwrap_or_else(|| {
            Arc::new(AVFoundationAudioSource::new(AVFoundationAudioSourceOptions::from_config(config)))
        });
        let audio_source = match speaker_remover {
            Some(log) => Arc::new(SpeakerFreeAudioSource::new(audio_source, config.sample_rate, log)),
            None => audio_source,
        };
        let transcriber: Arc<dyn RuntimeTranscriber> = match config.stt_provider {
            STTProvider::Soniox => {
                let soniox = SonioxTranscriber::with_options(
                    SonioxTranscriberOptions::from_config(config)
                        .with_voice_filter(voice_filter)
                        .with_terms(dictionary.terms()),
                )?;
                soniox.set_on_voice_filter_event(voice_filter_events);
                Arc::new(soniox)
            }
            STTProvider::Elevenlabs => Arc::new(ElevenLabsTranscriber::with_options(
                ElevenLabsTranscriberOptions::from_config(config, &dictionary.terms()),
            )?),
            STTProvider::Google => {
                Arc::new(GoogleTranscriber::with_options(GoogleTranscriberOptions::from_config(config))?)
            }
            STTProvider::Local => Arc::new(LocalTranscriber::new(LocalTranscriberOptions::from_config(config))),
        };
        let corrector = DictionaryCorrector::new(&dictionary);
        let text_corrector: Option<Arc<dyn Fn(&str) -> String + Send + Sync>> =
            if corrector.is_empty() { None } else { Some(Arc::new(move |text| corrector.apply(text))) };

        Ok(TranscriptionSessionRuntime::new(
            audio_source,
            transcriber,
            Arc::new(controller),
            TranscriptionSessionRuntimeOptions {
                verbose: config.verbose,
                ready_message: "[untype] UI session ready.".to_string(),
                stt_provider_label: config.stt_provider.as_str().to_string(),
                diagnostics: runtime_diagnostics,
                audio_gate,
                quick_close: config.quick_close,
                submission_diagnostics_enabled: true,
                release_latency_logger,
                emit: event_sink,
                save_protocol_settings: Self::save_protocol_settings(),
                text_corrector,
                ..TranscriptionSessionRuntimeOptions::default()
            },
        ))
    }

    /// One Push-to-Act run: the selected text goes through `operators` (see
    /// `PushToActChoice`), translating in `translation_policy` (None: the
    /// configured one); with `operators.alternative` on, `second_alternative`
    /// picks the second alternative LLM instead of the first. The result is delivered to the focused control,
    /// replacing the selection. Writes a release-latency record with trigger
    /// `push-to-act`. None: nothing was processed.
    pub async fn run_selection_hotkey(
        config: &ResolvedConfig,
        run: SelectionHotkeyRun,
    ) -> anyhow::Result<Option<ProtocolSubmissionSummary>> {
        let started = dispatch_uptime_nanoseconds();
        let release_timestamp = iso8601_internet_date_time(jiff::Timestamp::now());
        let protocol_config = Self::resolved_protocol_config(&config.protocol_config)?;
        let alternative_llm = Self::make_alternative_llm_clients(config, run.second_alternative)?;
        let release_latency_logger = Self::make_release_latency_logger(&config.release_latency_logging)?;
        let protocol_writer = Self::make_ui_protocol_writer(&protocol_config, run.protocol_output)?;
        let focused_input_delivery = Arc::new(FocusedInputDelivery::new().with_force_in_process(true));
        let (selection_replacer, focused_input_preparation) = (run.selection_replacer, run.focused_input_preparation);
        let focused_input_writer: FocusedInputTextDelivery = Arc::new(move |text| {
            let selection_replacer = selection_replacer.clone();
            let focused_input_preparation = focused_input_preparation.clone();
            let focused_input_delivery = focused_input_delivery.clone();
            async move {
                // The captured selection first (writes into its element,
                // whatever has the focus); ordinary delivery otherwise.
                if let Some(selection_replacer) = selection_replacer
                    && let Some(result) = selection_replacer(text.clone()).await
                {
                    return Ok(result);
                }
                focused_input_preparation().await;
                focused_input_delivery.deliver(&text).await
            }
            .boxed()
        });
        let controller = DisposedAtEnd(
            PrimaryClients::make(config)?
                .controller(
                    config,
                    &protocol_config,
                    Arc::new(UITranscriptRenderer::new(Arc::new(|_| {}))),
                    run.operators,
                    run.translation_policy.unwrap_or(protocol_config.translation_policy),
                )
                .with_writer(protocol_writer)
                .with_alternative_llm(alternative_llm)
                .with_turn_context(Some(Arc::new(SelectionHotkeyPlan::turn_context(&run.selected_text, run.screenshot))))
                .with_ask_conversation(Some(run.ask_conversation))
                .with_focused_input_writer(Some(focused_input_writer))
                .with_diagnostics(
                    ProtocolControllerDiagnostics::new(run.diagnostics.clone()).with_llm_failure(Some(run.llm_failure)),
                )
                .with_visible_operator_diagnostics(true)
                .with_streaming_progress(run.streaming_progress),
        );
        controller.0.start_session()?;
        let summary = controller.0.submit_without_dictation().await?;
        controller.0.end_session("push-to-act", EndProtocolSessionOptions::new(false)).await?;
        if let (Some(release_latency_logger), Some(summary)) = (release_latency_logger, &summary) {
            let delivered = summary.focused_input.as_ref().and_then(|input| input.ok) == Some(true);
            let record = ReleaseLatencyLogRecord {
                schema_version: 1,
                turn_id: format!("push-to-act-{}", uuid::Uuid::new_v4()),
                release_timestamp,
                trigger: "push-to-act".to_string(),
                stt_provider: "none".to_string(),
                quick_close: false,
                text_source: "selection".to_string(),
                outcome: if delivered { "delivered" } else { "focused_input_failed" }.to_string(),
                total_ms: release_latency_milliseconds(started),
                durations_ms: ReleaseLatencyDurations {
                    protocol_operator_processing_ms: summary.operator_processing_ms,
                    refine_ms: summary.refine_ms,
                    translate_ms: summary.translate_ms,
                    ask_ms: summary.ask_ms,
                    clipboard_ms: summary.clipboard_ms,
                    focused_input_ms: summary.focused_input_ms,
                    ..ReleaseLatencyDurations::default()
                },
                sections_processed: summary.sections_processed,
                focused_input: summary
                    .focused_input
                    .clone()
                    .unwrap_or_else(ReleaseLatencyFocusedInput::not_attempted),
                error_code: None,
                error_message: None,
            };
            if let Err(error) = release_latency_logger.append(&record) {
                (run.diagnostics)(
                    &format!(
                        "[untype] WARNING: failed to write release latency log: {}",
                        localized_description(&error)
                    ),
                    true,
                );
            }
        }
        Ok(summary)
    }

    fn resolved_protocol_config(protocol_config: &ProtocolRuntimeConfig) -> Result<ProtocolRuntimeConfig, UntypeError> {
        let persisted = load_persisted_protocol_settings(&ProtocolSettingsStoreOptions::default())?;
        Ok(apply_persisted_protocol_settings(protocol_config, persisted.as_ref()))
    }

    fn save_protocol_settings() -> SaveProtocolSettings {
        Arc::new(|snapshot| {
            save_persisted_protocol_settings(&snapshot, &ProtocolSettingsStoreOptions::default())?;
            Ok(())
        })
    }

    fn make_protocol_writer(
        protocol_config: &ProtocolRuntimeConfig,
        stdout: Arc<dyn TextOutput>,
    ) -> Result<Option<Arc<JsonlProtocolWriter>>, UntypeError> {
        if let Some(protocol_output) = &protocol_config.protocol_output {
            return Ok(Some(Arc::new(JsonlProtocolWriter::new(Arc::new(FileTextOutput::new(protocol_output)?)))));
        }
        if protocol_config.interaction_mode == InteractionMode::AgentProtocol {
            return Ok(Some(Arc::new(JsonlProtocolWriter::new(stdout))));
        }
        Ok(None)
    }

    fn make_ui_protocol_writer(
        protocol_config: &ProtocolRuntimeConfig,
        output: Arc<dyn TextOutput>,
    ) -> Result<Option<Arc<JsonlProtocolWriter>>, UntypeError> {
        if let Some(protocol_output) = &protocol_config.protocol_output {
            return Ok(Some(Arc::new(JsonlProtocolWriter::new(Arc::new(FileTextOutput::new(protocol_output)?)))));
        }
        if matches!(protocol_config.interaction_mode, InteractionMode::AgentProtocol | InteractionMode::Hybrid) {
            return Ok(Some(Arc::new(JsonlProtocolWriter::new(output))));
        }
        Ok(None)
    }

    fn make_release_latency_logger(
        config: &ReleaseLatencyLoggingConfig,
    ) -> anyhow::Result<Option<Arc<dyn ReleaseLatencyLogWriting>>> {
        if !config.enabled {
            return Ok(None);
        }
        if config.reset_on_start {
            ReleaseLatencyJsonlLogger::reset_on_start_if_needed(&config.path)?;
        }
        Ok(Some(Arc::new(ReleaseLatencyJsonlLogger::new(&config.path))))
    }
}

/// The primary LLM's clients and the controller settings that are the same
/// in all three functions of the factory (Swift writes them out in each).
struct PrimaryClients(ProtocolLLMClients);

impl PrimaryClients {
    fn make(config: &ResolvedConfig) -> Result<Self, UntypeError> {
        Ok(Self(ProtocolLLMClients::new(
            LLMRefinerFactory::make_refiner(&config.llm)?,
            LLMRefinerFactory::make_translator_with(&config.llm, &config.prompts.translation_system_prompt)?,
            LLMRefinerFactory::make_composite_refine_translator(&config.llm, &config.prompts)?,
            LLMRefinerFactory::make_asker_with(&config.llm, &config.prompts.ask_system_prompt)?,
        )))
    }

    fn controller(
        self,
        config: &ResolvedConfig,
        protocol_config: &ProtocolRuntimeConfig,
        renderer: Arc<dyn TranscriptRendering>,
        initial_operators: OperatorState,
        translation_policy: TranslationPolicy,
    ) -> VoiceAgentProtocolController {
        let clipboard_writer = Arc::new(MacOSClipboardWriter::default());
        let copy: TextDelivery = Arc::new(move |text| {
            let clipboard_writer = clipboard_writer.clone();
            async move { clipboard_writer.copy(&text).await }.boxed()
        });
        let prompts = &config.prompts;
        VoiceAgentProtocolController::new(
            protocol_config.interaction_mode,
            renderer,
            &protocol_config.markers,
            initial_operators,
            translation_policy,
        )
        .with_translation_user_prompt_template(&prompts.translation_user_prompt_template)
        .with_verbose(config.verbose)
        .with_refiner(self.0.refiner)
        .with_translator(self.0.translator)
        .with_composite_refine_translator(self.0.composite_refine_translator)
        .with_asker(self.0.asker)
        .with_primary_llm(Some(LLMIdentity::from_config(&config.llm, LLMSlot::Primary)))
        .with_ask_user_prompt_template(&prompts.ask_user_prompt_template)
        .with_ask_translated_user_prompt_template(&prompts.ask_translated_user_prompt_template)
        .with_selection_context_template(&prompts.selection_context_template)
        .with_ask_selection_template(&prompts.ask_selection_template)
        .with_ask_conversation_template(&prompts.ask_conversation_template)
        .with_screenshot_context_template(&prompts.screenshot_context_template)
        .with_ask_screenshot_template(&prompts.ask_screenshot_template)
        .with_window_text_context_template(&prompts.window_text_context_template)
        .with_ask_window_text_template(&prompts.ask_window_text_template)
        .with_clipboard_writer(copy)
    }
}

/// The `focusedInputWriter` closure of the native UI's controller.
struct UIFocusedInput {
    delivery: FocusedInputDelivery,
    live_paste_delivery: FocusedInputDelivery,
    preparation: AsyncAction,
    completion: AsyncHandler<bool>,
    reconciliation: FocusedInputReconciliation,
    sentence_delivery: FocusedInputSentenceDelivery,
}

impl UIFocusedInput {
    async fn write(&self, text: String) -> anyhow::Result<FocusedInputDeliveryResult> {
        (self.preparation)().await;
        let result = self.deliver_sentence(text).await;
        (self.completion)(result.as_ref().is_ok_and(|result| result.ok)).await;
        result
    }

    /// A turn refined together with the sentence around the caret replaces
    /// that sentence (selected in the field); when it cannot be selected,
    /// only the dictation part is delivered.
    async fn deliver_sentence(&self, text: String) -> anyhow::Result<FocusedInputDeliveryResult> {
        match (self.sentence_delivery)(text.clone()).await {
            SentenceDeliveryPlan::NotUsed => self.deliver_reconciled(text).await,
            SentenceDeliveryPlan::RegionSelected => self.delivery.deliver(&text).await,
            SentenceDeliveryPlan::DictationOnly(part) => self.deliver_reconciled(part).await,
            SentenceDeliveryPlan::Typed => Ok(FocusedInputDeliveryResult::success("field-text-retyped")),
            SentenceDeliveryPlan::Paste(rest) => self.live_paste_delivery.deliver(&rest).await,
            SentenceDeliveryPlan::Untouched(reason) => Ok(Self::not_replaced(&reason)),
        }
    }

    /// Text typed live during push-to-talk is edited in place with
    /// keystrokes; only turns without live text use regular delivery.
    async fn deliver_reconciled(&self, text: String) -> anyhow::Result<FocusedInputDeliveryResult> {
        match (self.reconciliation)(text.clone()).await {
            LiveInputReconciliation::NotLive => self.delivery.deliver(&text).await,
            LiveInputReconciliation::Completed => Ok(FocusedInputDeliveryResult::success("live-typed")),
            LiveInputReconciliation::Paste(rest) => self.live_paste_delivery.deliver(&rest).await,
            LiveInputReconciliation::Untouched(reason) => Ok(Self::not_replaced(&reason)),
        }
    }

    fn not_replaced(reason: &str) -> FocusedInputDeliveryResult {
        FocusedInputDeliveryResult::failure(
            "edited_text_not_replaced",
            &UntypeRuntimeFactory::edited_text_not_replaced(reason),
        )
    }
}

/// Gives the transcript to the UI as events.
///
/// PORT-NOTE: the Swift class takes no lock. Here its two variables are in
/// one, released before `emit` is called.
#[doc(hidden)]
pub struct UITranscriptRenderer {
    emit: UITranscriptSink,
    state: Mutex<UIRendererState>,
}

#[derive(Default)]
struct UIRendererState {
    last_partial_text: Option<String>,
    disposed: bool,
}

impl UITranscriptRenderer {
    pub fn new(emit: UITranscriptSink) -> Self {
        Self { emit, state: Mutex::default() }
    }

    /// Runs `change` unless disposed, then emits what it gives.
    fn update(&self, change: impl FnOnce(&mut UIRendererState) -> Option<UITranscriptEvent>) {
        let event = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if state.disposed {
                return;
            }
            change(&mut state)
        };
        if let Some(event) = event {
            (self.emit)(event);
        }
    }
}

impl TranscriptRendering for UITranscriptRenderer {
    fn partial(&self, text: &str) {
        self.update(|state| {
            let filtered = ui_filter_marker_tokens(text);
            let repeated =
                state.last_partial_text.as_deref().is_some_and(|last| swift_compat::strings_equal(last, &filtered));
            if filtered.is_empty() || repeated {
                return None;
            }
            state.last_partial_text = Some(filtered.clone());
            Some(UITranscriptEvent::Partial(filtered))
        });
    }

    fn r#final(&self, text: &str) {
        self.update(|state| {
            state.last_partial_text = None;
            let filtered = ui_filter_marker_tokens(text);
            (!filtered.is_empty()).then_some(UITranscriptEvent::Final(filtered))
        });
    }

    fn turn_boundary(&self) {
        self.update(|state| {
            state.last_partial_text = None;
            Some(UITranscriptEvent::TurnBoundary)
        });
    }

    fn refined(&self, text: &str) {
        self.update(|state| {
            state.last_partial_text = None;
            let filtered = ui_filter_marker_tokens(text);
            (!filtered.is_empty()).then_some(UITranscriptEvent::Processed(filtered))
        });
    }

    fn dispose(&self) {
        self.update(|state| {
            state.disposed = true;
            state.last_partial_text = None;
            None
        });
    }
}

fn ui_filter_marker_tokens(text: &str) -> String {
    let text = replacing_occurrences(text, "<end>", "");
    let text = replacing_occurrences(&text, "<fin>", "");
    swift_compat::trim_whitespaces_and_newlines(&text).to_string()
}
