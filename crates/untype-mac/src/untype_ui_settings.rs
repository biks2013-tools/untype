//! Port of Sources/UntypeMac/UntypeUISettings.swift

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use objc2_foundation::NSString;
use serde::Serialize;
use untype_core::config_resolver::ConfigResolver;
use untype_core::env_chain::{EnvChain, EnvSource};
use untype_core::meeting_transcript::MeetingTranscriptLanguage;
use untype_core::protocol_settings_store::{
    ProtocolSettingsStoreOptions, apply_persisted_protocol_settings, load_persisted_protocol_settings,
};
use untype_core::protocol_state_machine::OperatorKey;
use untype_core::resolved_config::{InteractionMode, LLMProvider, STTProvider, TranslationPolicy};
use untype_core::soniox_balance::BalanceAlertPreferences;
use untype_core::swift_compat::{self, DecodingError, JSONDecodable as _, decode_optional, decode_required};
use untype_core::swift_json;
use untype_core::transcription_session_types::AudioActivitySnapshot;
use untype_core::untype_error::UntypeError;
use untype_core::untype_home::untype_home_directory;
use untype_core::voice_filter::VoiceFilterPreferences;

use crate::turn_shortcuts::{TurnShortcut, TurnShortcutChoices};
use crate::hands_free_punctuation::HandsFreePreferences;
use crate::mac_os_permission_status::UntypePermissionStatus;
use crate::meeting_audio::{MeetingAudioLayout, MeetingAudioSettings, MeetingAudioSources};
use crate::selection_hotkey::PushToActPreferences;
use crate::untype_turn_context::SelectionRole;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UntypeUISettings {
    pub provider: String,
    pub model: String,
    pub languages: Vec<String>,
    pub sample_rate: i64,
    pub endpoint_detection: bool,
    pub quick_close: bool,
    pub protocol_mode: String,
    pub refine: bool,
    pub translate: bool,
    pub clipboard: bool,
    pub focused_input: bool,
    /// Ask operator: the dictated text is a request to the LLM, whose answer
    /// replaces it.
    pub ask: bool,
    /// Follow-up operator: Ask also sends the conversation so far.
    pub followup: bool,
    /// Selection operator: include the text selected in the active app.
    pub selection: bool,
    /// Alternative operator: refine, translate and Ask use the alternative LLM.
    pub alternative: bool,
    /// Screenshot operator: a screenshot of the active app's window goes with
    /// the request and is copied to the clipboard.
    pub screenshot: bool,
    /// Window text operator: the text of the active app's window goes with
    /// the request as reference.
    pub window_text: bool,
    /// `material` or `context` (see `SelectionRole`).
    pub selection_role: String,
    /// Operators (by `OperatorKey` raw value) that switch off again after
    /// each push-to-talk turn; the others stay as set until changed.
    pub per_turn_operators: Vec<String>,
    pub translation_policy: String,
    pub llm_enabled: bool,
    pub llm_provider: String,
    pub llm_model: String,
    pub llm_streaming: bool,
    /// Spoken commands (`command …`, `command send`, `command cancel`,
    /// `literal phrase`, the guard phrase). Off: everything spoken is text.
    pub voice_commands: bool,
    /// The alternative LLMs (empty: not configured in the UI). The
    /// Alternative operator (L) uses the first; Push-to-Act can pick either.
    pub alt_llm_provider: String,
    pub alt_llm_model: String,
    pub alt2_llm_provider: String,
    pub alt2_llm_model: String,
    pub api_key_name: String,
    pub api_key_status: String,
    pub expiry_status: String,
    pub storage_status: String,
    pub input_status: String,
    pub microphone_status: String,
    pub accessibility_status: String,
    pub hotkey_enabled: bool,
    pub hotkey: String,
    /// Selection hotkey: processes the text selected in the active app with
    /// the active refine/translate/Ask operators and replaces it (no
    /// recording). Independent of push-to-talk.
    pub selection_hotkey_enabled: bool,
    pub selection_hotkey: String,
    /// Not in the Swift app (the user's wish of 2026-12-27): push-to-talk with Ask switched on for that
    /// turn alone. `None`: off, and nothing about it is written in the file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask_hotkey: Option<String>,
    /// Not in the Swift app: the shortcuts after a tap of the hotkey that are not the usual ones. `None`: all are, and
    /// nothing about them is written in the file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn_shortcuts: Option<TurnShortcutChoices>,
    /// Not in the Swift app: switches "Only my voice" on and off. `None`: the usual keys, and
    /// nothing about it is written in the file; empty: none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice_hotkey: Option<String>,
    /// Not in the Swift app: `MacSound` raw value, what happens to the Mac's sound while the user dictates. `None`: it
    /// is left alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mac_sound: Option<String>,
    pub window_width: f64,
    pub window_height: f64,
    pub monitor_sidebar_expanded: bool,
    pub settings_expanded: bool,
    pub selected_monitor_tab: String,
    pub selected_events_filter: String,
    pub compact_window: bool,
    pub appearance: String,
    /// The push-to-talk overlay stays on screen when not dictating, so its
    /// operator chips can be clicked at any time.
    pub overlay_always_visible: bool,
    /// Push-to-Act's remembered choices (nil until the first Push-to-Act run).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub push_to_act: Option<PushToActPreferences>,
    /// Where the user dragged the overlay (nil: bottom centre of the screen
    /// under the mouse).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlay_position: Option<UntypeOverlayPosition>,
    /// Master switch of the experimental operators (`OperatorKey.experimental`).
    /// Off: they are not offered anywhere and are kept switched off.
    pub experimental_operators: bool,
    /// Meeting recording: transcript language, auto-stop, folder.
    pub meeting: MeetingPreferences,
    /// Operator chips (letters, e.g. "R", "I") the idle overlay shows at
    /// rest; empty: all of them.
    pub pinned_operators: Vec<String>,
    /// Hands-free turns: who ends the sentences.
    pub hands_free: HandsFreePreferences,
    /// Only my voice: the filter and the learned loudness of the user.
    pub voice_filter: VoiceFilterPreferences,
    /// Low Soniox balance warning: the dollar amount to warn below.
    pub balance_alert: BalanceAlertPreferences,
}

untype_core::swift_decodable!(UntypeUISettings {
    provider: decode_required = "provider",
    model: decode_required = "model",
    languages: decode_required = "languages",
    sample_rate: decode_required = "sampleRate",
    endpoint_detection: decode_required = "endpointDetection",
    quick_close: decode_required = "quickClose",
    protocol_mode: decode_required = "protocolMode",
    refine: decode_required = "refine",
    translate: decode_required = "translate",
    clipboard: decode_required = "clipboard",
    focused_input: decode_required = "focusedInput",
    ask: decode_required = "ask",
    followup: decode_required = "followup",
    selection: decode_required = "selection",
    alternative: decode_required = "alternative",
    screenshot: decode_required = "screenshot",
    window_text: decode_required = "windowText",
    selection_role: decode_required = "selectionRole",
    per_turn_operators: decode_required = "perTurnOperators",
    translation_policy: decode_required = "translationPolicy",
    llm_enabled: decode_required = "llmEnabled",
    llm_provider: decode_required = "llmProvider",
    llm_model: decode_required = "llmModel",
    llm_streaming: decode_required = "llmStreaming",
    voice_commands: decode_required = "voiceCommands",
    alt_llm_provider: decode_required = "altLlmProvider",
    alt_llm_model: decode_required = "altLlmModel",
    alt2_llm_provider: decode_required = "alt2LlmProvider",
    alt2_llm_model: decode_required = "alt2LlmModel",
    api_key_name: decode_required = "apiKeyName",
    api_key_status: decode_required = "apiKeyStatus",
    expiry_status: decode_required = "expiryStatus",
    storage_status: decode_required = "storageStatus",
    input_status: decode_required = "inputStatus",
    microphone_status: decode_required = "microphoneStatus",
    accessibility_status: decode_required = "accessibilityStatus",
    hotkey_enabled: decode_required = "hotkeyEnabled",
    hotkey: decode_required = "hotkey",
    selection_hotkey_enabled: decode_required = "selectionHotkeyEnabled",
    selection_hotkey: decode_required = "selectionHotkey",
    ask_hotkey: decode_optional = "askHotkey",
    turn_shortcuts: decode_optional = "turnShortcuts",
    voice_hotkey: decode_optional = "voiceHotkey",
    mac_sound: decode_optional = "macSound",
    window_width: decode_required = "windowWidth",
    window_height: decode_required = "windowHeight",
    monitor_sidebar_expanded: decode_required = "monitorSidebarExpanded",
    settings_expanded: decode_required = "settingsExpanded",
    selected_monitor_tab: decode_required = "selectedMonitorTab",
    selected_events_filter: decode_required = "selectedEventsFilter",
    compact_window: decode_required = "compactWindow",
    appearance: decode_required = "appearance",
    overlay_always_visible: decode_required = "overlayAlwaysVisible",
    push_to_act: decode_optional = "pushToAct",
    overlay_position: decode_optional = "overlayPosition",
    experimental_operators: decode_required = "experimentalOperators",
    meeting: decode_required = "meeting",
    pinned_operators: decode_required = "pinnedOperators",
    hands_free: decode_required = "handsFree",
    voice_filter: decode_voice_filter_required = "voiceFilter",
    balance_alert: decode_balance_alert_required = "balanceAlert",
});

impl Default for UntypeUISettings {
    /// Swift `UntypeUISettings.default`.
    fn default() -> Self {
        Self {
            provider: STTProvider::Soniox.as_str().to_string(),
            model: STTProvider::Soniox.default_model().to_string(),
            languages: vec!["el".to_string(), "en".to_string()],
            sample_rate: 16_000,
            endpoint_detection: true,
            quick_close: false,
            protocol_mode: "dictation".to_string(),
            refine: false,
            translate: false,
            clipboard: false,
            focused_input: false,
            ask: false,
            followup: false,
            selection: false,
            alternative: false,
            screenshot: false,
            window_text: false,
            selection_role: SelectionRole::Material.as_str().to_string(),
            per_turn_operators: Self::default_per_turn_operators(),
            translation_policy: TranslationPolicy::Opposite.as_str().to_string(),
            llm_enabled: true,
            llm_provider: LLMProvider::AzureOpenAI.as_str().to_string(),
            llm_model: "gpt-5.4".to_string(),
            llm_streaming: false,
            voice_commands: true,
            alt_llm_provider: String::new(),
            alt_llm_model: String::new(),
            alt2_llm_provider: String::new(),
            alt2_llm_model: String::new(),
            api_key_name: "SONIOX_API_KEY".to_string(),
            api_key_status: "unknown".to_string(),
            expiry_status: "not set".to_string(),
            storage_status: "resolved config".to_string(),
            input_status: "Off".to_string(),
            microphone_status: "unknown".to_string(),
            accessibility_status: "unknown".to_string(),
            hotkey_enabled: false,
            hotkey: "Control+`".to_string(),
            selection_hotkey_enabled: true,
            selection_hotkey: Self::DEFAULT_SELECTION_HOTKEY.to_string(),
            ask_hotkey: None,
            turn_shortcuts: None,
            voice_hotkey: None,
            mac_sound: None,
            window_width: 1180.0,
            window_height: 760.0,
            monitor_sidebar_expanded: true,
            settings_expanded: true,
            selected_monitor_tab: "history".to_string(),
            selected_events_filter: "all".to_string(),
            compact_window: false,
            appearance: "system".to_string(),
            overlay_always_visible: false,
            push_to_act: None,
            overlay_position: None,
            experimental_operators: false,
            meeting: MeetingPreferences::default(),
            pinned_operators: Vec::new(),
            hands_free: HandsFreePreferences::default(),
            voice_filter: VoiceFilterPreferences::default(),
            balance_alert: BalanceAlertPreferences::default(),
        }
    }
}

