//! Port of Sources/UntypeMac/VoiceAgentProtocolController.swift

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use futures_util::FutureExt as _;
use futures_util::future::BoxFuture;
use unicode_segmentation::UnicodeSegmentation as _;
use untype_core::llm_failure_notice::{LLMFailureCause, LLMIdentity, LLMOperatorFailure, LLMOperatorSteps};
use untype_core::llm_refiners::{
    CompositeRefineTranslateRequest, CompositeRefineTranslating, LLMImageAttachment, LLMRefinementError,
    LLMRefinementFailureKind, LLMTextRefining, ProgressHandler,
};
use untype_core::prompt_config::UntypePromptDefaults;
use untype_core::protocol_jsonl_writer::{JsonlProtocolWriter, ProtocolEvent, ProtocolLanguage};
use untype_core::protocol_marker_matcher::{MarkerKind, find_first_marker};
use untype_core::protocol_state_machine::{
    DrainForShutdownOptions, OperatorKey, ProtocolAction, ProtocolSettingsSnapshot, ProtocolStatusReport,
    VoiceCommandStateMachine,
};
use untype_core::resolved_config::{InteractionMode, MarkerConfig, OperatorState, TranslationPolicy};
use untype_core::swift_compat::{
    self, dispatch_uptime_nanoseconds, localized_description, replacing_occurrences,
};
use untype_core::transcript_renderer::TranscriptRendering;
use untype_core::untype_error::UntypeError;

use crate::focused_input_delivery::{FocusedInputDeliveryError, FocusedInputDeliveryResult};
use crate::release_latency_logger::{
    ProtocolSubmissionSummary, ReleaseLatencyFocusedInput, release_latency_milliseconds,
};
use crate::untype_turn_context::{AskConversation, AskExchange, SelectionRole, UntypeTurnContext};
use crate::window_text_capture::WindowText;

/// Swift `(_ line: String, _ warning: Bool) -> Void`.
pub type DiagnosticWriter = Arc<dyn Fn(&str, bool) + Send + Sync>;

/// Swift `(LLMOperatorFailure) -> Void`.
pub type LLMFailureHandler = Arc<dyn Fn(LLMOperatorFailure) + Send + Sync>;

#[derive(Clone)]
pub struct ProtocolControllerDiagnostics {
    pub write: DiagnosticWriter,
    /// A language model step of a section that did not run, for the user
    /// (plan-085): once per section, after its steps, before delivery. The
    /// warning line is written as well.
    pub llm_failure: Option<LLMFailureHandler>,
}

impl Default for ProtocolControllerDiagnostics {
    /// The default argument of the Swift initializers: lines go nowhere.
    fn default() -> Self {
        Self::new(Arc::new(|_, _| {}))
    }
}

impl ProtocolControllerDiagnostics {
    pub fn new(write: DiagnosticWriter) -> Self {
        Self { write, llm_failure: None }
    }

