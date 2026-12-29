//! Port of Tests/UntypeMacTests/AlternativeLLMTests.swift
//!
//! The tests of `ConfigResolver` are in untype-core; those of the protocol
//! controller need the feature `runtime`.
#![cfg(feature = "data")]

mod data_support;
#[cfg(feature = "runtime")]
mod runtime_support;

use data_support::{merged, text};
use untype_core::protocol_state_machine::OperatorKey;
use untype_mac::untype_ui_settings::{UntypeUISettings, UntypeUISettingsPatch, UntypeUISettingsStore};

fn passes(settings: &UntypeUISettings, argument: &str) -> bool {
    settings.session_arguments().unwrap().iter().any(|other| other == argument)
}

#[test]
fn ui_settings_pass_the_alternative_llm_only_when_complete() {
    let base = UntypeUISettings::default();
    assert!(!base.alternative);
    assert!(base.alt_llm_provider.is_empty());
    assert!(!passes(&base, "--alt-llm-provider"));

    let provider_only =
        merged(UntypeUISettingsPatch { alt_llm_provider: text("azure-openai"), ..Default::default() });
    assert!(!passes(&provider_only, "--alt-llm-provider"));

    let complete = provider_only
        .merged(&UntypeUISettingsPatch {
            alternative: Some(true),
            alt_llm_model: text(" gpt-5-mini "),
            ..Default::default()
        })
        .unwrap();
    assert!(passes(&complete, "--alt-llm-provider"));
    assert!(passes(&complete, "gpt-5-mini"));
    assert!(passes(&complete, "--alternative-default"));
    assert!(complete.value_of(OperatorKey::Alternative));

    assert!(base.merged(&UntypeUISettingsPatch { alt_llm_provider: text("nope"), ..Default::default() }).is_err());
}

#[test]
fn ui_settings_store_round_trips_the_alternative_llm() {
    let temp = tempfile::tempdir().unwrap();
    let settings = merged(UntypeUISettingsPatch {
        alternative: Some(true),
        alt_llm_provider: text("google"),
        alt_llm_model: text("gemini-3"),
        ..Default::default()
    });

    UntypeUISettingsStore::save_with(&settings, temp.path()).unwrap();
    let loaded = UntypeUISettingsStore::load_with(temp.path()).unwrap();

    assert!(loaded.alternative);
    assert_eq!(loaded.alt_llm_provider, "google");
    assert_eq!(loaded.alt_llm_model, "gemini-3");
}

fn second_alternative() -> UntypeUISettings {
    merged(UntypeUISettingsPatch {
        alt2_llm_provider: text("google"),
        alt2_llm_model: text("gemini-3.8-flash"),
        ..Default::default()
    })
}

/// The part of the Swift test from `UntypeUISettings` on; the part before it
/// is in untype-core.
#[test]
fn second_alternative_llm_is_resolved_independently_and_reaches_the_session_arguments() {
    let settings = second_alternative();
    assert!(passes(&settings, "--alt2-llm-provider") && passes(&settings, "gemini-3.8-flash"));
    assert!(!passes(&settings, "--alt-llm-provider"));
    let model_only =
        merged(UntypeUISettingsPatch { alt2_llm_model: text("gemini-3.8-flash"), ..Default::default() });
    assert!(!passes(&model_only, "--alt2-llm-provider"));
}

#[test]
fn second_alternative_llm_settings_round_trip() {
    let temp = tempfile::tempdir().unwrap();
    UntypeUISettingsStore::save_with(&second_alternative(), temp.path()).unwrap();
    let loaded = UntypeUISettingsStore::load_with(temp.path()).unwrap();
    assert_eq!(loaded.alt2_llm_provider, "google");
    assert_eq!(loaded.alt2_llm_model, "gemini-3.8-flash");
}

#[cfg(feature = "runtime")]
mod protocol_controller {
    use std::sync::Arc;

    use untype_core::llm_refiners::LLMTextRefining;
    use untype_core::resolved_config::{InteractionMode, OperatorState, TranslationPolicy};
    use untype_core::stream_writer::MemoryOutput;
    use untype_mac::voice_agent_protocol_controller::{ProtocolLLMClients, VoiceAgentProtocolController};

    use super::runtime_support::{
        MockRefiner, all_off, diagnostics_to, first_event, markers, no_renderer, output, writer,
    };

    fn refining(refiner: &Arc<MockRefiner>) -> ProtocolLLMClients {
        ProtocolLLMClients { refiner: some(refiner), ..Default::default() }
    }

    fn translating(translator: &Arc<MockRefiner>) -> ProtocolLLMClients {
        ProtocolLLMClients { translator: some(translator), ..Default::default() }
    }

