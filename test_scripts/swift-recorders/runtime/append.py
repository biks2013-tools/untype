import re,os
D="/Volumes/My Shared Files/aiwork/tools/Untype-2/crates/untype-mac/tests/"
def edit(name, head_old, head_new, module):
    p=D+name+"_tests.rs"; s=open(p).read()
    assert s.count(head_old)==1,(name,s.count(head_old))
    s=s.replace(head_old,head_new)
    # the support module, after the file's cfg attribute
    m=re.search(r'^#!\[cfg\(feature = "\w+"\)\]\n',s,re.M)
    rest=s[m.end():]
    if "mod data_support;\n" in rest:
        rest=rest.replace("mod data_support;\n",'mod data_support;\n#[cfg(feature = "runtime")]\nmod runtime_support;\n',1)
    else:
        rest='\n#[cfg(feature = "runtime")]\nmod runtime_support;\n'+rest
    s=s[:m.end()]+rest
    s=s.rstrip("\n")+"\n\n"+module.strip("\n")+"\n"
    open(p,"w").write(s)

edit("alternative_llm","""//! The tests of `ConfigResolver` are in untype-core. Left for the protocol
//! controller: alternativeOperatorSendsRefineToTheAlternativeLLM,
//! withoutTheAlternativeOperatorThePrimaryLLMIsUsed,
//! alternativeOperatorSendsAskAndTranslateToTheAlternativeLLM,
//! unconfiguredAlternativeLLMNeverFallsBackToThePrimary.
""","""//! The tests of `ConfigResolver` are in untype-core; those of the protocol
//! controller need the feature `runtime`.
""",'''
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
''')

edit("ask_operator","""//! The tests of `ConfigResolver` and the state machine are in untype-core.
//! Left for the protocol controller:
//! askOperatorReplacesTheRequestWithTheModelAnswer,
//! askWithTranslateAnswersInTheTargetLanguageInOneCall,
//! askFailureKeepsTheDictatedTextAndWarns.
""","""//! The tests of `ConfigResolver` and the state machine are in untype-core;
//! those of the protocol controller need the feature `runtime`.
""",'''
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
''')

edit("followup_selection","""//! followupAndSelectionResolveFromFlagsAndPrompts is in untype-core. Left
//! for the protocol controller: selectionAsMaterialIsProcessedWithTheDictation,
//! selectionAsContextIsAReferenceBlockOnly,
//! selectionIsIgnoredWhileTheOperatorIsOff,
//! followupSendsTheConversationAndOffStartsANewOne,
//! aReleaseWithoutDictationStillProcessesASelection.
""","""//! followupAndSelectionResolveFromFlagsAndPrompts is in untype-core; the
//! tests of the protocol controller need the feature `runtime`.
""",'''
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
        assert_eq!(refiner.calls(), ["rough selected text\\n\\nand more"]);
        assert_eq!(processed_output(&output).unwrap(), "clean: rough selected text\\n\\nand more");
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
        assert_eq!(translator.calls(), ["To English: γεια σου\\n\\nREF[glossary]"]);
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
                "HIST[User: first question\\nAssistant: {first_answer}]\\n\\nSEL[the paragraph]\\n\\nRequest: make it shorter"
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
''')

