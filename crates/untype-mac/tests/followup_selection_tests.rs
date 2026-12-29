//! Port of Tests/UntypeMacTests/FollowupSelectionTests.swift
//!
//! followupAndSelectionResolveFromFlagsAndPrompts is in untype-core; the
//! tests of the protocol controller need the feature `runtime`.
#![cfg(feature = "data")]

mod data_support;
#[cfg(feature = "runtime")]
mod runtime_support;

use data_support::{merged, strings, text};
use untype_core::protocol_state_machine::OperatorKey;
use untype_mac::untype_turn_context::{AskConversation, AskExchange};
use untype_mac::untype_ui_settings::{UntypeUISettings, UntypeUISettingsPatch};

#[test]
fn ask_conversation_keeps_the_latest_exchanges() {
    let conversation = AskConversation::new();
    for index in 0..AskConversation::MAX_EXCHANGES + 3 {
        conversation.append(AskExchange::new(format!("q{index}"), format!("a{index}")));
    }
    assert_eq!(conversation.exchanges().len(), AskConversation::MAX_EXCHANGES);
    assert_eq!(conversation.exchanges()[0].request, "q3");

    // Not in the Swift test: the text sent along, and a new conversation.
    assert!(conversation.rendered().starts_with("User: q3\nAssistant: a3\n\nUser: q4\nAssistant: a4\n\n"));
    conversation.clear();
    assert_eq!(conversation.rendered(), "");
}

