//! Port of Tests/UntypeMacTests/WindowTextOperatorTests.swift
//!
//! Here is the part of windowTextOperatorIsPersistedAndConfigurable that
//! only needs the state machine's types; its last line needs
//! `UntypeUISettings`. The other tests need the window text reader or the
//! protocol controller.
#![cfg(feature = "protocol")]

use untype_core::protocol_state_machine::OperatorKey;
use untype_core::resolved_config::OperatorState;
use untype_core::swift_json;

#[test]
fn window_text_operator_is_persisted_and_configurable() {
    let state = OperatorState { window_text: true, ..OperatorState::new(true, false, false, true) };
    let encoded = swift_json::encode(&state, swift_json::Options::NONE).unwrap();
    let decoded: OperatorState = serde_json::from_str(&encoded).unwrap();
    assert!(decoded.window_text);
    let legacy = r#"{"refine":true,"translate":false,"clipboard":false,"input":true}"#;
    assert!(!serde_json::from_str::<OperatorState>(legacy).unwrap().window_text);
    assert_eq!(OperatorKey::from_raw("windowtext"), Some(OperatorKey::WindowText));
}
