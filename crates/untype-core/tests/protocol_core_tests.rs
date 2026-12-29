//! Port of Tests/UntypeCoreTests/ProtocolCoreTests.swift
#![cfg(feature = "protocol")]

use std::sync::Arc;

use serde_json::Value;
use untype_core::protocol_jsonl_writer::{JsonlProtocolWriter, ProtocolEvent, ProtocolLanguage};
use untype_core::protocol_marker_matcher::*;
use untype_core::protocol_settings_store::*;
use untype_core::protocol_state_machine::*;
use untype_core::resolved_config::*;
use untype_core::stream_writer::MemoryOutput;

fn markers() -> MarkerConfig {
    MarkerConfig::new(
        "command",
        "command send",
        vec!["τέλος εντολής".to_string()],
        "command cancel",
        "literal phrase",
    )
}

fn operators_off() -> OperatorState {
    OperatorState::new(false, false, false, false)
}

fn kind(text: &str) -> Option<MarkerKind> {
    find_first_marker(text, &marker_definitions(&markers())).map(|found| found.kind)
}

#[test]
fn marker_matcher_normalizes_case_accents_and_punctuation() {
    assert_eq!(normalize_ordinary_marker("Τέλος,   Εντολής!"), "τελοσ εντολησ");
    assert_eq!(kind("κείμενο ΤΕΛΟΣ ΕΝΤΟΛΗΣ."), Some(MarkerKind::SectionEnd));
}

#[test]
fn marker_matcher_prefers_longer_marker_at_same_start() {
    assert_eq!(kind("command refine"), Some(MarkerKind::StateCommand));
    assert_eq!(kind("this commandment is text"), None);
    assert_eq!(kind("please command send"), Some(MarkerKind::SectionEnd));
}

#[test]
fn marker_matcher_strips_markers_and_state_command_arguments_for_display() {
    let definitions = marker_definitions(&markers());

    let visible = strip_markers_for_display("hello command refine world command send", &definitions);

    assert_eq!(visible, "hello world");
}

#[test]
fn state_machine_updates_operators_and_reports_status() {
    let state_machine = VoiceCommandStateMachine::new(&markers(), operators_off(), TranslationPolicy::ToEnglish);

    let refine = state_machine.process_final("command refine");
    state_machine.process_final("command translate");
    state_machine.process_final("command clipboard");
    state_machine.process_final("command input");
    let status = state_machine.process_final("command status");

    assert!(refine.actions.contains(&ProtocolAction::StateChanged {
        key: OperatorKey::Refine,
        value: true,
        target_policy: None
    }));
    assert_eq!(state_machine.state(), OperatorState::new(true, true, true, true));
    assert!(status.actions.contains(&ProtocolAction::StatusReported(ProtocolStatusReport {
        operators: OperatorState::new(true, true, true, true),
        translation_policy: TranslationPolicy::ToEnglish,
        pending_section: false
    })));
}

#[test]
fn state_machine_submits_sections_and_keeps_section_ids_stable_across_segments() {
    let state_machine = VoiceCommandStateMachine::new(
        &markers(),
        OperatorState::new(true, false, false, false),
        TranslationPolicy::Opposite,
    );

    assert!(state_machine.process_final("Open the").actions.is_empty());
    let result = state_machine.process_final("design docs. command send");

    assert!(result.actions.contains(&ProtocolAction::SectionSubmitted {
        section_id: "sec_000001".to_string(),
        raw_text: "Open the design docs.".to_string(),
        operators: vec![OperatorKey::Refine]
    }));
}

#[test]
fn state_machine_matches_greek_section_end_across_final_segments() {
    let state_machine = VoiceCommandStateMachine::new(&markers(), operators_off(), TranslationPolicy::Opposite);

    assert!(state_machine.process_final("γράψε αυτό τέλος").actions.is_empty());
    let result = state_machine.process_final("εντολής");

    assert!(result.actions.contains(&ProtocolAction::SectionSubmitted {
        section_id: "sec_000001".to_string(),
        raw_text: "γράψε αυτό".to_string(),
        operators: vec![]
    }));
}

#[test]
fn state_machine_cancels_or_submits_pending_section_on_shutdown() {
    let cancel_machine = VoiceCommandStateMachine::new(&markers(), operators_off(), TranslationPolicy::Opposite);
    cancel_machine.process_final("unsubmitted text");

    let submit_machine = VoiceCommandStateMachine::new(
        &markers(),
        OperatorState::new(true, false, false, false),
        TranslationPolicy::Opposite,
    );
    submit_machine.process_final("hotkey dictated text");

    assert_eq!(
        cancel_machine.drain_for_shutdown(DrainForShutdownOptions::default()),
        [ProtocolAction::SectionCancelled {
            section_id: "sec_000001".to_string(),
            reason: SectionCancelReason::Shutdown
        }]
    );
    assert_eq!(
        submit_machine.drain_for_shutdown(DrainForShutdownOptions::new(true)),
        [ProtocolAction::SectionSubmitted {
            section_id: "sec_000001".to_string(),
            raw_text: "hotkey dictated text".to_string(),
            operators: vec![OperatorKey::Refine]
        }]
    );
}

fn written(events: &[ProtocolEvent]) -> Vec<Value> {
    let output = Arc::new(MemoryOutput::new());
    let writer = JsonlProtocolWriter::new(output.clone());
    for event in events {
        writer.write(event).unwrap();
    }
    output.text().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
}

fn streaming_progress(section_id: &str, accumulated_text: &str) -> ProtocolEvent {
    ProtocolEvent::StreamingProgress {
        section_id: section_id.to_string(),
        accumulated_text: accumulated_text.to_string(),
    }
}