#[test]
fn per_turn_operators_switch_off_after_a_turn() {
    let settings = merged(UntypeUISettingsPatch {
        translate: Some(true),
        ask: Some(true),
        selection: Some(true),
        ..Default::default()
    });
    assert_eq!(settings.per_turn_operators, ["ask", "followup", "selection"]);
    let patch = settings.per_turn_reset_patch().unwrap();
    let settings = settings.merged(&patch).unwrap();
    assert!(!settings.ask && !settings.selection);
    assert!(settings.translate);
    assert_eq!(settings.per_turn_reset_patch(), None);

    let persistent_ask = settings
        .merged(&UntypeUISettingsPatch {
            ask: Some(true),
            per_turn_operators: Some(settings.setting_per_turn(OperatorKey::Ask, false)),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(persistent_ask.per_turn_reset_patch(), None);
    let per_turn_translate = settings
        .merged(&UntypeUISettingsPatch {
            per_turn_operators: Some(settings.setting_per_turn(OperatorKey::Translate, true)),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        per_turn_translate.per_turn_reset_patch(),
        Some(UntypeUISettingsPatch { translate: Some(false), ..Default::default() })
    );

    let base = UntypeUISettings::default();
    assert!(base.merged(&UntypeUISettingsPatch { selection_role: text("both"), ..Default::default() }).is_err());
    let unknown = UntypeUISettingsPatch { per_turn_operators: Some(strings(&["nope"])), ..Default::default() };
    assert!(base.merged(&unknown).is_err());
}

#[cfg(feature = "runtime")]
mod protocol_controller {
    use std::sync::Arc;

    use untype_core::resolved_config::{InteractionMode, OperatorState, TranslationPolicy};
    use untype_core::stream_writer::MemoryOutput;
    use untype_mac::untype_turn_context::{AskConversation, SelectionRole, UntypeTurnContext};
    use untype_mac::voice_agent_protocol_controller::VoiceAgentProtocolController;

    use super::runtime_support::{MockRefiner, all_off, markers, no_renderer, output, processed_output, writer};

    fn controller(operators: OperatorState, output: &Arc<MemoryOutput>) -> VoiceAgentProtocolController {
        VoiceAgentProtocolController::new(
            InteractionMode::Hybrid,
            no_renderer(),
            &markers(&[]),
            operators,
            TranslationPolicy::ToEnglish,
        )
        .with_writer(writer(output))
        .with_translation_user_prompt_template("To {target_language}: {text}")
        .with_ask_user_prompt_template("Request: {text}")
        .with_selection_context_template("REF[{selection}]")
        .with_ask_selection_template("SEL[{selection}]")
        .with_ask_conversation_template("HIST[{history}]")
    }

    fn selected(text: &str, role: SelectionRole) -> Option<Arc<UntypeTurnContext>> {
        Some(Arc::new(UntypeTurnContext::with(Some(text.to_string()), role, None, None)))
    }

    fn echo() -> Arc<MockRefiner> {
        MockRefiner::new(|text| Ok(text.to_string()))
    }

    #[tokio::test]
    async fn selection_as_material_is_processed_with_the_dictation() {
        let output = output();
        let refiner = MockRefiner::new(|text| Ok(format!("clean: {text}")));
        let sut = controller(OperatorState { refine: true, selection: true, ..all_off() }, &output)
            .with_refiner(Some(refiner.clone()))
            .with_turn_context(selected("rough selected text", SelectionRole::Material));
        sut.start_session().unwrap();
        sut.r#final("and more command send").await.unwrap();
        assert_eq!(refiner.calls(), ["rough selected text\n\nand more"]);
        assert_eq!(processed_output(&output).unwrap(), "clean: rough selected text\n\nand more");
    }

    #[tokio::test]
    async fn selection_as_context_is_a_reference_block_only() {
        let output = output();
        let translator = MockRefiner::reply("translated");
        let sut = controller(OperatorState { translate: true, selection: true, ..all_off() }, &output)
            .with_translator(Some(translator.clone()))
            .with_turn_context(selected("glossary", SelectionRole::Context));
        sut.start_session().unwrap();
        sut.r#final("γεια σου command send").await.unwrap();
        assert_eq!(translator.calls(), ["To English: γεια σου\n\nREF[glossary]"]);
        assert_eq!(processed_output(&output).unwrap(), "translated");
    }

    #[tokio::test]
    async fn selection_is_ignored_while_the_operator_is_off() {
        let refiner = echo();
        let sut = controller(OperatorState { refine: true, ..all_off() }, &output())
            .with_refiner(Some(refiner.clone()))
            .with_turn_context(selected("selected", SelectionRole::Material));
        sut.start_session().unwrap();
        sut.r#final("dictated command send").await.unwrap();
        assert_eq!(refiner.calls(), ["dictated"]);
    }

    #[tokio::test]
    async fn followup_sends_the_conversation_and_off_starts_a_new_one() {
        let conversation = Arc::new(AskConversation::new());
        let asker = MockRefiner::new(|text| Ok(format!("answer to {}", text.len())));
        let first = controller(OperatorState { ask: true, ..all_off() }, &output())
            .with_asker(Some(asker.clone()))
            .with_ask_conversation(Some(conversation.clone()));
        first.start_session().unwrap();
        first.r#final("first question command send").await.unwrap();
        assert_eq!(asker.calls().last().unwrap(), "Request: first question");
        assert_eq!(conversation.exchanges().len(), 1);

        // A new runtime (next turn) with Follow-up on and a selection.
        let second =
            controller(OperatorState { ask: true, followup: true, selection: true, ..all_off() }, &output())
                .with_asker(Some(asker.clone()))
                .with_turn_context(selected("the paragraph", SelectionRole::Material))
                .with_ask_conversation(Some(conversation.clone()));
        second.start_session().unwrap();
        second.r#final("make it shorter command send").await.unwrap();
        let first_answer = conversation.exchanges()[0].answer.clone();
        assert_eq!(
            *asker.calls().last().unwrap(),
            format!(
                "HIST[User: first question\nAssistant: {first_answer}]\n\nSEL[the paragraph]\n\nRequest: make it shorter"
            )
        );
        assert_eq!(conversation.exchanges().len(), 2);

        let third = controller(OperatorState { ask: true, ..all_off() }, &output())
            .with_asker(Some(asker.clone()))
            .with_ask_conversation(Some(conversation.clone()));
        third.start_session().unwrap();
        third.r#final("unrelated command send").await.unwrap();
        assert_eq!(asker.calls().last().unwrap(), "Request: unrelated");
        let requests: Vec<_> = conversation.exchanges().into_iter().map(|exchange| exchange.request).collect();
        assert_eq!(requests, ["unrelated"]);
    }

    #[tokio::test]
    async fn a_release_without_dictation_still_processes_a_selection() {
        let material_output = output();
        let translator = MockRefiner::reply("Hello");
        let material =
            controller(OperatorState { translate: true, selection: true, ..all_off() }, &material_output)
                .with_translator(Some(translator.clone()))
                .with_turn_context(selected("Γεια σου", SelectionRole::Material));
        material.start_session().unwrap();
        let summary = material.submit_without_dictation().await.unwrap().unwrap();
        assert_eq!(summary.sections_processed, 1);
        assert_eq!(translator.calls(), ["To English: Γεια σου"]);
        assert_eq!(processed_output(&material_output).unwrap(), "Hello");

        let context = controller(OperatorState { refine: true, selection: true, ..all_off() }, &output())
            .with_refiner(Some(echo()))
            .with_turn_context(selected("reference", SelectionRole::Context));
        context.start_session().unwrap();
        assert_eq!(context.submit_without_dictation().await.unwrap(), None);

        let no_selection = controller(OperatorState { ask: true, selection: true, ..all_off() }, &output())
            .with_asker(Some(echo()))
            .with_turn_context(Some(Arc::new(UntypeTurnContext::default())));
        no_selection.start_session().unwrap();
        assert_eq!(no_selection.submit_without_dictation().await.unwrap(), None);
    }
}
