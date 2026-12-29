//! Port of Tests/UntypeMacTests/UntypeUISettingsTests.swift
#![cfg(feature = "data")]

mod data_support;

use data_support::{merged, shell, strings, text, write_state};
use serde_json::Value;
use untype_core::protocol_settings_store::{ProtocolSettingsStoreOptions, save_persisted_protocol_settings};
use untype_core::protocol_state_machine::ProtocolSettingsSnapshot;
use untype_core::resolved_config::{OperatorState, TranslationPolicy};
use untype_core::soniox_balance::BalanceAlertPreferences;
use untype_core::transcription_session_types::AudioActivitySnapshot;
use untype_core::untype_error::UntypeError;
use untype_mac::mac_os_permission_status::UntypePermissionStatus;
use untype_mac::untype_ui_settings::{
    UntypeUIAudioStatusFormatter, UntypeUIControlAvailability, UntypeUISettings, UntypeUISettingsPatch,
    UntypeUISettingsStore,
};

/// The state file the older-version tests write, with the tab given.
fn older_state(saved_at: &str, selected_monitor_tab: &str) -> String {
    format!(
        r#"{{
  "version" : 1,
  "saved_at" : "{saved_at}",
  "settings" : {{
    "clipboard" : false,
    "endpointDetection" : true,
    "focusedInput" : false,
    "hotkey" : "Control+`",
    "hotkeyEnabled" : false,
    "languages" : [
      "el",
      "en"
    ],
    "llmEnabled" : true,
    "llmModel" : "gpt-5.4",
    "llmProvider" : "azure-openai",
    "model" : "stt-rt-v5",
    "protocolMode" : "dictation",
    "provider" : "soniox",
    "refine" : false,
    "sampleRate" : 16000,
    "selectedMonitorTab" : "{selected_monitor_tab}",
    "settingsExpanded" : true,
    "translate" : false,
    "translationPolicy" : "opposite",
    "windowHeight" : 760,
    "windowWidth" : 1180
  }}
}}"#
    )
}

#[test]
fn ui_settings_session_arguments_do_not_contain_secrets_or_statuses() {
    let settings = merged(UntypeUISettingsPatch {
        provider: text("elevenlabs"),
        languages: Some(strings(&["auto"])),
        quick_close: Some(true),
        refine: Some(true),
        clipboard: Some(true),
        hotkey_enabled: Some(true),
        hotkey: text("Command+`"),
        ..Default::default()
    });

    let args = settings.session_arguments().unwrap();
    let contains = |argument: &str| args.iter().any(|other| other == argument);

    assert!(contains("--stt-provider"));
    assert!(contains("elevenlabs"));
    assert!(contains("--clipboard-default"));
    assert!(contains("on"));
    assert!(contains("--quick-close"));
    assert!(!contains("ELEVENLABS_API_KEY"));
    assert!(!contains(&settings.api_key_status));
    assert!(!contains(&settings.storage_status));
}

#[test]
fn ui_settings_default_llm_streaming_is_off() {
    assert!(!UntypeUISettings::default().llm_streaming);
}

fn streaming(value: bool) -> UntypeUISettingsPatch {
    UntypeUISettingsPatch { llm_streaming: Some(value), ..Default::default() }
}

#[test]
fn ui_settings_merge_applies_llm_streaming_patch() {
    let enabled = merged(streaming(true));
    assert!(enabled.llm_streaming);

    let disabled = enabled.merged(&streaming(false)).unwrap();
    assert!(!disabled.llm_streaming);

    let unchanged = enabled.merged(&UntypeUISettingsPatch { refine: Some(true), ..Default::default() }).unwrap();
    assert!(unchanged.llm_streaming);
}

#[test]
fn ui_settings_session_arguments_emit_llm_streaming_flag() {
    let streaming_args = merged(streaming(true)).session_arguments().unwrap();
    assert!(streaming_args.contains(&"--llm-streaming".to_string()));
    assert!(!streaming_args.contains(&"--no-llm-streaming".to_string()));

    let non_streaming_args = merged(streaming(false)).session_arguments().unwrap();
    assert!(non_streaming_args.contains(&"--no-llm-streaming".to_string()));
    assert!(!non_streaming_args.contains(&"--llm-streaming".to_string()));
}

#[test]
fn ui_settings_store_loads_a_state_file_written_with_the_retired_hotkey_mode_key() {
    let temp = tempfile::tempdir().unwrap();
    let saved =
        merged(UntypeUISettingsPatch { hotkey_enabled: Some(true), hotkey: text("F16"), ..Default::default() });
    UntypeUISettingsStore::save_with(&saved, temp.path()).unwrap();
    let url = UntypeUISettingsStore::path_with(temp.path());
    let mut object: Value = serde_json::from_slice(&std::fs::read(&url).unwrap()).unwrap();
    object["hotkeyHoldToTalk"] = false.into();
    std::fs::write(&url, serde_json::to_vec(&object).unwrap()).unwrap();

    let loaded = UntypeUISettingsStore::load_with(temp.path()).unwrap();

    assert!(loaded.hotkey_enabled);
    assert_eq!(loaded.hotkey, "F16");
}

