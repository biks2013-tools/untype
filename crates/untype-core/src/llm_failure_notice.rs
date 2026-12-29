//! Port of Sources/UntypeCore/LLMFailureNotice.swift
//!
//! What the user is told when a language model step of a turn does not run
//! (plan-085, FR-94): which model, why, and what to fix. The controller
//! builds an `LLMOperatorFailure`; the UI turns it into a
//! `ProviderAccountAlert` (History row, overlay notice, notification).
//!
//! The types `TranscriptionSessionEvent` carries are always compiled; what
//! needs `LLMRefinementError` or only serves the `llm` group is behind that
//! feature while the port is in progress.

#[cfg(feature = "llm")]
use crate::llm_refiners::{LLMRefinementError, LLMRefinementFailureKind};
use crate::resolved_config::{LLMConfig, LLMProvider, ProviderConfig};

/// The three language-model slots of Settings → Language Models.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LLMSlot {
    Primary,
    /// The Alternative operator's model.
    Alternative,
    /// The second alternative, offered in the Push-to-Act pop-up.
    Alternative2,
}

impl LLMSlot {
    /// Swift `allCases`.
    pub const ALL_CASES: [Self; 3] = [Self::Primary, Self::Alternative, Self::Alternative2];

    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Alternative => "alternative",
            Self::Alternative2 => "alternative2",
        }
    }

    /// Swift `LLMSlot(rawValue:)`.
    pub fn from_raw(raw_value: &str) -> Option<Self> {
        Self::ALL_CASES.into_iter().find(|case| case.as_str() == raw_value)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Primary => "primary language model",
            Self::Alternative => "alternative language model",
            Self::Alternative2 => "second alternative language model",
        }
    }
}

#[cfg(feature = "llm")]
impl LLMProvider {
    /// Providers untype has a client for. The others are accepted by the
    /// configuration but cannot run (`ProviderConfig::Unimplemented`).
    pub const fn is_implemented(self) -> bool {
        match self {
            Self::AzureOpenAI | Self::Google | Self::Anthropic | Self::AzureAnthropic | Self::Deepseek => true,
            Self::OpenAI | Self::AzureAIInference | Self::Ollama | Self::Litellm | Self::OpenAICompat => false,
        }
    }

    /// The providers a Settings picker offers: the implemented ones, plus
    /// `current` when it is set to one that is not (so the picker still
    /// shows what is configured instead of a blank).
    pub fn selectable(current: &str) -> Vec<String> {
        let mut offered: Vec<String> = Self::ALL_CASES
            .into_iter()
            .filter(|provider| provider.is_implemented())
            .map(|provider| provider.as_str().to_string())
            .collect();
        if !current.is_empty() && !offered.iter().any(|name| name == current) {
            offered.push(current.to_string());
        }
        offered
    }

    /// The provider's name in messages.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::AzureOpenAI => "Azure OpenAI",
            Self::OpenAI => "OpenAI",
            Self::Anthropic => "Anthropic",
            Self::AzureAnthropic => "Claude on Azure",
            Self::Google => "Google Gemini",
            Self::Deepseek => "DeepSeek",
            Self::AzureAIInference => "Azure AI Inference",
            Self::Ollama => "Ollama",
            Self::Litellm => "LiteLLM",
            Self::OpenAICompat => "OpenAI-compatible provider",
        }
    }

    /// The setting that holds the provider's API key, for advice.
    pub const fn api_key_name(self) -> Option<&'static str> {
        match self {
            Self::AzureOpenAI => Some("AZURE_OPENAI_API_KEY"),
            Self::Anthropic => Some("ANTHROPIC_API_KEY"),
            Self::AzureAnthropic => Some("ANTHROPIC_FOUNDRY_API_KEY"),
            Self::Google => Some("GOOGLE_API_KEY"),
            Self::Deepseek => Some("DEEPSEEK_API_KEY"),
            Self::OpenAI | Self::AzureAIInference | Self::Ollama | Self::Litellm | Self::OpenAICompat => None,
        }
    }
}

