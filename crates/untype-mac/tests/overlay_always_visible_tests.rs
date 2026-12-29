//! Port of Tests/UntypeMacTests/OverlayAlwaysVisibleTests.swift
#![cfg(feature = "data")]

mod data_support;

use data_support::{merged, remove_setting, text};
use untype_mac::untype_ui_settings::{
    UntypeOverlayPosition, UntypeUISettings, UntypeUISettingsPatch, UntypeUISettingsStore,
};

#[test]
fn overlay_always_visible_defaults_off_and_round_trips() {
    assert!(!UntypeUISettings::default().overlay_always_visible);

    let home = tempfile::tempdir().unwrap();
    let changed = merged(UntypeUISettingsPatch { overlay_always_visible: Some(true), ..Default::default() });
    assert!(changed.overlay_always_visible);
    UntypeUISettingsStore::save_with(&changed, home.path()).unwrap();
    assert!(UntypeUISettingsStore::load_with(home.path()).unwrap().overlay_always_visible);

    // A state file written before the setting existed loads with it off.
    remove_setting(home.path(), "overlayAlwaysVisible");
    assert!(!UntypeUISettingsStore::load_with(home.path()).unwrap().overlay_always_visible);
}

#[test]
fn overlay_position_is_remembered_and_can_be_reset() {
    assert_eq!(UntypeUISettings::default().overlay_position, None);

    let home = tempfile::tempdir().unwrap();
    let position = UntypeOverlayPosition::new(120.0, 640.0);
    let placed = merged(UntypeUISettingsPatch { overlay_position: Some(position), ..Default::default() });
    UntypeUISettingsStore::save_with(&placed, home.path()).unwrap();
    let loaded = UntypeUISettingsStore::load_with(home.path()).unwrap();
    assert_eq!(loaded.overlay_position, Some(position));

    // Unrelated changes keep the position; a reset forgets it.
    let dark = UntypeUISettingsPatch { appearance: text("dark"), ..Default::default() };
    assert_eq!(loaded.merged(&dark).unwrap().overlay_position, loaded.overlay_position);
    let reset = loaded
        .merged(&UntypeUISettingsPatch { reset_overlay_position: Some(true), ..Default::default() })
        .unwrap();
    assert_eq!(reset.overlay_position, None);
    UntypeUISettingsStore::save_with(&reset, home.path()).unwrap();
    assert_eq!(UntypeUISettingsStore::load_with(home.path()).unwrap().overlay_position, None);
}
