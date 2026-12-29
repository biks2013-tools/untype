//! Port of Tests/UntypeMacTests/ScreenshotOperatorTests.swift
//!
//! The tests of the protocol controller need the feature `runtime`.
#![cfg(feature = "data")]

mod data_support;
#[cfg(feature = "runtime")]
mod runtime_support;

use data_support::merged;
use untype_core::protocol_state_machine::OperatorKey;
use untype_mac::selection_hotkey::{PushToActChoice, PushToActPreferences};
use untype_mac::untype_ui_settings::{UntypeUISettings, UntypeUISettingsPatch};

/// The part of the Swift test about `UntypeUISettings`; the part before it
/// is in untype-core.
#[test]
fn screenshot_operator_settings_round_trip() {
    let settings = merged(UntypeUISettingsPatch { experimental_operators: Some(true), ..Default::default() })
        .merged(&UntypeUISettings::operator_patch(OperatorKey::Screenshot, true))
        .unwrap();
    assert!(settings.screenshot);
    assert!(settings.session_arguments().unwrap().contains(&"--screenshot-default".to_string()));
}

#[test]
fn push_to_act_remembers_the_screenshot_choice() {
    let mut choice = PushToActChoice::new(&UntypeUISettings::default(), false, false);
    choice.refine = true;
    assert!(!choice.screenshot);
    assert!(choice.toggle("w"));
    assert!(choice.operators().unwrap().screenshot);
    assert!(choice.preferences().screenshot);

    // Choices saved before the Screenshot option open with it off.
    let saved = r#"{"refine":true,"translate":false,"ask":false,"followup":false,"clipboard":false,"model":"primary","translationPolicy":"opposite"}"#;
    let legacy: PushToActPreferences = serde_json::from_str(saved).unwrap();
    assert!(!legacy.screenshot);
}

/// Not in the Swift tests: the size the capture asks for (`1568` pixels on
/// the longer side at most, never larger than the window).
#[cfg(feature = "text")]
#[test]
fn a_screenshot_is_scaled_down_to_the_longest_side_and_never_up() {
    use untype_mac::window_screenshot_capture::fitted_size;

    assert_eq!(fitted_size(800.0, 600.0), (800, 600));
    assert_eq!(fitted_size(3136.0, 1000.0), (1568, 500));
    assert_eq!(fitted_size(1000.0, 3000.0), (523, 1568));
    assert_eq!(fitted_size(5000.0, 1.0), (1568, 1));
    assert_eq!(fitted_size(0.0, 0.0), (1, 1));
}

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
        assert_eq!(refiner.calls(), [("reply to this\n\nSHOT[Mail]".to_string(), Some(shot().image))]);
    }

    #[tokio::test]
    async fn ask_with_the_screenshot_names_the_app_before_the_request() {
        let asker = Arc::new(ImageRecordingRefiner::default());
        let sut = controller(ask(), &output(), with_shot()).with_asker(Some(asker.clone()));
        sut.start_session().unwrap();
        sut.r#final("what does this error mean command send").await.unwrap();
        let calls = asker.calls();
        assert_eq!(calls[0].0, "ASKSHOT[Mail]\n\nRequest: what does this error mean");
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
