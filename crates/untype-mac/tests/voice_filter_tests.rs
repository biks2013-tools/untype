//! Port of Tests/UntypeMacTests/VoiceFilterTests.swift
//!
//! The other tests of the file are in untype-core.
#![cfg(feature = "data")]

mod data_support;

use data_support::merged;
use untype_core::voice_filter::VoiceFilterPreferences;
use untype_mac::untype_ui_settings::{UntypeUISettings, UntypeUISettingsPatch};

/// The lines of the Swift test about `UntypeUISettings`; the others are in
/// untype-core.
#[test]
fn voice_filter_preferences_default_to_off() {
    assert_eq!(UntypeUISettings::default().voice_filter, VoiceFilterPreferences::default());
    let merged = merged(UntypeUISettingsPatch {
        voice_filter: Some(VoiceFilterPreferences::new(Some(true))),
        ..Default::default()
    });
    assert!(merged.voice_filter.is_on());
}
