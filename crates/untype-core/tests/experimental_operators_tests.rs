//! Port of Tests/UntypeMacTests/ExperimentalOperatorsTests.swift
//!
//! Here is the test of that file that only needs `OperatorKey`. Left for
//! `UntypeUISettings`: experimentalOperatorsDefaultOffAndUnavailable,
//! experimentalOperatorsStayOffWhileSwitchedOff,
//! experimentalOperatorsCanBeSwitchedOnWithTheSwitch,
//! switchingExperimentalOperatorsOffSwitchesThemOff,
//! experimentalOperatorsSwitchRoundTripsThroughTheStore.
#![cfg(feature = "protocol")]

use untype_core::protocol_state_machine::OperatorKey;

#[test]
fn experimental_operators_are_followup_selection_screenshot_window_text() {
    assert_eq!(
        OperatorKey::EXPERIMENTAL,
        [OperatorKey::Followup, OperatorKey::Selection, OperatorKey::Screenshot, OperatorKey::WindowText]
    );
    let experimental: Vec<OperatorKey> =
        OperatorKey::ALL_CASES.into_iter().filter(|key| key.is_experimental()).collect();
    assert_eq!(experimental, OperatorKey::EXPERIMENTAL);
    assert!(!OperatorKey::Refine.is_experimental());
}