edit("llm_failure_notice","""//! The tests of the notices are in untype-core. Left for the protocol
//! controller: aTranslateFailureIsReportedOnceWithTheModelAndCause,
//! aCompositeFailureIsOneReportForBothSteps,
//! aStepWithNoModelIsReportedAsNotConfigured,
//! theAlternativeModelIsNamedWhenItWasTheOneUsed,
//! aTurnWhoseStepsRanReportsNothing.
""","""//! The tests of the notices are in untype-core; those of the protocol
//! controller need the feature `runtime`.
""",'''
// MARK: - The controller reports what did not run

#[cfg(feature = "runtime")]
mod protocol_controller {
    use std::sync::Arc;

    use untype_core::llm_failure_notice::{
        LLMFailureCause, LLMIdentity, LLMOperatorFailure, LLMOperatorSteps, LLMSlot,
    };
    use untype_core::llm_refiners::{LLMRefinementError, LLMRefinementFailureKind};
    use untype_core::resolved_config::{InteractionMode, LLMProvider, OperatorState, TranslationPolicy};
    use untype_mac::voice_agent_protocol_controller::{
        ProtocolControllerDiagnostics, ProtocolLLMClients, VoiceAgentProtocolController,
    };

    use super::azure;
    use super::runtime_support::{
        Collected, MockComposite, MockRefiner, all_off, diagnostics_to, markers, no_renderer, output,
    };

    fn controller(
        operators: OperatorState,
        diagnostics: ProtocolControllerDiagnostics,
        sink: &Collected<LLMOperatorFailure>,
    ) -> VoiceAgentProtocolController {
        let failures = sink.clone();
        VoiceAgentProtocolController::new(
            InteractionMode::Hybrid,
            no_renderer(),
            &markers(&[]),
            operators,
            TranslationPolicy::ToEnglish,
        )
        .with_primary_llm(Some(azure()))
        .with_diagnostics(
            diagnostics.with_llm_failure(Some(Arc::new(move |failure| failures.append(failure)))),
        )
        .with_visible_operator_diagnostics(true)
    }

    fn silent() -> ProtocolControllerDiagnostics {
        ProtocolControllerDiagnostics::default()
    }

    fn both() -> LLMOperatorSteps {
        LLMOperatorSteps::REFINE.union(LLMOperatorSteps::TRANSLATE)
    }

    #[tokio::test]
    async fn a_translate_failure_is_reported_once_with_the_model_and_cause() {
        let sink = Collected::new();
        let diagnostics = output();
        let translator = MockRefiner::new(|_| Err(LLMRefinementError::http(401, "denied").into()));
        let controller =
            controller(OperatorState { translate: true, ..all_off() }, diagnostics_to(&diagnostics), &sink)
                .with_translator(Some(translator));

        controller.start_session().unwrap();
        controller.r#final("γράψε αυτό command send").await.unwrap();

        assert_eq!(
            sink.values(),
            [LLMOperatorFailure::new(
                LLMOperatorSteps::TRANSLATE,
                Some(azure()),
                LLMFailureCause::KeyRejected { status: Some(401) },
                "LLM HTTP 401: denied"
            )]
        );
        // The event log line is still written.
        assert!(diagnostics.text().contains("translate operator failed: LLM HTTP 401: denied"));
    }

    #[tokio::test]
    async fn a_composite_failure_is_one_report_for_both_steps() {
        let sink = Collected::new();
        let composite =
            MockComposite::new(|_| Err(LLMRefinementError::new("late", LLMRefinementFailureKind::Timeout).into()));
        let controller =
            controller(OperatorState { refine: true, translate: true, ..all_off() }, silent(), &sink)
                .with_refiner(Some(MockRefiner::reply("unused")))
                .with_translator(Some(MockRefiner::reply("unused")))
                .with_composite_refine_translator(Some(composite));

        controller.start_session().unwrap();
        controller.r#final("γράψε αυτό command send").await.unwrap();

        let failures = sink.values();
        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0].steps, both());
        assert_eq!(failures[0].cause, LLMFailureCause::Timeout);
    }

    #[tokio::test]
    async fn a_step_with_no_model_is_reported_as_not_configured() {
        let sink = Collected::new();
        let controller =
            controller(OperatorState { refine: true, translate: true, ..all_off() }, silent(), &sink);

        controller.start_session().unwrap();
        controller.r#final("γράψε αυτό command send").await.unwrap();

        let failures = sink.values();
        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0].steps, both());
        assert_eq!(failures[0].cause, LLMFailureCause::NotConfigured);
        assert_eq!(failures[0].llm, Some(azure()));
    }

    #[tokio::test]
    async fn the_alternative_model_is_named_when_it_was_the_one_used() {
        let sink = Collected::new();
        let alternative = LLMIdentity::new(LLMSlot::Alternative, LLMProvider::Anthropic, "claude-x");
        let controller =
            controller(OperatorState { refine: true, alternative: true, ..all_off() }, silent(), &sink)
                .with_refiner(Some(MockRefiner::reply("primary")))
                .with_alternative_llm(Some(ProtocolLLMClients {
                    refiner: Some(MockRefiner::new(|_| Err(LLMRefinementError::http(404, "no").into()))),
                    identity: Some(alternative.clone()),
                    ..Default::default()
                }));

        controller.start_session().unwrap();
        controller.r#final("write this command send").await.unwrap();

        let failures = sink.values();
        assert_eq!(failures[0].llm, Some(alternative));
        assert_eq!(failures[0].cause, LLMFailureCause::ModelNotFound);
    }

    #[tokio::test]
    async fn a_turn_whose_steps_ran_reports_nothing() {
        let sink = Collected::new();
        let controller = controller(OperatorState { translate: true, ..all_off() }, silent(), &sink)
            .with_translator(Some(MockRefiner::reply("write this")));

        controller.start_session().unwrap();
        controller.r#final("γράψε αυτό command send").await.unwrap();

        assert!(sink.values().is_empty());
    }
}
''')

