//! Port of Sources/UntypeMac/SelectionHotkey.swift

use serde::Serialize;
use untype_core::resolved_config::{OperatorState, TranslationPolicy};
use untype_core::swift_compat::{self, DecodingError, decode_optional, decode_required};

use crate::untype_turn_context::{SelectionRole, UntypeTurnContext, WindowScreenshot};
use crate::untype_ui_settings::UntypeUISettings;

/// Push-to-Act (the selection hotkey): the text selected in the active app is
/// processed by the refine/translate/Ask operators chosen in the Push-to-Act
/// pop-up and the result replaces it. No recording, no STT.
pub enum SelectionHotkeyPlan {}

impl SelectionHotkeyPlan {
    /// The operators of a run: the active ones, with the selection as
    /// material (Selection on) and focused-input delivery on, so the result
    /// replaces the selection. nil when none of refine, translate or Ask is
    /// on (there would be nothing to do).
    pub fn operators(settings: &UntypeUISettings) -> Option<OperatorState> {
        PushToActChoice::new(settings, true, false).operators()
    }

    /// The turn context of a run: the selection as material, and the
    /// window's screenshot when the Screenshot operator is on.
    pub fn turn_context(selected_text: &str, screenshot: Option<WindowScreenshot>) -> UntypeTurnContext {
        UntypeTurnContext::with(Some(selected_text.to_string()), SelectionRole::Material, screenshot, None)
    }
}

/// The model of one Push-to-Act run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PushToActModel {
    Primary,
    /// The alternative LLM (`UNTYPE_ALT_LLM_*`), the one the Alternative operator uses.
    Alternative,
    /// The second alternative LLM (`UNTYPE_ALT2_LLM_*`).
    Alternative2,
}

impl PushToActModel {
    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Alternative => "alternative",
            Self::Alternative2 => "alternative2",
        }
    }

    /// Swift `PushToActModel(rawValue:)`.
    pub fn from_raw(raw_value: &str) -> Option<Self> {
        [Self::Primary, Self::Alternative, Self::Alternative2].into_iter().find(|case| case.as_str() == raw_value)
    }
}

/// Push-to-Act's own remembered choices, separate from the push-to-talk /
/// push-to-listen operators: saved on every Push-to-Act run and restored
/// the next time the pop-up opens. Stored as `pushToAct` in ui-state.json.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PushToActPreferences {
    pub refine: bool,
    pub translate: bool,
    pub ask: bool,
    pub followup: bool,
    pub clipboard: bool,
    /// Send a screenshot of the app's window (absent in choices saved
    /// before build 39: off).
    pub screenshot: bool,
    /// `PushToActModel` raw value; an unknown or no-longer-configured model
    /// opens as the primary.
    pub model: String,
    /// `TranslationPolicy` raw value.
    pub translation_policy: String,
}

untype_core::swift_decodable!(PushToActPreferences {
    refine: decode_required = "refine",
    translate: decode_required = "translate",
    ask: decode_required = "ask",
    followup: decode_required = "followup",
    clipboard: decode_required = "clipboard",
    screenshot: decode_optional_flag = "screenshot",
    model: decode_required = "model",
    translation_policy: decode_required = "translationPolicy",
});

/// `decodeIfPresent(Bool.self, forKey: key) ?? false`.
fn decode_optional_flag(
    container: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Result<bool, DecodingError> {
    Ok(decode_optional(container, key)?.unwrap_or(false))
}

/// What one Push-to-Act run does, edited in the pop-up. It starts from the
/// remembered Push-to-Act choices (`settings.pushToAct`); before the first
/// run, from the push-to-talk operators. The launcher saves it back on Run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushToActChoice {
    pub refine: bool,
    pub translate: bool,
    pub ask: bool,
    pub followup: bool,
    pub clipboard: bool,
    /// Send a screenshot of the app's window with the request.
    pub screenshot: bool,
    /// The LLM that runs the action; only a configured one can be picked.
    model: PushToActModel,
    pub translation_policy: TranslationPolicy,
    /// Whether the alternative LLMs are configured.
    alternative_available: bool,
    alternative2_available: bool,
}

