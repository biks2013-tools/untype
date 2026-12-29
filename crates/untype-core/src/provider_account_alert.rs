//! Port of Sources/UntypeCore/ProviderAccountAlert.swift

use std::collections::HashMap;

use crate::exit_code::ExitCode;
use crate::llm_failure_notice::{
    LLMFailureCause, LLMIdentity, LLMOperatorFailure, LLMOperatorSteps, LLMSetupProblem, LLMSlot,
};
use crate::resolved_config::LLMProvider;
use crate::swift_compat;
use crate::untype_error::UntypeError;

/// What to tell the user when the speech provider refuses to work until they
/// act (empty balance, rejected key, missing configuration). Shown as a macOS
/// notification, a notice on the overlay and a row in History, so
/// the user learns it even with the untype window closed. Pure, so the text
/// and the rules are testable apart from the UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderAccountAlert {
    pub title: String,
    pub body: String,
    /// The few words the push-to-talk overlay has room for (two lines).
    pub short: String,
    /// Groups repeats of the same problem, for `AlertThrottle`.
    pub key: String,
    /// A second, smaller line on the overlay under `short`.
    pub detail: Option<String>,
    /// Also a macOS notification (throttled). Off for passing problems
    /// (a timeout, a rate limit), which the overlay and History tell.
    pub notifies: bool,
}

impl ProviderAccountAlert {
    /// The Swift memberwise initializer with `detail` (nil) and `notifies`
    /// (true) at their defaults.
    pub fn new(
        title: impl Into<String>,
        body: impl Into<String>,
        short: impl Into<String>,
        key: impl Into<String>,
    ) -> Self {
        Self {
            title: title.into(),
            body: body.into(),
            short: short.into(),
            key: key.into(),
            detail: None,
            notifies: true,
        }
    }

    /// Swift `make(for: Error)`. None for failures that clear up on their
    /// own (network, protocol): those keep the silent re-warm with backoff.
    pub fn make_for_error(failure: &anyhow::Error) -> Option<Self> {
        let error = failure.downcast_ref::<UntypeError>()?;
        let provider = provider_name(&error.code);
        match error.exit_code {
            ExitCode::ProviderAuth if swift_compat::has_suffix(&error.code, "_billing") => Some(billing(provider)),
            ExitCode::ProviderAuth => Some(Self::new(
                "untype can't transcribe",
                format!(
                    "{provider} rejected the API key. Update it in Settings → Permissions & Keys, then press the hotkey again."
                ),
                format!("{provider} API key rejected"),
                error.code.clone(),
            )),
            ExitCode::Configuration => Some(Self::new(
                "untype can't transcribe",
                format!("{} Fix it in Settings, then press the hotkey again.", error.message),
                "Setup needed in Settings",
                error.code.clone(),
            )),
            _ => None,
        }
    }

    /// Swift `make(forMeetingFailure:)`. Meeting streams report Soniox errors
    /// as plain text; only a billing failure is recognised there.
    ///
    /// PORT-NOTE: behind `stt` as well while the port is in progress, because
    /// `isSonioxBillingMessage` lives in SonioxTranscriber.swift. Its caller,
    /// the meeting group, has both features.
    #[cfg(feature = "stt")]
    pub fn make_for_meeting_failure(message: &str) -> Option<Self> {
        if !crate::soniox_transcriber::is_soniox_billing_message(message) {
            return None;
        }
        Some(Self::new(
            "Meeting recording stopped",
            "Your Soniox balance is used up, so nothing could be transcribed. Add funds at console.soniox.com or switch provider in Settings.",
            "Soniox balance used up",
            "soniox_billing_meeting",
        ))
    }
}

fn billing(provider: &str) -> ProviderAccountAlert {
    ProviderAccountAlert::new(
        "untype can't transcribe",
        if provider == "Soniox" {
            "Your Soniox balance is used up. Add funds at console.soniox.com or switch provider in Settings, then press the hotkey again.".to_string()
        } else {
            format!(
                "Your {provider} balance is used up. Add funds or switch provider in Settings, then press the hotkey again."
            )
        },
        format!("{provider} balance used up"),
        format!("{}_billing", provider.to_lowercase()),
    )
}

fn provider_name(code: &str) -> &'static str {
    if swift_compat::has_prefix(code, "soniox") {
        return "Soniox";
    }
    if swift_compat::has_prefix(code, "elevenlabs") {
        return "ElevenLabs";
    }
    if swift_compat::has_prefix(code, "google") {
        return "Google";
    }
    "The speech provider"
}

// MARK: - Language model steps (plan-085, FR-94)