edit("screenshot_operator","""//! Left for the protocol controller: screenshotGoesWithRefineAndThePromptSaysSo,
//! askWithTheScreenshotNamesTheAppBeforeTheRequest,
//! askAboutTheScreenshotWorksWithoutDictation,
//! screenshotOperatorWithoutACaptureSkipsTheLLM and
//! pendingCaptureIsAwaitedBeforeTheLLMCall (its turn context is tested in
//! untype_turn_context_tests.rs).
""","""//! The tests of the protocol controller need the feature `runtime`.
""",'''
#[cfg(feature = "runtime")]
mod protocol_controller {
    use std::sync::Arc;
    use std::time::Duration;

    use bytes::Bytes;
    use untype_core::llm_refiners::LLMImageAttachment;
    use untype_core::resolved_config::{InteractionMode, OperatorState, TranslationPolicy};
    use untype_core::stream_writer::MemoryOutput;
    use untype_mac::untype_turn_context::{SelectionRole, UntypeTurnContext, WindowScreenshot};
    use untype_mac::voice_agent_protocol_controller::VoiceAgentProtocolController;

    use super::runtime_support::{
        ImageRecordingRefiner, all_off, markers, no_renderer, output, protocol_events, writer,
    };

    fn shot() -> WindowScreenshot {
        WindowScreenshot::new(LLMImageAttachment::new(Bytes::from_static(&[1, 2, 3]), "image/png", 3, 1), "Mail")
    }

    fn with_shot() -> Arc<UntypeTurnContext> {
        Arc::new(UntypeTurnContext::with(None, SelectionRole::Material, Some(shot()), None))
    }

    fn controller(
        operators: OperatorState,
        output: &Arc<MemoryOutput>,
        turn_context: Arc<UntypeTurnContext>,
    ) -> VoiceAgentProtocolController {
        VoiceAgentProtocolController::new(
            InteractionMode::Hybrid,
            no_renderer(),
            &markers(&[]),
            operators,
            TranslationPolicy::ToEnglish,
        )
        .with_writer(writer(output))
        .with_ask_user_prompt_template("Request: {text}")
        .with_turn_context(Some(turn_context))
        .with_screenshot_context_template("SHOT[{app}]")
        .with_ask_screenshot_template("ASKSHOT[{app}]")
    }

    fn refine() -> OperatorState {
        OperatorState { refine: true, screenshot: true, ..all_off() }
    }

    fn ask() -> OperatorState {
        OperatorState { ask: true, screenshot: true, ..all_off() }
    }

    #[tokio::test]
    async fn screenshot_goes_with_refine_and_the_prompt_says_so() {
        let refiner = Arc::new(ImageRecordingRefiner::default());
        let sut = controller(refine(), &output(), with_shot()).with_refiner(Some(refiner.clone()));
        sut.start_session().unwrap();
        sut.r#final("reply to this command send").await.unwrap();
        assert_eq!(refiner.calls(), [("reply to this\\n\\nSHOT[Mail]".to_string(), Some(shot().image))]);
    }

    #[tokio::test]
    async fn ask_with_the_screenshot_names_the_app_before_the_request() {
        let asker = Arc::new(ImageRecordingRefiner::default());
        let sut = controller(ask(), &output(), with_shot()).with_asker(Some(asker.clone()));
        sut.start_session().unwrap();
        sut.r#final("what does this error mean command send").await.unwrap();
        let calls = asker.calls();
        assert_eq!(calls[0].0, "ASKSHOT[Mail]\\n\\nRequest: what does this error mean");
        assert_eq!(calls[0].1, Some(shot().image));
    }

    #[tokio::test]
    async fn ask_about_the_screenshot_works_without_dictation() {
        let asker = Arc::new(ImageRecordingRefiner::default());
        let sut = controller(ask(), &output(), with_shot()).with_asker(Some(asker.clone()));
        sut.start_session().unwrap();
        assert!(sut.submit_without_dictation().await.unwrap().is_some());
        assert!(asker.calls()[0].0.contains("respond to what the screenshot shows"));
    }

    #[tokio::test]
    async fn screenshot_operator_without_a_capture_skips_the_llm() {
        let refiner = Arc::new(ImageRecordingRefiner::default());
        let output = output();
        let sut = controller(refine(), &output, Arc::new(UntypeTurnContext::default()))
            .with_refiner(Some(refiner.clone()));
        sut.start_session().unwrap();
        sut.r#final("hello command send").await.unwrap();
        assert!(refiner.calls().is_empty());
        assert!(protocol_events(&output.text()).iter().any(|event| {
            event["type"] == "protocol.warning" && event["message"].as_str().unwrap().contains("no screenshot")
        }));
    }

    #[tokio::test]
    async fn pending_capture_is_awaited_before_the_llm_call() {
        let refiner = Arc::new(ImageRecordingRefiner::default());
        let context = Arc::new(UntypeTurnContext::default());
        context.set_screenshot_capture(tokio::spawn(async {
            tokio::time::sleep(Duration::from_millis(30)).await;
            Some(shot())
        }));
        assert!(context.has_screenshot());
        let sut = controller(refine(), &output(), context).with_refiner(Some(refiner.clone()));
        sut.start_session().unwrap();
        sut.r#final("hello command send").await.unwrap();
        assert_eq!(refiner.calls()[0].1, Some(shot().image));
    }
}
''')

