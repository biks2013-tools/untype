//! Port of Tests/UntypeMacTests/ProtocolControllerTests.swift
#![cfg(feature = "runtime")]

mod runtime_support;

use std::sync::Arc;

use runtime_support::{
    Collected, MockComposite, MockRefiner, MockStreamingRefiner, all_off, delivery_to, diagnostics_to, event_types,
    first_event, markers, no_renderer, output, protocol_events, ready, renderer, writer,
};
use serde_json::Value;
use untype_core::llm_refiners::{
    CompositeRefineTranslateRequest, CompositeRefineTranslateResult, CompositeRefineTranslating, LLMRefinementError,
    LLMRefinementFailureKind, ProgressHandler,
};
use untype_core::protocol_state_machine::{OperatorKey, ProtocolSettingsSnapshot};
use untype_core::resolved_config::{InteractionMode, MarkerConfig, OperatorState, TranslationPolicy};
use untype_core::stream_writer::MemoryOutput;
use untype_mac::focused_input_delivery::FocusedInputDeliveryResult;
use untype_mac::voice_agent_protocol_controller::{EndProtocolSessionOptions, VoiceAgentProtocolController};

fn controller_markers() -> MarkerConfig {
    markers(&["τέλος εντολής"])
}

/// The parameters nearly every test of the file gives.
fn controller(
    mode: InteractionMode,
    rendered: &Arc<MemoryOutput>,
    operators: OperatorState,
    policy: TranslationPolicy,
) -> VoiceAgentProtocolController {
    VoiceAgentProtocolController::new(mode, renderer(rendered), &controller_markers(), operators, policy)
}

#[tokio::test]
async fn protocol_controller_agent_mode_emits_jsonl_without_rendering_transcript() {
    let rendered = output();
    let protocol_output = output();
    let controller =
        controller(InteractionMode::AgentProtocol, &rendered, all_off(), TranslationPolicy::Opposite)
            .with_writer(writer(&protocol_output));

    controller.start_session().unwrap();
    controller.partial("draft partial");
    controller.r#final("hello command send").await.unwrap();
    controller.end_session("test", EndProtocolSessionOptions::default()).await.unwrap();

    let events = protocol_events(&protocol_output.text());
    assert!(rendered.text().is_empty());
    assert_eq!(
        event_types(&events),
        ["session.started", "section.submitted", "section.processed", "session.ended"]
    );
    assert_eq!(events[1]["raw_text"], "hello");
    assert_eq!(events[2]["output_text"], "hello");
    assert_eq!(events[0]["seq"], 1);
    assert_eq!(events[3]["seq"], 4);
}

#[tokio::test]
async fn protocol_controller_visible_mode_renders_status_report() {
    let rendered = output();
    let diagnostics = output();
    let controller = controller(
        InteractionMode::Dictation,
        &rendered,
        OperatorState::new(true, false, true, false),
        TranslationPolicy::ToEnglish,
    )
    .with_verbose(true)
    .with_diagnostics(diagnostics_to(&diagnostics));

    controller.start_session().unwrap();
    controller.r#final("command status").await.unwrap();

    assert_eq!(
        rendered.text(),
        "[untype] status: refine=on, translate=off, clipboard=on, input=off, ask=off, followup=off, selection=off, alternative=off, screenshot=off, windowtext=off, translation_policy=to-en, pending_section=no\n\n"
    );
    assert!(diagnostics.text().contains("[untype] protocol status: refine=on"));
}