impl UntypeUISettings {
    /// The overlay's operator letters, in chip order.
    pub const OPERATOR_LETTERS: [&'static str; 10] = ["R", "T", "A", "F", "S", "L", "W", "X", "C", "I"];

    /// Known letters only, upper case, in chip order, once each.
    #[doc(hidden)]
    pub fn normalize_pinned_operators(letters: &[String]) -> Result<Vec<String>, UntypeError> {
        let wanted: HashSet<String> = letters.iter().map(|letter| letter.to_uppercase()).collect();
        let unknown = wanted
            .iter()
            .filter(|letter| !Self::OPERATOR_LETTERS.contains(&letter.as_str()))
            .min_by(|left, right| swift_compat::compare_strings(left, right));
        if let Some(unknown) = unknown {
            return Err(UntypeError::invalid_configuration(format!(
                "Unknown operator in pinnedOperators: {unknown}. Use {}.",
                Self::OPERATOR_LETTERS.join(", ")
            )));
        }
        Ok(Self::OPERATOR_LETTERS.into_iter().filter(|letter| wanted.contains(*letter)).map(str::to_string).collect())
    }

    /// What the switch of push-to-ask in the settings turns on.
    pub const DEFAULT_ASK_HOTKEY: &'static str = "Control+LeftShift+`";
    pub const DEFAULT_SELECTION_HOTKEY: &'static str = "Control+Option+`";
    pub const DEFAULT_VOICE_HOTKEY: &'static str = "Control+.";

    /// The keys that switch "Only my voice"; `None`: there are none. The usual ones give way to the other hotkeys and to
    /// the shortcuts the user has chosen.
    pub fn sound_while_dictating(&self) -> MacSound {
        self.mac_sound.as_deref().and_then(MacSound::from_raw).unwrap_or(MacSound::Leave)
    }

    pub fn voice_hotkey_keys(&self) -> Option<String> {
        if let Some(keys) = &self.voice_hotkey {
            return Some(keys.clone()).filter(|keys| !keys.is_empty());
        }
        let same = |other: &str| hotkey_identity(other) == hotkey_identity(Self::DEFAULT_VOICE_HOTKEY);
        let is_taken = same(&self.hotkey)
            || self.ask_hotkey.as_deref().is_some_and(same)
            || (self.selection_hotkey_enabled && same(&self.selection_hotkey))
            || self.turn_shortcuts.iter().flat_map(|choices| choices.0.values()).any(|keys| !keys.is_empty() && same(keys));
        (!is_taken).then(|| Self::DEFAULT_VOICE_HOTKEY.to_string())
    }

    /// The keys of a shortcut after a tap of the hotkey; empty: it has none. The usual ones are the hotkey's modifiers with
    /// the letter of the operator. They give way to every hotkey and to every shortcut the user has chosen.
    pub fn turn_shortcut(&self, shortcut: TurnShortcut) -> String {
        let chosen = |shortcut: TurnShortcut| self.turn_shortcuts.as_ref().and_then(|choices| choices.0.get(shortcut.name()));
        if let Some(keys) = chosen(shortcut) {
            return keys.clone();
        }
        let Some(keys) = usual_turn_shortcut(shortcut, &self.hotkey) else { return String::new() };
        let same = |other: &str| !other.is_empty() && hotkey_identity(other) == hotkey_identity(&keys);
        let is_taken = same(&self.hotkey)
            || self.ask_hotkey.as_deref().is_some_and(same)
            || (self.selection_hotkey_enabled && same(&self.selection_hotkey))
            || TurnShortcut::ALL.into_iter().filter_map(chosen).any(|other| same(other));
        if is_taken { String::new() } else { keys }
    }

    /// The chosen shortcuts of operators, for the tap that hears them while the hotkey is still held: who
    /// types the two quickly presses the second before the first is up.
    pub fn held_operator_keys(&self) -> Vec<(String, OperatorKey)> {
        let keys = |shortcut| match shortcut {
            TurnShortcut::Operator(key) => {
                let chosen = self.turn_shortcuts.as_ref()?.0.get(shortcut.name()).filter(|keys| !keys.is_empty())?;
                Some((chosen.clone(), key))
            }
            TurnShortcut::Settings => None,
        };
        TurnShortcut::ALL.into_iter().filter_map(keys).collect()
    }

    /// The choices with this one changed; empty: the shortcut is switched off.
    pub fn choosing_turn_shortcut(&self, shortcut: TurnShortcut, keys: &str) -> TurnShortcutChoices {
        let mut choices = self.turn_shortcuts.clone().unwrap_or_default();
        choices.0.insert(shortcut.name().to_string(), keys.to_string());
        choices
    }

    pub fn normalized(&self) -> Result<Self, UntypeError> {
        let provider = normalize_provider(&self.provider)?;
        let languages = normalize_languages(&self.languages)?;
        let protocol_mode = normalize_protocol_mode(&self.protocol_mode)?;
        let translation_policy = normalize_translation_policy(&self.translation_policy)?;
        let llm_provider = normalize_llm_provider(&self.llm_provider)?;
        // A model its provider has replaced gives way to the successor.
        let model = STTProvider::current_model(&normalize_non_empty(&self.model, "model")?);
        let llm_model = normalize_non_empty(&self.llm_model, "llmModel")?;
        let hotkey = normalize_hotkey(&self.hotkey)?;
        if hotkey.split('+').any(|part| part == "LeftShift") {
            return Err(UntypeError::invalid_configuration(
                "LeftShift works only in the hotkeys of push-to-ask and Push-to-Act; use Shift for push-to-talk.",
            ));
        }
        let selection_hotkey = normalize_hotkey(&self.selection_hotkey)?;
        if self.selection_hotkey_enabled
            && swift_compat::strings_equal(&hotkey_identity(&selection_hotkey), &hotkey_identity(&hotkey))
        {
            return Err(UntypeError::invalid_configuration(format!(
                "selectionHotkey must differ from the push-to-talk hotkey ({hotkey})."
            )));
        }
        let ask_hotkey = self.ask_hotkey.as_deref().map(normalize_hotkey).transpose()?;
        if let Some(ask_hotkey) = &ask_hotkey {
            let same = |other: &str| hotkey_identity(ask_hotkey) == hotkey_identity(other);
            if same(&hotkey) {
                return Err(UntypeError::invalid_configuration(format!(
                    "askHotkey must differ from the push-to-talk hotkey ({hotkey})."
                )));
            }
            if self.selection_hotkey_enabled && same(&selection_hotkey) {
                return Err(UntypeError::invalid_configuration(format!(
                    "askHotkey must differ from the Push-to-Act hotkey ({selection_hotkey})."
                )));
            }
        }
        let mut taken = vec![(hotkey.as_str(), "the push-to-talk hotkey")];
        taken.extend(ask_hotkey.as_deref().map(|ask_hotkey| (ask_hotkey, "the push-to-ask hotkey")));
        if self.selection_hotkey_enabled {
            taken.push((&selection_hotkey, "the Push-to-Act hotkey"));
        }
        let voice_hotkey = match self.voice_hotkey.as_deref().map(swift_compat::trim_whitespaces_and_newlines) {
            Some("") => Some(String::new()),
            keys => keys.map(normalize_hotkey).transpose()?,
        };
        if let Some(keys) = voice_hotkey.as_deref().filter(|keys| !keys.is_empty()) {
            if let Some((_, other)) = taken.iter().find(|(other, _)| hotkey_identity(other) == hotkey_identity(keys)) {
                return Err(UntypeError::invalid_configuration(format!("voiceHotkey must differ from {other} ({keys}).")));
            }
            taken.push((keys, "the hotkey of Only my voice"));
        }
        let turn_shortcuts = self
            .turn_shortcuts
            .as_ref()
            .map(|choices| normalize_turn_shortcuts(choices, &hotkey, &taken))
            .transpose()?
            .filter(|choices| !choices.0.is_empty());
        let selected_monitor_tab = normalize_monitor_tab(&self.selected_monitor_tab)?;
        if !(8_000..=48_000).contains(&self.sample_rate) {
            return Err(UntypeError::invalid_configuration(format!(
                "sampleRate must be an integer between 8000 and 48000. Got: {}.",
                self.sample_rate
            )));
        }
        // A NaN is refused too, as by Swift's `guard windowWidth >= 860`.
        if self.window_width.is_nan() || self.window_width < 860.0 {
            return Err(UntypeError::invalid_configuration(format!(
                "windowWidth must be at least 860. Got: {}.",
                swift_compat::double_description(self.window_width)
            )));
        }
        if self.window_height.is_nan() || self.window_height < 620.0 {
            return Err(UntypeError::invalid_configuration(format!(
                "windowHeight must be at least 620. Got: {}.",
                swift_compat::double_description(self.window_height)
            )));
        }

        let mut next = self.clone();
        next.provider = provider;
        next.model = model;
        next.languages = languages;
        next.protocol_mode = protocol_mode;
        next.translation_policy = translation_policy;
        next.llm_provider = llm_provider;
        next.llm_model = llm_model;
        next.hotkey = hotkey;
        next.selection_hotkey = selection_hotkey;
        next.turn_shortcuts = turn_shortcuts;
        next.ask_hotkey = ask_hotkey;
        next.voice_hotkey = voice_hotkey;
        next.mac_sound = match self.mac_sound.as_deref() {
            None => None,
            Some(value) => match MacSound::from_raw(value) {
                // Nothing about it in the file, as before it was chosen.
                Some(MacSound::Leave) => None,
                Some(sound) => Some(sound.as_str().to_string()),
                None => {
                    return Err(UntypeError::invalid_configuration(format!(
                        "macSound must be leave, silence, or remove. Got: {value}."
                    )));
                }
            },
        };
        next.selected_monitor_tab = selected_monitor_tab;
        next.selected_events_filter = normalize_events_filter(&self.selected_events_filter)?;
        next.appearance = normalize_appearance(&self.appearance)?;
        next.selection_role = normalize_selection_role(&self.selection_role)?;
        next.per_turn_operators = normalize_per_turn_operators(&self.per_turn_operators)?;
        next.pinned_operators = Self::normalize_pinned_operators(&self.pinned_operators)?;
        let alt_provider = swift_compat::trim_whitespaces_and_newlines(&self.alt_llm_provider);
        next.alt_llm_provider =
            if alt_provider.is_empty() { String::new() } else { normalize_llm_provider(alt_provider)? };
        next.alt_llm_model = swift_compat::trim_whitespaces_and_newlines(&self.alt_llm_model).to_string();
        let alt2_provider = swift_compat::trim_whitespaces_and_newlines(&self.alt2_llm_provider);
        next.alt2_llm_provider =
            if alt2_provider.is_empty() { String::new() } else { normalize_llm_provider(alt2_provider)? };
        next.alt2_llm_model = swift_compat::trim_whitespaces_and_newlines(&self.alt2_llm_model).to_string();
        next.api_key_name = credential_name(stt_provider(&next.provider)?);
        next.api_key_status = non_empty_status(&self.api_key_status, "unknown");
        next.expiry_status = non_empty_status(&self.expiry_status, "not set");
        next.storage_status = non_empty_status(&self.storage_status, "resolved config");
        next.input_status = if self.focused_input { "Ready" } else { "Off" }.to_string();
        next.microphone_status = non_empty_status(&self.microphone_status, "unknown");
        next.accessibility_status = non_empty_status(&self.accessibility_status, "unknown");
        if !self.experimental_operators {
            next.followup = false;
            next.selection = false;
            next.screenshot = false;
            next.window_text = false;
        }
        Ok(next)
    }

    pub fn merged(&self, patch: &UntypeUISettingsPatch) -> Result<Self, UntypeError> {
        let mut next = self.clone();
        macro_rules! take {
            ($($field:ident),+ $(,)?) => {
                $(if let Some(value) = &patch.$field {
                    next.$field = value.clone();
                })+
            };
        }
        take!(
            provider, model, languages, sample_rate, endpoint_detection, quick_close, protocol_mode, refine,
            translate, clipboard, focused_input, ask, followup, selection, alternative, screenshot,
            window_text, selection_role, per_turn_operators, translation_policy, llm_enabled, llm_provider,
            llm_model, llm_streaming, voice_commands, alt_llm_provider, alt_llm_model, alt2_llm_provider,
            alt2_llm_model, hotkey_enabled, hotkey, selection_hotkey_enabled, selection_hotkey, window_width,
            window_height, monitor_sidebar_expanded, settings_expanded, selected_monitor_tab,
            selected_events_filter, compact_window, appearance, overlay_always_visible, experimental_operators,
            meeting, hands_free, voice_filter, balance_alert, pinned_operators,
        );
        if let Some(ask_hotkey) = &patch.ask_hotkey {
            next.ask_hotkey = (!ask_hotkey.is_empty()).then(|| ask_hotkey.clone());
        }
        if let Some(mac_sound) = &patch.mac_sound {
            next.mac_sound = Some(mac_sound.clone());
        }
        if let Some(voice_hotkey) = &patch.voice_hotkey {
            next.voice_hotkey = Some(voice_hotkey.clone());
        }
        if let Some(turn_shortcuts) = &patch.turn_shortcuts {
            next.turn_shortcuts = Some(turn_shortcuts.clone());
        }
        if patch.reset_overlay_position == Some(true) {
            next.overlay_position = None;
        } else if let Some(overlay_position) = patch.overlay_position {
            next.overlay_position = Some(overlay_position);
        }
        if let Some(push_to_act) = &patch.push_to_act {
            next.push_to_act = Some(push_to_act.clone());
        }
        next.normalized()
    }

    pub fn session_arguments(&self) -> Result<Vec<String>, UntypeError> {
        let normalized = self.normalized()?;
        let on_off = |value: bool| if value { "on" } else { "off" };
        let sample_rate = normalized.sample_rate.to_string();
        let mut args: Vec<&str> = vec![
            "--stt-provider",
            &normalized.provider,
            "--model",
            &normalized.model,
            "--sample-rate",
            &sample_rate,
            if normalized.quick_close { "--quick-close" } else { "--no-quick-close" },
            if normalized.endpoint_detection { "--endpoint-detection" } else { "--no-endpoint-detection" },
            "--interaction-mode",
            &normalized.protocol_mode,
            "--refine-default",
            on_off(normalized.refine),
            "--translate-default",
            on_off(normalized.translate),
            "--clipboard-default",
            on_off(normalized.clipboard),
            "--input-default",
            on_off(normalized.focused_input),
            "--ask-default",
            on_off(normalized.ask),
            "--followup-default",
            on_off(normalized.followup),
            "--selection-default",
            on_off(normalized.selection),
            "--alternative-default",
            on_off(normalized.alternative),
            "--screenshot-default",
            on_off(normalized.screenshot),
            "--windowtext-default",
            on_off(normalized.window_text),
            "--translation-policy",
            &normalized.translation_policy,
            if normalized.llm_enabled { "--refine" } else { "--no-refine" },
            if normalized.llm_streaming { "--llm-streaming" } else { "--no-llm-streaming" },
            if normalized.voice_commands { "--voice-commands" } else { "--no-voice-commands" },
            "--llm-provider",
            &normalized.llm_provider,
            "--llm-model",
            &normalized.llm_model,
        ];
        if !normalized.alt_llm_provider.is_empty() && !normalized.alt_llm_model.is_empty() {
            args.extend([
                "--alt-llm-provider",
                &normalized.alt_llm_provider,
                "--alt-llm-model",
                &normalized.alt_llm_model,
            ]);
        }
        if !normalized.alt2_llm_provider.is_empty() && !normalized.alt2_llm_model.is_empty() {
            args.extend([
                "--alt2-llm-provider",
                &normalized.alt2_llm_provider,
                "--alt2-llm-model",
                &normalized.alt2_llm_model,
            ]);
        }
        for language in &normalized.languages {
            args.extend(["--language", language]);
        }
        Ok(args.into_iter().map(str::to_string).collect())
    }

    /// The arguments of a meeting recording: those of a session, but always
    /// with Soniox and the meetings' own model.
    pub fn meeting_arguments(&self) -> Result<Vec<String>, UntypeError> {
        let mut settings = self.clone();
        let is_soniox = settings.provider == STTProvider::Soniox.as_str();
        settings.provider = STTProvider::Soniox.as_str().to_string();
        settings.model = self.meeting.transcription_model();
        let mut arguments = settings.session_arguments()?;
        if !is_soniox {
            // UNTYPE_ENDPOINT, where it is set, is the dictation provider's.
            arguments.extend(["--endpoint", STTProvider::Soniox.default_endpoint()].map(str::to_string));
        }
        Ok(arguments)
    }

    /// Swift `refreshingCredentialStatus()` with every parameter at its
    /// default: the process's working folder, the untype home, the process
    /// environment, the permissions as they are.
    pub fn refreshing_credential_status(&self) -> Self {
        self.refreshing_credential_status_with(
            &current_directory(),
            &untype_home_directory(),
            &process_environment(),
            &UntypePermissionStatus::current,
        )
    }

    /// Swift `refreshingCredentialStatus(cwd:home:shell:permissionStatus:)`.
    pub fn refreshing_credential_status_with(
        &self,
        cwd: &Path,
        home: &Path,
        shell: &HashMap<String, String>,
        permission_status: &dyn Fn() -> UntypePermissionStatus,
    ) -> Self {
        let mut next = self.normalized().unwrap_or_else(|_| self.clone());
        let Ok(provider) = stt_provider(&next.provider) else {
            next.api_key_status = "unknown".to_string();
            return next;
        };
        let key_name = provider.api_key_env_name();
        let expiry_name = provider.api_key_expiry_env_name();
        next.api_key_name = credential_name(provider);
        match EnvChain::new(cwd, home, shell.clone()) {
            Ok(chain) => {
                if let Some(key) = chain.get(key_name) {
                    next.api_key_status = "configured".to_string();
                    next.storage_status = ui_source_label(key.source).to_string();
                } else {
                    next.api_key_status = "missing".to_string();
                    next.storage_status = "not found".to_string();
                }
                next.expiry_status =
                    chain.get(&expiry_name).map_or_else(|| "not set".to_string(), |expiry| expiry.value);
            }
            Err(error) => {
                next.api_key_status = "unknown".to_string();
                next.storage_status = error.to_string();
                next.expiry_status = "unknown".to_string();
            }
        }
        if provider == STTProvider::Local {
            // No key: what it needs is its model.
            let installed = local_speech_is_installed(&next.model);
            next.api_key_status = if installed { "configured" } else { "missing" }.to_string();
            next.storage_status = if installed { "on this Mac" } else { "not found" }.to_string();
            next.expiry_status = "not set".to_string();
        }
        next.input_status = if next.focused_input { "Ready" } else { "Off" }.to_string();
        let permissions = permission_status();
        next.microphone_status = permissions.microphone;
        next.accessibility_status = permissions.accessibility;
        next
    }
}

/// The changes `UntypeUISettings::merged` applies; `None` leaves a setting
/// as it is. Build it with struct update syntax over `default()`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UntypeUISettingsPatch {
    pub provider: Option<String>,
    pub model: Option<String>,
    pub languages: Option<Vec<String>>,
    pub sample_rate: Option<i64>,
    pub endpoint_detection: Option<bool>,
    pub quick_close: Option<bool>,
    pub protocol_mode: Option<String>,
    pub refine: Option<bool>,
    pub translate: Option<bool>,
    pub clipboard: Option<bool>,
    pub focused_input: Option<bool>,
    pub ask: Option<bool>,
    pub followup: Option<bool>,
    pub selection: Option<bool>,
    pub alternative: Option<bool>,
    pub screenshot: Option<bool>,
    pub window_text: Option<bool>,
    pub selection_role: Option<String>,
    pub per_turn_operators: Option<Vec<String>>,
    pub translation_policy: Option<String>,
    pub llm_enabled: Option<bool>,
    pub llm_provider: Option<String>,
    pub llm_model: Option<String>,
    pub llm_streaming: Option<bool>,
    pub voice_commands: Option<bool>,
    pub alt_llm_provider: Option<String>,
    pub alt_llm_model: Option<String>,
    pub alt2_llm_provider: Option<String>,
    pub alt2_llm_model: Option<String>,
    pub hotkey_enabled: Option<bool>,
    pub hotkey: Option<String>,
    pub selection_hotkey_enabled: Option<bool>,
    pub selection_hotkey: Option<String>,
    /// Empty: push-to-ask is switched off.
    pub ask_hotkey: Option<String>,
    /// All of them; an empty list: the usual ones.
    pub turn_shortcuts: Option<TurnShortcutChoices>,
    /// Not in the Swift app: switches "Only my voice" on and off. `None`: the usual keys; empty: none.
    pub voice_hotkey: Option<String>,
    /// Not in the Swift app: `MacSound` raw value.
    pub mac_sound: Option<String>,
    pub window_width: Option<f64>,
    pub window_height: Option<f64>,
    pub monitor_sidebar_expanded: Option<bool>,
    pub settings_expanded: Option<bool>,
    pub selected_monitor_tab: Option<String>,
    pub selected_events_filter: Option<String>,
    pub compact_window: Option<bool>,
    pub appearance: Option<String>,
    pub overlay_always_visible: Option<bool>,
    pub push_to_act: Option<PushToActPreferences>,
    pub overlay_position: Option<UntypeOverlayPosition>,
    /// true: forget `overlayPosition` (back to the default place).
    pub reset_overlay_position: Option<bool>,
    pub experimental_operators: Option<bool>,
    pub meeting: Option<MeetingPreferences>,
    pub hands_free: Option<HandsFreePreferences>,
    pub voice_filter: Option<VoiceFilterPreferences>,
    pub balance_alert: Option<BalanceAlertPreferences>,
    pub pinned_operators: Option<Vec<String>>,
}