edit("window_text_operator","""//! Left for the protocol controller: windowTextIsAReferenceBlockOfRefine,
//! windowTextGoesBeforeAnAskRequestAndAllowsAnAskWithoutDictation,
//! windowTextIsNotSentWhileTheOperatorIsOff,
//! missingWindowTextSkipsTheLLMWithAWarning.
""","""//! The tests of the protocol controller need the feature `runtime`.
""",'''
#[cfg(feature = "runtime")]
mod protocol_controller {
    use std::sync::Arc;

    use untype_core::resolved_config::{InteractionMode, OperatorState, TranslationPolicy};
    use untype_core::stream_writer::MemoryOutput;
    use untype_mac::untype_turn_context::{SelectionRole, UntypeTurnContext};
    use untype_mac::voice_agent_protocol_controller::VoiceAgentProtocolController;
    use untype_mac::window_text_capture::WindowText;

    use super::runtime_support::{MockRefiner, all_off, markers, no_renderer, output, writer};

    fn controller(
        operators: OperatorState,
        output: &Arc<MemoryOutput>,
        turn_context: UntypeTurnContext,
    ) -> VoiceAgentProtocolController {
        VoiceAgentProtocolController::new(
            InteractionMode::Hybrid,
            no_renderer(),
            &markers(&[]),
            operators,
            TranslationPolicy::ToEnglish,
        )
        .with_writer(writer(output))
        .with_ask_user_prompt_template("Request: {text}")
        .with_turn_context(Some(Arc::new(turn_context)))
        .with_window_text_context_template("WIN[{app}|{text}]")
        .with_ask_window_text_template("ASKWIN[{app}|{text}]")
    }

    fn email() -> UntypeTurnContext {
        UntypeTurnContext::with(
            None,
            SelectionRole::Material,
            None,
            Some(WindowText::new("the whole email", "Mail")),
        )
    }

    #[tokio::test]
    async fn window_text_is_a_reference_block_of_refine() {
        let refiner = MockRefiner::reply("out");
        let sut = controller(OperatorState { refine: true, window_text: true, ..all_off() }, &output(), email())
            .with_refiner(Some(refiner.clone()));
        sut.start_session().unwrap();
        sut.r#final("my reply command send").await.unwrap();
        assert_eq!(refiner.calls(), ["my reply\\n\\nWIN[Mail|the whole email]"]);
    }

    #[tokio::test]
    async fn window_text_goes_before_an_ask_request_and_allows_an_ask_without_dictation() {
        let asker = MockRefiner::reply("out");
        let sut = controller(OperatorState { ask: true, window_text: true, ..all_off() }, &output(), email())
            .with_asker(Some(asker.clone()));
        sut.start_session().unwrap();
        sut.r#final("summarise this command send").await.unwrap();
        assert_eq!(asker.calls(), ["ASKWIN[Mail|the whole email]\\n\\nRequest: summarise this"]);
        assert!(sut.submit_without_dictation().await.unwrap().is_some());
        assert_eq!(
            asker.calls().last().unwrap(),
            "ASKWIN[Mail|the whole email]\\n\\nRequest: (no spoken request: respond to the text of the window)"
        );
    }

    #[tokio::test]
    async fn window_text_is_not_sent_while_the_operator_is_off() {
        let refiner = MockRefiner::reply("out");
        let sut = controller(OperatorState { refine: true, ..all_off() }, &output(), email())
            .with_refiner(Some(refiner.clone()));
        sut.start_session().unwrap();
        sut.r#final("my reply command send").await.unwrap();
        assert_eq!(refiner.calls(), ["my reply"]);
    }

    #[tokio::test]
    async fn missing_window_text_skips_the_llm_with_a_warning() {
        let output = output();
        let refiner = MockRefiner::reply("out");
        let sut = controller(
            OperatorState { refine: true, window_text: true, ..all_off() },
            &output,
            UntypeTurnContext::default(),
        )
        .with_refiner(Some(refiner.clone()));
        sut.start_session().unwrap();
        sut.r#final("my reply command send").await.unwrap();
        assert!(refiner.calls().is_empty());
        assert!(
            output
                .text()
                .contains("Window text operator is enabled, but the text of the app's window was not captured")
        );
    }
}
''')