#[tokio::test]
async fn protocol_controller_processes_section_before_clipboard_and_input_delivery() {
    let rendered = output();
    let protocol_output = output();
    let refiner = MockRefiner::reply("καθαρό κείμενο");
    let translator = MockRefiner::new(|prompt| {
        assert!(prompt.contains("Translate the following text to English."));
        Ok("clean text".to_string())
    });
    let clipboard_text = Collected::new();
    let input_text = Collected::new();
    let controller = controller(
        InteractionMode::Hybrid,
        &rendered,
        OperatorState::new(true, true, true, true),
        TranslationPolicy::Opposite,
    )
    .with_writer(writer(&protocol_output))
    .with_refiner(Some(refiner))
    .with_translator(Some(translator))
    .with_clipboard_writer(delivery_to(&clipboard_text))
    .with_input_writer(delivery_to(&input_text));

    controller.start_session().unwrap();
    controller.r#final("γράψε αυτό command send").await.unwrap();

    let events = protocol_events(&protocol_output.text());
    assert_eq!(
        event_types(&events),
        ["session.started", "section.submitted", "section.processed", "clipboard.copied", "input.sent"]
    );
    assert_eq!(events[2]["raw_text"], "γράψε αυτό");
    assert_eq!(events[2]["refined_text"], "καθαρό κείμενο");
    assert_eq!(events[2]["source_language"], "el");
    assert_eq!(events[2]["target_language"], "en");
    assert_eq!(events[2]["output_text"], "clean text");
    assert_eq!(clipboard_text.values(), ["clean text"]);
    assert_eq!(input_text.values(), ["clean text"]);
    assert_eq!(rendered.text(), "γράψε αυτό\n\nclean text\n\n");
}

#[tokio::test]
async fn protocol_controller_uses_composite_refine_translate_when_both_operators_are_enabled() {
    let rendered = output();
    let protocol_output = output();
    let refiner = MockRefiner::never("Separate refiner should not be called when composite processing is configured");
    let translator =
        MockRefiner::never("Separate translator should not be called when composite processing is configured");
    let composite = MockComposite::new(|request| {
        assert_eq!(request.raw_text, "γράψε αυτό");
        assert_eq!(request.target_language_name, "English");
        Ok(CompositeRefineTranslateResult::new("καθαρό κείμενο", "clean text"))
    });
    let controller = controller(
        InteractionMode::Hybrid,
        &rendered,
        OperatorState::new(true, true, false, false),
        TranslationPolicy::Opposite,
    )
    .with_writer(writer(&protocol_output))
    .with_refiner(Some(refiner.clone()))
    .with_translator(Some(translator.clone()))
    .with_composite_refine_translator(Some(composite.clone()));

    controller.start_session().unwrap();
    controller.r#final("γράψε αυτό command send").await.unwrap();

    let events = protocol_events(&protocol_output.text());
    assert_eq!(events[2]["raw_text"], "γράψε αυτό");
    assert_eq!(events[2]["refined_text"], "καθαρό κείμενο");
    assert_eq!(events[2]["source_language"], "el");
    assert_eq!(events[2]["target_language"], "en");
    assert_eq!(events[2]["output_text"], "clean text");
    assert_eq!(composite.requests.len(), 1);
    assert!(refiner.calls().is_empty());
    assert!(translator.calls().is_empty());
    assert_eq!(rendered.text(), "γράψε αυτό\n\nclean text\n\n");
}

#[tokio::test]
async fn protocol_controller_composite_failure_is_fail_open_without_sequential_fallback() {
    let rendered = output();
    let protocol_output = output();
    let diagnostics = output();
    let refiner = MockRefiner::never("Separate refiner should not be called after composite failure");
    let translator = MockRefiner::never("Separate translator should not be called after composite failure");
    let composite = MockComposite::new(|_| {
        Err(LLMRefinementError::new("bad composite shape", LLMRefinementFailureKind::Shape).into())
    });
    let controller = controller(
        InteractionMode::Hybrid,
        &rendered,
        OperatorState::new(true, true, false, false),
        TranslationPolicy::Opposite,
    )
    .with_writer(writer(&protocol_output))
    .with_refiner(Some(refiner.clone()))
    .with_translator(Some(translator.clone()))
    .with_composite_refine_translator(Some(composite.clone()))
    .with_diagnostics(diagnostics_to(&diagnostics))
    .with_visible_operator_diagnostics(true);

    controller.start_session().unwrap();
    controller.r#final("γράψε αυτό command send").await.unwrap();

    let events = protocol_events(&protocol_output.text());
    assert_eq!(
        event_types(&events),
        ["session.started", "section.submitted", "protocol.warning", "protocol.warning", "section.processed"]
    );
    assert_eq!(events[4]["raw_text"], "γράψε αυτό");
    assert_eq!(events[4]["source_language"], "el");
    assert_eq!(events[4]["target_language"], "en");
    assert_eq!(events[4]["output_text"], "γράψε αυτό");
    assert!(events[4].get("refined_text").is_none());
    assert_eq!(composite.requests.len(), 1);
    assert!(refiner.calls().is_empty());
    assert!(translator.calls().is_empty());
    assert!(diagnostics.text().contains("refine operator failed: bad composite shape"));
    assert!(diagnostics.text().contains("translate operator failed: bad composite shape"));
}