/// The overlay's bottom-left corner in global screen coordinates (points).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct UntypeOverlayPosition {
    pub x: f64,
    pub y: f64,
}

untype_core::swift_decodable!(UntypeOverlayPosition { x: decode_required = "x", y: decode_required = "y" });

impl UntypeOverlayPosition {
    pub fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

impl UntypeUISettings {
    /// The hotkey monitor must NOT be reconfigured for unrelated settings
    /// changes: reconfiguration tears down the event tap / Carbon hotkey and
    /// resets the shared pressed state, which permanently swallows the release
    /// event of a push-to-talk key held during the change (e.g. an operator
    /// toggle while dictating).
    pub fn hotkey_monitor_configuration_changed(previous: &Self, next: &Self) -> bool {
        previous.hotkey != next.hotkey
            || previous.hotkey_enabled != next.hotkey_enabled
            || previous.selection_hotkey != next.selection_hotkey
            || previous.selection_hotkey_enabled != next.selection_hotkey_enabled
            || previous.ask_hotkey != next.ask_hotkey
            // The letters pressed while the hotkey is held.
            || previous.turn_shortcuts != next.turn_shortcuts
            || previous.voice_hotkey != next.voice_hotkey
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UntypeUIControlAvailability {
    pub session_shaping_controls_enabled: bool,
    pub protocol_operator_controls_enabled: bool,
}

impl UntypeUIControlAvailability {
    pub fn new(is_session_active: bool) -> Self {
        Self { session_shaping_controls_enabled: !is_session_active, protocol_operator_controls_enabled: true }
    }
}

pub enum UntypeUIAudioStatusFormatter {}

impl UntypeUIAudioStatusFormatter {
    pub fn label(snapshot: &AudioActivitySnapshot) -> String {
        // PORT-NOTE: a peak that is not finite stops Swift; here NaN gives 0 and an infinity the largest number.
        let percent = (snapshot.peak * 100.0).round() as i64;
        if snapshot.muted_by_gate {
            return format!("muted by push-to-talk {percent}%");
        }
        if percent <= 1 {
            return format!("silent {percent}%");
        }
        format!("active {percent}%")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct UntypeUISettingsLoadResult {
    pub settings: UntypeUISettings,
    pub error_message: Option<String>,
}

impl UntypeUISettingsLoadResult {
    pub fn new(settings: UntypeUISettings, error_message: Option<String>) -> Self {
        Self { settings, error_message }
    }
}

/// The settings file `~/.tool-agents/untype/ui-state.json`, shared with the
/// Swift app.
pub enum UntypeUISettingsStore {}

impl UntypeUISettingsStore {
    /// Swift `path()`.
    pub fn path() -> PathBuf {
        Self::path_with(&untype_home_directory())
    }

    /// Swift `path(home:)`.
    pub fn path_with(home: &Path) -> PathBuf {
        [".tool-agents", "untype", "ui-state.json"]
            .iter()
            .fold(home.to_path_buf(), |path, component| swift_compat::appending_path_component(&path, component))
    }

    /// Swift `loadForUI()` with every parameter at its default.
    pub fn load_for_ui() -> UntypeUISettingsLoadResult {
        Self::load_for_ui_with(
            &current_directory(),
            &untype_home_directory(),
            &process_environment(),
            &UntypePermissionStatus::current,
        )
    }

    /// Swift `loadForUI(cwd:home:shell:permissionStatus:)`.
    pub fn load_for_ui_with(
        cwd: &Path,
        home: &Path,
        shell: &HashMap<String, String>,
        permission_status: &dyn Fn() -> UntypePermissionStatus,
    ) -> UntypeUISettingsLoadResult {
        let persisted = match Self::load_if_exists_with(home) {
            Ok(persisted) => persisted,
            Err(error) => {
                return UntypeUISettingsLoadResult::new(
                    UntypeUISettings::default().refreshing_credential_status_with(cwd, home, shell, permission_status),
                    Some(settings_diagnostic_line(&error)),
                );
            }
        };

        let argv = persisted.as_ref().and_then(|settings| settings.session_arguments().ok()).unwrap_or_default();
        let current = persisted.unwrap_or_default();
        let from_configuration = |validate_llm_provider_config: bool| {
            Self::settings_from_configuration(
                &argv,
                &current,
                cwd,
                home,
                shell,
                validate_llm_provider_config,
                permission_status,
            )
        };
        match from_configuration(true) {
            Ok(settings) => UntypeUISettingsLoadResult::new(settings, None),
            Err(strict_error) => {
                let settings = from_configuration(false).unwrap_or_else(|_| {
                    current.refreshing_credential_status_with(cwd, home, shell, permission_status)
                });
                UntypeUISettingsLoadResult::new(settings, Some(settings_diagnostic_line(&strict_error)))
            }
        }
    }

    /// Swift `loadIfExists()`.
    pub fn load_if_exists() -> Result<Option<UntypeUISettings>, UntypeError> {
        Self::load_if_exists_with(&untype_home_directory())
    }

    /// Swift `loadIfExists(home:)`.
    pub fn load_if_exists_with(home: &Path) -> Result<Option<UntypeUISettings>, UntypeError> {
        if !swift_compat::file_exists(&Self::path_with(home)) {
            return Ok(None);
        }
        Self::load_with(home).map(Some)
    }

    /// Swift `load()`.
    pub fn load() -> Result<UntypeUISettings, UntypeError> {
        Self::load_with(&untype_home_directory())
    }

    /// Swift `load(home:)`.
    pub fn load_with(home: &Path) -> Result<UntypeUISettings, UntypeError> {
        let url = Self::path_with(home);
        if !swift_compat::file_exists(&url) {
            return Ok(UntypeUISettings::default());
        }
        let path = swift_compat::path_string(&url);
        let failed_to_parse = |error: String| {
            UntypeError::invalid_configuration(format!("Failed to parse UI settings state at {path}: {error}"))
        };
        let data = swift_compat::read_data(&url).map_err(|error| failed_to_parse(error.to_string()))?;
        let file = swift_compat::decode_json_exact(&data)
            .and_then(|json| PersistedUIStateFile::decode_json(&json))
            .map_err(|error| failed_to_parse(error.to_string()))?;
        if file.version != 1 {
            return Err(UntypeError::invalid_configuration(format!(
                "Invalid UI settings state at {path}: version must be 1. Delete or fix {path}."
            )));
        }
        let Some(settings) = file.settings else {
            if let Some(push_to_talk) = file.push_to_talk {
                return UntypeUISettings::default().merged(&UntypeUISettingsPatch {
                    hotkey_enabled: Some(push_to_talk.enabled),
                    hotkey: Some(push_to_talk.hotkey),
                    ..Default::default()
                });
            }
            return Err(UntypeError::invalid_configuration(format!(
                "Invalid UI settings state at {path}: settings or push_to_talk must be present. Delete or fix {path}."
            )));
        };
        settings.to_runtime_settings(&path)?.normalized()
    }

    /// Swift `save(_:)`.
    pub fn save(settings: &UntypeUISettings) -> Result<(), UntypeError> {
        Self::save_with(settings, &untype_home_directory())
    }

    /// Swift `save(_:home:)`.
    pub fn save_with(settings: &UntypeUISettings, home: &Path) -> Result<(), UntypeError> {
        let normalized = settings.normalized()?;
        let url = Self::path_with(home);
        let directory = swift_compat::deleting_last_path_component(&url);
        let written = (|| -> anyhow::Result<()> {
            swift_compat::create_directory(&directory, true, None)?;
            swift_compat::set_posix_permissions(&directory, 0o700)?;
            let file = PersistedUIStateFile {
                version: 1,
                saved_at: iso8601_now(),
                settings: Some(PersistedUISettings::new(&normalized)),
                push_to_talk: Some(PersistedPushToTalkSettings {
                    enabled: normalized.hotkey_enabled,
                    hotkey: normalized.hotkey.clone(),
                }),
            };
            swift_compat::check_encodable_doubles(
                [normalized.window_width, normalized.window_height]
                    .into_iter()
                    .chain(normalized.overlay_position.iter().flat_map(|position| [position.x, position.y]))
                    .chain(normalized.balance_alert.threshold_usd),
            )?;
            let mut data =
                swift_json::encode(&file, swift_json::Options::PRETTY_SORTED_KEYS_WITHOUT_ESCAPING_SLASHES)?;
            data.push('\n');
            swift_compat::write_atomically(&url, data.as_bytes())?;
            swift_compat::set_posix_permissions(&url, 0o600)?;
            Ok(())
        })();
        written.map_err(|error| {
            UntypeError::invalid_configuration(format!(
                "Failed to write UI settings state at {}: {}",
                swift_compat::path_string(&url),
                swift_compat::localized_description(&error)
            ))
        })
    }

    fn settings_from_configuration(
        argv: &[String],
        current: &UntypeUISettings,
        cwd: &Path,
        home: &Path,
        shell: &HashMap<String, String>,
        validate_llm_provider_config: bool,
        permission_status: &dyn Fn() -> UntypePermissionStatus,
    ) -> Result<UntypeUISettings, UntypeError> {
        let config = ConfigResolver::new(cwd, home, shell.clone())
            .with_require_protocol_output_for_hybrid(false)
            .with_validate_llm_provider_config(validate_llm_provider_config)
            .resolve(argv)?;
        let persisted_protocol = load_persisted_protocol_settings(&ProtocolSettingsStoreOptions::new("untype", home))?;
        let protocol_config =
            apply_persisted_protocol_settings(&config.protocol_config, persisted_protocol.as_ref());
        let operators = protocol_config.initial_operators;
        let slot = |configured: Option<&untype_core::resolved_config::LLMConfig>, provider: &str, model: &str| {
            configured.map_or_else(
                || (provider.to_string(), model.to_string()),
                |llm| (llm.provider.as_str().to_string(), llm.model.clone()),
            )
        };
        let (alt_llm_provider, alt_llm_model) =
            slot(config.alternative_llm.as_ref(), &current.alt_llm_provider, &current.alt_llm_model);
        let (alt2_llm_provider, alt2_llm_model) =
            slot(config.alternative_llm2.as_ref(), &current.alt2_llm_provider, &current.alt2_llm_model);
        let settings = UntypeUISettings {
            provider: config.stt_provider.as_str().to_string(),
            model: config.model,
            languages: config.languages,
            sample_rate: config.sample_rate,
            endpoint_detection: config.enable_endpoint_detection,
            quick_close: config.quick_close,
            protocol_mode: protocol_config.interaction_mode.as_str().to_string(),
            refine: operators.refine,
            translate: operators.translate,
            clipboard: operators.clipboard,
            focused_input: operators.input,
            ask: operators.ask,
            followup: operators.followup,
            selection: operators.selection,
            alternative: operators.alternative,
            screenshot: operators.screenshot,
            window_text: operators.window_text,
            translation_policy: protocol_config.translation_policy.as_str().to_string(),
            llm_enabled: config.llm.enabled,
            llm_provider: config.llm.provider.as_str().to_string(),
            llm_model: config.llm.model,
            llm_streaming: config.llm.streaming_enabled,
            voice_commands: protocol_config.markers.voice_commands_enabled,
            alt_llm_provider,
            alt_llm_model,
            alt2_llm_provider,
            alt2_llm_model,
            api_key_name: config.api_key_env_name,
            api_key_status: "configured".to_string(),
            expiry_status: config.api_key_expires_at.unwrap_or_else(|| "not set".to_string()),
            storage_status: ui_source_label(config.api_key_source).to_string(),
            input_status: if operators.input { "Ready" } else { "Off" }.to_string(),
            // Everything else stays as it is in `current`: the roles and
            // per-turn operators, permissions, hotkeys, window, overlay,
            // Push-to-Act, meeting and the other preferences.
            ..current.clone()
        };
        Ok(settings.normalized()?.refreshing_credential_status_with(cwd, home, shell, permission_status))
    }
}

/// `URL(fileURLWithPath: FileManager.default.currentDirectoryPath)`.
fn current_directory() -> PathBuf {
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"))
}

/// `ProcessInfo.processInfo.environment`.
fn process_environment() -> HashMap<String, String> {
    std::env::vars_os()
        .map(|(key, value)| (key.to_string_lossy().into_owned(), value.to_string_lossy().into_owned()))
        .collect()
}

#[derive(Serialize)]
struct PersistedUIStateFile {
    version: i64,
    saved_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    settings: Option<PersistedUISettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    push_to_talk: Option<PersistedPushToTalkSettings>,
}

untype_core::swift_decodable!(PersistedUIStateFile {
    version: decode_required = "version",
    saved_at: decode_required = "saved_at",
    settings: decode_optional = "settings",
    push_to_talk: decode_optional = "push_to_talk",
});

#[derive(Serialize)]
struct PersistedPushToTalkSettings {
    enabled: bool,
    hotkey: String,
}

untype_core::swift_decodable!(PersistedPushToTalkSettings {
    enabled: decode_required = "enabled",
    hotkey: decode_required = "hotkey",
});

type JSONObject = serde_json::Map<String, serde_json::Value>;

/// `decodeIfPresent(VoiceFilterPreferences.self, forKey: key)`.
fn decode_voice_filter(container: &JSONObject, key: &str) -> Result<Option<VoiceFilterPreferences>, DecodingError> {
    swift_compat::decode_member_if_present(container, key)
        .map(|value| Ok(VoiceFilterPreferences::new(decode_optional(swift_compat::decode_keyed_container(value)?, "enabled")?)))
        .transpose()
}

fn decode_voice_filter_required(container: &JSONObject, key: &str) -> Result<VoiceFilterPreferences, DecodingError> {
    let value = swift_compat::decode_member(container, key)?;
    Ok(VoiceFilterPreferences::new(decode_optional(swift_compat::decode_keyed_container(value)?, "enabled")?))
}

/// `decodeIfPresent(BalanceAlertPreferences.self, forKey: key)`.
fn decode_balance_alert(container: &JSONObject, key: &str) -> Result<Option<BalanceAlertPreferences>, DecodingError> {
    swift_compat::decode_member_if_present(container, key)
        .map(|value| {
            Ok(BalanceAlertPreferences::new(decode_optional(
                swift_compat::decode_keyed_container(value)?,
                "thresholdUsd",
            )?))
        })
        .transpose()
}

fn decode_balance_alert_required(container: &JSONObject, key: &str) -> Result<BalanceAlertPreferences, DecodingError> {
    let value = swift_compat::decode_member(container, key)?;
    Ok(BalanceAlertPreferences::new(decode_optional(swift_compat::decode_keyed_container(value)?, "thresholdUsd")?))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PersistedUISettings {
    provider: String,
    model: String,
    languages: Vec<String>,
    sample_rate: i64,
    endpoint_detection: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    quick_close: Option<bool>,
    protocol_mode: String,
    refine: bool,
    translate: bool,
    clipboard: bool,
    focused_input: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    ask: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    followup: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    selection: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    alternative: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    screenshot: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    window_text: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    selection_role: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    per_turn_operators: Option<Vec<String>>,
    translation_policy: String,
    llm_enabled: bool,
    llm_provider: String,
    llm_model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    llm_streaming: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    voice_commands: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    alt_llm_provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    alt_llm_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    alt2_llm_provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    alt2_llm_model: Option<String>,
    hotkey_enabled: bool,
    hotkey: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    selection_hotkey_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    selection_hotkey: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ask_hotkey: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    turn_shortcuts: Option<TurnShortcutChoices>,
    #[serde(skip_serializing_if = "Option::is_none")]
    voice_hotkey: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mac_sound: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    window_width: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    window_height: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    monitor_sidebar_expanded: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    settings_expanded: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    selected_monitor_tab: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    selected_events_filter: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    compact_window: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    appearance: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    overlay_always_visible: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    push_to_act: Option<PushToActPreferences>,
    #[serde(skip_serializing_if = "Option::is_none")]
    overlay_position: Option<UntypeOverlayPosition>,
    #[serde(skip_serializing_if = "Option::is_none")]
    experimental_operators: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    meeting: Option<MeetingPreferences>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hands_free: Option<HandsFreePreferences>,
    #[serde(skip_serializing_if = "Option::is_none")]
    voice_filter: Option<VoiceFilterPreferences>,
    #[serde(skip_serializing_if = "Option::is_none")]
    balance_alert: Option<BalanceAlertPreferences>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pinned_operators: Option<Vec<String>>,
}

untype_core::swift_decodable!(PersistedUISettings {
    provider: decode_required = "provider",
    model: decode_required = "model",
    languages: decode_required = "languages",
    sample_rate: decode_required = "sampleRate",
    endpoint_detection: decode_required = "endpointDetection",
    quick_close: decode_optional = "quickClose",
    protocol_mode: decode_required = "protocolMode",
    refine: decode_required = "refine",
    translate: decode_required = "translate",
    clipboard: decode_required = "clipboard",
    focused_input: decode_required = "focusedInput",
    ask: decode_optional = "ask",
    followup: decode_optional = "followup",
    selection: decode_optional = "selection",
    alternative: decode_optional = "alternative",
    screenshot: decode_optional = "screenshot",
    window_text: decode_optional = "windowText",
    selection_role: decode_optional = "selectionRole",
    per_turn_operators: decode_optional = "perTurnOperators",
    translation_policy: decode_required = "translationPolicy",
    llm_enabled: decode_required = "llmEnabled",
    llm_provider: decode_required = "llmProvider",
    llm_model: decode_required = "llmModel",
    llm_streaming: decode_optional = "llmStreaming",
    voice_commands: decode_optional = "voiceCommands",
    alt_llm_provider: decode_optional = "altLlmProvider",
    alt_llm_model: decode_optional = "altLlmModel",
    alt2_llm_provider: decode_optional = "alt2LlmProvider",
    alt2_llm_model: decode_optional = "alt2LlmModel",
    hotkey_enabled: decode_required = "hotkeyEnabled",
    hotkey: decode_required = "hotkey",
    selection_hotkey_enabled: decode_optional = "selectionHotkeyEnabled",
    selection_hotkey: decode_optional = "selectionHotkey",
    ask_hotkey: decode_optional = "askHotkey",
    turn_shortcuts: decode_optional = "turnShortcuts",
    voice_hotkey: decode_optional = "voiceHotkey",
    mac_sound: decode_optional = "macSound",
    window_width: decode_optional = "windowWidth",
    window_height: decode_optional = "windowHeight",
    monitor_sidebar_expanded: decode_optional = "monitorSidebarExpanded",
    settings_expanded: decode_optional = "settingsExpanded",
    selected_monitor_tab: decode_optional = "selectedMonitorTab",
    selected_events_filter: decode_optional = "selectedEventsFilter",
    compact_window: decode_optional = "compactWindow",
    appearance: decode_optional = "appearance",
    overlay_always_visible: decode_optional = "overlayAlwaysVisible",
    push_to_act: decode_optional = "pushToAct",
    overlay_position: decode_optional = "overlayPosition",
    experimental_operators: decode_optional = "experimentalOperators",
    meeting: decode_optional = "meeting",
    hands_free: decode_optional = "handsFree",
    voice_filter: decode_voice_filter = "voiceFilter",
    balance_alert: decode_balance_alert = "balanceAlert",
    pinned_operators: decode_optional = "pinnedOperators",
});

impl PersistedUISettings {
    fn new(settings: &UntypeUISettings) -> Self {
        Self {
            provider: settings.provider.clone(),
            model: settings.model.clone(),
            languages: settings.languages.clone(),
            sample_rate: settings.sample_rate,
            endpoint_detection: settings.endpoint_detection,
            quick_close: Some(settings.quick_close),
            protocol_mode: settings.protocol_mode.clone(),
            refine: settings.refine,
            translate: settings.translate,
            clipboard: settings.clipboard,
            focused_input: settings.focused_input,
            ask: Some(settings.ask),
            followup: Some(settings.followup),
            selection: Some(settings.selection),
            alternative: Some(settings.alternative),
            screenshot: Some(settings.screenshot),
            window_text: Some(settings.window_text),
            selection_role: Some(settings.selection_role.clone()),
            per_turn_operators: Some(settings.per_turn_operators.clone()),
            translation_policy: settings.translation_policy.clone(),
            llm_enabled: settings.llm_enabled,
            llm_provider: settings.llm_provider.clone(),
            llm_model: settings.llm_model.clone(),
            llm_streaming: Some(settings.llm_streaming),
            voice_commands: Some(settings.voice_commands),
            alt_llm_provider: Some(settings.alt_llm_provider.clone()),
            alt_llm_model: Some(settings.alt_llm_model.clone()),
            alt2_llm_provider: Some(settings.alt2_llm_provider.clone()),
            alt2_llm_model: Some(settings.alt2_llm_model.clone()),
            hotkey_enabled: settings.hotkey_enabled,
            hotkey: settings.hotkey.clone(),
            selection_hotkey_enabled: Some(settings.selection_hotkey_enabled),
            selection_hotkey: Some(settings.selection_hotkey.clone()),
            ask_hotkey: settings.ask_hotkey.clone(),
            turn_shortcuts: settings.turn_shortcuts.clone(),
            voice_hotkey: settings.voice_hotkey.clone(),
            mac_sound: settings.mac_sound.clone(),
            window_width: Some(settings.window_width),
            window_height: Some(settings.window_height),
            monitor_sidebar_expanded: Some(settings.monitor_sidebar_expanded),
            settings_expanded: Some(settings.settings_expanded),
            selected_monitor_tab: Some(settings.selected_monitor_tab.clone()),
            selected_events_filter: Some(settings.selected_events_filter.clone()),
            compact_window: Some(settings.compact_window),
            appearance: Some(settings.appearance.clone()),
            overlay_always_visible: Some(settings.overlay_always_visible),
            push_to_act: settings.push_to_act.clone(),
            overlay_position: settings.overlay_position,
            experimental_operators: Some(settings.experimental_operators),
            meeting: Some(settings.meeting.clone()),
            hands_free: Some(settings.hands_free),
            voice_filter: Some(settings.voice_filter),
            balance_alert: Some(settings.balance_alert),
            pinned_operators: Some(settings.pinned_operators.clone()),
        }
    }

    fn to_runtime_settings(&self, path: &str) -> Result<UntypeUISettings, UntypeError> {
        let defaults = UntypeUISettings::default();
        let patch = UntypeUISettingsPatch {
            provider: Some(self.provider.clone()),
            model: Some(self.model.clone()),
            languages: Some(self.languages.clone()),
            sample_rate: Some(self.sample_rate),
            endpoint_detection: Some(self.endpoint_detection),
            quick_close: Some(self.quick_close.unwrap_or(defaults.quick_close)),
            protocol_mode: Some(self.protocol_mode.clone()),
            refine: Some(self.refine),
            translate: Some(self.translate),
            clipboard: Some(self.clipboard),
            focused_input: Some(self.focused_input),
            ask: Some(self.ask.unwrap_or(defaults.ask)),
            followup: Some(self.followup.unwrap_or(defaults.followup)),
            selection: Some(self.selection.unwrap_or(defaults.selection)),
            alternative: Some(self.alternative.unwrap_or(defaults.alternative)),
            screenshot: Some(self.screenshot.unwrap_or(defaults.screenshot)),
            window_text: Some(self.window_text.unwrap_or(defaults.window_text)),
            selection_role: Some(self.selection_role.clone().unwrap_or(defaults.selection_role)),
            per_turn_operators: Some(self.per_turn_operators.clone().unwrap_or(defaults.per_turn_operators)),
            translation_policy: Some(self.translation_policy.clone()),
            llm_enabled: Some(self.llm_enabled),
            llm_provider: Some(self.llm_provider.clone()),
            llm_model: Some(self.llm_model.clone()),
            llm_streaming: Some(self.llm_streaming.unwrap_or(defaults.llm_streaming)),
            voice_commands: Some(self.voice_commands.unwrap_or(defaults.voice_commands)),
            alt_llm_provider: Some(self.alt_llm_provider.clone().unwrap_or(defaults.alt_llm_provider)),
            alt_llm_model: Some(self.alt_llm_model.clone().unwrap_or(defaults.alt_llm_model)),
            alt2_llm_provider: Some(self.alt2_llm_provider.clone().unwrap_or(defaults.alt2_llm_provider)),
            alt2_llm_model: Some(self.alt2_llm_model.clone().unwrap_or(defaults.alt2_llm_model)),
            hotkey_enabled: Some(self.hotkey_enabled),
            hotkey: Some(self.hotkey.clone()),
            selection_hotkey_enabled: Some(self.selection_hotkey_enabled.unwrap_or(defaults.selection_hotkey_enabled)),
            selection_hotkey: Some(self.selection_hotkey.clone().unwrap_or(defaults.selection_hotkey)),
            ask_hotkey: self.ask_hotkey.clone(),
            turn_shortcuts: self.turn_shortcuts.clone(),
            voice_hotkey: self.voice_hotkey.clone(),
            mac_sound: self.mac_sound.clone(),
            window_width: Some(self.window_width.unwrap_or(defaults.window_width)),
            window_height: Some(self.window_height.unwrap_or(defaults.window_height)),
            monitor_sidebar_expanded: Some(self.monitor_sidebar_expanded.unwrap_or(defaults.monitor_sidebar_expanded)),
            settings_expanded: Some(self.settings_expanded.unwrap_or(defaults.settings_expanded)),
            selected_monitor_tab: Some(self.selected_monitor_tab.clone().unwrap_or(defaults.selected_monitor_tab)),
            selected_events_filter: Some(self.selected_events_filter.clone().unwrap_or(defaults.selected_events_filter)),
            compact_window: Some(self.compact_window.unwrap_or(defaults.compact_window)),
            appearance: Some(self.appearance.clone().unwrap_or(defaults.appearance)),
            overlay_always_visible: Some(self.overlay_always_visible.unwrap_or(defaults.overlay_always_visible)),
            push_to_act: self.push_to_act.clone(),
            overlay_position: self.overlay_position,
            experimental_operators: Some(self.experimental_operators.unwrap_or(defaults.experimental_operators)),
            meeting: Some(self.meeting.clone().unwrap_or_default()),
            hands_free: Some(self.hands_free.unwrap_or_default()),
            voice_filter: Some(self.voice_filter.unwrap_or_default()),
            balance_alert: Some(self.balance_alert.unwrap_or_default()),
            pinned_operators: Some(self.pinned_operators.clone().unwrap_or_default()),
            reset_overlay_position: None,
        };
        UntypeUISettings::default().merged(&patch).map_err(|error| {
            UntypeError::invalid_configuration(format!(
                "Invalid UI settings state at {path}: {error}. Delete or fix {path}."
            ))
        })
    }
}

/// `value.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()`.
fn trimmed_lowercased(value: &str) -> String {
    swift_compat::lowercased(swift_compat::trim_whitespaces_and_newlines(value))
}

fn normalize_provider(value: &str) -> Result<String, UntypeError> {
    let normalized = trimmed_lowercased(value);
    Ok(stt_provider(&normalized)?.as_str().to_string())
}

/// What a provider needs before it can be used: the name of its key, or the
/// model on this Mac.
fn credential_name(provider: STTProvider) -> String {
    match provider {
        STTProvider::Local => "Speech model".to_string(),
        _ => provider.api_key_env_name().to_string(),
    }
}

#[cfg(feature = "cli")]
fn local_speech_is_installed(model: &str) -> bool {
    crate::local_speech::LocalSpeechModel::is_installed(model)
}

#[cfg(not(feature = "cli"))]
fn local_speech_is_installed(_model: &str) -> bool {
    false
}

fn stt_provider(value: &str) -> Result<STTProvider, UntypeError> {
    let normalized = trimmed_lowercased(value);
    STTProvider::from_raw(&normalized)
        .ok_or_else(|| UntypeError::invalid_configuration(format!("Unsupported STT provider: {value}.")))
}

fn normalize_protocol_mode(value: &str) -> Result<String, UntypeError> {
    let normalized = trimmed_lowercased(value);
    if InteractionMode::from_raw(&normalized).is_some() {
        return Ok(normalized);
    }
    Err(UntypeError::invalid_configuration(format!("Unsupported protocol mode: {value}.")))
}

fn normalize_translation_policy(value: &str) -> Result<String, UntypeError> {
    let normalized = trimmed_lowercased(value);
    if TranslationPolicy::from_raw(&normalized).is_some() {
        return Ok(normalized);
    }
    Err(UntypeError::invalid_configuration(format!("Unsupported translation policy: {value}.")))
}

fn normalize_llm_provider(value: &str) -> Result<String, UntypeError> {
    let normalized = trimmed_lowercased(value);
    if LLMProvider::from_raw(&normalized).is_some() {
        return Ok(normalized);
    }
    Err(UntypeError::invalid_configuration(format!("Unsupported LLM provider: {value}.")))
}

fn normalize_languages(values: &[String]) -> Result<Vec<String>, UntypeError> {
    let normalized: Vec<String> = values
        .iter()
        .map(|value| swift_compat::trim_whitespaces_and_newlines(value))
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .collect();
    if normalized.is_empty() {
        return Err(UntypeError::invalid_configuration("At least one language hint is required."));
    }
    Ok(normalized)
}

fn normalize_non_empty(value: &str, field: &str) -> Result<String, UntypeError> {
    let normalized = swift_compat::trim_whitespaces_and_newlines(value);
    if normalized.is_empty() {
        return Err(UntypeError::invalid_configuration(format!("{field} must not be empty.")));
    }
    Ok(normalized.to_string())
}

fn normalize_hotkey(value: &str) -> Result<String, UntypeError> {
    let separator = if swift_compat::contains(value, "+") { "+" } else { "-" };
    let parts: Vec<&str> = swift_compat::split_character(value, separator)
        .into_iter()
        .map(swift_compat::trim_whitespaces_and_newlines)
        .filter(|part| !part.is_empty())
        .collect();
    if parts.is_empty() {
        return Err(UntypeError::invalid_configuration("hotkey must not be empty."));
    }
    let mut modifiers: Vec<&str> = Vec::new();
    let mut key: Option<String> = None;
    for part in parts {
        let modifier = match swift_compat::lowercased(part).as_str() {
            "commandorcontrol" | "cmdorctrl" | "commandorctrl" => Some("CommandOrControl"),
            "control" | "ctrl" => Some("Control"),
            "command" | "cmd" | "meta" | "super" => Some("Command"),
            "option" | "alt" => Some("Option"),
            "shift" => Some("Shift"),
            // Not in the Swift app: see `UntypeHotkeyDescriptor::left_shift`.
            "leftshift" | "left shift" | "lshift" => Some("LeftShift"),
            _ => None,
        };
        if let Some(modifier) = modifier {
            let shifts = |name: &str| name == "Shift" || name == "LeftShift";
            if modifiers.iter().any(|known| *known == modifier || (shifts(known) && shifts(modifier))) {
                return Err(UntypeError::invalid_configuration(format!("Duplicate hotkey modifier: {part}.")));
            }
            modifiers.push(modifier);
            continue;
        }
        if key.is_some() {
            return Err(UntypeError::invalid_configuration(format!(
                "hotkey must contain exactly one non-modifier key: {value}."
            )));
        }
        key = Some(normalize_hotkey_key(part)?);
    }
    let Some(key) = key else {
        return Err(UntypeError::invalid_configuration(format!("hotkey must include a non-modifier key: {value}.")));
    };
    if modifiers.contains(&"CommandOrControl") && (modifiers.contains(&"Control") || modifiers.contains(&"Command")) {
        return Err(UntypeError::invalid_configuration(
            "CommandOrControl cannot be combined with explicit Command or Control modifiers.",
        ));
    }
    modifiers.push(&key);
    Ok(modifiers.join("+"))
}

/// The usual keys of a shortcut after a tap of `hotkey` (normalized): its modifiers with the operator's letter. None for a
/// hotkey without Control, Command or Option, where they would be a letter typed.
fn usual_turn_shortcut(shortcut: TurnShortcut, hotkey: &str) -> Option<String> {
    let Some(letter) = shortcut.letter() else { return Some(TurnShortcut::SETTINGS_DEFAULT.to_string()) };
    let mut parts: Vec<&str> = hotkey.split('+').collect();
    parts.pop();
    if !has_typeless_modifier(&parts) {
        return None;
    }
    parts.push(letter);
    Some(parts.join("+"))
}

/// Whether the keys type nothing.
fn has_typeless_modifier(parts: &[&str]) -> bool {
    parts.iter().any(|part| matches!(*part, "CommandOrControl" | "Control" | "Command" | "Option"))
}

/// The choices without those that are the usual keys anyway, so that these go on following the hotkey.
fn normalize_turn_shortcuts(
    choices: &TurnShortcutChoices,
    hotkey: &str,
    taken: &[(&str, &str)],
) -> Result<TurnShortcutChoices, UntypeError> {
    let mut normalized = TurnShortcutChoices::default();
    for (name, keys) in &choices.0 {
        let invalid = |what: String| UntypeError::invalid_configuration(format!("turnShortcuts.{name} {what}."));
        let shortcut = TurnShortcut::from_name(name).ok_or_else(|| invalid("is no operator and not settings".into()))?;
        if swift_compat::trim_whitespaces_and_newlines(keys).is_empty() {
            normalized.0.insert(name.clone(), String::new());
            continue;
        }
        let keys = normalize_hotkey(keys)?;
        if !has_typeless_modifier(&keys.split('+').collect::<Vec<_>>()) {
            return Err(invalid(format!("needs Control, Command or Option: {keys} would be typed")));
        }
        let same = |other: &str| !other.is_empty() && hotkey_identity(other) == hotkey_identity(&keys);
        if let Some((other, whose)) = taken.iter().find(|(other, _)| same(other)) {
            return Err(invalid(format!("must differ from {whose} ({other})")));
        }
        if let Some((other, _)) = normalized.0.iter().find(|(_, other)| same(other)) {
            return Err(invalid(format!("must differ from that of {other} ({keys})")));
        }
        if usual_turn_shortcut(shortcut, hotkey).as_deref() == Some(keys.as_str()) {
            continue;
        }
        normalized.0.insert(name.clone(), keys);
    }
    Ok(normalized)
}

/// Order-independent form of a normalized hotkey, for collision checks. The left Shift is a Shift: the
/// two would answer to the same keys.
fn hotkey_identity(normalized: &str) -> String {
    let mut parts: Vec<&str> = normalized.split('+').map(|part| if part == "LeftShift" { "Shift" } else { part }).collect();
    let key = parts.pop().unwrap_or_default();
    parts.sort_unstable();
    parts.push(key);
    parts.join("+")
}

fn normalize_hotkey_key(value: &str) -> Result<String, UntypeError> {
    static FUNCTION_KEY: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^F(?:[1-9]|1[0-9]|2[0-4])$").expect("valid pattern")
    });
    let trimmed = swift_compat::trim_whitespaces_and_newlines(value);
    // Swift compares by canonical equivalence: U+1FEF is a grave accent too.
    let lower = swift_compat::lowercased(trimmed).replace('\u{1FEF}', "`");
    let named = match lower.as_str() {
        " " | "space" | "spacebar" => Some("Space"),
        "`" | "grave" | "backquote" => Some("`"),
        "'" | "apostrophe" | "quote" | "singlequote" => Some("'"),
        "esc" | "escape" => Some("Escape"),
        "return" | "enter" => Some("Enter"),
        "tab" => Some("Tab"),
        "del" | "delete" => Some("Delete"),
        "backspace" => Some("Backspace"),
        "up" | "arrowup" => Some("ArrowUp"),
        "down" | "arrowdown" => Some("ArrowDown"),
        "left" | "arrowleft" => Some("ArrowLeft"),
        "right" | "arrowright" => Some("ArrowRight"),
        "pageup" => Some("PageUp"),
        "pagedown" => Some("PageDown"),
        _ => None,
    };
    if let Some(named) = named {
        return Ok(named.to_string());
    }
    if swift_compat::count(trimmed) == 1
        && trimmed.chars().next().is_some_and(|scalar| !swift_compat::is_in_whitespaces_and_newlines(scalar))
    {
        return Ok(trimmed.to_uppercase());
    }
    let upper = trimmed.to_uppercase();
    if FUNCTION_KEY.is_match(&upper) {
        return Ok(upper);
    }
    // Swift: `trimmed.capitalized == "Home" || trimmed.capitalized == "End"`.
    if trimmed.eq_ignore_ascii_case("home") {
        return Ok("Home".to_string());
    }
    if trimmed.eq_ignore_ascii_case("end") {
        return Ok("End".to_string());
    }
    Err(UntypeError::invalid_configuration(format!("Unsupported hotkey key: {value}.")))
}

fn normalize_monitor_tab(value: &str) -> Result<String, UntypeError> {
    let normalized = trimmed_lowercased(value);
    if normalized == "history" || normalized == "events" {
        return Ok(normalized);
    }
    // The Transcript tab was removed in build 93; History shows the same
    // turns, so a file saved with it opens there.
    if normalized == "transcript" {
        return Ok("history".to_string());
    }
    Err(UntypeError::invalid_configuration(format!("selectedMonitorTab must be history or events. Got: {value}.")))
}

fn normalize_events_filter(value: &str) -> Result<String, UntypeError> {
    /// Sorted, as the message lists them.
    const ALLOWED: [&str; 6] = ["all", "audio", "hotkey", "protocol", "provider", "warnings"];
    let normalized = trimmed_lowercased(value);
    if ALLOWED.contains(&normalized.as_str()) {
        return Ok(normalized);
    }
    Err(UntypeError::invalid_configuration(format!(
        "selectedEventsFilter must be one of {}. Got: {value}.",
        ALLOWED.join(", ")
    )))
}

impl UntypeUISettings {
    /// Swift `defaultPerTurnOperators`.
    pub fn default_per_turn_operators() -> Vec<String> {
        [OperatorKey::Ask, OperatorKey::Followup, OperatorKey::Selection]
            .iter()
            .map(|key| key.as_str().to_string())
            .collect()
    }

    pub fn is_per_turn(&self, key: OperatorKey) -> bool {
        self.per_turn_operators.iter().any(|name| name == key.as_str())
    }

    pub fn selection_role_value(&self) -> SelectionRole {
        SelectionRole::from_raw(&self.selection_role).unwrap_or(SelectionRole::Material)
    }

    /// Whether the operator is offered to the user: the experimental ones
    /// only while their master switch is on.
    pub fn is_available(&self, key: OperatorKey) -> bool {
        self.experimental_operators || !key.is_experimental()
    }

    /// Swift `value(of:)`.
    pub fn value_of(&self, key: OperatorKey) -> bool {
        match key {
            OperatorKey::Refine => self.refine,
            OperatorKey::Translate => self.translate,
            OperatorKey::Clipboard => self.clipboard,
            OperatorKey::Input => self.focused_input,
            OperatorKey::Ask => self.ask,
            OperatorKey::Followup => self.followup,
            OperatorKey::Selection => self.selection,
            OperatorKey::Alternative => self.alternative,
            OperatorKey::Screenshot => self.screenshot,
            OperatorKey::WindowText => self.window_text,
        }
    }

    /// The patch that switches off every per-turn operator that is on, or nil.
    pub fn per_turn_reset_patch(&self) -> Option<UntypeUISettingsPatch> {
        let reset = |key: OperatorKey| (self.is_per_turn(key) && self.value_of(key)).then_some(false);
        if !OperatorKey::ALL_CASES.into_iter().any(|key| reset(key).is_some()) {
            return None;
        }
        Some(UntypeUISettingsPatch {
            refine: reset(OperatorKey::Refine),
            translate: reset(OperatorKey::Translate),
            clipboard: reset(OperatorKey::Clipboard),
            focused_input: reset(OperatorKey::Input),
            ask: reset(OperatorKey::Ask),
            followup: reset(OperatorKey::Followup),
            selection: reset(OperatorKey::Selection),
            alternative: reset(OperatorKey::Alternative),
            screenshot: reset(OperatorKey::Screenshot),
            window_text: reset(OperatorKey::WindowText),
            ..Default::default()
        })
    }

    pub fn operator_patch(key: OperatorKey, value: bool) -> UntypeUISettingsPatch {
        let mut patch = UntypeUISettingsPatch::default();
        let field = match key {
            OperatorKey::Refine => &mut patch.refine,
            OperatorKey::Translate => &mut patch.translate,
            OperatorKey::Clipboard => &mut patch.clipboard,
            OperatorKey::Input => &mut patch.focused_input,
            OperatorKey::Ask => &mut patch.ask,
            OperatorKey::Followup => &mut patch.followup,
            OperatorKey::Selection => &mut patch.selection,
            OperatorKey::Alternative => &mut patch.alternative,
            OperatorKey::Screenshot => &mut patch.screenshot,
            OperatorKey::WindowText => &mut patch.window_text,
        };
        *field = Some(value);
        patch
    }

    pub fn setting_per_turn(&self, key: OperatorKey, per_turn: bool) -> Vec<String> {
        OperatorKey::ALL_CASES
            .into_iter()
            .filter(|other| if *other == key { per_turn } else { self.is_per_turn(*other) })
            .map(|other| other.as_str().to_string())
            .collect()
    }
}

fn normalize_selection_role(value: &str) -> Result<String, UntypeError> {
    let normalized = trimmed_lowercased(value);
    if SelectionRole::from_raw(&normalized).is_none() {
        return Err(UntypeError::invalid_configuration(format!(
            "Unsupported selection role: {value}. Expected material or context."
        )));
    }
    Ok(normalized)
}

fn normalize_per_turn_operators(values: &[String]) -> Result<Vec<String>, UntypeError> {
    if let Some(value) = values.iter().find(|value| OperatorKey::from_raw(value).is_none()) {
        return Err(UntypeError::invalid_configuration(format!("Unknown operator in perTurnOperators: {value}.")));
    }
    Ok(OperatorKey::ALL_CASES
        .into_iter()
        .map(|key| key.as_str().to_string())
        .filter(|name| values.contains(name))
        .collect())
}

fn normalize_appearance(value: &str) -> Result<String, UntypeError> {
    let normalized = trimmed_lowercased(value);
    if normalized == "system" || normalized == "light" || normalized == "dark" {
        return Ok(normalized);
    }
    Err(UntypeError::invalid_configuration(format!("appearance must be system, light, or dark. Got: {value}.")))
}

fn non_empty_status(value: &str, fallback: &str) -> String {
    let trimmed = swift_compat::trim_whitespaces_and_newlines(value);
    if trimmed.is_empty() { fallback.to_string() } else { trimmed.to_string() }
}

fn ui_source_label(source: EnvSource) -> &'static str {
    match source {
        EnvSource::Flag => "CLI flag",
        EnvSource::LocalEnv => "local .env",
        EnvSource::UserEnv => "user .env",
        EnvSource::ShellEnv => "shell env",
    }
}

/// PORT-NOTE: Swift writes `unknown: …` for an error that is not an
/// `UntypeError`; loading throws no other error, here by its type.
fn settings_diagnostic_line(error: &UntypeError) -> String {
    error.diagnostic_line()
}

fn iso8601_now() -> String {
    swift_compat::iso8601_internet_date_time(jiff::Timestamp::now())
}

/// What happens to what the Mac plays while the user dictates (Settings →
/// Push-to-Talk; not in the Swift app).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MacSound {
    Leave,
    /// The volume goes to nothing from the press to the release.
    Silence,
    /// It goes on, and is taken out of the microphone's audio.
    Remove,
}

impl MacSound {
    pub const ALL_CASES: [Self; 3] = [Self::Leave, Self::Silence, Self::Remove];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Leave => "leave",
            Self::Silence => "silence",
            Self::Remove => "remove",
        }
    }

