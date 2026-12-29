//! Port of Tests/UntypeMacTests/LLMFailureNoticeTests.swift
//!
//! Left for the modules they need, the protocol controller:
//! aTranslateFailureIsReportedOnceWithTheModelAndCause,
//! aCompositeFailureIsOneReportForBothSteps,
//! aStepWithNoModelIsReportedAsNotConfigured,
//! theAlternativeModelIsNamedWhenItWasTheOneUsed,
//! aTurnWhoseStepsRanReportsNothing; `LLMSetup`:
//! aCorrectSetupResolvesWithNoProblem,
//! anUnsupportedPrimaryProviderIsLeftOutAndDictationStarts,
//! aMissingKeyIsLeftOutAndNamed, onlyTheBrokenAlternativeIsLeftOut,
//! aProblemThatIsNotTheLanguageModelIsThrownAsItIs; `LLMConnectionCheck`:
//! the tests whose names start with "check" and
//! theDeploymentInUseIsKnownWithoutARequest.

use untype_core::llm_failure_notice::{LLMFailureCause, LLMIdentity, LLMOperatorFailure, LLMOperatorSteps, LLMSlot};
use untype_core::resolved_config::LLMProvider;

fn azure() -> LLMIdentity {
    LLMIdentity::new(LLMSlot::Primary, LLMProvider::AzureOpenAI, "gpt-4.1")
}

#[test]
fn failures_of_one_model_and_cause_are_told_once() {
    let key = LLMFailureCause::KeyRejected { status: Some(401) };
    let merged = LLMOperatorFailure::merged(&[
        LLMOperatorFailure::new(LLMOperatorSteps::REFINE, Some(azure()), key, "a"),
        LLMOperatorFailure::new(LLMOperatorSteps::TRANSLATE, Some(azure()), key, "b"),
        LLMOperatorFailure::new(LLMOperatorSteps::ASK, Some(azure()), LLMFailureCause::Timeout, "c"),
    ]);
    assert_eq!(merged.len(), 2);
    assert_eq!(merged[0].steps, LLMOperatorSteps::REFINE.union(LLMOperatorSteps::TRANSLATE));
    assert_eq!(merged[1].steps, LLMOperatorSteps::ASK);
}

#[cfg(feature = "llm")]
mod llm {
    use std::collections::HashMap;

    use untype_core::config_resolver::ConfigResolver;
    use untype_core::llm_failure_notice::LLMSetupProblem;
    use untype_core::llm_refiners::{LLMRefinementError, LLMRefinementFailureKind, LLMRefinerFactory};
    use untype_core::provider_account_alert::ProviderAccountAlert;
    use untype_core::resolved_config::{LLMConfig, ProviderConfig};
    use untype_core::untype_error::UntypeError;

    use super::*;

    fn http(status: i64, body: &str) -> anyhow::Error {
        LLMRefinementError::http(status, body).into()
    }

    fn failure(steps: LLMOperatorSteps, llm: LLMIdentity, cause: LLMFailureCause) -> LLMOperatorFailure {
        LLMOperatorFailure::new(steps, Some(llm), cause, "")
    }

    fn alert(failure: &LLMOperatorFailure) -> ProviderAccountAlert {
        ProviderAccountAlert::make_for_operator_failure(failure, None)
    }

    // MARK: - Why a step failed

    #[test]
    fn an_http_error_answer_is_classified_by_its_status() {
        for (status, cause) in [
            (401, LLMFailureCause::KeyRejected { status: Some(401) }),
            (403, LLMFailureCause::KeyRejected { status: Some(403) }),
            (404, LLMFailureCause::ModelNotFound),
            (429, LLMFailureCause::RateLimited),
            (400, LLMFailureCause::RequestRejected { status: 400 }),
            (500, LLMFailureCause::ProviderError { status: Some(500) }),
            (503, LLMFailureCause::ProviderError { status: Some(503) }),
        ] {
            assert_eq!(LLMFailureCause::from_error(&http(status, "{}")), cause);
        }
    }

