//! Port of Sources/UntypeMac/LLMSetup.swift
//!
//! Both read the Mac app's settings (`UntypeUISettings`), which the iPhone does not have.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use untype_core::llm_failure_notice::{LLMFailureCause, LLMIdentity, LLMSetupProblem, LLMSlot};
use untype_core::llm_refiners::LLMRefinerFactory;
use untype_core::provider_account_alert::ProviderAccountAlert;
use untype_core::resolved_config::{LLMConfig, LLMProvider, ResolvedConfig};
use untype_core::swift_compat;
use untype_core::text_refining::TextRefining;
use untype_core::untype_error::UntypeError;

use crate::untype_ui_settings::UntypeUISettings;

/// Swift `resolve: ([String]) throws -> ResolvedConfig`.
pub type ResolveConfig<'a> = &'a (dyn Fn(&[String]) -> anyhow::Result<ResolvedConfig> + Send + Sync);

/// Swift `makeRefiner: (LLMConfig) throws -> TextRefining?`.
pub type MakeRefiner<'a> =
    &'a (dyn Fn(&LLMConfig) -> anyhow::Result<Option<Arc<dyn TextRefining>>> + Send + Sync);

pub enum LLMSetup {}

impl LLMSetup {
    /// The session configuration of the UI. When a language model is what
    /// keeps the configuration from resolving, or its client from being
    /// made, the session is configured without that model and each model
    /// left out is returned as a problem; a wrong LLM setting never stops
    /// dictation. Any other error is thrown as it is.
    pub fn session_config(
        settings: &UntypeUISettings,
        resolve: ResolveConfig<'_>,
    ) -> anyhow::Result<(ResolvedConfig, Vec<LLMSetupProblem>)> {
        let arguments = settings.session_arguments()?;
        let attempt = |off: &HashSet<LLMSlot>| -> anyhow::Result<ResolvedConfig> {
            let mut arguments = arguments.clone();
            arguments.extend(Self::overrides(off));
            let config = resolve(&arguments)?;
            Self::make_clients(&config, off)?;
            Ok(config)
        };
        let original = match attempt(&HashSet::new()) {
            Ok(config) => return Ok((config, Vec::new())),
            Err(error) => error,
        };
        // Each slot on its own, the others left out: the ones that still
        // fail are the ones to leave out.
        let mut off = HashSet::new();
        let mut problems = Vec::new();
        for slot in LLMSlot::ALL_CASES {
            if let Err(error) = attempt(&others(slot)) {
                off.insert(slot);
                problems.push(LLMSetupProblem::new(slot, Self::provider(slot, settings), Self::message(&error)));
            }
        }
        if off.is_empty() {
            return Err(original);
        }
        match attempt(&off) {
            Ok(config) => Ok((config, problems)),
            Err(_) => Err(original),
        }
    }

    /// Session arguments that leave the slots out (the last value of a
    /// flag wins).
    #[doc(hidden)]
    pub fn overrides(off: &HashSet<LLMSlot>) -> Vec<String> {
        let mut arguments: Vec<&str> = Vec::new();
        if off.contains(&LLMSlot::Primary) {
            arguments.push("--no-refine");
        }
        if off.contains(&LLMSlot::Alternative) {
            arguments.extend(["--alt-llm-provider", "", "--alt-llm-model", ""]);
        }
        if off.contains(&LLMSlot::Alternative2) {
            arguments.extend(["--alt2-llm-provider", "", "--alt2-llm-model", ""]);
        }
        arguments.into_iter().map(str::to_string).collect()
    }

    /// Makes (and drops) the clients a session would make, which is where
    /// an unsupported provider fails. No request is sent.
    #[doc(hidden)]
    pub fn make_clients(config: &ResolvedConfig, off: &HashSet<LLMSlot>) -> anyhow::Result<()> {
        let mut llms: Vec<&LLMConfig> = Vec::new();
        if !off.contains(&LLMSlot::Primary) {
            llms.push(&config.llm);
        }
        if !off.contains(&LLMSlot::Alternative) {
            llms.extend(&config.alternative_llm);
        }
        if !off.contains(&LLMSlot::Alternative2) {
            llms.extend(&config.alternative_llm2);
        }
        for llm in llms {
            if let Some(refiner) = LLMRefinerFactory::make_refiner(llm)? {
                refiner.dispose();
            }
        }
        Ok(())
    }

