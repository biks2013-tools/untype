//! Port of Tests/UntypeMacTests/LLMFailureNoticeTests.swift
//!
//! The tests of the notices are in untype-core; those of the protocol
//! controller need the feature `runtime`.
//!
//! plan-085 / FR-94: a wrong LLM setting never stops dictation; Settings
//! can check a model before a turn needs it.
#![cfg(feature = "data")]

mod data_support;
#[cfg(feature = "runtime")]
mod runtime_support;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use data_support::shell;
use untype_core::config_resolver::ConfigResolver;
use untype_core::llm_failure_notice::{LLMFailureCause, LLMIdentity, LLMSlot};
use untype_core::llm_refiners::LLMRefinementError;
use untype_core::resolved_config::{LLMConfig, LLMProvider, ResolvedConfig};
use untype_core::text_refining::TextRefining;
use untype_core::untype_error::UntypeError;
use untype_mac::llm_setup::{LLMConnectionCheck, LLMConnectionCheckOutcome, LLMSetup};
use untype_mac::untype_ui_settings::UntypeUISettings;

const AZURE_SHELL: [(&str, &str); 4] = [
    ("SONIOX_API_KEY", "soniox-key"),
    ("AZURE_OPENAI_API_KEY", "azure-key"),
    ("AZURE_OPENAI_ENDPOINT", "https://example.openai.azure.com"),
    ("AZURE_OPENAI_DEPLOYMENT", "gpt-4.1"),
];

fn azure() -> LLMIdentity {
    LLMIdentity::new(LLMSlot::Primary, LLMProvider::AzureOpenAI, "gpt-4.1")
}

fn resolver(values: &[(&str, &str)]) -> impl Fn(&[String]) -> anyhow::Result<ResolvedConfig> + Send + Sync + use<> {
    let temp = tempfile::tempdir().unwrap();
    let shell = shell(values);
    move |arguments| {
        Ok(ConfigResolver::new(temp.path(), temp.path(), shell.clone())
            .with_require_protocol_output_for_hybrid(false)
            .resolve(arguments)?)
    }
}

/// Swift `settings()`: the defaults, with the primary model on.
fn settings() -> UntypeUISettings {
    UntypeUISettings {
        llm_enabled: true,
        llm_provider: "azure-openai".to_string(),
        llm_model: "gpt-5.4".to_string(),
        ..Default::default()
    }
}

fn settings_with_provider(provider: &str, model: &str) -> UntypeUISettings {
    UntypeUISettings { llm_provider: provider.to_string(), llm_model: model.to_string(), ..settings() }
}

fn settings_with_alternative(provider: &str, model: &str) -> UntypeUISettings {
    UntypeUISettings { alt_llm_provider: provider.to_string(), alt_llm_model: model.to_string(), ..settings() }
}

type Handler = Box<dyn Fn() -> anyhow::Result<String> + Send + Sync>;

struct NoticeMockRefiner {
    handler: Handler,
    calls: Mutex<Vec<String>>,
    disposed: AtomicUsize,
}

impl NoticeMockRefiner {
    fn new(handler: impl Fn() -> anyhow::Result<String> + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self { handler: Box::new(handler), calls: Mutex::default(), disposed: AtomicUsize::new(0) })
    }

    fn ok() -> Arc<Self> {
        Self::new(|| Ok("OK".to_string()))
    }
}

#[async_trait::async_trait]
impl TextRefining for NoticeMockRefiner {
    async fn refine(&self, text: &str) -> anyhow::Result<String> {
        self.calls.lock().unwrap().push(text.to_string());
        (self.handler)()
    }

    fn dispose(&self) {
        self.disposed.fetch_add(1, Ordering::SeqCst);
    }
}

async fn check_primary(settings: &UntypeUISettings, refiner: &Arc<NoticeMockRefiner>) -> LLMConnectionCheckOutcome {
    let refiner = refiner.clone();
    LLMConnectionCheck::run_with(
        settings,
        LLMSlot::Primary,
        &resolver(&AZURE_SHELL),
        &move |_: &LLMConfig| Ok(Some(refiner.clone() as Arc<dyn TextRefining>)),
    )
    .await
}

// MARK: - A wrong LLM setting never stops dictation

#[test]
fn a_correct_setup_resolves_with_no_problem() {
    let (config, problems) = LLMSetup::session_config(&settings(), &resolver(&AZURE_SHELL)).unwrap();
    assert!(problems.is_empty());
    assert!(config.llm.enabled);
}

#[test]
fn an_unsupported_primary_provider_is_left_out_and_dictation_starts() {
    let (config, problems) =
        LLMSetup::session_config(&settings_with_provider("openai", "gpt-5.4"), &resolver(&AZURE_SHELL)).unwrap();
    assert!(!config.llm.enabled);
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].slot, LLMSlot::Primary);
    assert_eq!(problems[0].provider, "openai");
    assert!(problems[0].reason.contains("not implemented"));
}

