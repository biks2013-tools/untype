//! Port of Tests/UntypeMacTests/ExperimentalOperatorsTests.swift
//!
//! experimentalOperatorsAreFollowupSelectionScreenshotWindowText is in
//! untype-core.
#![cfg(feature = "data")]

mod data_support;

use data_support::merged;
use untype_core::protocol_state_machine::OperatorKey;
use untype_mac::untype_ui_settings::{UntypeUISettings, UntypeUISettingsPatch, UntypeUISettingsStore};

fn experimental(value: bool) -> UntypeUISettingsPatch {
    UntypeUISettingsPatch { experimental_operators: Some(value), ..Default::default() }
}

#[test]
fn experimental_operators_default_off_and_unavailable() {
    let settings = UntypeUISettings::default();
    assert!(!settings.experimental_operators);
    for key in OperatorKey::ALL_CASES {
        assert_eq!(settings.is_available(key), !key.is_experimental());
    }
}

#[test]
fn experimental_operators_stay_off_while_switched_off() {
    let mut settings = UntypeUISettings::default();
    for key in OperatorKey::EXPERIMENTAL {
        settings = settings.merged(&UntypeUISettings::operator_patch(key, true)).unwrap();
        assert!(!settings.value_of(key));
    }
    // The others are not touched.
    settings = settings.merged(&UntypeUISettings::operator_patch(OperatorKey::Refine, true)).unwrap();
    assert!(settings.refine);
}

#[test]
fn experimental_operators_can_be_switched_on_with_the_switch() {
    let mut settings = merged(experimental(true));
    for key in OperatorKey::EXPERIMENTAL {
        assert!(settings.is_available(key));
        assert!(!settings.value_of(key));
        settings = settings.merged(&UntypeUISettings::operator_patch(key, true)).unwrap();
        assert!(settings.value_of(key));
    }
}

#[test]
fn switching_experimental_operators_off_switches_them_off() {
    let on = merged(UntypeUISettingsPatch {
        refine: Some(true),
        followup: Some(true),
        selection: Some(true),
        screenshot: Some(true),
        window_text: Some(true),
        ..experimental(true)
    });
    assert!(on.followup && on.selection && on.screenshot && on.window_text);
    let off = on.merged(&experimental(false)).unwrap();
    assert!(!off.followup && !off.selection && !off.screenshot && !off.window_text);
    assert!(off.refine);
    // Back on: they stay off until the user switches each one on.
    let again = off.merged(&experimental(true)).unwrap();
    assert!(!again.followup && !again.selection && !again.screenshot && !again.window_text);
}

#[test]
fn experimental_operators_switch_round_trips_through_the_store() {
    let home = tempfile::tempdir().unwrap();
    let changed = merged(UntypeUISettingsPatch { selection: Some(true), ..experimental(true) });
    UntypeUISettingsStore::save_with(&changed, home.path()).unwrap();
    let loaded = UntypeUISettingsStore::load_with(home.path()).unwrap();
    assert!(loaded.experimental_operators);
    assert!(loaded.selection);
}