    #[doc(hidden)]
    pub fn provider(slot: LLMSlot, settings: &UntypeUISettings) -> String {
        let value = match slot {
            LLMSlot::Primary => &settings.llm_provider,
            LLMSlot::Alternative => &settings.alt_llm_provider,
            LLMSlot::Alternative2 => &settings.alt2_llm_provider,
        };
        if value.is_empty() { slot.label().to_string() } else { value.clone() }
    }

    #[doc(hidden)]
    pub fn message(error: &anyhow::Error) -> String {
        match error.downcast_ref::<UntypeError>() {
            Some(error) => error.message.clone(),
            None => swift_compat::localized_description(error),
        }
    }
}

/// `Set(LLMSlot.allCases).subtracting([slot])`.
fn others(slot: LLMSlot) -> HashSet<LLMSlot> {
    LLMSlot::ALL_CASES.into_iter().filter(|other| *other != slot).collect()
}

/// Swift `LLMConnectionCheck.Outcome`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LLMConnectionCheckOutcome {
    Works { identity: LLMIdentity, milliseconds: i64 },
    Failed { identity: LLMIdentity, cause: LLMFailureCause, detail: String },
    /// The configuration does not resolve, or the provider has no client.
    NotSetUp { provider: String, reason: String },
    /// An alternative slot with no provider.
    NotConfigured,
}

/// Settings → Language Models → Check: one short request to a slot's
/// model, to tell whether it works before a turn needs it.
pub enum LLMConnectionCheck {}

impl LLMConnectionCheck {
    /// The model a slot would call, from the settings and the keys
    /// (`AZURE_OPENAI_DEPLOYMENT` included), without sending anything.
    pub fn identity(
        settings: &UntypeUISettings,
        slot: LLMSlot,
        resolve: ResolveConfig<'_>,
    ) -> Result<Option<LLMIdentity>, LLMSetupProblem> {
        let config = Self::llm_config(settings, slot, resolve)?;
        Ok(config.map(|config| LLMIdentity::from_config(&config, slot)))
    }

    /// Swift `run(settings:slot:resolve:)`, with the factory's clients.
    pub async fn run(
        settings: &UntypeUISettings,
        slot: LLMSlot,
        resolve: ResolveConfig<'_>,
    ) -> LLMConnectionCheckOutcome {
        Self::run_with(settings, slot, resolve, &|config| {
            Ok(LLMRefinerFactory::make_refiner(config)?.map(|refiner| refiner as Arc<dyn TextRefining>))
        })
        .await
    }

    /// Swift `run(settings:slot:resolve:makeRefiner:)`.
    pub async fn run_with(
        settings: &UntypeUISettings,
        slot: LLMSlot,
        resolve: ResolveConfig<'_>,
        make_refiner: MakeRefiner<'_>,
    ) -> LLMConnectionCheckOutcome {
        let config = match Self::llm_config(settings, slot, resolve) {
            Ok(Some(config)) => config,
            Ok(None) => return LLMConnectionCheckOutcome::NotConfigured,
            Err(problem) => {
                return LLMConnectionCheckOutcome::NotSetUp { provider: problem.provider, reason: problem.reason };
            }
        };
        let identity = LLMIdentity::from_config(&config, slot);
        let refiner = match make_refiner(&config) {
            Ok(Some(refiner)) => DisposeOnDrop(refiner),
            Ok(None) => return LLMConnectionCheckOutcome::NotConfigured,
            Err(error) => {
                return LLMConnectionCheckOutcome::NotSetUp {
                    provider: config.provider.as_str().to_string(),
                    reason: LLMSetup::message(&error),
                };
            }
        };
        let started = Instant::now();
        match refiner.0.refine("OK").await {
            Ok(_) => {
                LLMConnectionCheckOutcome::Works { identity, milliseconds: started.elapsed().as_millis() as i64 }
            }
            Err(error) => LLMConnectionCheckOutcome::Failed {
                identity,
                cause: LLMFailureCause::from_error(&error),
                detail: swift_compat::localized_description(&error),
            },
        }
    }