    #[test]
    fn failures_without_a_status_are_classified_by_their_kind() {
        let cause = |kind| LLMFailureCause::from_error(&LLMRefinementError::new("x", kind).into());
        assert_eq!(cause(LLMRefinementFailureKind::Timeout), LLMFailureCause::Timeout);
        assert_eq!(cause(LLMRefinementFailureKind::Network), LLMFailureCause::Network);
        assert_eq!(cause(LLMRefinementFailureKind::Shape), LLMFailureCause::UnexpectedAnswer);
        assert_eq!(cause(LLMRefinementFailureKind::Auth), LLMFailureCause::KeyRejected { status: None });
        assert_eq!(cause(LLMRefinementFailureKind::Server), LLMFailureCause::ProviderError { status: None });
        assert_eq!(
            LLMFailureCause::from_error(&UntypeError::invalid_configuration("other").into()),
            LLMFailureCause::Unknown
        );
    }

    #[test]
    fn the_http_error_keeps_its_status_and_its_message() {
        let error = LLMRefinementError::http(401, r#"{"error":{"code":"401"}}"#);
        assert_eq!(error.status_code, Some(401));
        assert_eq!(error.kind, LLMRefinementFailureKind::Auth);
        assert_eq!(error.message, r#"LLM HTTP 401: {"error":{"code":"401"}}"#);
        assert_eq!(LLMRefinementError::http(404, "").kind, LLMRefinementFailureKind::Server);
    }

    // MARK: - What the user is told

    #[test]
    fn the_reported_case_says_not_translated_and_which_key_to_fix() {
        // The user's turn of 2026-11-29: Translate on, the Azure OpenAI key
        // rejected with 401. Before, the text came back untranslated with no
        // word about it.
        let failure = LLMOperatorFailure::from_error(
            LLMOperatorSteps::TRANSLATE,
            Some(azure()),
            &http(401, r#"{"error":{"code":"401","message":"Access denied due to invalid subscription key"}}"#),
        );
        let alert = alert(&failure);
        assert_eq!(alert.short, "Not translated");
        assert_eq!(alert.detail.as_deref(), Some("Azure OpenAI key rejected (HTTP 401)"));
        assert_eq!(alert.title, "untype could not translate");
        assert_eq!(alert.body, "Azure OpenAI rejected the API key (HTTP 401), so the text was delivered as spoken, without translation. Update AZURE_OPENAI_API_KEY in Settings → Permissions & Keys → Edit Keys…, then press Check in Settings → Language Models.");
        assert!(alert.notifies);
        assert_eq!(alert.key, "llm_key_rejected_azure-openai");
    }

    #[test]
    fn the_providers_raw_answer_never_reaches_the_overlay_or_history() {
        let failure = LLMOperatorFailure::from_error(
            LLMOperatorSteps::TRANSLATE,
            Some(azure()),
            &http(401, r#"{"error":{"code":"401"}}"#),
        );
        let alert = alert(&failure);
        for text in [alert.short, alert.detail.unwrap_or_default(), alert.body] {
            assert!(!text.contains('{'));
        }
    }

    #[test]
    fn the_headline_names_the_steps_that_did_not_run() {
        let short = |steps| alert(&failure(steps, azure(), LLMFailureCause::Timeout)).short;
        assert_eq!(short(LLMOperatorSteps::TRANSLATE), "Not translated");
        assert_eq!(short(LLMOperatorSteps::REFINE), "Not refined");
        assert_eq!(short(LLMOperatorSteps::REFINE.union(LLMOperatorSteps::TRANSLATE)), "Not refined or translated");
        assert_eq!(short(LLMOperatorSteps::ASK), "No answer");
    }

    #[test]
    fn a_missing_deployment_or_model_is_named() {
        let on_azure = alert(&failure(LLMOperatorSteps::REFINE, azure(), LLMFailureCause::ModelNotFound));
        assert_eq!(on_azure.detail.as_deref(), Some("Azure OpenAI deployment gpt-4.1 not found"));
        assert!(on_azure.body.contains("AZURE_OPENAI_DEPLOYMENT"));
        assert!(on_azure.notifies);

        let claude = LLMIdentity::new(LLMSlot::Primary, LLMProvider::Anthropic, "claude-x");
        let elsewhere = alert(&failure(LLMOperatorSteps::REFINE, claude, LLMFailureCause::ModelNotFound));
        assert_eq!(elsewhere.detail.as_deref(), Some("Anthropic model claude-x not found"));
    }

    #[test]
    fn passing_problems_are_told_without_a_notification() {
        for cause in [
            LLMFailureCause::Timeout,
            LLMFailureCause::Network,
            LLMFailureCause::RateLimited,
            LLMFailureCause::ProviderError { status: Some(502) },
            LLMFailureCause::RequestRejected { status: 400 },
            LLMFailureCause::UnexpectedAnswer,
        ] {
            let alert = alert(&failure(LLMOperatorSteps::TRANSLATE, azure(), cause));
            assert!(!alert.notifies, "{cause:?}");
            assert_eq!(alert.short, "Not translated");
        }
    }

    #[test]
    fn a_model_left_out_of_the_session_is_not_set_up_correctly() {
        let problem =
            LLMSetupProblem::new(LLMSlot::Primary, "openai", "Provider 'openai' is not implemented in v1.");
        let openai = LLMIdentity::new(LLMSlot::Primary, LLMProvider::OpenAI, "gpt-5.4");
        let turn = ProviderAccountAlert::make_for_operator_failure(
            &failure(LLMOperatorSteps::TRANSLATE, openai, LLMFailureCause::NotConfigured),
            Some(&problem),
        );
        assert_eq!(turn.short, "Not translated");
        assert_eq!(turn.detail.as_deref(), Some("openai is not set up correctly"));
        assert!(turn.body.contains("Provider 'openai' is not implemented in v1."));
        assert!(turn.notifies);

        let at_start = ProviderAccountAlert::make_for_setup_problem(&problem);
        assert_eq!(at_start.short, "openai is not set up correctly");
        assert_eq!(at_start.detail.as_deref(), Some("Refine, translate and Ask are off"));
        assert!(at_start.body.contains("dictation works as usual"));
        // The turn and the session start share the throttle: never two
        // notifications for one problem.
        assert_eq!(turn.key, at_start.key);
    }

    #[test]
    fn a_step_on_with_the_language_model_off_says_so() {
        let alert = alert(&failure(LLMOperatorSteps::TRANSLATE, azure(), LLMFailureCause::NotConfigured));
        assert_eq!(alert.detail.as_deref(), Some("Language model is off"));
        assert!(alert.body.starts_with("Translate is on but the language model is off"));
        assert!(!alert.notifies);
    }

    #[test]
    fn the_speech_provider_alerts_are_unchanged() {
        let auth = ProviderAccountAlert::make_for_error(&UntypeError::eleven_labs_auth("bad key").into()).unwrap();
        assert_eq!(auth.detail, None);
        assert!(auth.notifies);
    }

    // MARK: - Providers in Settings

    #[test]
    fn only_providers_untype_can_run_are_offered() {
        let offered = LLMProvider::selectable("azure-openai");
        assert_eq!(offered, ["azure-openai", "anthropic", "azure-anthropic", "google", "deepseek"]);
        for name in ["openai", "ollama", "litellm", "openai-compat", "azure-ai-inference"] {
            assert!(!offered.iter().any(|provider| provider == name));
        }
        // A provider set elsewhere stays visible rather than leaving a blank.
        assert_eq!(LLMProvider::selectable("openai").last().map(String::as_str), Some("openai"));
        assert_eq!(LLMProvider::selectable(""), offered);
    }

    #[test]
    fn is_implemented_matches_what_the_factory_can_make() {
        for provider in LLMProvider::ALL_CASES {
            let provider_config = if provider.is_implemented() {
                ProviderConfig::OpenAICompatible { api_key: "k".into(), base_url: "https://example.com".into() }
            } else {
                ProviderConfig::Unimplemented { provider }
            };
            let made =
                LLMRefinerFactory::make_refiner(&LLMConfig::new(true, provider, "m", "s", 1000, provider_config, false));
            if provider.is_implemented() {
                assert!(matches!(made, Ok(Some(_))), "{provider:?}");
            } else {
                assert!(made.is_err(), "{provider:?}");
            }
        }
    }

    #[test]
    fn is_implemented_matches_what_the_resolver_resolves() {
        for provider in LLMProvider::ALL_CASES {
            let temp = tempfile::tempdir().unwrap();
            let shell = HashMap::from([("SONIOX_API_KEY".to_string(), "k".to_string())]);
            let argv = ["--refine", "--llm-provider", provider.as_str(), "--llm-model", "m"].map(str::to_string);
            let config = ConfigResolver::new(temp.path(), temp.path(), shell)
                .with_require_protocol_output_for_hybrid(false)
                .with_validate_llm_provider_config(false)
                .resolve(&argv)
                .unwrap();
            let unimplemented = config.llm.provider_config == ProviderConfig::Unimplemented { provider };
            assert_eq!(unimplemented, !provider.is_implemented(), "{provider:?}");
        }
    }
}