impl ProviderAccountAlert {
    /// Swift `make(for: LLMOperatorFailure, setupProblem:)`. A language model
    /// step of a turn that did not run: the turn delivered the text as it
    /// stood before that step; this says so, why, and what to fix.
    /// `setup_problem`: the model was left out of the session because it is
    /// not set up correctly.
    pub fn make_for_operator_failure(failure: &LLMOperatorFailure, setup_problem: Option<&LLMSetupProblem>) -> Self {
        let steps = failure.steps;
        let llm = failure.llm.as_ref();
        let provider = llm.map_or("The language model", |llm| llm.provider.display_name());
        let delivered = format!("so the text was delivered as spoken, {}", without(steps));
        let key_provider = llm.map_or("llm", |llm| llm.provider.as_str());
        let mut detail = Self::cause_phrase(failure.cause, llm);
        let body = match failure.cause {
            LLMFailureCause::KeyRejected { status } => {
                let key_name = llm.and_then(|llm| llm.provider.api_key_name()).unwrap_or("the API key");
                format!(
                    "{provider} rejected the API key{}, {delivered}. Update {key_name} in Settings → Permissions & Keys → Edit Keys…, then press Check in Settings → Language Models.",
                    status_phrase(status)
                )
            }
            LLMFailureCause::ModelNotFound => match llm {
                Some(llm) if llm.provider == LLMProvider::AzureOpenAI => format!(
                    "{provider} has no deployment named {} (HTTP 404), {delivered}. Check the deployment name (AZURE_OPENAI_DEPLOYMENT, or the model in Settings → Language Models) and AZURE_OPENAI_ENDPOINT.",
                    llm.model
                ),
                Some(llm) => format!(
                    "{provider} has no model named {} (HTTP 404), {delivered}. Fix the model in Settings → Language Models.",
                    llm.model
                ),
                None => format!(
                    "The language model was not found (HTTP 404), {delivered}. Fix the model in Settings → Language Models."
                ),
            },
            LLMFailureCause::RateLimited => format!(
                "{provider} refused the request: a rate limit or the account's quota was reached (HTTP 429), {delivered}. Try again in a moment, or check the account's quota."
            ),
            LLMFailureCause::RequestRejected { status } => format!(
                "{provider} refused the request (HTTP {status}), {delivered}. The provider's answer is in the event log."
            ),
            LLMFailureCause::ProviderError { status } => format!(
                "{provider} answered with an error{}, {delivered}. Try again; if it keeps failing, the provider's answer is in the event log.",
                status_phrase(status)
            ),
            LLMFailureCause::Timeout => format!("{provider} did not answer in time, {delivered}."),
            LLMFailureCause::Network => {
                format!("{provider} could not be reached, {delivered}. Check the internet connection.")
            }
            LLMFailureCause::UnexpectedAnswer => {
                format!("{provider} answered in a form untype could not read, {delivered}.")
            }
            LLMFailureCause::NotConfigured => {
                if let Some(problem) = setup_problem {
                    detail = format!("{} is not set up correctly", problem.provider);
                    format!(
                        "{} is not set up correctly ({}), {delivered}. Fix it in Settings → Language Models.",
                        problem.provider, problem.reason
                    )
                } else {
                    detail = "Language model is off".to_string();
                    format!(
                        "{} is on but the language model is off (Settings → Language Models → Use a language model), {delivered}.",
                        step_names(steps)
                    )
                }
            }
            LLMFailureCause::Unknown => format!("{provider} failed ({}), {delivered}.", failure.detail),
        };
        let left_out = setup_problem.filter(|_| failure.cause == LLMFailureCause::NotConfigured);
        let notifies = if failure.cause == LLMFailureCause::NotConfigured {
            setup_problem.is_some()
        } else {
            failure.cause.needs_fix()
        };
        let key = match left_out {
            Some(problem) => setup_key(problem),
            None => format!("llm_{}_{key_provider}", failure.cause.tag()),
        };
        Self {
            title: title(steps).to_string(),
            body,
            short: headline(steps).to_string(),
            key,
            detail: Some(detail),
            notifies,
        }
    }

    /// Swift `make(forSetupProblem:)`. A language model left out of the
    /// session: what no longer runs and how to bring it back. Told when the
    /// session starts with it left out.
    pub fn make_for_setup_problem(problem: &LLMSetupProblem) -> Self {
        let off = match problem.slot {
            LLMSlot::Primary => "Refine, translate and Ask are off",
            LLMSlot::Alternative => "The Alternative operator is off",
            LLMSlot::Alternative2 => "The second alternative is off",
        };
        let provider = &problem.provider;
        Self {
            title: format!("untype: {provider} is not set up correctly"),
            body: format!(
                "{provider} (the {}) is not set up correctly: {} {off} until it is fixed in Settings → Language Models; dictation works as usual.",
                problem.slot.label(),
                problem.reason
            ),
            short: format!("{provider} is not set up correctly"),
            key: setup_key(problem),
            detail: Some(off.to_string()),
            notifies: true,
        }
    }