    /// The slot's configuration; the primary model is checked even while
    /// "Use a language model" is off. nil: an alternative slot with no
    /// provider.
    #[doc(hidden)]
    pub fn llm_config(
        settings: &UntypeUISettings,
        slot: LLMSlot,
        resolve: ResolveConfig<'_>,
    ) -> Result<Option<LLMConfig>, LLMSetupProblem> {
        let resolved = (|| -> anyhow::Result<Option<LLMConfig>> {
            let mut arguments = settings.session_arguments()?;
            // Only this slot: another slot's mistake must not fail the check.
            arguments.extend(LLMSetup::overrides(&others(slot)));
            if slot == LLMSlot::Primary {
                arguments.push("--refine".to_string());
            }
            let config = resolve(&arguments)?;
            Ok(match slot {
                LLMSlot::Primary => Some(config.llm),
                LLMSlot::Alternative => config.alternative_llm,
                LLMSlot::Alternative2 => config.alternative_llm2,
            })
        })();
        resolved.map_err(|error| {
            LLMSetupProblem::new(slot, LLMSetup::provider(slot, settings), LLMSetup::message(&error))
        })
    }

    /// The result in a few words, for the row next to the Check button.
    pub fn summary(outcome: &LLMConnectionCheckOutcome) -> String {
        match outcome {
            LLMConnectionCheckOutcome::Works { identity, milliseconds } => format!(
                "Works · {}/{} · {:.1} s",
                identity.provider.as_str(),
                identity.model,
                *milliseconds as f64 / 1000.0
            ),
            LLMConnectionCheckOutcome::Failed { identity, cause, .. } => {
                ProviderAccountAlert::cause_phrase(*cause, Some(identity))
            }
            LLMConnectionCheckOutcome::NotSetUp { provider, reason } => {
                format!("{provider} is not set up correctly: {reason}")
            }
            LLMConnectionCheckOutcome::NotConfigured => "No provider set".to_string(),
        }
    }

    /// What to do about a result that is not "works", for the line under
    /// it; nil when there is nothing to do.
    pub fn advice(outcome: &LLMConnectionCheckOutcome) -> Option<String> {
        let (identity, cause, detail) = match outcome {
            LLMConnectionCheckOutcome::Works { .. } | LLMConnectionCheckOutcome::NotConfigured => return None,
            LLMConnectionCheckOutcome::NotSetUp { reason, .. } => return Some(reason.clone()),
            LLMConnectionCheckOutcome::Failed { identity, cause, detail } => (identity, cause, detail),
        };
        Some(match cause {
            LLMFailureCause::KeyRejected { .. } => format!(
                "Update {} in Permissions & Keys → Edit Keys…, then check again.",
                identity.provider.api_key_name().unwrap_or("the API key")
            ),
            LLMFailureCause::ModelNotFound if identity.provider == LLMProvider::AzureOpenAI => {
                "Check the deployment name (AZURE_OPENAI_DEPLOYMENT, or the model above) and AZURE_OPENAI_ENDPOINT."
                    .to_string()
            }
            LLMFailureCause::ModelNotFound => "Check the model name above.".to_string(),
            LLMFailureCause::RateLimited => "Try again in a moment, or check the account's quota.".to_string(),
            LLMFailureCause::Network => "Check the internet connection.".to_string(),
            LLMFailureCause::Timeout => "Try again; the provider may be busy.".to_string(),
            LLMFailureCause::RequestRejected { .. }
            | LLMFailureCause::ProviderError { .. }
            | LLMFailureCause::UnexpectedAnswer
            | LLMFailureCause::NotConfigured
            | LLMFailureCause::Unknown => detail.clone(),
        })
    }
}

/// Swift `defer { refiner.dispose() }`.
struct DisposeOnDrop(Arc<dyn TextRefining>);

impl Drop for DisposeOnDrop {
    fn drop(&mut self) {
        self.0.dispose();
    }
}