    fn asking(asker: &Arc<MockRefiner>) -> ProtocolLLMClients {
        ProtocolLLMClients { asker: some(asker), ..Default::default() }
    }

    fn some(refiner: &Arc<MockRefiner>) -> Option<Arc<dyn LLMTextRefining>> {
        Some(refiner.clone())
    }

    fn make_controller(
        operators: OperatorState,
        primary: ProtocolLLMClients,
        alternative: Option<ProtocolLLMClients>,
        output: &Arc<MemoryOutput>,
        diagnostics: &Arc<MemoryOutput>,
    ) -> VoiceAgentProtocolController {
        VoiceAgentProtocolController::new(
            InteractionMode::Hybrid,
            no_renderer(),
            &markers(&[]),
            operators,
            TranslationPolicy::Opposite,
        )
        .with_writer(writer(output))
        .with_refiner(primary.refiner)
        .with_translator(primary.translator)
        .with_composite_refine_translator(primary.composite_refine_translator)
        .with_asker(primary.asker)
        .with_alternative_llm(alternative)
        .with_ask_user_prompt_template("Request: {text}")
        .with_diagnostics(diagnostics_to(diagnostics))
    }

    #[tokio::test]
    async fn alternative_operator_sends_refine_to_the_alternative_llm() {
        let protocol_output = output();
        let primary = MockRefiner::reply("primary refined");
        let alternative = MockRefiner::reply("alternative refined");
        let controller = make_controller(
            OperatorState { refine: true, alternative: true, ..all_off() },
            refining(&primary),
            Some(refining(&alternative)),
            &protocol_output,
            &output(),
        );

        controller.start_session().unwrap();
        controller.r#final("some dictated text command send").await.unwrap();

        let processed = first_event(&protocol_output, "section.processed");
        assert!(primary.calls().is_empty());
        assert_eq!(alternative.calls(), ["some dictated text"]);
        assert_eq!(processed["output_text"], "alternative refined");
        assert!(processed["operators"].as_array().unwrap().iter().any(|name| name == "alternative"));
    }

    #[tokio::test]
    async fn without_the_alternative_operator_the_primary_llm_is_used() {
        let primary = MockRefiner::reply("primary answer");
        let alternative = MockRefiner::reply("alternative answer");
        let controller = make_controller(
            OperatorState { ask: true, ..all_off() },
            asking(&primary),
            Some(asking(&alternative)),
            &output(),
            &output(),
        );

        controller.start_session().unwrap();
        controller.r#final("what time is it command send").await.unwrap();

        assert_eq!(primary.calls(), ["Request: what time is it"]);
        assert!(alternative.calls().is_empty());
    }

    #[tokio::test]
    async fn alternative_operator_sends_ask_and_translate_to_the_alternative_llm() {
        let primary_asker = MockRefiner::reply("primary");
        let alternative_asker = MockRefiner::reply("alt answer");
        let alternative_translator = MockRefiner::reply("alt translation");
        let ask_controller = make_controller(
            OperatorState { ask: true, alternative: true, ..all_off() },
            asking(&primary_asker),
            Some(asking(&alternative_asker)),
            &output(),
            &output(),
        );
        ask_controller.start_session().unwrap();
        ask_controller.r#final("draft a note command send").await.unwrap();
        assert!(primary_asker.calls().is_empty());
        assert_eq!(alternative_asker.calls(), ["Request: draft a note"]);

        let primary_translator = MockRefiner::reply("primary translation");
        let translate_controller = make_controller(
            OperatorState { translate: true, alternative: true, ..all_off() },
            translating(&primary_translator),
            Some(translating(&alternative_translator)),
            &output(),
            &output(),
        );
        translate_controller.start_session().unwrap();
        translate_controller.r#final("καλημέρα σε όλους command send").await.unwrap();
        assert!(primary_translator.calls().is_empty());
        assert_eq!(alternative_translator.calls().len(), 1);
    }

    #[tokio::test]
    async fn unconfigured_alternative_llm_never_falls_back_to_the_primary() {
        let protocol_output = output();
        let diagnostics = output();
        let primary = MockRefiner::reply("primary refined");
        let controller = make_controller(
            OperatorState { refine: true, alternative: true, ..all_off() },
            refining(&primary),
            None,
            &protocol_output,
            &diagnostics,
        );

        controller.start_session().unwrap();
        controller.r#final("keep this text command send").await.unwrap();

        assert!(primary.calls().is_empty());
        assert_eq!(first_event(&protocol_output, "section.processed")["output_text"], "keep this text");
        assert!(diagnostics.text().contains("no alternative LLM is configured"));
        assert!(!diagnostics.text().contains("no LLM refiner is configured"));
    }
}