#[test]
fn streaming_progress_event_serializes_to_expected_jsonl_shape() {
    let events = written(&[streaming_progress("sec_000001", "Hello, world")]);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["type"], "streaming.progress");
    assert_eq!(events[0]["section_id"], "sec_000001");
    assert_eq!(events[0]["accumulated_text"], "Hello, world");
    // Must contain seq
    assert_eq!(events[0]["seq"], 1);
    // Must NOT contain fields from other events (e.g. no output_text, no raw_text)
    assert!(events[0].get("output_text").is_none());
    assert!(events[0].get("raw_text").is_none());
}

#[test]
fn streaming_progress_event_serializes_empty_accumulated_text() {
    let events = written(&[streaming_progress("sec_000099", "")]);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["type"], "streaming.progress");
    assert_eq!(events[0]["section_id"], "sec_000099");
    assert_eq!(events[0]["accumulated_text"], "");
}

#[test]
fn streaming_progress_event_does_not_affect_section_processed_shape() {
    // Regression: existing sectionProcessed serialization must be unchanged.
    let events = written(&[
        streaming_progress("sec_000001", "partial text"),
        ProtocolEvent::SectionProcessed {
            section_id: "sec_000001".to_string(),
            operators: vec![OperatorKey::Refine],
            raw_text: "raw input".to_string(),
            refined_text: Some("refined output".to_string()),
            source_language: Some(ProtocolLanguage::English),
            target_language: None,
            output_text: "refined output".to_string(),
        },
    ]);
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["type"], "streaming.progress");
    assert_eq!(events[1]["type"], "section.processed");
    assert_eq!(events[1]["output_text"], "refined output");
    assert_eq!(events[1]["raw_text"], "raw input");
    assert_eq!(events[1]["refined_text"], "refined output");
    // seq must be monotonically increasing
    assert!(events[0]["seq"].as_i64().unwrap() < events[1]["seq"].as_i64().unwrap());
}

#[test]
fn jsonl_protocol_writer_emits_monotonic_seq_values() {
    let events = written(&[
        ProtocolEvent::SessionStarted,
        ProtocolEvent::StateChanged { key: OperatorKey::Clipboard, value: true, target_policy: None },
        ProtocolEvent::SessionEnded { reason: "test".to_string() },
    ]);

    assert_eq!(events.len(), 3);
    assert_eq!(events[0]["type"], "session.started");
    assert_eq!(events[0]["seq"], 1);
    assert_eq!(events[1]["type"], "state.changed");
    assert_eq!(events[1]["key"], "clipboard");
    assert_eq!(events[1]["value"], true);
    assert_eq!(events[1]["seq"], 2);
    assert_eq!(events[2]["type"], "session.ended");
    assert_eq!(events[2]["seq"], 3);
}

#[test]
fn protocol_settings_store_saves_loads_and_applies_non_secret_state() {
    let temp = tempfile::tempdir().unwrap();
    let options = ProtocolSettingsStoreOptions::new("untype", temp.path());
    let snapshot =
        ProtocolSettingsSnapshot::new(OperatorState::new(true, false, true, true), TranslationPolicy::ToEnglish);

    save_persisted_protocol_settings(&snapshot, &options).unwrap();

    let raw = std::fs::read_to_string(protocol_settings_path(&options)).unwrap();
    assert!(raw.contains(r#""version" : 1"#));
    assert!(raw.contains(r#""translation_policy" : "to-en""#));
    assert!(!raw.contains("API_KEY"));
    assert_eq!(load_persisted_protocol_settings(&options).unwrap(), Some(snapshot));

    use ProtocolSettingSource::{Configured, Default};
    let config = ProtocolRuntimeConfig::new(
        InteractionMode::Dictation,
        markers(),
        operators_off(),
        TranslationPolicy::Opposite,
        None,
        ProtocolSettingSources::new(Default, Configured, Default, Default, Configured),
    );
    let applied = apply_persisted_protocol_settings(&config, Some(&snapshot));

    assert_eq!(applied.initial_operators, OperatorState::new(true, false, true, true));
    assert_eq!(applied.translation_policy, TranslationPolicy::Opposite);
    // Not in the Swift test: nothing saved changes nothing.
    assert_eq!(apply_persisted_protocol_settings(&config, None), config);
}

#[test]
fn protocol_settings_store_loads_old_state_without_input_as_off() {
    let temp = tempfile::tempdir().unwrap();
    let options = ProtocolSettingsStoreOptions::new("untype", temp.path());
    let path = protocol_settings_path(&options);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        &path,
        r#"{
  "version": 1,
  "saved_at": "2026-05-16T00:00:00.000Z",
  "protocol": {
    "operators": {
      "refine": true,
      "translate": false,
      "clipboard": true
    },
    "translation_policy": "opposite"
  }
}"#,
    )
    .unwrap();

    assert_eq!(
        load_persisted_protocol_settings(&options).unwrap(),
        Some(ProtocolSettingsSnapshot::new(
            OperatorState::new(true, false, true, false),
            TranslationPolicy::Opposite
        ))
    );
}

#[test]
fn a_slash_end_phrase_is_found_right_after_a_greek_phrase() {
    let definitions = [MarkerDefinition::new(MarkerKind::SectionEnd, vec!["τέλος".to_string(), "/send".to_string()])];

    assert_eq!(strip_markers_for_display("κείμενο τέλος.", &definitions), "κείμενο .");
    assert_eq!(strip_markers_for_display("κείμενο τέλος/send", &definitions), "κείμενο");
}