    pub fn with_llm_failure(mut self, llm_failure: Option<LLMFailureHandler>) -> Self {
        self.llm_failure = llm_failure;
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EndProtocolSessionOptions {
    pub submit_pending: bool,
}

impl EndProtocolSessionOptions {
    pub fn new(submit_pending: bool) -> Self {
        Self { submit_pending }
    }
}

/// The LLM clients of one model: the primary LLM, or the alternative LLM
/// used while the Alternative operator is on.
#[derive(Clone, Default)]
pub struct ProtocolLLMClients {
    pub refiner: Option<Arc<dyn LLMTextRefining>>,
    pub translator: Option<Arc<dyn LLMTextRefining>>,
    pub composite_refine_translator: Option<Arc<dyn CompositeRefineTranslating>>,
    pub asker: Option<Arc<dyn LLMTextRefining>>,
    /// Which model these clients call, for failure messages.
    pub identity: Option<LLMIdentity>,
}

impl ProtocolLLMClients {
    /// The Swift initializer with `identity` at its default, nil.
    pub fn new(
        refiner: Option<Arc<dyn LLMTextRefining>>,
        translator: Option<Arc<dyn LLMTextRefining>>,
        composite_refine_translator: Option<Arc<dyn CompositeRefineTranslating>>,
        asker: Option<Arc<dyn LLMTextRefining>>,
    ) -> Self {
        Self { refiner, translator, composite_refine_translator, asker, identity: None }
    }

    pub fn with_identity(mut self, identity: Option<LLMIdentity>) -> Self {
        self.identity = identity;
        self
    }
}

/// Swift `VoiceAgentProtocolController.TextDelivery`.
pub type TextDelivery = Arc<dyn Fn(String) -> BoxFuture<'static, anyhow::Result<()>> + Send + Sync>;

/// Swift `VoiceAgentProtocolController.FocusedInputTextDelivery`.
pub type FocusedInputTextDelivery =
    Arc<dyn Fn(String) -> BoxFuture<'static, anyhow::Result<FocusedInputDeliveryResult>> + Send + Sync>;

/// Turns the final transcript into sections, runs the operators of each
/// section and delivers the result. Shared as `Arc`.
///
/// PORT-NOTE: the Swift class is not an actor and takes no lock: its methods
/// run on whichever thread calls them, and two of them may be under way at
/// once (a final that arrives while a release is processed). The port keeps
/// that: the three flags are atomics, the state machine, the writer, the
/// renderer and the turn context lock themselves for one call at a time,
/// and nothing is held across an `.await`.
pub struct VoiceAgentProtocolController {
    mode: InteractionMode,
    renderer: Arc<dyn TranscriptRendering>,
    writer: Option<Arc<JsonlProtocolWriter>>,
    state_machine: VoiceCommandStateMachine,
    translation_policy: TranslationPolicy,
    translation_user_prompt_template: String,
    verbose: bool,
    refiner: Option<Arc<dyn LLMTextRefining>>,
    translator: Option<Arc<dyn LLMTextRefining>>,
    composite_refine_translator: Option<Arc<dyn CompositeRefineTranslating>>,
    asker: Option<Arc<dyn LLMTextRefining>>,
    alternative_llm: Option<ProtocolLLMClients>,
    /// The primary model, for failure messages.
    primary_llm: Option<LLMIdentity>,
    ask_user_prompt_template: String,
    ask_translated_user_prompt_template: String,
    turn_context: Option<Arc<UntypeTurnContext>>,
    ask_conversation: Option<Arc<AskConversation>>,
    selection_context_template: String,
    ask_selection_template: String,
    ask_conversation_template: String,
    screenshot_context_template: String,
    ask_screenshot_template: String,
    window_text_context_template: String,
    ask_window_text_template: String,
    clipboard_writer: TextDelivery,
    input_writer: TextDelivery,
    focused_input_writer: Option<FocusedInputTextDelivery>,
    diagnostics: ProtocolControllerDiagnostics,
    visible_operator_diagnostics: bool,
    streaming_progress: Option<ProgressHandler>,

    session_started: AtomicBool,
    session_ended: AtomicBool,
    disposed: AtomicBool,
}

impl VoiceAgentProtocolController {
    /// The Swift initializer with every defaulted parameter at its default;
    /// each has a `with_…` setter.
    pub fn new(
        mode: InteractionMode,
        renderer: Arc<dyn TranscriptRendering>,
        markers: &MarkerConfig,
        initial_operators: OperatorState,
        translation_policy: TranslationPolicy,
    ) -> Self {
        Self {
            mode,
            renderer,
            writer: None,
            state_machine: VoiceCommandStateMachine::new(markers, initial_operators, translation_policy),
            translation_policy,
            translation_user_prompt_template: UntypePromptDefaults::TRANSLATION_USER_PROMPT_TEMPLATE.to_string(),
            verbose: false,
            refiner: None,
            translator: None,
            composite_refine_translator: None,
            asker: None,
            alternative_llm: None,
            primary_llm: None,
            ask_user_prompt_template: UntypePromptDefaults::ASK_USER_PROMPT_TEMPLATE.to_string(),
            ask_translated_user_prompt_template: UntypePromptDefaults::ASK_TRANSLATED_USER_PROMPT_TEMPLATE.to_string(),
            turn_context: None,
            ask_conversation: None,
            selection_context_template: UntypePromptDefaults::SELECTION_CONTEXT_TEMPLATE.to_string(),
            ask_selection_template: UntypePromptDefaults::ASK_SELECTION_TEMPLATE.to_string(),
            ask_conversation_template: UntypePromptDefaults::ASK_CONVERSATION_TEMPLATE.to_string(),
            screenshot_context_template: UntypePromptDefaults::SCREENSHOT_CONTEXT_TEMPLATE.to_string(),
            ask_screenshot_template: UntypePromptDefaults::ASK_SCREENSHOT_TEMPLATE.to_string(),
            window_text_context_template: UntypePromptDefaults::WINDOW_TEXT_CONTEXT_TEMPLATE.to_string(),
            ask_window_text_template: UntypePromptDefaults::ASK_WINDOW_TEXT_TEMPLATE.to_string(),
            clipboard_writer: Arc::new(|_| async { Ok(()) }.boxed()),
            input_writer: Arc::new(|_| async { Ok(()) }.boxed()),
            focused_input_writer: None,
            diagnostics: ProtocolControllerDiagnostics::default(),
            visible_operator_diagnostics: false,
            streaming_progress: None,
            session_started: AtomicBool::new(false),
            session_ended: AtomicBool::new(false),
            disposed: AtomicBool::new(false),
        }
    }

    pub fn with_writer(mut self, writer: Option<Arc<JsonlProtocolWriter>>) -> Self {
        self.writer = writer;
        self
    }

    pub fn with_translation_user_prompt_template(mut self, template: impl Into<String>) -> Self {
        self.translation_user_prompt_template = template.into();
        self
    }

    pub fn with_verbose(mut self, verbose: bool) -> Self {
        self.verbose = verbose;
        self
    }

    pub fn with_refiner(mut self, refiner: Option<Arc<dyn LLMTextRefining>>) -> Self {
        self.refiner = refiner;
        self
    }

    pub fn with_translator(mut self, translator: Option<Arc<dyn LLMTextRefining>>) -> Self {
        self.translator = translator;
        self
    }

    pub fn with_composite_refine_translator(
        mut self,
        composite_refine_translator: Option<Arc<dyn CompositeRefineTranslating>>,
    ) -> Self {
        self.composite_refine_translator = composite_refine_translator;
        self
    }

    pub fn with_asker(mut self, asker: Option<Arc<dyn LLMTextRefining>>) -> Self {
        self.asker = asker;
        self
    }

    pub fn with_alternative_llm(mut self, alternative_llm: Option<ProtocolLLMClients>) -> Self {
        self.alternative_llm = alternative_llm;
        self
    }

    pub fn with_primary_llm(mut self, primary_llm: Option<LLMIdentity>) -> Self {
        self.primary_llm = primary_llm;
        self
    }

    pub fn with_ask_user_prompt_template(mut self, template: impl Into<String>) -> Self {
        self.ask_user_prompt_template = template.into();
        self
    }

    pub fn with_ask_translated_user_prompt_template(mut self, template: impl Into<String>) -> Self {
        self.ask_translated_user_prompt_template = template.into();
        self
    }

    pub fn with_turn_context(mut self, turn_context: Option<Arc<UntypeTurnContext>>) -> Self {
        self.turn_context = turn_context;
        self
    }

    pub fn with_ask_conversation(mut self, ask_conversation: Option<Arc<AskConversation>>) -> Self {
        self.ask_conversation = ask_conversation;
        self
    }

    pub fn with_selection_context_template(mut self, template: impl Into<String>) -> Self {
        self.selection_context_template = template.into();
        self
    }

    pub fn with_ask_selection_template(mut self, template: impl Into<String>) -> Self {
        self.ask_selection_template = template.into();
        self
    }

    pub fn with_ask_conversation_template(mut self, template: impl Into<String>) -> Self {
        self.ask_conversation_template = template.into();
        self
    }

    pub fn with_screenshot_context_template(mut self, template: impl Into<String>) -> Self {
        self.screenshot_context_template = template.into();
        self
    }

    pub fn with_ask_screenshot_template(mut self, template: impl Into<String>) -> Self {
        self.ask_screenshot_template = template.into();
        self
    }

    pub fn with_window_text_context_template(mut self, template: impl Into<String>) -> Self {
        self.window_text_context_template = template.into();
        self
    }

    pub fn with_ask_window_text_template(mut self, template: impl Into<String>) -> Self {
        self.ask_window_text_template = template.into();
        self
    }

    pub fn with_clipboard_writer(mut self, clipboard_writer: TextDelivery) -> Self {
        self.clipboard_writer = clipboard_writer;
        self
    }

    /// Used only while no focused input writer is set.
    pub fn with_input_writer(mut self, input_writer: TextDelivery) -> Self {
        self.input_writer = input_writer;
        self
    }

    pub fn with_focused_input_writer(mut self, focused_input_writer: Option<FocusedInputTextDelivery>) -> Self {
        self.focused_input_writer = focused_input_writer;
        self
    }

    pub fn with_diagnostics(mut self, diagnostics: ProtocolControllerDiagnostics) -> Self {
        self.diagnostics = diagnostics;
        self
    }

    pub fn with_visible_operator_diagnostics(mut self, visible_operator_diagnostics: bool) -> Self {
        self.visible_operator_diagnostics = visible_operator_diagnostics;
        self
    }

    pub fn with_streaming_progress(mut self, streaming_progress: Option<ProgressHandler>) -> Self {
        self.streaming_progress = streaming_progress;
        self
    }

    fn is_disposed(&self) -> bool {
        self.disposed.load(Ordering::SeqCst)
    }

    fn has_session_ended(&self) -> bool {
        self.session_ended.load(Ordering::SeqCst)
    }

    pub fn start_session(&self) -> anyhow::Result<()> {
        if self.session_started.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        self.write_protocol(&ProtocolEvent::SessionStarted)?;
        Ok(())
    }

    pub fn partial(&self, text: &str) {
        if self.is_disposed() {
            return;
        }
        if self.mode != InteractionMode::AgentProtocol {
            self.renderer.partial(text);
        }
    }

    pub fn partial_contains_actionable_command(&self, text: &str) -> bool {
        let Some(found) = find_first_marker(text, self.state_machine.definitions()) else {
            return false;
        };
        match found.kind {
            MarkerKind::SectionEnd | MarkerKind::SectionCancel => true,
            MarkerKind::LiteralNext => false,
            MarkerKind::StateCommand => {
                let tokens = command_argument_tokens(found.end, text);
                let Some(operator_name) = tokens.first().map(|token| swift_compat::lowercased(token)) else {
                    return false;
                };
                if operator_name == "status" {
                    return true;
                }
                if OperatorKey::from_raw(&operator_name).is_none() {
                    return true;
                }
                if tokens.len() <= 1 {
                    return true;
                }
                let value = swift_compat::lowercased(&tokens[1]);
                value == "on" || value == "off"
            }
        }
    }

    pub fn has_pending_content(&self) -> bool {
        self.state_machine.status_report().pending_section
    }

    pub async fn r#final(&self, text: &str) -> anyhow::Result<()> {
        if self.is_disposed() {
            return Ok(());
        }

        let result = self.state_machine.process_final(text);
        if self.mode != InteractionMode::AgentProtocol && !result.visible_text.is_empty() {
            self.renderer.r#final(&result.visible_text);
        }
        for action in result.actions {
            self.handle_action(action).await?;
        }
        Ok(())
    }

    pub async fn submit_pending(&self) -> anyhow::Result<ProtocolSubmissionSummary> {
        if self.has_session_ended() || self.is_disposed() {
            return Ok(ProtocolSubmissionSummary::default());
        }
        let mut summary = ProtocolSubmissionSummary::default();
        for action in self.state_machine.drain_for_shutdown(DrainForShutdownOptions::new(true)) {
            summary.merge(&self.handle_action(action).await?);
        }
        Ok(summary)
    }

    /// A release with no dictated text: still process the turn when the
    /// selected text alone can be processed (Ask, or refine/translate with the
    /// selection as material), or when Ask can answer about the screenshot.
    /// Returns None when there is nothing to do.
    pub async fn submit_without_dictation(&self) -> anyhow::Result<Option<ProtocolSubmissionSummary>> {
        if self.has_session_ended() || self.is_disposed() {
            return Ok(None);
        }
        let operators = self.state_machine.active_operator_keys();
        let on = |key: OperatorKey| operators.contains(&key);
        let context = self.turn_context.as_ref();
        let has_selection =
            on(OperatorKey::Selection) && context.is_some_and(|context| context.selected_text().is_some());
        let has_screenshot = on(OperatorKey::Screenshot) && context.is_some_and(|context| context.has_screenshot());
        let processes_selection = has_selection
            && (on(OperatorKey::Ask)
                || (context.is_some_and(|context| context.selection_role() == SelectionRole::Material)
                    && (on(OperatorKey::Refine) || on(OperatorKey::Translate))));
        let asks_about_screenshot = has_screenshot && on(OperatorKey::Ask);
        let asks_about_window_text = on(OperatorKey::WindowText)
            && on(OperatorKey::Ask)
            && context.is_some_and(|context| context.has_window_text());
        if !(processes_selection || asks_about_screenshot || asks_about_window_text) {
            return Ok(None);
        }
        self.handle_action(ProtocolAction::SectionSubmitted {
            section_id: self.state_machine.make_section_id(),
            raw_text: String::new(),
            operators,
        })
        .await
        .map(Some)
    }

    /// Swift `endSession(reason:options:)`; its default is
    /// `EndProtocolSessionOptions::default()`.
    pub async fn end_session(&self, reason: &str, options: EndProtocolSessionOptions) -> anyhow::Result<()> {
        if self.has_session_ended() {
            return Ok(());
        }
        for action in self.state_machine.drain_for_shutdown(DrainForShutdownOptions::new(options.submit_pending)) {
            self.handle_action(action).await?;
        }
        self.write_protocol(&ProtocolEvent::SessionEnded { reason: reason.to_string() })?;
        if let Some(writer) = &self.writer {
            writer.end();
        }
        self.session_ended.store(true, Ordering::SeqCst);
        Ok(())
    }

    pub async fn toggle_operator(&self, key: OperatorKey) -> anyhow::Result<()> {
        if self.has_session_ended() || self.is_disposed() {
            return Ok(());
        }
        self.handle_action(self.state_machine.toggle_operator(key)).await?;
        Ok(())
    }

    pub fn dispose(&self) {
        if self.disposed.swap(true, Ordering::SeqCst) {
            return;
        }
        let dispose = |refiner: &Option<Arc<dyn LLMTextRefining>>| {
            if let Some(refiner) = refiner {
                refiner.dispose();
            }
        };
        let dispose_composite = |composite: &Option<Arc<dyn CompositeRefineTranslating>>| {
            if let Some(composite) = composite {
                composite.dispose();
            }
        };
        dispose(&self.refiner);
        dispose(&self.translator);
        dispose_composite(&self.composite_refine_translator);
        dispose(&self.asker);
        if let Some(alternative) = &self.alternative_llm {
            dispose(&alternative.refiner);
            dispose(&alternative.translator);
            dispose_composite(&alternative.composite_refine_translator);
            dispose(&alternative.asker);
        }
        self.renderer.dispose();
    }

    pub fn settings_snapshot(&self) -> ProtocolSettingsSnapshot {
        self.state_machine.settings_snapshot()
    }

    async fn handle_action(&self, action: ProtocolAction) -> anyhow::Result<ProtocolSubmissionSummary> {
        match action {
            ProtocolAction::StateChanged { key, value, target_policy } => {
                self.write_protocol(&ProtocolEvent::StateChanged { key, value, target_policy })?;
                if self.verbose {
                    self.write_diagnostic(
                        &format!("[untype] protocol state: {}={}", key.as_str(), if value { "on" } else { "off" }),
                        false,
                    );
                }
                Ok(ProtocolSubmissionSummary::default())
            }
            ProtocolAction::StatusReported(report) => {
                self.write_protocol(&ProtocolEvent::StatusReported(report))?;
                if self.mode != InteractionMode::AgentProtocol {
                    self.renderer.refined(&format_status_report(&report));
                }
                if self.verbose {
                    self.write_diagnostic(
                        &format!("[untype] protocol status: {}", format_status_summary(&report)),
                        false,
                    );
                }
                Ok(ProtocolSubmissionSummary::default())
            }
            ProtocolAction::SectionSubmitted { section_id, raw_text, operators } => {
                self.write_protocol(&ProtocolEvent::SectionSubmitted {
                    section_id: section_id.clone(),
                    raw_text: raw_text.clone(),
                })?;
                if self.mode != InteractionMode::AgentProtocol {
                    self.renderer.turn_boundary();
                }
                Ok(self.process_section(section_id, raw_text, operators).await)
            }
            ProtocolAction::SectionCancelled { section_id, reason } => {
                self.write_protocol(&ProtocolEvent::SectionCancelled { section_id: section_id.clone(), reason })?;
                if self.verbose {
                    self.write_diagnostic(
                        &format!("[untype] protocol section cancelled: {section_id} ({})", reason.as_str()),
                        false,
                    );
                }
                Ok(ProtocolSubmissionSummary::default())
            }
            ProtocolAction::Warning { message } => {
                self.warn(&message);
                Ok(ProtocolSubmissionSummary::default())
            }
            ProtocolAction::SectionEmpty => {
                if self.verbose {
                    self.write_diagnostic("[untype] protocol: empty section ignored", false);
                }
                Ok(ProtocolSubmissionSummary::default())
            }
        }
    }

    async fn process_section(
        &self,
        section_id: String,
        raw_text: String,
        operators: Vec<OperatorKey>,
    ) -> ProtocolSubmissionSummary {
        let section_started = dispatch_uptime_nanoseconds();
        let on = |key: OperatorKey| operators.contains(&key);
        let context = self.turn_context.as_ref();
        // Selection: as material it is the text to process (the dictation
        // follows it); as context it is a reference block added to the input.
        let selection = if on(OperatorKey::Selection) {
            context.and_then(|context| context.selected_text())
        } else {
            None
        };
        let selection_role = context.map_or(SelectionRole::Material, |context| context.selection_role());
        let mut process_input = raw_text.clone();
        let mut selection_reference: Option<String> = None;
        if let Some(selection) = &selection {
            match selection_role {
                SelectionRole::Material => {
                    process_input =
                        if raw_text.is_empty() { selection.clone() } else { format!("{selection}\n\n{raw_text}") };
                }
                SelectionRole::Context => {
                    selection_reference =
                        Some(replacing_occurrences(&self.selection_context_template, "{selection}", selection));
                }
            }
        }
        // The user edited the text in the field while dictating (moved the
        // caret, typed over a word): what stands in the field is processed,
        // not what was spoken in the order it was spoken, and the output
        // replaces it there.
        let mut spoken_text = raw_text.clone();
        let processes_text = on(OperatorKey::Refine) || on(OperatorKey::Translate) || on(OperatorKey::Ask);
        let mut edited: Option<String> = None;
        if selection.is_none()
            && processes_text
            && !raw_text.is_empty()
            && let Some(context) = context
        {
            edited = context.edited_field_text().await;
        }
        if let Some(edited) = edited {
            process_input = edited.clone();
            spoken_text = edited.clone();
            if self.verbose || self.visible_operator_diagnostics {
                self.write_diagnostic(
                    &format!(
                        "[untype] protocol: the text was edited in the field during the dictation; the field's text is processed ({} characters, {} dictated)",
                        swift_compat::count(&edited),
                        swift_compat::count(&raw_text)
                    ),
                    false,
                );
            }
        } else if selection.is_none()
            && on(OperatorKey::Refine)
            && !on(OperatorKey::Ask)
            && !raw_text.is_empty()
            && let Some(sentence) = context.and_then(|context| context.take_sentence(&raw_text))
        {
            process_input = sentence.compose(&raw_text);
            if self.verbose || self.visible_operator_diagnostics {
                self.write_diagnostic(
                    &format!(
                        "[untype] protocol refine: the sentence around the cursor is included ({} characters)",
                        sentence.length()
                    ),
                    false,
                );
            }
        }
        // Screenshot: the image goes with every LLM call of the section and
        // the prompt says so. Operator on but no screenshot captured: no LLM
        // call (the capture already warned why).
        let wants_screenshot = on(OperatorKey::Screenshot);
        let screenshot = match context {
            Some(context) if wants_screenshot => context.screenshot().await,
            _ => None,
        };
        let image = screenshot.as_ref().map(|screenshot| &screenshot.image);
        let screenshot_reference = screenshot.as_ref().map(|screenshot| {
            replacing_occurrences(&self.screenshot_context_template, "{app}", &screenshot.app_name)
        });
        // Window text: the text of the app's window is a reference block
        // of every LLM call of the section. Operator on but nothing
        // captured: no LLM call (the capture already warned why).
        let wants_window_text = on(OperatorKey::WindowText);
        let window_text = match context {
            Some(context) if wants_window_text => context.window_text().await,
            _ => None,
        };
        let window_text_reference = window_text
            .as_ref()
            .map(|captured| render_window_text(&self.window_text_context_template, captured));
        let with_reference = |input: &str| -> String {
            [
                Some(input),
                selection_reference.as_deref(),
                window_text_reference.as_deref(),
                screenshot_reference.as_deref(),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("\n\n")
        };
        let mut current = process_input.clone();
        let mut refined_text: Option<String> = None;
        let mut source_language: Option<ProtocolLanguage> = None;
        let mut target_language: Option<ProtocolLanguage> = None;
        let mut summary = ProtocolSubmissionSummary { sections_processed: 1, ..ProtocolSubmissionSummary::default() };
        // Alternative: every LLM call of this section goes to the
        // alternative LLM. Not configured: no LLM call at all (never the
        // primary LLM), with one warning.
        let use_alternative = on(OperatorKey::Alternative);
        let llm_operators_on = on(OperatorKey::Ask) || on(OperatorKey::Refine) || on(OperatorKey::Translate);
        let alternative_missing = use_alternative && self.alternative_llm.is_none();
        let screenshot_missing = wants_screenshot && screenshot.is_none();
        let window_text_missing = wants_window_text && window_text.is_none();
        if alternative_missing && llm_operators_on {
            self.warn("Alternative LLM operator is enabled, but no alternative LLM is configured (Settings → Language Models → Alternative, or UNTYPE_ALT_LLM_PROVIDER and UNTYPE_ALT_LLM_MODEL). The text was not processed by an LLM.");
        } else if screenshot_missing && llm_operators_on {
            self.warn("Screenshot operator is enabled, but no screenshot of the app's window was captured. The text was not processed by an LLM.");
        }
        if window_text_missing && llm_operators_on && !alternative_missing && !screenshot_missing {
            self.warn("Window text operator is enabled, but the text of the app's window was not captured. The text was not processed by an LLM.");
        }
        let skip_llm = alternative_missing || screenshot_missing || window_text_missing;
        // The model these steps call, and the steps that did not run, told
        // to the user once after the steps (plan-085).
        let llm_in_use = if use_alternative {
            self.alternative_llm.as_ref().and_then(|alternative| alternative.identity.clone())
        } else {
            self.primary_llm.clone()
        };
        let mut llm_failures: Vec<LLMOperatorFailure> = Vec::new();
        let warn_missing_llm = |failures: &mut Vec<LLMOperatorFailure>, steps: LLMOperatorSteps, message: &str| {
            if skip_llm {
                return;
            }
            self.warn(message);
            failures.push(LLMOperatorFailure::new(
                steps,
                llm_in_use.clone(),
                LLMFailureCause::NotConfigured,
                message,
            ));
        };
        let record_llm_failure =
            |failures: &mut Vec<LLMOperatorFailure>, steps: LLMOperatorSteps, error: &anyhow::Error| {
                failures.push(LLMOperatorFailure::from_error(steps, llm_in_use.clone(), error));
            };
        let clients = if screenshot_missing || window_text_missing {
            ProtocolLLMClients::default()
        } else if use_alternative {
            self.alternative_llm.clone().unwrap_or_default()
        } else {
            ProtocolLLMClients::new(
                self.refiner.clone(),
                self.translator.clone(),
                self.composite_refine_translator.clone(),
                self.asker.clone(),
            )
        };
        let ProtocolLLMClients { refiner, translator, composite_refine_translator, asker, .. } = clients;
        // Ask: the section is a request to the model and its answer becomes
        // the output. Refine is moot (the model reads the raw dictation);
        // translate only chooses the answer's language.
        let should_ask = on(OperatorKey::Ask);
        let composite = if !should_ask && on(OperatorKey::Refine) && on(OperatorKey::Translate) {
            composite_refine_translator
        } else {
            None
        };
        let should_composite_process = composite.is_some();
        let on_progress = self.make_streaming_progress_handler(&section_id);

        if should_ask {
            if let Some(asker) = &asker {
                self.operator_diagnostic(OperatorKey::Ask, "started");
                let request = if spoken_text.is_empty() {
                    if selection.is_some() {
                        "(no spoken request: respond to the selected text)"
                    } else if screenshot.is_some() {
                        "(no spoken request: respond to what the screenshot shows)"
                    } else {
                        "(no spoken request: respond to the text of the window)"
                    }
                    .to_string()
                } else {
                    spoken_text.clone()
                };
                let mut prompt = replacing_occurrences(&self.ask_user_prompt_template, "{text}", &request);
                if on(OperatorKey::Translate) {
                    let source = detect_protocol_language(if spoken_text.is_empty() {
                        selection.as_deref().unwrap_or("")
                    } else {
                        &spoken_text
                    });
                    let target = target_language_for(source, self.translation_policy);
                    source_language = Some(source);
                    target_language = Some(target);
                    prompt = replacing_occurrences(
                        &self.ask_translated_user_prompt_template,
                        "{target_language}",
                        language_display_name(target),
                    );
                    prompt = replacing_occurrences(&prompt, "{text}", &request);
                }
                // Follow-up sends the conversation so far; without it every
                // Ask starts a new conversation.
                let mut preamble: Vec<String> = Vec::new();
                if on(OperatorKey::Followup) {
                    let history =
                        self.ask_conversation.as_ref().map(|conversation| conversation.rendered()).unwrap_or_default();
                    if !history.is_empty() {
                        preamble.push(replacing_occurrences(&self.ask_conversation_template, "{history}", &history));
                    }
                } else if let Some(conversation) = &self.ask_conversation {
                    conversation.clear();
                }
                if let Some(selection) = &selection {
                    preamble.push(replacing_occurrences(&self.ask_selection_template, "{selection}", selection));
                }
                if let Some(window_text) = &window_text {
                    preamble.push(render_window_text(&self.ask_window_text_template, window_text));
                }
                if let Some(screenshot) = &screenshot {
                    preamble.push(replacing_occurrences(
                        &self.ask_screenshot_template,
                        "{app}",
                        &screenshot.app_name,
                    ));
                }
                preamble.push(prompt);
                let prompt = preamble.join("\n\n");
                let started = dispatch_uptime_nanoseconds();
                match refine(&prompt, image, asker, &on_progress).await {
                    Ok(answer) => {
                        summary.ask_ms = Some(release_latency_milliseconds(started));
                        if !answer.is_empty() {
                            current = answer.clone();
                            if let Some(conversation) = &self.ask_conversation {
                                conversation.append(AskExchange::new(request, answer));
                            }
                        }
                        self.operator_diagnostic(OperatorKey::Ask, "completed");
                    }
                    Err(error) => {
                        summary.ask_ms = Some(summary.ask_ms.unwrap_or(0.0));
                        self.log_operator_failure(OperatorKey::Ask, &error);
                        record_llm_failure(&mut llm_failures, LLMOperatorSteps::ASK, &error);
                    }
                }
            } else {
                warn_missing_llm(
                    &mut llm_failures,
                    LLMOperatorSteps::ASK,
                    "Ask operator is enabled, but no LLM is configured.",
                );
            }
        } else if let Some(composite) = &composite {
            self.operator_diagnostic(OperatorKey::Refine, "started");
            self.operator_diagnostic(OperatorKey::Translate, "started");
            let source = detect_protocol_language(&current);
            let target = target_language_for(source, self.translation_policy);
            source_language = Some(source);
            target_language = Some(target);
            let started = dispatch_uptime_nanoseconds();
            let request =
                CompositeRefineTranslateRequest::new(with_reference(&process_input), language_display_name(target))
                    .with_image(image.cloned());
            match composite.refine_and_translate_with(&request, Some(on_progress.clone())).await {
                Ok(result) => {
                    let elapsed = release_latency_milliseconds(started);
                    summary.refine_ms = Some(elapsed);
                    summary.translate_ms = Some(elapsed);
                    refined_text = Some(result.refined_text);
                    current = result.translated_text;
                    self.operator_diagnostic(OperatorKey::Refine, "completed");
                    self.operator_diagnostic(OperatorKey::Translate, "completed");
                }
                Err(error) => {
                    summary.refine_ms = Some(summary.refine_ms.unwrap_or(0.0));
                    summary.translate_ms = Some(summary.translate_ms.unwrap_or(0.0));
                    self.log_operator_failure(OperatorKey::Refine, &error);
                    self.log_operator_failure(OperatorKey::Translate, &error);
                    record_llm_failure(
                        &mut llm_failures,
                        LLMOperatorSteps::REFINE.union(LLMOperatorSteps::TRANSLATE),
                        &error,
                    );
                }
            }
        } else if on(OperatorKey::Refine) {
            if let Some(refiner) = &refiner {
                self.operator_diagnostic(OperatorKey::Refine, "started");
                let started = dispatch_uptime_nanoseconds();
                match refine(&with_reference(&current), image, refiner, &on_progress).await {
                    Ok(refined) => {
                        summary.refine_ms = Some(release_latency_milliseconds(started));
                        if !refined.is_empty() {
                            refined_text = Some(refined.clone());
                            current = refined;
                        }
                        self.operator_diagnostic(OperatorKey::Refine, "completed");
                    }
                    Err(error) => {
                        summary.refine_ms = Some(summary.refine_ms.unwrap_or(0.0));
                        self.log_operator_failure(OperatorKey::Refine, &error);
                        record_llm_failure(&mut llm_failures, LLMOperatorSteps::REFINE, &error);
                    }
                }
            } else {
                warn_missing_llm(
                    &mut llm_failures,
                    LLMOperatorSteps::REFINE,
                    "Refine operator is enabled, but no LLM refiner is configured.",
                );
            }
        }

        if !should_ask && !should_composite_process && on(OperatorKey::Translate) {
            if let Some(translator) = &translator {
                self.operator_diagnostic(OperatorKey::Translate, "started");
                let source = detect_protocol_language(&current);
                let target = target_language_for(source, self.translation_policy);
                source_language = Some(source);
                target_language = Some(target);
                let prompt =
                    with_reference(&self.render_translation_prompt(&current, language_display_name(target)));
                let started = dispatch_uptime_nanoseconds();
                match refine(&prompt, image, translator, &on_progress).await {
                    Ok(translated) => {
                        summary.translate_ms = Some(release_latency_milliseconds(started));
                        if !translated.is_empty() {
                            current = translated;
                        }
                        self.operator_diagnostic(OperatorKey::Translate, "completed");
                    }
                    Err(error) => {
                        summary.translate_ms = Some(summary.translate_ms.unwrap_or(0.0));
                        self.log_operator_failure(OperatorKey::Translate, &error);
                        record_llm_failure(&mut llm_failures, LLMOperatorSteps::TRANSLATE, &error);
                    }
                }
            } else {
                warn_missing_llm(
                    &mut llm_failures,
                    LLMOperatorSteps::TRANSLATE,
                    "Translate operator is enabled, but no LLM translator is configured.",
                );
            }
        }

        if let Some(llm_failure) = &self.diagnostics.llm_failure {
            for failure in LLMOperatorFailure::merged(&llm_failures) {
                llm_failure(failure);
            }
        }

        let _ = self.write_protocol(&ProtocolEvent::SectionProcessed {
            section_id: section_id.clone(),
            operators: operators.clone(),
            raw_text,
            refined_text,
            source_language,
            target_language,
            output_text: current.clone(),
        });

        if self.mode != InteractionMode::AgentProtocol && !current.is_empty() {
            self.renderer.refined(&current);
        }

        if on(OperatorKey::Clipboard) {
            self.operator_diagnostic(OperatorKey::Clipboard, "started");
            let started = dispatch_uptime_nanoseconds();
            let copied = match (self.clipboard_writer)(current.clone()).await {
                Ok(()) => {
                    summary.clipboard_ms = Some(release_latency_milliseconds(started));
                    self.write_protocol(&ProtocolEvent::ClipboardCopied { section_id: section_id.clone() })
                        .map_err(anyhow::Error::from)
                }
                Err(error) => Err(error),
            };
            match copied {
                Ok(()) => self.operator_diagnostic(OperatorKey::Clipboard, "completed"),
                Err(error) => {
                    summary.clipboard_ms = Some(summary.clipboard_ms.unwrap_or(0.0));
                    self.log_operator_failure(OperatorKey::Clipboard, &error);
                }
            }
        }

        if on(OperatorKey::Input) {
            self.operator_diagnostic(OperatorKey::Input, "started");
            if let Err(error) = self.deliver_to_focused_input(&section_id, &current, &mut summary).await {
                summary.focused_input_ms = Some(summary.focused_input_ms.unwrap_or(0.0));
                summary.focused_input = Some(ReleaseLatencyFocusedInput::failure(&error));
                self.warn(&format!(
                    "input operator failed: {} Check that the target control is focused before command send completes, and grant Accessibility permission to the app running untype.",
                    localized_description(&error)
                ));
            }
        }
        summary.operator_processing_ms = Some(release_latency_milliseconds(section_started));
        summary
    }

    /// The body of the `do` block of Swift's Input operator.
    async fn deliver_to_focused_input(
        &self,
        section_id: &str,
        text: &str,
        summary: &mut ProtocolSubmissionSummary,
    ) -> anyhow::Result<()> {
        let started = dispatch_uptime_nanoseconds();
        let result = match &self.focused_input_writer {
            Some(focused_input_writer) => focused_input_writer(text.to_string()).await?,
            None => {
                (self.input_writer)(text.to_string()).await?;
                FocusedInputDeliveryResult::success("in-process")
            }
        };
        let elapsed = release_latency_milliseconds(started);
        summary.focused_input_ms = Some(elapsed);
        summary.focused_input = Some(ReleaseLatencyFocusedInput::from_result(&result));
        if !result.ok {
            let mut error = FocusedInputDeliveryError::new(format!(
                "{}: {}",
                result.code.as_deref().unwrap_or("focused_input_failed"),
                result.message.as_deref().unwrap_or("Focused input delivery failed.")
            ));
            error.code = result.code;
            return Err(error.into());
        }
        self.write_protocol(&ProtocolEvent::InputSent { section_id: section_id.to_string() })?;
        self.operator_diagnostic(
            OperatorKey::Input,
            &format!("completed via {}", result.method.as_deref().unwrap_or("unknown")),
        );
        Ok(())
    }

    /// Builds the streaming progress closure forwarded to the refine/translate/composite
    /// streaming call sites. When invoked (only when a streaming-capable refiner actually
    /// streams), it (a) forwards the accumulated DISPLAY text to the injected overlay sink,
    /// (b) emits a `streaming.progress` protocol event, and (c) writes one verbose diagnostic
    /// line. It NEVER affects the committed result — that remains the strict final value
    /// returned by the refine/translate/composite call.
    ///
    /// PORT-NOTE: Swift captures `[weak self]`; the port captures the few
    /// shared parts the closure uses. They differ only for a refiner that
    /// reports progress after its call returned and the controller is gone:
    /// Swift drops that report.
    fn make_streaming_progress_handler(&self, section_id: &str) -> ProgressHandler {
        let streaming_progress = self.streaming_progress.clone();
        let writer = self.writer.clone();
        let diagnostics = self.diagnostics.clone();
        let writes_diagnostic = self.visible_operator_diagnostics || self.verbose;
        let section_id = section_id.to_string();
        Arc::new(move |accumulated: String| {
            if let Some(streaming_progress) = &streaming_progress {
                streaming_progress(accumulated.clone());
            }
            let characters = swift_compat::count(&accumulated);
            if let Some(writer) = &writer {
                let _ = writer.write(&ProtocolEvent::StreamingProgress {
                    section_id: section_id.clone(),
                    accumulated_text: accumulated,
                });
            }
            if writes_diagnostic {
                (diagnostics.write)(
                    &format!("[untype] protocol streaming progress: {section_id} ({characters} chars)"),
                    false,
                );
            }
        })
    }

    fn write_protocol(&self, event: &ProtocolEvent) -> Result<(), UntypeError> {
        match &self.writer {
            Some(writer) => writer.write(event),
            None => Ok(()),
        }
    }

    fn write_diagnostic(&self, line: &str, warning: bool) {
        (self.diagnostics.write)(line, warning);
    }

    fn warn(&self, message: &str) {
        self.write_diagnostic(&format!("[untype] protocol warning: {message}"), true);
        let _ = self.write_protocol(&ProtocolEvent::Warning { message: message.to_string() });
    }

    fn render_translation_prompt(&self, text: &str, target_language: &str) -> String {
        let prompt =
            replacing_occurrences(&self.translation_user_prompt_template, "{target_language}", target_language);
        replacing_occurrences(&prompt, "{text}", text)
    }

    fn log_operator_failure(&self, operator_key: OperatorKey, error: &anyhow::Error) {
        if self.visible_operator_diagnostics {
            self.warn(&format!("{} operator failed: {}", operator_key.as_str(), localized_description(error)));
            return;
        }
        if !self.verbose {
            return;
        }
        self.write_diagnostic(
            &format!("[untype] protocol {} failed: {}", operator_key.as_str(), localized_description(error)),
            true,
        );
    }

    fn operator_diagnostic(&self, operator_key: OperatorKey, stage: &str) {
        if !(self.visible_operator_diagnostics || self.verbose) {
            return;
        }
        self.write_diagnostic(&format!("[untype] protocol {} operator {stage}", operator_key.as_str()), false);
    }
}

/// Refines `text` through the given refiner, using the streaming overload when the refiner
/// conforms to `StreamingTextRefining` (and thus may stream); otherwise falls back to the
/// existing one-shot `refine(_:)` path. The returned value is always the strict final result.
async fn refine(
    text: &str,
    image: Option<&LLMImageAttachment>,
    refiner: &Arc<dyn LLMTextRefining>,
    on_progress: &ProgressHandler,
) -> anyhow::Result<String> {
    if let Some(image) = image {
        let Some(image_refiner) = refiner.as_image_input_refining() else {
            return Err(LLMRefinementError::new(
                "This LLM client cannot send images, so the screenshot cannot be sent.",
                LLMRefinementFailureKind::Shape,
            )
            .into());
        };
        return image_refiner.refine_image(text, image, Some(on_progress.clone())).await;
    }
    if let Some(streaming) = refiner.as_streaming_text_refining() {
        return streaming.refine_streaming(text, Some(on_progress.clone())).await;
    }
    refiner.refine(text).await
}

/// Swift's local closure `renderWindowText`.
fn render_window_text(template: &str, captured: &WindowText) -> String {
    let named = replacing_occurrences(template, "{app}", &captured.app_name);
    replacing_occurrences(&named, "{text}", &captured.text)
}

fn language_display_name(language: ProtocolLanguage) -> &'static str {
    if language == ProtocolLanguage::English { "English" } else { "Greek" }
}

pub fn detect_protocol_language(text: &str) -> ProtocolLanguage {
    for scalar in text.chars() {
        if matches!(scalar, '\u{0370}'..='\u{03FF}' | '\u{1F00}'..='\u{1FFF}') {
            return ProtocolLanguage::Greek;
        }
    }
    ProtocolLanguage::English
}

pub fn target_language_for(source: ProtocolLanguage, policy: TranslationPolicy) -> ProtocolLanguage {
    match policy {
        TranslationPolicy::ToEnglish => ProtocolLanguage::English,
        TranslationPolicy::ToGreek => ProtocolLanguage::Greek,
        TranslationPolicy::Opposite => {
            if source == ProtocolLanguage::Greek {
                ProtocolLanguage::English
            } else {
                ProtocolLanguage::Greek
            }
        }
    }
}

fn format_status_report(report: &ProtocolStatusReport) -> String {
    format!("[untype] status: {}", format_status_summary(report))
}

fn format_status_summary(report: &ProtocolStatusReport) -> String {
    let on_off = |value: bool| if value { "on" } else { "off" };
    let operators = &report.operators;
    [
        format!("refine={}", on_off(operators.refine)),
        format!("translate={}", on_off(operators.translate)),
        format!("clipboard={}", on_off(operators.clipboard)),
        format!("input={}", on_off(operators.input)),
        format!("ask={}", on_off(operators.ask)),
        format!("followup={}", on_off(operators.followup)),
        format!("selection={}", on_off(operators.selection)),
        format!("alternative={}", on_off(operators.alternative)),
        format!("screenshot={}", on_off(operators.screenshot)),
        format!("windowtext={}", on_off(operators.window_text)),
        format!("translation_policy={}", report.translation_policy.as_str()),
        format!("pending_section={}", if report.pending_section { "yes" } else { "no" }),
    ]
    .join(", ")
}

/// Swift `commandArgumentTokens(after:in:)`. Characters are compared as
/// Swift compares them, so the Greek question mark (U+037E) is a `;`.
fn command_argument_tokens(start: usize, text: &str) -> Vec<String> {
    let mut tokens: Vec<String> = Vec::new();
    let mut current = String::new();
    for character in text[start..].graphemes(true) {
        if tokens.len() >= 2 {
            break;
        }
        if swift_compat::is_whitespace_character(character)
            || [".", ",", ";", ":", "!", "?"].iter().any(|mark| swift_compat::strings_equal(character, mark))
        {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
        } else {
            current.push_str(character);
        }
    }
    if !current.is_empty() && tokens.len() < 2 {
        tokens.push(current);
    }
    tokens
}