    /// The cause in a few words: the overlay's second line and the result
    /// of Check in Settings.
    pub fn cause_phrase(cause: LLMFailureCause, llm: Option<&LLMIdentity>) -> String {
        let provider = llm.map_or("Language model", |llm| llm.provider.display_name());
        match cause {
            LLMFailureCause::KeyRejected { status } => format!("{provider} key rejected{}", status_phrase(status)),
            LLMFailureCause::ModelNotFound => match llm {
                Some(llm) => format!("{provider} {} not found", llm.model_phrase()),
                None => "Model not found".to_string(),
            },
            LLMFailureCause::RateLimited => format!("{provider} rate limit or quota reached"),
            LLMFailureCause::RequestRejected { status } => format!("{provider} refused the request (HTTP {status})"),
            LLMFailureCause::ProviderError { status } => format!("{provider} error{}", status_phrase(status)),
            LLMFailureCause::Timeout => format!("{provider} did not answer in time"),
            LLMFailureCause::Network => format!("No connection to {provider}"),
            LLMFailureCause::UnexpectedAnswer => format!("Unexpected answer from {provider}"),
            LLMFailureCause::NotConfigured => "Language model is off".to_string(),
            LLMFailureCause::Unknown => format!("{provider} failed"),
        }
    }
}

fn setup_key(problem: &LLMSetupProblem) -> String {
    format!("llm_setup_{}_{}", problem.slot.as_str(), problem.provider)
}

fn status_phrase(status: Option<i64>) -> String {
    status.map(|status| format!(" (HTTP {status})")).unwrap_or_default()
}

fn headline(steps: LLMOperatorSteps) -> &'static str {
    if steps.contains(LLMOperatorSteps::ASK) {
        return "No answer";
    }
    if steps.contains(LLMOperatorSteps::REFINE) && steps.contains(LLMOperatorSteps::TRANSLATE) {
        return "Not refined or translated";
    }
    if steps.contains(LLMOperatorSteps::TRANSLATE) { "Not translated" } else { "Not refined" }
}

fn title(steps: LLMOperatorSteps) -> &'static str {
    if steps.contains(LLMOperatorSteps::ASK) {
        return "untype got no answer";
    }
    if steps.contains(LLMOperatorSteps::REFINE) && steps.contains(LLMOperatorSteps::TRANSLATE) {
        return "untype could not refine or translate";
    }
    if steps.contains(LLMOperatorSteps::TRANSLATE) { "untype could not translate" } else { "untype could not refine" }
}

fn without(steps: LLMOperatorSteps) -> &'static str {
    if steps.contains(LLMOperatorSteps::ASK) {
        return "without an answer";
    }
    if steps.contains(LLMOperatorSteps::REFINE) && steps.contains(LLMOperatorSteps::TRANSLATE) {
        return "without refinement or translation";
    }
    if steps.contains(LLMOperatorSteps::TRANSLATE) { "without translation" } else { "without refinement" }
}

fn step_names(steps: LLMOperatorSteps) -> String {
    let mut names: Vec<&str> = Vec::new();
    if steps.contains(LLMOperatorSteps::ASK) {
        names.push("Ask");
    }
    if steps.contains(LLMOperatorSteps::REFINE) {
        names.push("Refine");
    }
    if steps.contains(LLMOperatorSteps::TRANSLATE) {
        names.push("Translate");
    }
    if names.is_empty() { "A language model step".to_string() } else { names.join(" and ") }
}

/// At most one alert per key in `interval`, so a user pressing the hotkey
/// several times in a row is told once, not once per press.
#[derive(Clone, Debug)]
pub struct AlertThrottle {
    /// Seconds.
    pub interval: f64,
    last_shown: HashMap<String, jiff::Timestamp>,
}

impl Default for AlertThrottle {
    /// Swift `AlertThrottle()`: 30 seconds.
    fn default() -> Self {
        Self::new(30.0)
    }
}

impl AlertThrottle {
    pub fn new(interval: f64) -> Self {
        Self { interval, last_shown: HashMap::new() }
    }

    /// Swift `shouldShow(_:)` with `now` at its default, the current time.
    pub fn should_show(&mut self, key: &str) -> bool {
        self.should_show_at(key, jiff::Timestamp::now())
    }

    /// Swift `shouldShow(_:now:)`.
    pub fn should_show_at(&mut self, key: &str, now: jiff::Timestamp) -> bool {
        if let Some(last) = self.last_shown.get(key)
            && now.duration_since(*last).as_secs_f64() < self.interval
        {
            return false;
        }
        self.last_shown.insert(key.to_string(), now);
        true
    }
}