impl PushToActChoice {
    /// Swift's `alternative2Available` defaults to false.
    pub fn new(settings: &UntypeUISettings, alternative_available: bool, alternative2_available: bool) -> Self {
        if let Some(saved) = &settings.push_to_act {
            let mut choice = Self {
                refine: saved.refine,
                translate: saved.translate,
                ask: saved.ask,
                followup: saved.followup,
                clipboard: saved.clipboard,
                screenshot: saved.screenshot,
                model: PushToActModel::Primary,
                translation_policy: TranslationPolicy::from_raw(&saved.translation_policy)
                    .unwrap_or(TranslationPolicy::Opposite),
                alternative_available,
                alternative2_available,
            };
            if let Some(saved_model) = PushToActModel::from_raw(&saved.model) {
                choice.select(saved_model);
            }
            return choice;
        }
        Self {
            refine: settings.refine,
            translate: settings.translate,
            ask: settings.ask,
            followup: settings.followup,
            clipboard: settings.clipboard,
            screenshot: settings.screenshot,
            // The Alternative operator's setting picks the first alternative LLM.
            model: if alternative_available && settings.alternative {
                PushToActModel::Alternative
            } else {
                PushToActModel::Primary
            },
            translation_policy: TranslationPolicy::from_raw(&settings.translation_policy)
                .unwrap_or(TranslationPolicy::Opposite),
            alternative_available,
            alternative2_available,
        }
    }

    pub fn model(&self) -> PushToActModel {
        self.model
    }

    pub fn alternative_available(&self) -> bool {
        self.alternative_available
    }

    pub fn alternative2_available(&self) -> bool {
        self.alternative2_available
    }

    /// The choices to remember for the next Push-to-Act run.
    pub fn preferences(&self) -> PushToActPreferences {
        PushToActPreferences {
            refine: self.refine,
            translate: self.translate,
            ask: self.ask,
            followup: self.followup,
            clipboard: self.clipboard,
            screenshot: self.screenshot,
            model: self.model.as_str().to_string(),
            translation_policy: self.translation_policy.as_str().to_string(),
        }
    }

    /// true: an alternative LLM runs the action.
    pub fn alternative(&self) -> bool {
        self.model != PushToActModel::Primary
    }

    /// The models that can be picked, in pop-up order.
    pub fn available_models(&self) -> Vec<PushToActModel> {
        let mut models = vec![PushToActModel::Primary];
        if self.alternative_available {
            models.push(PushToActModel::Alternative);
        }
        if self.alternative2_available {
            models.push(PushToActModel::Alternative2);
        }
        models
    }

    /// Picks `model`; false (unchanged) when it is not configured.
    pub fn select(&mut self, model: PushToActModel) -> bool {
        if !self.available_models().contains(&model) {
            return false;
        }
        self.model = model;
        true
    }

    /// Whether the run has something to do (refine, translate or Ask on).
    pub fn can_run(&self) -> bool {
        self.refine || self.translate || self.ask
    }

    /// The operators of the run; nil when `can_run` is false.
    pub fn operators(&self) -> Option<OperatorState> {
        if !self.can_run() {
            return None;
        }
        Some(OperatorState {
            refine: self.refine,
            translate: self.translate,
            clipboard: self.clipboard,
            input: true,
            ask: self.ask,
            followup: self.followup,
            selection: true,
            alternative: self.alternative(),
            screenshot: self.screenshot,
            window_text: false,
        })
    }

    /// Single-key toggles of the pop-up: r, t, a, f, c, w, and l (next model:
    /// primary → alternative → alternative 2 → primary, configured ones only).
    /// Returns false for any other key. `key` is one Swift `Character`.
    pub fn toggle(&mut self, key: &str) -> bool {
        let flag = match swift_compat::lowercased(key).as_str() {
            "r" => &mut self.refine,
            "t" => &mut self.translate,
            "a" => &mut self.ask,
            "f" => &mut self.followup,
            "c" => &mut self.clipboard,
            "w" => &mut self.screenshot,
            "l" => {
                let models = self.available_models();
                let Some(index) = models.iter().position(|model| *model == self.model).filter(|_| models.len() > 1)
                else {
                    return false;
                };
                self.model = models[(index + 1) % models.len()];
                return true;
            }
            _ => return false,
        };
        *flag = !*flag;
        true
    }

    /// Picks the translation direction. Picking a language means "translate
    /// to it", so Translate is turned on too (otherwise the choice would
    /// silently do nothing).
    pub fn select_translation(&mut self, policy: TranslationPolicy) {
        self.translation_policy = policy;
        self.translate = true;
    }

    /// Next translation direction (opposite → to English → to Greek → …);
    /// turns Translate on like `select_translation`.
    pub fn cycle_translation_policy(&mut self) {
        let all = TranslationPolicy::ALL_CASES;
        let index = all.iter().position(|policy| *policy == self.translation_policy).unwrap_or(0);
        self.select_translation(all[(index + 1) % all.len()]);
    }
}
