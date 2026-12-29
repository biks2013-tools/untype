//! Port of Tests/UntypeMacTests/MeetingTranscriptTests.swift
//!
//! The other tests of the file are in untype-core.
#![cfg(feature = "data")]

mod data_support;

use data_support::{merged, remove_setting, text};
use untype_core::meeting_transcript::MeetingTranscriptLanguage;
use untype_core::swift_compat;
use untype_mac::untype_ui_settings::{
    MeetingPreferences, UntypeUISettings, UntypeUISettingsPatch, UntypeUISettingsStore,
};

#[test]
fn meeting_preferences_default_to_english_and_three_minutes_and_round_trip() {
    let defaults = UntypeUISettings::default().meeting;
    assert_eq!(defaults.transcript_language(), Ok(MeetingTranscriptLanguage::English));
    assert_eq!(defaults.silence_minutes, 3);
    assert_eq!(defaults.folder_url().file_name().unwrap(), "untype Meetings");

    let home = tempfile::tempdir().unwrap();
    let changed = merged(UntypeUISettingsPatch {
        meeting: Some(MeetingPreferences {
            language: "original".to_string(),
            silence_minutes: 5,
            folder: text("~/Calls"),
            ..Default::default()
        }),
        ..Default::default()
    });
    UntypeUISettingsStore::save_with(&changed, home.path()).unwrap();
    let loaded = UntypeUISettingsStore::load_with(home.path()).unwrap().meeting;
    assert_eq!(loaded.transcript_language(), Ok(MeetingTranscriptLanguage::Original));
    assert_eq!(loaded.silence_minutes, 5);
    assert!(swift_compat::path_string(&loaded.folder_url()).ends_with("/Calls"));

    // A state file written before the setting existed loads the defaults.
    remove_setting(home.path(), "meeting");
    assert_eq!(UntypeUISettingsStore::load_with(home.path()).unwrap().meeting, MeetingPreferences::default());

    let french = MeetingPreferences { language: "fr".to_string(), ..Default::default() };
    assert!(french.transcript_language().is_err());
}