#[test]
fn a_missing_key_is_left_out_and_named() {
    let (config, problems) = LLMSetup::session_config(
        &settings_with_provider("anthropic", "claude-x"),
        &resolver(&[("SONIOX_API_KEY", "k")]),
    )
    .unwrap();
    assert!(!config.llm.enabled);
    assert_eq!(problems[0].provider, "anthropic");
    assert!(problems[0].reason.contains("ANTHROPIC_API_KEY"));
}

#[test]
fn only_the_broken_alternative_is_left_out() {
    let (config, problems) =
        LLMSetup::session_config(&settings_with_alternative("openai", "gpt-5.4"), &resolver(&AZURE_SHELL)).unwrap();
    assert!(config.llm.enabled);
    assert_eq!(config.alternative_llm, None);
    assert_eq!(problems.iter().map(|problem| problem.slot).collect::<Vec<_>>(), [LLMSlot::Alternative]);
    assert_eq!(problems[0].provider, "openai");
}

#[test]
fn a_problem_that_is_not_the_language_model_is_thrown_as_it_is() {
    let broken = UntypeUISettings { provider: "soniox".to_string(), ..settings() };
    // No speech key at all: no language model setting can be the cause.
    let error = LLMSetup::session_config(&broken, &resolver(&[])).unwrap_err();
    assert!(error.downcast_ref::<UntypeError>().is_some());
}

// MARK: - Check in Settings

#[tokio::test]
async fn check_says_it_works_with_the_model_it_called() {
    let refiner = NoticeMockRefiner::ok();
    let outcome = check_primary(&settings(), &refiner).await;
    let LLMConnectionCheckOutcome::Works { identity, .. } = &outcome else {
        panic!("expected works, got {outcome:?}");
    };
    // The deployment from AZURE_OPENAI_DEPLOYMENT, not the model typed in Settings.
    assert_eq!(*identity, azure());
    assert_eq!(*refiner.calls.lock().unwrap(), ["OK"]);
    assert_eq!(refiner.disposed.load(Ordering::SeqCst), 1);
    assert!(LLMConnectionCheck::summary(&outcome).starts_with("Works · azure-openai/gpt-4.1 · "));
}

#[tokio::test]
async fn check_tells_a_rejected_key_and_what_to_do() {
    let refiner = NoticeMockRefiner::new(|| Err(LLMRefinementError::http(401, "denied").into()));
    let outcome = check_primary(&settings(), &refiner).await;
    assert_eq!(
        outcome,
        LLMConnectionCheckOutcome::Failed {
            identity: azure(),
            cause: LLMFailureCause::KeyRejected { status: Some(401) },
            detail: "LLM HTTP 401: denied".to_string(),
        }
    );
    assert_eq!(LLMConnectionCheck::summary(&outcome), "Azure OpenAI key rejected (HTTP 401)");
    assert_eq!(
        LLMConnectionCheck::advice(&outcome).as_deref(),
        Some("Update AZURE_OPENAI_API_KEY in Permissions & Keys → Edit Keys…, then check again.")
    );
}

#[tokio::test]
async fn check_works_while_the_language_model_is_switched_off() {
    let off = UntypeUISettings { llm_enabled: false, ..settings() };
    let outcome = check_primary(&off, &NoticeMockRefiner::ok()).await;
    assert!(matches!(outcome, LLMConnectionCheckOutcome::Works { .. }), "{outcome:?}");
}

#[tokio::test]
async fn check_of_an_unsupported_provider_says_it_is_not_set_up_correctly() {
    let outcome = LLMConnectionCheck::run(
        &settings_with_provider("openai", "gpt-5.4"),
        LLMSlot::Primary,
        &resolver(&AZURE_SHELL),
    )
    .await;
    let LLMConnectionCheckOutcome::NotSetUp { provider, reason } = &outcome else {
        panic!("expected notSetUp, got {outcome:?}");
    };
    assert_eq!(provider, "openai");
    assert!(reason.contains("not implemented"));
    assert!(LLMConnectionCheck::summary(&outcome).starts_with("openai is not set up correctly: "));
}

#[tokio::test]
async fn check_of_an_empty_alternative_slot_says_no_provider() {
    let outcome = LLMConnectionCheck::run(&settings(), LLMSlot::Alternative, &resolver(&AZURE_SHELL)).await;
    assert_eq!(outcome, LLMConnectionCheckOutcome::NotConfigured);
    assert_eq!(LLMConnectionCheck::advice(&outcome), None);
}

#[tokio::test]
async fn check_of_one_slot_is_not_failed_by_another_slots_mistake() {
    // The alternative is broken; checking the primary must still work.
    let outcome = check_primary(&settings_with_alternative("openai", "x"), &NoticeMockRefiner::ok()).await;
    assert!(matches!(outcome, LLMConnectionCheckOutcome::Works { .. }), "{outcome:?}");
}

#[test]
fn the_deployment_in_use_is_known_without_a_request() {
    let identity = LLMConnectionCheck::identity(&settings(), LLMSlot::Primary, &resolver(&AZURE_SHELL));
    assert_eq!(identity, Ok(Some(azure())));
}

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