#[test]
fn ui_settings_store_round_trips_llm_streaming() {
    let temp = tempfile::tempdir().unwrap();
    UntypeUISettingsStore::save_with(&merged(streaming(true)), temp.path()).unwrap();
    assert!(UntypeUISettingsStore::load_with(temp.path()).unwrap().llm_streaming);
}

#[test]
fn ui_settings_load_defaults_llm_streaming_off_for_older_persisted_state() {
    let temp = tempfile::tempdir().unwrap();
    write_state(temp.path(), &older_state("2026-05-26T10:00:00Z", "transcript"));

    let loaded = UntypeUISettingsStore::load_with(temp.path()).unwrap();

    assert!(!loaded.llm_streaming);
}

#[test]
fn ui_settings_store_persists_only_non_secret_fields() {
    let temp = tempfile::tempdir().unwrap();
    let mut settings = merged(UntypeUISettingsPatch {
        provider: text("soniox"),
        model: text("stt-rt-v5"),
        languages: Some(strings(&["el", "en"])),
        quick_close: Some(true),
        hotkey_enabled: Some(true),
        hotkey: text("Control+`"),
        window_width: Some(1320.0),
        window_height: Some(840.0),
        monitor_sidebar_expanded: Some(false),
        settings_expanded: Some(false),
        selected_monitor_tab: text("events"),
        ..Default::default()
    });
    settings.api_key_name = "SONIOX_API_KEY".to_string();
    settings.api_key_status = "configured".to_string();
    settings.storage_status = "shell env".to_string();
    settings.expiry_status = "2026-06-01".to_string();
    settings.microphone_status = "authorized".to_string();
    settings.accessibility_status = "trusted".to_string();

    UntypeUISettingsStore::save_with(&settings, temp.path()).unwrap();
    let raw = std::fs::read_to_string(UntypeUISettingsStore::path_with(temp.path())).unwrap();
    let loaded = UntypeUISettingsStore::load_with(temp.path()).unwrap();

    assert_eq!(loaded.provider, "soniox");
    assert!(loaded.hotkey_enabled);
    assert!(loaded.quick_close);
    assert_eq!(loaded.window_width, 1320.0);
    assert_eq!(loaded.window_height, 840.0);
    assert!(!loaded.monitor_sidebar_expanded);
    assert!(!loaded.settings_expanded);
    assert_eq!(loaded.selected_monitor_tab, "events");
    for present in [
        "\"windowWidth\"",
        "\"windowHeight\"",
        "\"monitorSidebarExpanded\"",
        "\"settingsExpanded\"",
        "\"selectedMonitorTab\"",
        "\"quickClose\"",
        "\"push_to_talk\"",
    ] {
        assert!(raw.contains(present), "{present}");
    }
    for absent in ["configured", "shell env", "2026-06-01", "SONIOX_API_KEY", "authorized", "trusted"] {
        assert!(!raw.contains(absent), "{absent}");
    }
}

#[test]
fn ui_settings_store_rejects_invalid_persisted_monitor_tab() {
    let temp = tempfile::tempdir().unwrap();
    write_state(temp.path(), &older_state("2026-05-25T10:00:00Z", "diagnostics"));
    assert!(UntypeUISettingsStore::load_with(temp.path()).is_err());
}

fn tab(name: &str) -> UntypeUISettingsPatch {
    UntypeUISettingsPatch { selected_monitor_tab: text(name), ..Default::default() }
}

#[test]
fn ui_settings_accepts_history_as_persisted_monitor_tab() {
    let temp = tempfile::tempdir().unwrap();
    UntypeUISettingsStore::save_with(&merged(tab("history")), temp.path()).unwrap();
    assert_eq!(UntypeUISettingsStore::load_with(temp.path()).unwrap().selected_monitor_tab, "history");
}

#[test]
fn ui_settings_open_history_for_the_removed_transcript_tab() {
    // The Transcript tab was removed in build 93: a state file saved with
    // it selected opens History, and History is the tab of a new install.
    assert_eq!(merged(tab("transcript")).selected_monitor_tab, "history");
    assert_eq!(UntypeUISettings::default().selected_monitor_tab, "history");
}

