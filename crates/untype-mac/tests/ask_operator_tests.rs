//! Port of Tests/UntypeMacTests/AskOperatorTests.swift
//!
//! The tests of `ConfigResolver` and the state machine are in untype-core;
//! those of the protocol controller need the feature `runtime`.
#![cfg(feature = "data")]

mod data_support;
#[cfg(feature = "runtime")]
mod runtime_support;

use data_support::merged;
use untype_mac::untype_ui_settings::UntypeUISettingsPatch;

#[test]
fn ui_settings_carry_the_ask_operator_into_session_arguments() {
    let settings = merged(UntypeUISettingsPatch { ask: Some(true), ..Default::default() });
    let args = settings.session_arguments().unwrap();
    let index = args.iter().position(|argument| argument == "--ask-default").unwrap();
    assert_eq!(args[index + 1], "on");
}

#[cfg(feature = "runtime")]
mod protocol_controller {
    use std::sync::Arc;

    use untype_core::llm_refiners::{CompositeRefineTranslateResult, LLMRefinementError, LLMRefinementFailureKind};
    use untype_core::resolved_config::{InteractionMode, OperatorState, TranslationPolicy};
    use untype_core::stream_writer::MemoryOutput;
    use untype_mac::voice_agent_protocol_controller::VoiceAgentProtocolController;

    use super::runtime_support::{
        MockComposite, MockRefiner, all_off, diagnostics_to, first_event, markers, no_renderer, output, writer,
    };

    fn controller(operators: OperatorState, protocol_output: &Arc<MemoryOutput>) -> VoiceAgentProtocolController {
        VoiceAgentProtocolController::new(
            InteractionMode::Hybrid,
            no_renderer(),
            &markers(&[]),
            operators,
            TranslationPolicy::Opposite,
        )
        .with_writer(writer(protocol_output))
    }

    #[tokio::test]
    async fn ask_operator_replaces_the_request_with_the_model_answer() {
        let protocol_output = output();
        let asker = MockRefiner::reply("Three short tips for a good meeting.");
        let refiner = MockRefiner::never("Refine must be skipped when Ask is on");
        let controller = controller(OperatorState { refine: true, ask: true, ..all_off() }, &protocol_output)
            .with_refiner(Some(refiner.clone()))
            .with_asker(Some(asker.clone()))
            .with_ask_user_prompt_template("Request: {text}");

        controller.start_session().unwrap();
        controller.r#final("give me tips for a good meeting command send").await.unwrap();

        let processed = first_event(&protocol_output, "section.processed");
        assert_eq!(asker.calls(), ["Request: give me tips for a good meeting"]);
        assert_eq!(processed["output_text"], "Three short tips for a good meeting.");
        assert!(processed["operators"].as_array().unwrap().iter().any(|name| name == "ask"));
        assert!(refiner.calls().is_empty());
    }

    #[tokio::test]
    async fn ask_with_translate_answers_in_the_target_language_in_one_call() {
        let protocol_output = output();
        let asker = MockRefiner::reply("An answer in English.");
        let translator = MockRefiner::never("Translate must not run a second call when Ask is on");
        let composite = MockComposite::new(|_| Ok(CompositeRefineTranslateResult::new("r", "t")));
        let controller =
            controller(OperatorState { refine: true, translate: true, ask: true, ..all_off() }, &protocol_output)
                .with_translator(Some(translator.clone()))
                .with_composite_refine_translator(Some(composite.clone()))
                .with_asker(Some(asker.clone()))
                .with_ask_translated_user_prompt_template("{text} -> {target_language}");

        controller.start_session().unwrap();
        controller.r#final("γράψε μια περίληψη command send").await.unwrap();

        let processed = first_event(&protocol_output, "section.processed");
        assert_eq!(asker.calls(), ["γράψε μια περίληψη -> English"]);
        assert_eq!(processed["output_text"], "An answer in English.");
        assert_eq!(processed["target_language"], "en");
        assert!(translator.calls().is_empty());
        assert_eq!(composite.requests.len(), 0);
    }

    #[tokio::test]
    async fn ask_failure_keeps_the_dictated_text_and_warns() {
        let protocol_output = output();
        let diagnostics = output();
        let asker = MockRefiner::new(|_| {
            Err(LLMRefinementError::new("network down", LLMRefinementFailureKind::Network).into())
        });
        let controller = controller(OperatorState { ask: true, ..all_off() }, &protocol_output)
            .with_asker(Some(asker))
            .with_diagnostics(diagnostics_to(&diagnostics))
            .with_visible_operator_diagnostics(true);

        controller.start_session().unwrap();
        controller.r#final("what is the capital of France command send").await.unwrap();

        let processed = first_event(&protocol_output, "section.processed");
        assert_eq!(processed["output_text"], "what is the capital of France");
        assert!(diagnostics.text().contains("ask operator failed: network down"));
    }
}
