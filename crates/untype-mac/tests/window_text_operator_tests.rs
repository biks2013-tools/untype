//! Port of Tests/UntypeMacTests/WindowTextOperatorTests.swift
//!
//! The tests of the protocol controller need the feature `runtime`.
#![cfg(feature = "data")]

#[cfg(feature = "runtime")]
mod runtime_support;

use untype_core::protocol_state_machine::OperatorKey;
use untype_mac::untype_ui_settings::UntypeUISettings;

/// The last line of the Swift test; the rest is in untype-core.
#[test]
fn window_text_operator_is_persisted_and_configurable() {
    assert_eq!(UntypeUISettings::operator_patch(OperatorKey::WindowText, true).window_text, Some(true));
}

#[cfg(feature = "text")]
mod collector {
    use untype_mac::window_text_capture::{WindowTextCollector, WindowTextNode};

    fn node(role: &str, value: Option<&str>, children: Vec<WindowTextNode>) -> WindowTextNode {
        WindowTextNode { role: role.to_string(), subrole: None, value: value.map(str::to_string), children }
    }

    fn leaf(role: &str, value: &str) -> WindowTextNode {
        node(role, Some(value), Vec::new())
    }

    #[test]
    fn window_text_collects_text_elements_in_reading_order() {
        let window = node(
            "AXWindow",
            None,
            vec![
                node("AXToolbar", None, vec![leaf("AXStaticText", "Reply")]),
                node(
                    "AXGroup",
                    Some("Subject line duplicated by the group"),
                    vec![leaf("AXStaticText", "  Subject line ")],
                ),
                node(
                    "AXScrollArea",
                    None,
                    vec![node(
                        "AXWebArea",
                        None,
                        vec![
                            leaf("AXStaticText", "First paragraph."),
                            node("AXLink", None, vec![leaf("AXStaticText", "a link")]),
                            node("AXTextArea", Some("Draft reply"), vec![leaf("AXStaticText", "Draft reply")]),
                        ],
                    )],
                ),
                leaf("AXButton", "Send"),
            ],
        );
        let (text, truncated) = WindowTextCollector::text(&window);
        assert_eq!(text, "Subject line\nFirst paragraph.\na link\nDraft reply");
        assert!(!truncated);
    }

    #[test]
    fn window_text_skips_passwords_empty_values_and_repeats() {
        let password = WindowTextNode {
            subrole: Some("AXSecureTextField".to_string()),
            ..leaf("AXTextField", "secret")
        };
        let window = node(
            "AXWindow",
            None,
            vec![
                password,
                leaf("AXStaticText", "   "),
                leaf("AXStaticText", "Same"),
                leaf("AXStaticText", "Same"),
                leaf("AXStaticText", "Other"),
            ],
        );
        assert_eq!(WindowTextCollector::text(&window).0, "Same\nOther");
    }

    #[test]
    fn window_text_is_cut_at_the_limit() {
        let window = node(
            "AXWindow",
            None,
            vec![
                leaf("AXStaticText", "12345"),
                leaf("AXStaticText", "abcdefghij"),
                leaf("AXStaticText", "never reached"),
            ],
        );
        assert_eq!(WindowTextCollector::text_with(&window, 10), ("12345\nabcd".to_string(), true));
    }
}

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
        assert_eq!(refiner.calls(), ["my reply\n\nWIN[Mail|the whole email]"]);
    }

    #[tokio::test]
    async fn window_text_goes_before_an_ask_request_and_allows_an_ask_without_dictation() {
        let asker = MockRefiner::reply("out");
        let sut = controller(OperatorState { ask: true, window_text: true, ..all_off() }, &output(), email())
            .with_asker(Some(asker.clone()));
        sut.start_session().unwrap();
        sut.r#final("summarise this command send").await.unwrap();
        assert_eq!(asker.calls(), ["ASKWIN[Mail|the whole email]\n\nRequest: summarise this"]);
        assert!(sut.submit_without_dictation().await.unwrap().is_some());
        assert_eq!(
            asker.calls().last().unwrap(),
            "ASKWIN[Mail|the whole email]\n\nRequest: (no spoken request: respond to the text of the window)"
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