#[tokio::test]
async fn protocol_controller_uses_configured_translation_user_prompt_template() {
    let rendered = output();
    let translator = MockRefiner::reply("translated");
    let controller = controller(
        InteractionMode::Dictation,
        &rendered,
        OperatorState::new(false, true, false, false),
        TranslationPolicy::ToEnglish,
    )
    .with_translation_user_prompt_template("TARGET={target_language}\nBODY={text}")
    .with_translator(Some(translator.clone()));

    controller.start_session().unwrap();
    controller.r#final("γράψε αυτό command send").await.unwrap();

    assert_eq!(translator.calls(), ["TARGET=English\nBODY=γράψε αυτό"]);
    assert_eq!(rendered.text(), "γράψε αυτό\n\ntranslated\n\n");
}

#[tokio::test]
async fn protocol_controller_warnings_are_fail_open_when_refiner_is_missing() {
    let rendered = output();
    let protocol_output = output();
    let diagnostics = output();
    let controller = controller(
        InteractionMode::Hybrid,
        &rendered,
        OperatorState::new(true, false, false, false),
        TranslationPolicy::Opposite,
    )
    .with_writer(writer(&protocol_output))
    .with_diagnostics(diagnostics_to(&diagnostics));

    controller.start_session().unwrap();
    controller.r#final("raw words command send").await.unwrap();

    let events = protocol_events(&protocol_output.text());
    assert_eq!(
        event_types(&events),
        ["session.started", "section.submitted", "protocol.warning", "section.processed"]
    );
    assert_eq!(events[2]["message"], "Refine operator is enabled, but no LLM refiner is configured.");
    assert_eq!(events[3]["output_text"], "raw words");
    assert_eq!(rendered.text(), "raw words\n\nraw words\n\n");
    assert!(diagnostics.text().contains("[untype] protocol warning: Refine operator is enabled"));
}

#[tokio::test]
async fn protocol_controller_visible_operator_diagnostics_report_clipboard_failure_without_verbose() {
    let rendered = output();
    let protocol_output = output();
    let diagnostics = output();
    let controller = controller(
        InteractionMode::Hybrid,
        &rendered,
        OperatorState::new(false, false, true, false),
        TranslationPolicy::Opposite,
    )
    .with_writer(writer(&protocol_output))
    .with_verbose(false)
    .with_clipboard_writer(Arc::new(|_| ready(Err(anyhow::anyhow!("clipboard unavailable")))))
    .with_diagnostics(diagnostics_to(&diagnostics))
    .with_visible_operator_diagnostics(true);

    controller.start_session().unwrap();
    controller.r#final("raw words command send").await.unwrap();

    let events = protocol_events(&protocol_output.text());
    assert_eq!(
        event_types(&events),
        ["session.started", "section.submitted", "section.processed", "protocol.warning"]
    );
    assert_eq!(events[3]["message"], "clipboard operator failed: clipboard unavailable");
    assert!(diagnostics.text().contains("[untype] protocol clipboard operator started"));
    assert!(
        diagnostics.text().contains("[untype] protocol warning: clipboard operator failed: clipboard unavailable")
    );
    assert_eq!(rendered.text(), "raw words\n\nraw words\n\n");
}

#[tokio::test]
async fn protocol_controller_treats_focused_input_ok_false_as_failure() {
    let rendered = output();
    let protocol_output = output();
    let diagnostics = output();
    let controller = controller(
        InteractionMode::Hybrid,
        &rendered,
        OperatorState::new(false, false, false, true),
        TranslationPolicy::Opposite,
    )
    .with_writer(writer(&protocol_output))
    .with_focused_input_writer(Some(Arc::new(|_| {
        ready(Ok(FocusedInputDeliveryResult::failure(
            "focused_element_unavailable",
            "Could not read the focused UI element.",
        )))
    })))
    .with_diagnostics(diagnostics_to(&diagnostics))
    .with_visible_operator_diagnostics(true);

    controller.start_session().unwrap();
    controller.r#final("raw words command send").await.unwrap();

    let events = protocol_events(&protocol_output.text());
    assert_eq!(
        event_types(&events),
        ["session.started", "section.submitted", "section.processed", "protocol.warning"]
    );
    assert_eq!(
        events[3]["message"],
        "input operator failed: focused_element_unavailable: Could not read the focused UI element. Check that the target control is focused before command send completes, and grant Accessibility permission to the app running untype."
    );
    assert!(!protocol_output.text().contains("input.sent"));
    assert!(diagnostics.text().contains("[untype] protocol input operator started"));
    assert!(diagnostics.text().contains("[untype] protocol warning: input operator failed"));
    assert_eq!(rendered.text(), "raw words\n\nraw words\n\n");
}