    pub fn from_raw(raw_value: &str) -> Option<Self> {
        Self::ALL_CASES.into_iter().find(|case| case.as_str() == raw_value)
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::Leave => "Leave it",
            Self::Silence => "Silence it",
            Self::Remove => "Remove it from the microphone",
        }
    }
}

/// Meeting recording settings (Settings → Meetings).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingPreferences {
    /// `MeetingTranscriptLanguage` raw value.
    pub language: String,
    /// Auto-stop after this many minutes without speech (0: never).
    pub silence_minutes: i64,
    /// Folder of the meeting folders (nil: `~/Documents/untype Meetings`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// The calendar command (FR-87): a shell command line that prints the
    /// calendar of `{from}`…`{to}` (days, YYYY-MM-DD) as JSON — the format
    /// of `m365mail calendar export`, see `CalendarCommand`. Nil or empty:
    /// the calendar is not used — no meeting names from the calendar, no
    /// reminders.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calendar_command: Option<String>,
    /// `MeetingAudioSources` raw value: which audio is saved next to the
    /// transcript (nil: the default, the microphone and the system audio).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_sources: Option<String>,
    /// `MeetingAudioLayout` raw value, used when both sides are saved (nil:
    /// separate files).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_layout: Option<String>,
    /// While the user dictates (a push-to-talk turn) during a recording,
    /// the meeting gets silence from the microphone instead of the
    /// dictation (nil: the default, on).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mute_while_dictating: Option<bool>,
    /// The sound of the loudspeakers is removed from the microphone of a
    /// meeting recording (`MeetingEchoCanceller`, with the system audio as
    /// the reference; the microphone itself is not changed; nil: the
    /// default, off).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub echo_cancellation: Option<bool>,
    /// The microphone's transcript of a meeting keeps only the user's
    /// words, recognised by the saved voice sample (nil: the default, off).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub only_my_voice: Option<bool>,
    /// The finished transcript of a meeting is also written as a note in
    /// Apple Notes, in the folder "untype" (nil: the default, off).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub apple_notes: Option<bool>,
    /// The Soniox model that transcribes meetings, whatever dictation uses
    /// (nil: Soniox's current one). Not in the Swift app.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speech_model: Option<String>,
}