/// Which language model a step used: slot, provider and the model it
/// called (for azure-openai the deployment, which may come from
/// `AZURE_OPENAI_DEPLOYMENT` rather than the model in Settings).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LLMIdentity {
    pub slot: LLMSlot,
    pub provider: LLMProvider,
    pub model: String,
}

impl LLMIdentity {
    pub fn new(slot: LLMSlot, provider: LLMProvider, model: impl Into<String>) -> Self {
        Self { slot, provider, model: model.into() }
    }

    /// Swift `init(config:slot:)`.
    pub fn from_config(config: &LLMConfig, slot: LLMSlot) -> Self {
        let mut model = config.model.clone();
        if let ProviderConfig::AzureOpenAI { deployment, .. } = &config.provider_config
            && !deployment.is_empty()
        {
            model = deployment.clone();
        }
        Self::new(slot, config.provider, model)
    }

    /// "deployment gpt-4.1" on Azure OpenAI, "model gpt-5.4" elsewhere.
    #[cfg(feature = "llm")]
    #[doc(hidden)]
    pub fn model_phrase(&self) -> String {
        if self.provider == LLMProvider::AzureOpenAI {
            format!("deployment {}", self.model)
        } else {
            format!("model {}", self.model)
        }
    }
}

/// The steps of a turn a failure kept from running (a Swift `OptionSet`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LLMOperatorSteps {
    pub raw_value: i64,
}

impl LLMOperatorSteps {
    pub const fn new(raw_value: i64) -> Self {
        Self { raw_value }
    }

    pub const REFINE: Self = Self::new(1);
    pub const TRANSLATE: Self = Self::new(2);
    pub const ASK: Self = Self::new(4);

    /// `OptionSet.contains(_:)`.
    pub const fn contains(self, other: Self) -> bool {
        self.raw_value & other.raw_value == other.raw_value
    }

    /// `OptionSet.formUnion(_:)`.
    pub fn form_union(&mut self, other: Self) {
        self.raw_value |= other.raw_value;
    }

    /// `OptionSet.union(_:)`.
    pub const fn union(self, other: Self) -> Self {
        Self::new(self.raw_value | other.raw_value)
    }

    /// `OptionSet.isEmpty`.
    pub const fn is_empty(self) -> bool {
        self.raw_value == 0
    }
}

/// Why a language model step did not run, in the terms the advice needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LLMFailureCause {
    /// 401 or 403: the API key (or its subscription) is not accepted.
    KeyRejected { status: Option<i64> },
    /// 404: no such model or deployment (or a wrong endpoint).
    ModelNotFound,
    /// 429: rate limit or quota.
    RateLimited,
    /// Another 4xx answer.
    RequestRejected { status: i64 },
    /// A 5xx answer, or a server failure without a status.
    ProviderError { status: Option<i64> },
    Timeout,
    Network,
    /// An answer untype could not read (or an empty one).
    UnexpectedAnswer,
    /// The step is on but there is no language model to run it: switched
    /// off, or not set up correctly (see `LLMSetupProblem`).
    NotConfigured,
    Unknown,
}

impl LLMFailureCause {
    /// Swift `init(_ error:)`.
    #[cfg(feature = "llm")]
    pub fn from_error(error: &anyhow::Error) -> Self {
        let Some(error) = error.downcast_ref::<LLMRefinementError>() else {
            return Self::Unknown;
        };
        if let Some(status) = error.status_code {
            return match status {
                401 | 403 => Self::KeyRejected { status: Some(status) },
                404 => Self::ModelNotFound,
                429 => Self::RateLimited,
                400..500 => Self::RequestRejected { status },
                _ => Self::ProviderError { status: Some(status) },
            };
        }
        match error.kind {
            LLMRefinementFailureKind::Auth => Self::KeyRejected { status: None },
            LLMRefinementFailureKind::Network => Self::Network,
            LLMRefinementFailureKind::Timeout => Self::Timeout,
            LLMRefinementFailureKind::Shape => Self::UnexpectedAnswer,
            LLMRefinementFailureKind::Server => Self::ProviderError { status: None },
        }
    }