#[test]
fn ui_settings_load_for_ui_preserves_persisted_window_and_monitor_state() {
    let temp = tempfile::tempdir().unwrap();
    let settings = merged(UntypeUISettingsPatch {
        window_width: Some(1440.0),
        window_height: Some(900.0),
        monitor_sidebar_expanded: Some(false),
        settings_expanded: Some(false),
        selected_monitor_tab: text("events"),
        ..Default::default()
    });
    UntypeUISettingsStore::save_with(&settings, temp.path()).unwrap();

    let result = UntypeUISettingsStore::load_for_ui_with(
        temp.path(),
        temp.path(),
        &shell(&[("SONIOX_API_KEY", "secret-value")]),
        &|| UntypePermissionStatus::new("authorized", "trusted"),
    );

    assert_eq!(result.settings.window_width, 1440.0);
    assert_eq!(result.settings.window_height, 900.0);
    assert!(!result.settings.monitor_sidebar_expanded);
    assert!(!result.settings.settings_expanded);
    assert_eq!(result.settings.selected_monitor_tab, "events");
}

#[test]
fn ui_settings_load_supports_older_persisted_state_without_quick_close() {
    let temp = tempfile::tempdir().unwrap();
    write_state(temp.path(), &older_state("2026-05-26T10:00:00Z", "transcript"));

    let loaded = UntypeUISettingsStore::load_with(temp.path()).unwrap();

    assert!(!loaded.quick_close);
}

#[test]
fn ui_settings_credential_refresh_reports_source_without_secret_value() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(
        temp.path().join(".env"),
        "SONIOX_API_KEY=secret-value\nSONIOX_API_KEY_EXPIRES_AT=2026-06-01\n",
    )
    .unwrap();

    let settings = UntypeUISettings::default().refreshing_credential_status_with(
        temp.path(),
        temp.path(),
        &shell(&[]),
        &UntypePermissionStatus::current,
    );

    assert_eq!(settings.api_key_name, "SONIOX_API_KEY");
    assert_eq!(settings.api_key_status, "configured");
    assert_eq!(settings.storage_status, "local .env");
    assert_eq!(settings.expiry_status, "2026-06-01");
}

#[test]
fn ui_settings_credential_refresh_includes_transient_permission_status() {
    let temp = tempfile::tempdir().unwrap();
    let settings = UntypeUISettings::default().refreshing_credential_status_with(
        temp.path(),
        temp.path(),
        &shell(&[("SONIOX_API_KEY", "secret-value")]),
        &|| UntypePermissionStatus::new("authorized", "not trusted"),
    );

    assert_eq!(settings.api_key_status, "configured");
    assert_eq!(settings.microphone_status, "authorized");
    assert_eq!(settings.accessibility_status, "not trusted");
}

#[test]
fn ui_settings_load_for_ui_derives_initial_state_from_config_chain() {
    let temp = tempfile::tempdir().unwrap();
    let user_config = temp.path().join(".tool-agents").join("untype");
    std::fs::create_dir_all(&user_config).unwrap();
    std::fs::write(
        user_config.join(".env"),
        "ELEVENLABS_API_KEY=xi-user-key\n\
         UNTYPE_STT_PROVIDER=elevenlabs\n\
         UNTYPE_MODEL=scribe_custom\n\
         UNTYPE_LANGUAGES=en\n\
         UNTYPE_INTERACTION_MODE=agent-protocol\n\
         UNTYPE_REFINE=false",
    )
    .unwrap();
    save_persisted_protocol_settings(
        &ProtocolSettingsSnapshot::new(OperatorState::new(true, true, false, true), TranslationPolicy::ToEnglish),
        &ProtocolSettingsStoreOptions::new("untype", temp.path()),
    )
    .unwrap();

    let result = UntypeUISettingsStore::load_for_ui_with(temp.path(), temp.path(), &shell(&[]), &|| {
        UntypePermissionStatus::new("authorized", "trusted")
    });

    assert_eq!(result.error_message, None);
    let settings = result.settings;
    assert_eq!(settings.provider, "elevenlabs");
    assert_eq!(settings.api_key_name, "ELEVENLABS_API_KEY");
    assert_eq!(settings.api_key_status, "configured");
    assert_eq!(settings.storage_status, "user .env");
    assert_eq!(settings.model, "scribe_custom");
    assert_eq!(settings.languages, ["en"]);
    assert_eq!(settings.protocol_mode, "agent-protocol");
    assert!(settings.refine);
    assert!(settings.translate);
    assert!(settings.focused_input);
    assert_eq!(settings.translation_policy, "to-en");
    assert!(!settings.llm_enabled);
    assert_eq!(settings.microphone_status, "authorized");
    assert_eq!(settings.accessibility_status, "trusted");
}