untype_core::swift_decodable!(MeetingPreferences {
    language: decode_required = "language",
    silence_minutes: decode_required = "silenceMinutes",
    folder: decode_optional = "folder",
    calendar_command: decode_optional = "calendarCommand",
    audio_sources: decode_optional = "audioSources",
    audio_layout: decode_optional = "audioLayout",
    mute_while_dictating: decode_optional = "muteWhileDictating",
    echo_cancellation: decode_optional = "echoCancellation",
    only_my_voice: decode_optional = "onlyMyVoice",
    apple_notes: decode_optional = "appleNotes",
    speech_model: decode_optional = "speechModel",
});

impl Default for MeetingPreferences {
    /// Swift `MeetingPreferences()`; use struct update syntax for the
    /// parameters given.
    fn default() -> Self {
        Self {
            language: MeetingTranscriptLanguage::English.as_str().to_string(),
            silence_minutes: Self::DEFAULT_SILENCE_MINUTES,
            folder: None,
            calendar_command: None,
            audio_sources: None,
            audio_layout: None,
            mute_while_dictating: None,
            echo_cancellation: None,
            only_my_voice: None,
            apple_notes: None,
            speech_model: None,
        }
    }
}

impl MeetingPreferences {
    pub const DEFAULT_SILENCE_MINUTES: i64 = 3;

