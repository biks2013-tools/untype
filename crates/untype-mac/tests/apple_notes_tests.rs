//! Port of Tests/UntypeMacTests/AppleNotesTests.swift
//!
//! The tests of the note's HTML are in untype-core.
#![cfg(feature = "data")]

use untype_core::swift_json::{self, Options};
use untype_mac::untype_ui_settings::MeetingPreferences;

#[test]
fn the_apple_notes_switch_is_off_until_the_user_sets_it() {
    assert!(!MeetingPreferences::default().saves_to_apple_notes());
    let old: MeetingPreferences = serde_json::from_str(r#"{"language":"en","silenceMinutes":3}"#).unwrap();
    assert!(!old.saves_to_apple_notes());
    let on = MeetingPreferences { apple_notes: Some(true), ..old };
    let back: MeetingPreferences =
        serde_json::from_str(&swift_json::encode(&on, Options::NONE).unwrap()).unwrap();
    assert!(back.saves_to_apple_notes());
}

#[cfg(feature = "audio")]
#[test]
fn a_handler_of_a_script_gets_its_text_parameters_in_order() {
    use untype_mac::apple_notes_writer::AppleNotesWriter;

    // The same call the note is made with, on a script that touches no app.
    let source = r#"on joinThem(partOne, partTwo)
    return partOne & "|" & partTwo
end joinThem"#;
    let long = "λόγια with \"quotes\" and <tags>\n".repeat(2_000);
    let result = AppleNotesWriter::call(source, "joinThem", &["untype", &long]).unwrap();
    assert_eq!(result, Some(format!("untype|{long}")));
}

#[cfg(feature = "audio")]
#[test]
fn a_script_error_is_reported_with_its_message() {
    use untype_mac::apple_notes_writer::{AppleNotesWriter, Failure};

    let source = "on failNow(reason)\n    error reason number 42\nend failNow";
    assert_eq!(
        AppleNotesWriter::call(source, "failNow", &["the reason"]),
        Err(Failure { message: "Apple Notes: the reason (42)".to_string() })
    );
}
