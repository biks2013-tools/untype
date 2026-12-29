//! Port of Tests/UntypeMacTests/MeetingOnlyMyVoiceTests.swift
//!
//! The other tests of the file are in untype-core.
#![cfg(feature = "data")]

use untype_core::swift_json::{self, Options};
use untype_mac::untype_ui_settings::MeetingPreferences;

#[test]
fn meeting_only_my_voice_is_off_by_default_and_stored() {
    assert!(!MeetingPreferences::default().keeps_only_my_voice());
    let old: MeetingPreferences = serde_json::from_str(r#"{"language":"en","silenceMinutes":3}"#).unwrap();
    assert!(old.only_my_voice.is_none() && !old.keeps_only_my_voice());
    let meeting = MeetingPreferences { only_my_voice: Some(true), ..Default::default() };
    let json = swift_json::encode(&meeting, Options::NONE).unwrap();
    let stored: MeetingPreferences = serde_json::from_str(&json).unwrap();
    assert!(stored.keeps_only_my_voice());
}