edit("selection_hotkey","""//! Left for the protocol controller:
//! selectionHotkeyRefinesTheSelectionAndDeliversTheResult,
//! selectionHotkeyAsksAboutTheSelectionWithTheAlternativeLLM.
""","""//! The tests of the protocol controller need the feature `runtime`.
""",'''
#[cfg(feature = "runtime")]
mod protocol_controller {
    use std::sync::Arc;

    use untype_core::resolved_config::{InteractionMode, OperatorState, TranslationPolicy};
    use untype_mac::focused_input_delivery::FocusedInputDeliveryResult;
    use untype_mac::selection_hotkey::SelectionHotkeyPlan;
    use untype_mac::untype_ui_settings::UntypeUISettingsPatch;
    use untype_mac::voice_agent_protocol_controller::{ProtocolLLMClients, VoiceAgentProtocolController};

    use super::data_support::merged;
    use super::runtime_support::{Collected, MockRefiner, markers, no_renderer, output, ready, writer};

    fn selection_controller(
        operators: OperatorState,
        selected_text: &str,
        primary: ProtocolLLMClients,
        alternative: Option<ProtocolLLMClients>,
        delivered: &Collected<String>,
    ) -> VoiceAgentProtocolController {
        let delivered = delivered.clone();
        VoiceAgentProtocolController::new(
            InteractionMode::Hybrid,
            no_renderer(),
            &markers(&[]),
            operators,
            TranslationPolicy::Opposite,
        )
        .with_writer(writer(&output()))
        .with_refiner(primary.refiner)
        .with_translator(primary.translator)
        .with_composite_refine_translator(primary.composite_refine_translator)
        .with_asker(primary.asker)
        .with_alternative_llm(alternative)
        .with_ask_user_prompt_template("Request: {text}")
        .with_turn_context(Some(Arc::new(SelectionHotkeyPlan::turn_context(selected_text, None))))
        .with_ask_selection_template("Selected: {selection}")
        .with_focused_input_writer(Some(Arc::new(move |text| {
            delivered.append(text);
            ready(Ok(FocusedInputDeliveryResult::success("test")))
        })))
    }

    #[tokio::test]
    async fn selection_hotkey_refines_the_selection_and_delivers_the_result() {
        let settings = merged(UntypeUISettingsPatch { refine: Some(true), ..Default::default() });
        let refiner = MockRefiner::reply("Polished text.");
        let delivered = Collected::new();
        let controller = selection_controller(
            SelectionHotkeyPlan::operators(&settings).unwrap(),
            "ehm the the polished text",
            ProtocolLLMClients { refiner: Some(refiner.clone()), ..Default::default() },
            None,
            &delivered,
        );

        controller.start_session().unwrap();
        let summary = controller.submit_without_dictation().await.unwrap().unwrap();

        assert_eq!(refiner.calls(), ["ehm the the polished text"]);
        assert_eq!(delivered.values(), ["Polished text."]);
        assert_eq!(summary.focused_input.unwrap().ok, Some(true));
    }

    #[tokio::test]
    async fn selection_hotkey_asks_about_the_selection_with_the_alternative_llm() {
        let settings =
            merged(UntypeUISettingsPatch { ask: Some(true), alternative: Some(true), ..Default::default() });
        let primary = MockRefiner::reply("primary");
        let alternative = MockRefiner::reply("alternative answer");
        let delivered = Collected::new();
        let controller = selection_controller(
            SelectionHotkeyPlan::operators(&settings).unwrap(),
            "summarise me",
            ProtocolLLMClients { asker: Some(primary.clone()), ..Default::default() },
            Some(ProtocolLLMClients { asker: Some(alternative.clone()), ..Default::default() }),
            &delivered,
        );

        controller.start_session().unwrap();
        controller.submit_without_dictation().await.unwrap();

        assert!(primary.calls().is_empty());
        assert_eq!(alternative.calls().len(), 1);
        assert!(alternative.calls()[0].contains("Selected: summarise me"));
        assert_eq!(delivered.values(), ["alternative answer"]);
    }
}
''')