#[test]
fn ui_settings_load_for_ui_uses_inspection_mode_when_strict_llm_config_is_missing() {
    let temp = tempfile::tempdir().unwrap();

    let result = UntypeUISettingsStore::load_for_ui_with(
        temp.path(),
        temp.path(),
        &shell(&[("SONIOX_API_KEY", "shell-key")]),
        &|| UntypePermissionStatus::new("not determined", "not trusted"),
    );

    assert!(result.error_message.unwrap().contains("Azure OpenAI is enabled"));
    let settings = result.settings;
    assert_eq!(settings.provider, "soniox");
    assert_eq!(settings.api_key_status, "configured");
    assert_eq!(settings.storage_status, "shell env");
    assert!(settings.llm_enabled);
    assert_eq!(settings.llm_provider, "azure-openai");
    assert_eq!(settings.microphone_status, "not determined");
    assert_eq!(settings.accessibility_status, "not trusted");
}

fn hotkey(value: &str) -> UntypeUISettingsPatch {
    UntypeUISettingsPatch { hotkey: text(value), ..Default::default() }
}

#[test]
fn ui_settings_normalizes_source_style_hotkey_aliases() {
    assert_eq!(merged(hotkey("ctrl-Backquote")).hotkey, "Control+`");
}

#[test]
fn ui_settings_rejects_ambiguous_hotkey_modifiers() {
    assert_eq!(
        UntypeUISettings::default().merged(&hotkey("CommandOrControl+Command+`")).unwrap_err(),
        UntypeError::invalid_configuration(
            "CommandOrControl cannot be combined with explicit Command or Control modifiers."
        )
    );
}

#[test]
fn ui_control_availability_keeps_only_protocol_operators_editable_while_session_runs() {
    let idle = UntypeUIControlAvailability::new(false);
    let active = UntypeUIControlAvailability::new(true);

    assert!(idle.session_shaping_controls_enabled);
    assert!(idle.protocol_operator_controls_enabled);
    assert!(!active.session_shaping_controls_enabled);
    assert!(active.protocol_operator_controls_enabled);
}

#[test]
fn ui_audio_status_labels_push_to_talk_muted_audio_explicitly() {
    let label = |peak: f64, muted: bool| {
        UntypeUIAudioStatusFormatter::label(&AudioActivitySnapshot::new(peak, 2, muted))
    };
    assert_eq!(label(0.42, true), "muted by push-to-talk 42%");
    assert_eq!(label(0.01, false), "silent 1%");
    assert_eq!(label(0.25, false), "active 25%");
}

#[test]
fn hotkey_monitor_reconfiguration_only_for_hotkey_relevant_changes() {
    let base = UntypeUISettings::default();
    let changed = |next: &UntypeUISettings| UntypeUISettings::hotkey_monitor_configuration_changed(&base, next);

    let operator_toggle = UntypeUISettings { refine: !base.refine, ..base.clone() };
    assert!(!changed(&operator_toggle));

    let translate_toggle = UntypeUISettings {
        translate: !base.translate,
        clipboard: !base.clipboard,
        focused_input: !base.focused_input,
        ..base.clone()
    };
    assert!(!changed(&translate_toggle));

    let layout_change = UntypeUISettings { window_width: base.window_width + 100.0, ..base.clone() };
    assert!(!changed(&layout_change));

    let hotkey_change = UntypeUISettings { hotkey: "Control+F19".to_string(), ..base.clone() };
    assert!(changed(&hotkey_change));

    let enabled_change = UntypeUISettings { hotkey_enabled: !base.hotkey_enabled, ..base.clone() };
    assert!(changed(&enabled_change));
}

#[test]
fn pinned_operators_are_kept_in_chip_order_and_round_trip() {
    let temp = tempfile::tempdir().unwrap();
    let pinned =
        |letters: &[&str]| UntypeUISettingsPatch { pinned_operators: Some(strings(letters)), ..Default::default() };
    let settings = merged(pinned(&["I", "r", "T", "A", "R"]));
    assert_eq!(settings.pinned_operators, ["R", "T", "A", "I"]);
    assert!(UntypeUISettings::default().pinned_operators.is_empty());

    UntypeUISettingsStore::save_with(&settings, temp.path()).unwrap();
    let loaded = UntypeUISettingsStore::load_with(temp.path()).unwrap();
    assert_eq!(loaded.pinned_operators, ["R", "T", "A", "I"]);

    assert!(UntypeUISettings::default().merged(&pinned(&["Q"])).is_err());
}

#[test]
fn ui_settings_store_round_trips_low_balance_threshold() {
    let temp = tempfile::tempdir().unwrap();
    assert!(!UntypeUISettings::default().balance_alert.is_on());
    let settings = merged(UntypeUISettingsPatch {
        balance_alert: Some(BalanceAlertPreferences::new(Some(7.5))),
        ..Default::default()
    });

    UntypeUISettingsStore::save_with(&settings, temp.path()).unwrap();
    let loaded = UntypeUISettingsStore::load_with(temp.path()).unwrap();

    assert_eq!(loaded.balance_alert.threshold_usd, Some(7.5));
    assert!(loaded.balance_alert.is_on());
}