#[tokio::test]
async fn protocol_controller_persists_latest_operator_settings_snapshot() {
    let controller =
        controller(InteractionMode::Dictation, &output(), all_off(), TranslationPolicy::ToGreek);

    controller.toggle_operator(OperatorKey::Clipboard).await.unwrap();
    controller.toggle_operator(OperatorKey::Input).await.unwrap();

    assert_eq!(
        controller.settings_snapshot(),
        ProtocolSettingsSnapshot::new(OperatorState::new(false, false, true, true), TranslationPolicy::ToGreek)
    );
}

// MARK: - Streaming tests (Unit C / Phase-6)

/// A composite that drives streaming progress on the `on_progress` overload,
/// returning a strict final result from the plain result pair.
struct MockStreamingComposite {
    result: CompositeRefineTranslateResult,
    /// "Accumulated partial text" sequence emitted via on_progress before the result is
    /// returned. These are DISPLAY-ONLY values; the committed result is always `result`.
    progress_chunks: Vec<String>,
    requests: Collected<CompositeRefineTranslateRequest>,
}

impl MockStreamingComposite {
    fn new(refined: &str, translated: &str, progress_chunks: &[&str]) -> Arc<Self> {
        Arc::new(Self {
            result: CompositeRefineTranslateResult::new(refined, translated),
            progress_chunks: progress_chunks.iter().map(|chunk| chunk.to_string()).collect(),
            requests: Collected::new(),
        })
    }
}

#[async_trait::async_trait]
impl CompositeRefineTranslating for MockStreamingComposite {
    async fn refine_and_translate_with(
        &self,
        request: &CompositeRefineTranslateRequest,
        on_progress: Option<ProgressHandler>,
    ) -> anyhow::Result<CompositeRefineTranslateResult> {
        self.requests.append(request.clone());
        if let Some(on_progress) = on_progress {
            for chunk in &self.progress_chunks {
                on_progress(chunk.clone());
            }
        }
        Ok(self.result.clone())
    }
}

fn sink_to(sink: &Collected<String>) -> Option<ProgressHandler> {
    let sink = sink.clone();
    Some(Arc::new(move |accumulated| sink.append(accumulated)))
}

fn no_sink() -> Option<ProgressHandler> {
    Some(Arc::new(|_| {}))
}

fn progress_events(output: &MemoryOutput) -> Vec<Value> {
    protocol_events(&output.text()).into_iter().filter(|event| event["type"] == "streaming.progress").collect()
}

/// A controller in agent mode with a protocol output.
fn agent(operators: OperatorState, policy: TranslationPolicy, output: &Arc<MemoryOutput>) -> VoiceAgentProtocolController {
    VoiceAgentProtocolController::new(
        InteractionMode::AgentProtocol,
        no_renderer(),
        &controller_markers(),
        operators,
        policy,
    )
    .with_writer(writer(output))
}

fn refine_only() -> OperatorState {
    OperatorState::new(true, false, false, false)
}

fn translate_only() -> OperatorState {
    OperatorState::new(false, true, false, false)
}

fn refine_and_translate() -> OperatorState {
    OperatorState::new(true, true, false, false)
}

#[tokio::test]
async fn streaming_progress_sink_receives_accumulated_chunks_on_refine_only_path() {
    let chunks = ["Hello", "Hello,", "Hello, world"];
    let refiner = MockStreamingRefiner::new("Hello, world", &chunks);
    let sink = Collected::new();
    let controller = agent(refine_only(), TranslationPolicy::ToEnglish, &output())
        .with_refiner(Some(refiner.clone()))
        .with_streaming_progress(sink_to(&sink));

    controller.start_session().unwrap();
    controller.r#final("draft text command send").await.unwrap();

    // Sink must have been called once per progress chunk, with growing accumulated text.
    assert_eq!(sink.values(), chunks);
    // The streaming-capable overload must have been used (not the one-shot).
    assert_eq!(refiner.streaming_calls.len(), 1);
    assert!(refiner.calls.values().is_empty());
}