edit("sentence_context","""//! Left for the protocol controller:
//! refineProcessesTheWholeSentenceAroundTheCaret,
//! sentenceIsLeftAloneWithoutRefineAndWithAsk.
""","""//! The tests of the protocol controller need the feature `runtime`.
""",'''
#[cfg(feature = "runtime")]
mod protocol_controller {
    use std::sync::Arc;

    use untype_core::resolved_config::{InteractionMode, OperatorState, TranslationPolicy};
    use untype_mac::sentence_context::SentenceSpan;
    use untype_mac::untype_turn_context::UntypeTurnContext;
    use untype_mac::voice_agent_protocol_controller::VoiceAgentProtocolController;

    use super::runtime_support::{MockRefiner, all_off, markers, no_renderer};

    fn controller(
        operators: OperatorState,
        refiner: &Arc<MockRefiner>,
        turn_context: &Arc<UntypeTurnContext>,
    ) -> VoiceAgentProtocolController {
        VoiceAgentProtocolController::new(
            InteractionMode::Hybrid,
            no_renderer(),
            &markers(&[]),
            operators,
            TranslationPolicy::ToEnglish,
        )
        .with_refiner(Some(refiner.clone()))
        .with_turn_context(Some(turn_context.clone()))
    }

    fn echo() -> Arc<MockRefiner> {
        MockRefiner::new(|text| Ok(format!("refined: {text}")))
    }

    #[tokio::test]
    async fn refine_processes_the_whole_sentence_around_the_caret() {
        let refiner = echo();
        let context = Arc::new(UntypeTurnContext::default());
        context.set_sentence(Some(SentenceSpan::new(4, "I want ", "to go home.")));
        let sut = controller(OperatorState { refine: true, ..all_off() }, &refiner, &context);
        sut.start_session().unwrap();
        sut.r#final("really command send").await.unwrap();
        assert_eq!(refiner.calls(), ["I want really to go home."]);
        assert_eq!(context.take_sentence_delivery().as_deref(), Some("really"));
        assert_eq!(context.take_sentence_delivery(), None);
        // The sentence is used once: later speech is processed alone.
        sut.r#final("more words command send").await.unwrap();
        assert_eq!(refiner.calls().last().unwrap(), "more words");
        assert_eq!(context.take_sentence_delivery(), None);
    }

    #[tokio::test]
    async fn sentence_is_left_alone_without_refine_and_with_ask() {
        let refiner = echo();
        let context = Arc::new(UntypeTurnContext::default());
        context.set_sentence(Some(SentenceSpan::new(0, "I want ", "to go.")));
        let plain = controller(all_off(), &refiner, &context);
        plain.start_session().unwrap();
        plain.r#final("really command send").await.unwrap();
        assert!(refiner.calls().is_empty());
        assert_eq!(context.take_sentence_delivery(), None);

        let asker = echo();
        let asking = controller(OperatorState { refine: true, ask: true, ..all_off() }, &refiner, &context)
            .with_asker(Some(asker.clone()));
        asking.start_session().unwrap();
        asking.r#final("what is this command send").await.unwrap();
        assert!(refiner.calls().is_empty());
        assert_eq!(asker.calls().len(), 1);
        assert!(!asker.calls()[0].contains("I want"));
        assert_eq!(context.take_sentence_delivery(), None);
    }
}
''')