    /// Whether a meeting recording removes the loudspeakers' sound from
    /// the microphone.
    pub fn removes_speaker_sound(&self) -> bool {
        self.echo_cancellation.unwrap_or(false)
    }

    /// The Soniox model that transcribes meetings.
    pub fn transcription_model(&self) -> String {
        let chosen = swift_compat::trim_whitespaces_and_newlines(self.speech_model.as_deref().unwrap_or(""));
        if chosen.is_empty() {
            STTProvider::Soniox.default_model().to_string()
        } else {
            STTProvider::current_model(chosen)
        }
    }

    /// Whether the finished transcript also goes to Apple Notes.
    pub fn saves_to_apple_notes(&self) -> bool {
        self.apple_notes.unwrap_or(false)
    }

    /// Whether the microphone's transcript keeps only the user's words.
    /// Off, everyone the microphone hears is written and told apart ("You",
    /// "Person 2", …).
    pub fn keeps_only_my_voice(&self) -> bool {
        self.only_my_voice.unwrap_or(false)
    }

    /// Whether a dictation turn is kept out of the meeting being recorded.
    pub fn mutes_microphone_while_dictating(&self) -> bool {
        self.mute_while_dictating.unwrap_or(true)
    }

    /// Which audio a meeting recording saves.
    pub fn audio_settings(&self) -> Result<MeetingAudioSettings, UntypeError> {
        let sources_value = self.audio_sources.as_deref().unwrap_or(MeetingAudioSources::Both.as_str());
        let layout_value = self.audio_layout.as_deref().unwrap_or(MeetingAudioLayout::Separate.as_str());
        let Some(sources) = MeetingAudioSources::from_raw(sources_value) else {
            return Err(UntypeError::invalid_configuration(format!(
                "Unknown meeting audio sources '{sources_value}'. Use 'none', 'both', 'microphone' or 'system'."
            )));
        };
        let Some(layout) = MeetingAudioLayout::from_raw(layout_value) else {
            return Err(UntypeError::invalid_configuration(format!(
                "Unknown meeting audio layout '{layout_value}'. Use 'separate' or 'mixed'."
            )));
        };
        Ok(MeetingAudioSettings::new(sources, layout))
    }

    /// The calendar command line when the calendar is on (nil: off).
    pub fn calendar_command_line(&self) -> Option<String> {
        let line = swift_compat::trim_whitespaces_and_newlines(self.calendar_command.as_deref().unwrap_or(""));
        if line.is_empty() { None } else { Some(line.to_string()) }
    }

    pub fn transcript_language(&self) -> Result<MeetingTranscriptLanguage, UntypeError> {
        MeetingTranscriptLanguage::from_raw(&self.language).ok_or_else(|| {
            UntypeError::invalid_configuration(format!(
                "Unknown meeting transcript language '{}'. Use 'en' or 'original'.",
                self.language
            ))
        })
    }

    pub fn default_folder() -> PathBuf {
        swift_compat::appending_path_component(
            &swift_compat::appending_path_component(&untype_home_directory(), "Documents"),
            "untype Meetings",
        )
    }

    /// Swift `folderURL`.
    pub fn folder_url(&self) -> PathBuf {
        let Some(folder) = self.folder.as_deref().filter(|folder| !folder.is_empty()) else {
            return Self::default_folder();
        };
        let expanded = NSString::from_str(folder).stringByExpandingTildeInPath().to_string();
        PathBuf::from(swift_compat::file_url_path(&expanded))
    }
}
