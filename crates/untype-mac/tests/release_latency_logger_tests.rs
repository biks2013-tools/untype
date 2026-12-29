//! Port of Tests/UntypeMacTests/ReleaseLatencyLoggerTests.swift
#![cfg(feature = "data")]

use untype_mac::release_latency_logger::{
    ProtocolSubmissionSummary, ReleaseLatencyDurations, ReleaseLatencyFocusedInput, ReleaseLatencyJsonlLogger,
    ReleaseLatencyLogRecord, ReleaseLatencyLogWriting as _, ReleaseLatencyReleaseMarker, release_latency_milliseconds,
    release_latency_milliseconds_between,
};

#[test]
fn release_latency_jsonl_logger_appends_structured_privacy_safe_records() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join(".tool-agents").join("untype").join("release-latency.jsonl");
    let logger = ReleaseLatencyJsonlLogger::new(path.to_str().unwrap());
    let record = ReleaseLatencyLogRecord {
        schema_version: 1,
        turn_id: "turn-1".to_string(),
        release_timestamp: "2026-05-26T20:00:00.000Z".to_string(),
        trigger: "ui-hotkey-release".to_string(),
        stt_provider: "soniox".to_string(),
        quick_close: true,
        text_source: "quick_close_partial".to_string(),
        outcome: "delivered_to_focused_input".to_string(),
        total_ms: 12.5,
        durations_ms: ReleaseLatencyDurations {
            protocol_submission_ms: Some(8.0),
            protocol_operator_processing_ms: Some(7.0),
            refine_ms: Some(2.0),
            focused_input_ms: Some(3.0),
            ..Default::default()
        },
        sections_processed: 1,
        focused_input: ReleaseLatencyFocusedInput {
            attempted: true,
            ok: Some(true),
            method: Some("ax-value".to_string()),
            accessibility_trusted: Some(true),
            focused_element_available: Some(true),
            target_role: Some("AXTextArea".to_string()),
            ..Default::default()
        },
        error_code: None,
        error_message: None,
    };

    logger.append(&record).unwrap();
    logger.append(&record).unwrap();

    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text.lines().count(), 2);
    assert!(text.contains(r#""text_source":"quick_close_partial""#));
    assert!(text.contains(r#""focused_input":{"#));
    assert!(!text.contains("dictated secret"));
    assert!(!text.contains("processed secret"));
    assert!(!text.contains("api-key"));
}

#[test]
fn release_latency_jsonl_logger_reset_on_start_clears_existing_custom_path_once() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("custom").join("release-latency.jsonl");
    let path = path.to_str().unwrap();
    std::fs::create_dir_all(temp.path().join("custom")).unwrap();
    std::fs::write(path, "old record\n").unwrap();
    // Not in the Swift test: a copy kept by an earlier start gives way.
    std::fs::write(format!("{path}.previous"), "older record\n").unwrap();

    ReleaseLatencyJsonlLogger::reset_on_start_if_needed(path).unwrap();

    assert_eq!(std::fs::read_to_string(path).unwrap(), "");
    assert_eq!(std::fs::read_to_string(format!("{path}.previous")).unwrap(), "old record\n");

    let logger = ReleaseLatencyJsonlLogger::new(path);
    logger.append(&sample_release_latency_record("turn-1")).unwrap();

    std::fs::write(path, "replacement record\n").unwrap();
    ReleaseLatencyJsonlLogger::reset_on_start_if_needed(path).unwrap();

    assert_eq!(std::fs::read_to_string(path).unwrap(), "replacement record\n");
}

#[test]
fn release_latency_jsonl_logger_preserves_existing_log_when_reset_is_not_requested() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("release-latency.jsonl");
    std::fs::write(&path, "old record\n").unwrap();

    let logger = ReleaseLatencyJsonlLogger::new(path.to_str().unwrap());
    logger.append(&sample_release_latency_record("turn-2")).unwrap();

    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("old record\n"));
    assert!(text.contains(r#""turn_id":"turn-2""#));
}

/// Not in the Swift tests: the arithmetic the runtime does with these types.
#[test]
fn summaries_add_up_and_the_clock_runs_forward() {
    let mut summary = ProtocolSubmissionSummary { sections_processed: 1, refine_ms: Some(2.0), ..Default::default() };
    summary.merge(&ProtocolSubmissionSummary {
        sections_processed: 2,
        refine_ms: Some(1.5),
        ask_ms: Some(4.0),
        focused_input: Some(ReleaseLatencyFocusedInput::not_attempted()),
        ..Default::default()
    });
    summary.merge(&ProtocolSubmissionSummary::default());
    assert_eq!(
        summary,
        ProtocolSubmissionSummary {
            sections_processed: 3,
            refine_ms: Some(3.5),
            ask_ms: Some(4.0),
            focused_input: Some(ReleaseLatencyFocusedInput::not_attempted()),
            ..Default::default()
        }
    );
    assert_eq!(release_latency_milliseconds_between(1_000_000, 3_500_000), 2.5);
    let marker = ReleaseLatencyReleaseMarker::default();
    assert!(marker.detected_nanoseconds > 0);
    assert!((0.0..10_000.0).contains(&release_latency_milliseconds(marker.detected_nanoseconds)));
}

fn sample_release_latency_record(turn_id: &str) -> ReleaseLatencyLogRecord {
    ReleaseLatencyLogRecord {
        schema_version: 1,
        turn_id: turn_id.to_string(),
        release_timestamp: "2026-05-26T20:00:00.000Z".to_string(),
        trigger: "ui-hotkey-release".to_string(),
        stt_provider: "soniox".to_string(),
        quick_close: false,
        text_source: "provider_final".to_string(),
        outcome: "delivered_to_focused_input".to_string(),
        total_ms: 20.0,
        durations_ms: ReleaseLatencyDurations { focused_input_ms: Some(3.0), ..Default::default() },
        sections_processed: 1,
        focused_input: ReleaseLatencyFocusedInput::not_attempted(),
        error_code: None,
        error_message: None,
    }
}