#[tokio::test]
async fn section_processed_contains_final_result_not_partial_text_on_refine_only_path() {
    let protocol_output = output();
    let refiner = MockStreamingRefiner::new("final refined", &["partial", "partial fin"]);
    let controller = agent(refine_only(), TranslationPolicy::ToEnglish, &protocol_output)
        .with_refiner(Some(refiner))
        .with_streaming_progress(no_sink());

    controller.start_session().unwrap();
    controller.r#final("source text command send").await.unwrap();

    let processed = first_event(&protocol_output, "section.processed");
    // Committed output_text must be the strict final result, NEVER the partial progress text.
    assert_eq!(processed["output_text"], "final refined");
    assert_eq!(processed["refined_text"], "final refined");
}

#[tokio::test]
async fn streaming_progress_events_are_emitted_to_protocol_writer_on_refine_only_path() {
    let protocol_output = output();
    let refiner = MockStreamingRefiner::new("final text", &["tok1", "tok1 tok2", "tok1 tok2 tok3"]);
    let controller = agent(refine_only(), TranslationPolicy::ToEnglish, &protocol_output)
        .with_refiner(Some(refiner))
        .with_streaming_progress(no_sink());

    controller.start_session().unwrap();
    controller.r#final("source command send").await.unwrap();

    let progress = progress_events(&protocol_output);
    // One streaming.progress event per progress callback.
    assert_eq!(progress.len(), 3);
    assert_eq!(progress[0]["accumulated_text"], "tok1");
    assert_eq!(progress[1]["accumulated_text"], "tok1 tok2");
    assert_eq!(progress[2]["accumulated_text"], "tok1 tok2 tok3");
    // section_id must be consistent across progress events.
    assert!(progress[0]["section_id"].is_string());
    assert!(progress.iter().all(|event| event["section_id"] == progress[0]["section_id"]));
    // sectionProcessed still fires exactly once, AFTER the progress events.
    let events = protocol_events(&protocol_output.text());
    assert_eq!(events.iter().filter(|event| event["type"] == "section.processed").count(), 1);
}

#[tokio::test]
async fn streaming_progress_sink_receives_accumulated_chunks_on_translate_only_path() {
    let chunks = ["Hola", "Hola,", "Hola, mundo"];
    let translator = MockStreamingRefiner::new("Hola, mundo", &chunks);
    let sink = Collected::new();
    let controller = agent(translate_only(), TranslationPolicy::ToEnglish, &output())
        .with_writer(None)
        .with_translator(Some(translator.clone()))
        .with_streaming_progress(sink_to(&sink));

    controller.start_session().unwrap();
    controller.r#final("source text command send").await.unwrap();

    assert_eq!(sink.values(), chunks);
    assert_eq!(translator.streaming_calls.len(), 1);
}

#[tokio::test]
async fn section_processed_contains_final_translated_text_not_partial_on_translate_only_path() {
    let protocol_output = output();
    let translator = MockStreamingRefiner::new("final translation", &["partial translation"]);
    let controller = agent(translate_only(), TranslationPolicy::ToEnglish, &protocol_output)
        .with_translator(Some(translator))
        .with_streaming_progress(no_sink());

    controller.start_session().unwrap();
    controller.r#final("source text command send").await.unwrap();

    assert_eq!(first_event(&protocol_output, "section.processed")["output_text"], "final translation");
}

#[tokio::test]
async fn streaming_progress_sink_receives_partial_display_text_on_composite_path() {
    let partial_chunks = ["partial refined", "partial refined text"];
    let composite = MockStreamingComposite::new("strictly refined", "strictly translated", &partial_chunks);
    let sink = Collected::new();
    let controller = agent(refine_and_translate(), TranslationPolicy::Opposite, &output())
        .with_writer(None)
        .with_composite_refine_translator(Some(composite.clone()))
        .with_streaming_progress(sink_to(&sink));

    controller.start_session().unwrap();
    controller.r#final("γράψε αυτό command send").await.unwrap();

    // The sink must have received the partial display-only text from composite.
    assert_eq!(sink.values(), partial_chunks);
    assert_eq!(composite.requests.len(), 1);
}

