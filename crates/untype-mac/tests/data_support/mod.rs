//! What the tests of the data group share.
#![allow(dead_code)]

use std::collections::HashMap;
use std::path::Path;

use serde::de::DeserializeOwned;
use serde_json::Value;
use untype_core::swift_compat;
use untype_mac::untype_ui_settings::{UntypeUISettings, UntypeUISettingsPatch, UntypeUISettingsStore};

pub fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

pub fn shell(values: &[(&str, &str)]) -> HashMap<String, String> {
    values.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

pub fn text(value: &str) -> Option<String> {
    Some(value.to_string())
}

/// `UntypeUISettings.default.merged(patch)` that must work.
pub fn merged(patch: UntypeUISettingsPatch) -> UntypeUISettings {
    UntypeUISettings::default().merged(&patch).unwrap()
}

/// Writes `ui-state.json` as it is given.
pub fn write_state(home: &Path, contents: &str) {
    let path = UntypeUISettingsStore::path_with(home);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

/// Takes `key` out of the `settings` of the saved state file, as a file of
/// an older version has it.
pub fn remove_setting(home: &Path, key: &str) {
    let path = UntypeUISettingsStore::path_with(home);
    let mut root: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert!(root["settings"].as_object_mut().unwrap().shift_remove(key).is_some(), "{key} was saved");
    std::fs::write(&path, serde_json::to_vec(&root).unwrap()).unwrap();
}

fn field<T: DeserializeOwned>(object: &Value, key: &str) -> Option<T> {
    object.get(key).map(|value| serde_json::from_value(value.clone()).unwrap())
}

/// The patch a fixture gives as JSON, keyed by the Swift names.
pub fn patch_from_json(object: &Value) -> UntypeUISettingsPatch {
    UntypeUISettingsPatch {
        provider: field(object, "provider"),
        model: field(object, "model"),
        languages: field(object, "languages"),
        sample_rate: field(object, "sampleRate"),
        endpoint_detection: field(object, "endpointDetection"),
        quick_close: field(object, "quickClose"),
        protocol_mode: field(object, "protocolMode"),
        refine: field(object, "refine"),
        translate: field(object, "translate"),
        clipboard: field(object, "clipboard"),
        focused_input: field(object, "focusedInput"),
        ask: field(object, "ask"),
        followup: field(object, "followup"),
        selection: field(object, "selection"),
        alternative: field(object, "alternative"),
        screenshot: field(object, "screenshot"),
        window_text: field(object, "windowText"),
        selection_role: field(object, "selectionRole"),
        per_turn_operators: field(object, "perTurnOperators"),
        translation_policy: field(object, "translationPolicy"),
        llm_enabled: field(object, "llmEnabled"),
        llm_provider: field(object, "llmProvider"),
        llm_model: field(object, "llmModel"),
        llm_streaming: field(object, "llmStreaming"),
        voice_commands: field(object, "voiceCommands"),
        alt_llm_provider: field(object, "altLlmProvider"),
        alt_llm_model: field(object, "altLlmModel"),
        alt2_llm_provider: field(object, "alt2LlmProvider"),
        alt2_llm_model: field(object, "alt2LlmModel"),
        hotkey_enabled: field(object, "hotkeyEnabled"),
        hotkey: field(object, "hotkey"),
        ask_hotkey: field(object, "askHotkey"),
        turn_shortcuts: None,
        voice_hotkey: None,
        mac_sound: None,
        selection_hotkey_enabled: field(object, "selectionHotkeyEnabled"),
        selection_hotkey: field(object, "selectionHotkey"),
        window_width: field(object, "windowWidth"),
        window_height: field(object, "windowHeight"),
        monitor_sidebar_expanded: field(object, "monitorSidebarExpanded"),
        settings_expanded: field(object, "settingsExpanded"),
        selected_monitor_tab: field(object, "selectedMonitorTab"),
        selected_events_filter: field(object, "selectedEventsFilter"),
        compact_window: field(object, "compactWindow"),
        appearance: field(object, "appearance"),
        overlay_always_visible: field(object, "overlayAlwaysVisible"),
        push_to_act: field(object, "pushToAct"),
        overlay_position: field(object, "overlayPosition"),
        reset_overlay_position: field(object, "resetOverlayPosition"),
        experimental_operators: field(object, "experimentalOperators"),
        meeting: field(object, "meeting"),
        hands_free: field(object, "handsFree"),
        voice_filter: field(object, "voiceFilter"),
        balance_alert: field(object, "balanceAlert"),
        pinned_operators: field(object, "pinnedOperators"),
    }
}

/// `path` as Swift errors print it.
pub fn printed(path: &Path) -> String {
    swift_compat::path_string(path)
}
