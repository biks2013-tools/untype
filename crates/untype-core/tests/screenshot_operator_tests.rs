//! Port of Tests/UntypeMacTests/ScreenshotOperatorTests.swift
//!
//! Here is the part of screenshotOperatorSettingsRoundTrip that only needs
//! `OperatorState: Codable`; the rest of it needs `UntypeUISettings`. The
//! other tests need the protocol controller or `UntypeUISettings`.
#![cfg(feature = "protocol")]

use untype_core::resolved_config::OperatorState;
use untype_core::swift_json;

#[test]
fn screenshot_operator_settings_round_trip() {
    let state = OperatorState { screenshot: true, ..OperatorState::new(false, false, false, false) };
    let encoded = swift_json::encode(&state, swift_json::Options::NONE).unwrap();
    let decoded: OperatorState = serde_json::from_str(&encoded).unwrap();
    assert!(decoded.screenshot);
    let legacy: OperatorState =
        serde_json::from_str(r#"{"refine":true,"translate":false,"clipboard":false}"#).unwrap();
    assert!(!legacy.screenshot);
}