#[tokio::test]
async fn composite_path_never_commits_partial_text_as_output_text() {
    // Risk #1: partial JSON from composite must NEVER reach the committed outputText.
    let protocol_output = output();
    let partial_chunks = [
        r#"{"refined_text": "partial"#,                      // intentionally incomplete JSON fragment
        r#"{"refined_text": "partial refined", "translated"#, // still incomplete
    ];
    let composite = MockStreamingComposite::new("final refined", "final translated", &partial_chunks);
    let controller = agent(refine_and_translate(), TranslationPolicy::Opposite, &protocol_output)
        .with_composite_refine_translator(Some(composite))
        .with_streaming_progress(no_sink());

    controller.start_session().unwrap();
    controller.r#final("γράψε αυτό command send").await.unwrap();

    let processed = first_event(&protocol_output, "section.processed");
    // Committed output_text must be the strict final translatedText, not any partial chunk.
    assert_eq!(processed["output_text"], "final translated");
    assert_eq!(processed["refined_text"], "final refined");
    // Partial chunks must NOT appear as output_text under any circumstance.
    for partial_chunk in partial_chunks {
        assert_ne!(processed["output_text"], partial_chunk);
    }
}

#[tokio::test]
async fn streaming_progress_sink_is_never_invoked_when_refiner_does_not_conform_to_streaming_text_refining() {
    // Silently-inert path: plain MockRefiner does not conform to StreamingTextRefining.
    let protocol_output = output();
    let sink = Collected::new();
    let controller = agent(refine_only(), TranslationPolicy::ToEnglish, &protocol_output)
        .with_refiner(Some(MockRefiner::reply("refined text")))
        .with_streaming_progress(sink_to(&sink));

    controller.start_session().unwrap();
    controller.r#final("some text command send").await.unwrap();

    // Sink must never fire — the refiner is not a StreamingTextRefining conformer.
    assert!(sink.values().is_empty());
    // No streaming.progress events must appear in the protocol output.
    assert!(progress_events(&protocol_output).is_empty());
    // Normal processing still completes correctly.
    assert_eq!(first_event(&protocol_output, "section.processed")["output_text"], "refined text");
}

#[tokio::test]
async fn constructing_controller_with_nil_streaming_progress_leaves_existing_behavior_unchanged() {
    // Regression guard: default nil parameter must not break anything.
    let protocol_output = output();
    let refiner = MockStreamingRefiner::new("processed output", &["partial", "partial output"]);
    // No streaming progress sink — uses the default None.
    let controller =
        agent(refine_only(), TranslationPolicy::ToEnglish, &protocol_output).with_refiner(Some(refiner));

    controller.start_session().unwrap();
    controller.r#final("text command send").await.unwrap();

    // Streaming progress events are still emitted to the protocol stream even with nil sink
    // (the sink is nil but the protocol writer still records them per C5).
    assert_eq!(progress_events(&protocol_output).len(), 2);
    // sectionProcessed fires with the final result.
    assert_eq!(first_event(&protocol_output, "section.processed")["output_text"], "processed output");
}

#[tokio::test]
async fn streaming_progress_sink_is_never_invoked_when_no_streaming_progress_param_and_composite_is_plain() {
    // Silently-inert composite path: MockComposite does not override
    // the streaming overload, so its default routes back to the base method.
    // The sink (even when set) must not be invoked since no on_progress is called.
    let protocol_output = output();
    let sink = Collected::new();
    let composite = MockComposite::new(|_| Ok(CompositeRefineTranslateResult::new("refined", "translated")));
    let controller = agent(refine_and_translate(), TranslationPolicy::Opposite, &protocol_output)
        .with_composite_refine_translator(Some(composite))
        .with_streaming_progress(sink_to(&sink));

    controller.start_session().unwrap();
    controller.r#final("γράψε αυτό command send").await.unwrap();

    // Plain composite (implements only base method) never calls on_progress.
    assert!(sink.values().is_empty());
    assert!(progress_events(&protocol_output).is_empty());
    // Normal result still committed.
    assert_eq!(first_event(&protocol_output, "section.processed")["output_text"], "translated");
}
