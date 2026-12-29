//! Settings → Language Models (Swift lines 1211–1282).

use untype_core::llm_failure_notice::LLMSlot;
use untype_core::resolved_config::LLMProvider;

use super::{UntypeUIModel, dispatch_to, resolve_config};
use crate::llm_setup::{LLMConnectionCheck, LLMConnectionCheckOutcome};
use crate::untype_ui_settings::UntypeUISettings;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguageModelCheck {
    /// The provider and model the check was for.
    pub settings_key: String,
    /// nil while the request is out.
    pub outcome: Option<LLMConnectionCheckOutcome>,
}

fn language_model_settings_key(settings: &UntypeUISettings, slot: LLMSlot) -> String {
    match slot {
        LLMSlot::Primary => format!("{}|{}", settings.llm_provider, settings.llm_model),
        LLMSlot::Alternative => format!("{}|{}", settings.alt_llm_provider, settings.alt_llm_model),
        LLMSlot::Alternative2 => format!("{}|{}", settings.alt2_llm_provider, settings.alt2_llm_model),
    }
}

impl UntypeUIModel {
    /// The slot's last Check, unless the provider or model changed since.
    pub fn language_model_check(&self, slot: LLMSlot) -> Option<LanguageModelCheck> {
        self.read(|state| {
            let check = state.language_model_checks.get(&slot)?;
            (check.settings_key == language_model_settings_key(&state.settings, slot)).then(|| check.clone())
        })
    }

    /// Sends one short request to the slot's model and keeps the result
    /// for Settings. Only the outcome reaches the event log, never a key.
    pub fn check_language_model(&self, slot: LLMSlot) {
        let current_settings = self.settings();
        let key = language_model_settings_key(&current_settings, slot);
        let running = self.read(|state| {
            state
                .language_model_checks
                .get(&slot)
                .is_some_and(|running| running.settings_key == key && running.outcome.is_none())
        });
        if running {
            return;
        }
        self.publish(|state| {
            state
                .language_model_checks
                .insert(slot, LanguageModelCheck { settings_key: key.clone(), outcome: None });
        });
        let (main, model_box) = (self.main.clone(), self.model_box());
        let check = self.system.check_language_model(current_settings, slot);
        self.main.detached(async move {
            let outcome = check.await;
            dispatch_to(&main, &model_box, move |model| {
                let is_current = model.read(|state| {
                    state.language_model_checks.get(&slot).is_some_and(|check| check.settings_key == key)
                });
                if !is_current {
                    return;
                }
                model.publish(|state| {
                    state
                        .language_model_checks
                        .insert(slot, LanguageModelCheck { settings_key: key, outcome: Some(outcome.clone()) });
                });
                model.append_event(&format!(
                    "diagnostic.info: [untype] language model check ({}): {}",
                    slot.as_str(),
                    LLMConnectionCheck::summary(&outcome)
                ));
                if let LLMConnectionCheckOutcome::Failed { detail, .. } = &outcome {
                    model.append_event(&format!(
                        "diagnostic.info: [untype] language model check ({}) answer: {detail}",
                        slot.as_str()
                    ));
                }
            });
        });
    }

    /// Works out, without a request, whether the primary model calls a
    /// deployment other than the model in Settings.
    pub fn refresh_primary_deployment_note(&self) {
        let current_settings = self.settings();
        let (main, model_box) = (self.main.clone(), self.model_box());
        self.main.detached(async move {
            let mut note = None;
            if current_settings.llm_provider == LLMProvider::AzureOpenAI.as_str()
                && let Ok(Some(identity)) =
                    LLMConnectionCheck::identity(&current_settings, LLMSlot::Primary, &resolve_config)
                && identity.model != current_settings.llm_model
            {
                note = Some(format!("{} (from AZURE_OPENAI_DEPLOYMENT)", identity.model));
            }
            dispatch_to(&main, &model_box, move |model| {
                model.publish(|state| state.primary_deployment_note = note);
            });
        });
    }
}