edit("edited_turn_text","""//!
//! Left for the protocol controller: theTextEditedInTheFieldIsWhatGetsTranslated,
//! anUneditedTurnIsProcessedAsSpoken,
//! theFieldIsNotReadWhenNothingProcessesTheText,
//! anEditedTurnIsRefinedWithoutTheSentenceAroundTheCursor.
""","""//!
//! The tests of the protocol controller need the feature `runtime`.
""",'''
#[cfg(feature = "runtime")]
mod protocol_controller {
    use std::sync::Arc;

    use untype_core::resolved_config::{InteractionMode, OperatorState, TranslationPolicy};
    use untype_core::stream_writer::MemoryOutput;
    use untype_mac::sentence_context::SentenceSpan;
    use untype_mac::untype_turn_context::UntypeTurnContext;
    use untype_mac::voice_agent_protocol_controller::VoiceAgentProtocolController;

    use super::runtime_support::{
        Collected, MockRefiner, all_off, markers, no_renderer, output, processed_output, ready, writer,
    };

    fn controller(
        operators: OperatorState,
        output: &Arc<MemoryOutput>,
        turn_context: &Arc<UntypeTurnContext>,
    ) -> VoiceAgentProtocolController {
        VoiceAgentProtocolController::new(
            InteractionMode::Hybrid,
            no_renderer(),
            &markers(&[]),
            operators,
            TranslationPolicy::ToEnglish,
        )
        .with_writer(writer(output))
        .with_translation_user_prompt_template("To {target_language}: {text}")
        .with_turn_context(Some(turn_context.clone()))
    }

    /// A turn whose field reads `text` (None: not edited).
    fn field(text: Option<&'static str>) -> Arc<UntypeTurnContext> {
        let context = UntypeTurnContext::default();
        context.set_field_text_reader(Some(Arc::new(move || ready(text.map(str::to_string)))));
        Arc::new(context)
    }

    fn translate() -> OperatorState {
        OperatorState { translate: true, ..all_off() }
    }

    #[tokio::test]
    async fn the_text_edited_in_the_field_is_what_gets_translated() {
        let output = output();
        let translator = MockRefiner::reply("translated");
        // Spoken: first sentence, an insertion made in the middle, last sentence.
        let context = field(Some("η αναφορά του Οκτωβρίου είναι έτοιμη. Τα αποτελέσματα είναι καλά."));
        let sut = controller(translate(), &output, &context).with_translator(Some(translator.clone()));
        sut.start_session().unwrap();
        sut.r#final("η αναφορά είναι έτοιμη. του Οκτωβρίου Τα αποτελέσματα είναι καλά. command send")
            .await
            .unwrap();
        assert_eq!(
            translator.calls(),
            ["To English: η αναφορά του Οκτωβρίου είναι έτοιμη. Τα αποτελέσματα είναι καλά."]
        );
        assert_eq!(processed_output(&output).unwrap(), "translated");
    }

    #[tokio::test]
    async fn an_unedited_turn_is_processed_as_spoken() {
        let translator = MockRefiner::reply("translated");
        let sut = controller(translate(), &output(), &field(None)).with_translator(Some(translator.clone()));
        sut.start_session().unwrap();
        sut.r#final("γεια σου command send").await.unwrap();
        assert_eq!(translator.calls(), ["To English: γεια σου"]);
    }

    #[tokio::test]
    async fn the_field_is_not_read_when_nothing_processes_the_text() {
        let output = output();
        let reads = Collected::new();
        let context = Arc::new(UntypeTurnContext::default());
        let counted = reads.clone();
        context.set_field_text_reader(Some(Arc::new(move || {
            counted.append(());
            ready(Some("edited".to_string()))
        })));
        let sut = controller(all_off(), &output, &context);
        sut.start_session().unwrap();
        sut.r#final("as spoken command send").await.unwrap();
        assert_eq!(reads.len(), 0);
        assert_eq!(processed_output(&output).unwrap(), "as spoken");
    }

    #[tokio::test]
    async fn an_edited_turn_is_refined_without_the_sentence_around_the_cursor() {
        let refiner = MockRefiner::new(|text| Ok(format!("clean: {text}")));
        let context = field(Some("the four teams"));
        context.set_sentence(Some(SentenceSpan::new(0, "We met ", " yesterday.")));
        let sut = controller(OperatorState { refine: true, ..all_off() }, &output(), &context)
            .with_refiner(Some(refiner.clone()));
        sut.start_session().unwrap();
        sut.r#final("the three teams command send").await.unwrap();
        assert_eq!(refiner.calls(), ["the four teams"]);
        // The sentence was not taken, so the delivery does not replace it.
        assert_eq!(context.take_sentence_delivery(), None);
    }
}
''')