    /// The user has to change something before it works again (not a
    /// passing problem): worth a macOS notification.
    #[cfg(feature = "llm")]
    #[doc(hidden)]
    pub const fn needs_fix(self) -> bool {
        match self {
            Self::KeyRejected { .. } | Self::ModelNotFound | Self::NotConfigured => true,
            Self::RateLimited
            | Self::RequestRejected { .. }
            | Self::ProviderError { .. }
            | Self::Timeout
            | Self::Network
            | Self::UnexpectedAnswer
            | Self::Unknown => false,
        }
    }

    pub const fn tag(self) -> &'static str {
        match self {
            Self::KeyRejected { .. } => "key_rejected",
            Self::ModelNotFound => "model_not_found",
            Self::RateLimited => "rate_limited",
            Self::RequestRejected { .. } => "request_rejected",
            Self::ProviderError { .. } => "provider_error",
            Self::Timeout => "timeout",
            Self::Network => "network",
            Self::UnexpectedAnswer => "unexpected_answer",
            Self::NotConfigured => "not_configured",
            Self::Unknown => "unknown",
        }
    }
}

/// A language model step of a turn that did not run. The turn still
/// delivers the text as it stood before that step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LLMOperatorFailure {
    pub steps: LLMOperatorSteps,
    /// Nil when the turn had no language model to name.
    pub llm: Option<LLMIdentity>,
    pub cause: LLMFailureCause,
    /// The error as it was raised, for the event log (it can hold the
    /// provider's answer; never shown in the overlay).
    pub detail: String,
}

impl LLMOperatorFailure {
    pub fn new(steps: LLMOperatorSteps, llm: Option<LLMIdentity>, cause: LLMFailureCause, detail: impl Into<String>) -> Self {
        Self { steps, llm, cause, detail: detail.into() }
    }

    /// Swift `init(steps:llm:error:)`.
    #[cfg(feature = "llm")]
    pub fn from_error(steps: LLMOperatorSteps, llm: Option<LLMIdentity>, error: &anyhow::Error) -> Self {
        Self::new(steps, llm, LLMFailureCause::from_error(error), crate::swift_compat::localized_description(error))
    }

    /// One failure per model and cause: refine and translate failing for
    /// the same reason in one turn are told once ("Not refined or
    /// translated").
    pub fn merged(failures: &[LLMOperatorFailure]) -> Vec<LLMOperatorFailure> {
        let mut merged: Vec<LLMOperatorFailure> = Vec::new();
        for failure in failures {
            if let Some(index) =
                merged.iter().position(|existing| existing.llm == failure.llm && existing.cause == failure.cause)
            {
                merged[index].steps.form_union(failure.steps);
            } else {
                merged.push(failure.clone());
            }
        }
        merged
    }
}

/// A language model left out of the session because it is not set up
/// correctly (an unsupported provider, a missing key or setting): the
/// session runs without it instead of not starting at all.
///
/// `Display` is the `localizedDescription` Swift gives an error that has no
/// text of its own.
#[cfg(feature = "llm")]
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("The operation couldn’t be completed. (UntypeCore.LLMSetupProblem error 1.)")]
pub struct LLMSetupProblem {
    pub slot: LLMSlot,
    /// The provider as set, e.g. "openai".
    pub provider: String,
    /// Why, as the configuration said it.
    pub reason: String,
}

#[cfg(feature = "llm")]
impl LLMSetupProblem {
    pub fn new(slot: LLMSlot, provider: impl Into<String>, reason: impl Into<String>) -> Self {
        Self { slot, provider: provider.into(), reason: reason.into() }
    }
}
