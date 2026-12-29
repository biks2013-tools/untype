//! Port of Tests/UntypeMacTests/VoiceCommandsToggleTests.swift
//!
//! The tests of `ConfigResolver` and the state machine are in untype-core.
#![cfg(feature = "data")]

mod data_support;

use data_support::{merged, remove_setting};
use untype_mac::untype_ui_settings::{UntypeUISettings, UntypeUISettingsPatch, UntypeUISettingsStore};

fn off() -> UntypeUISettings {
    merged(UntypeUISettingsPatch { voice_commands: Some(false), ..Default::default() })
}

#[test]
fn ui_settings_voice_commands_default_on_and_reach_session_arguments() {
    let base = UntypeUISettings::default();
    assert!(base.voice_commands);
    assert!(base.session_arguments().unwrap().contains(&"--voice-commands".to_string()));

    assert!(!off().voice_commands);
    assert!(off().session_arguments().unwrap().contains(&"--no-voice-commands".to_string()));
}

#[test]
fn ui_settings_store_round_trips_voice_commands_and_defaults_older_state_to_on() {
    let temp = tempfile::tempdir().unwrap();
    UntypeUISettingsStore::save_with(&off(), temp.path()).unwrap();
    assert!(!UntypeUISettingsStore::load_with(temp.path()).unwrap().voice_commands);

    remove_setting(temp.path(), "voiceCommands");
    assert!(UntypeUISettingsStore::load_with(temp.path()).unwrap().voice_commands);
}
