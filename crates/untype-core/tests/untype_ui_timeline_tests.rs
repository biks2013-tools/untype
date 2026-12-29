//! Port of Tests/UntypeCoreTests/UntypeUITimelineTests.swift
#![cfg(feature = "protocol")]

use untype_core::untype_ui_export::UntypeUIExportDocument;
use untype_core::untype_ui_timeline::*;

fn kinds(turn: &UntypeUITimelineTurn) -> Vec<UntypeUITimelineBubbleKind> {
    turn.bubbles.iter().map(|bubble| bubble.kind).collect()
}

const RAW_AND_PROCESSED: [UntypeUITimelineBubbleKind; 2] =
    [UntypeUITimelineBubbleKind::Raw, UntypeUITimelineBubbleKind::Processed];

#[test]
fn ui_timeline_groups_final_and_processed_output_by_turn() {
    let mut timeline = UntypeUITimelineState::default();

    timeline.update_partial("open the");
    timeline.commit_final_with("Open the design docs.", "en", Some("10:00:00"));
    timeline.commit_processed_with("Open the design documentation.", "refined", Some("10:00:01"));

    assert_eq!(timeline.partial(), None);
    assert_eq!(timeline.turns().len(), 1);
    assert!(!timeline.turns()[0].sealed);
    assert_eq!(kinds(&timeline.turns()[0]), RAW_AND_PROCESSED);
    assert_eq!(timeline.turns()[0].bubbles[0].label, "Dictated text");
    assert_eq!(timeline.turns()[0].bubbles[1].label, "Processed output");
}

#[test]
fn ui_timeline_appends_final_segments_and_seals_on_turn_boundary() {
    let mut timeline = UntypeUITimelineState::default();

    timeline.commit_final_with("Open the design docs.", "en", Some("10:00:00"));
    timeline.commit_final_with("Check provider status.", "en", Some("10:00:01"));
    timeline.seal_current_turn();
    timeline.commit_final_with("Start a new turn.", "en", Some("10:00:02"));

    assert_eq!(timeline.turns().len(), 2);
    assert!(timeline.turns()[0].sealed);
    assert_eq!(timeline.turns()[0].bubbles.len(), 1);
    assert_eq!(timeline.turns()[0].bubbles[0].text, "Open the design docs. Check provider status.");
    assert_eq!(timeline.turns()[1].bubbles[0].text, "Start a new turn.");
}

#[test]
fn ui_timeline_clear_removes_visible_transcript_without_accepting_dangling_processed_output() {
    let mut timeline = UntypeUITimelineState::default();

    timeline.commit_final_with("Keep this visible.", "en", Some("10:00:00"));
    timeline.clear();
    timeline.commit_processed_with("This should not reappear.", "refined", Some("10:00:01"));

    assert!(timeline.turns().is_empty());
    assert_eq!(timeline.partial(), None);
    assert_eq!(timeline.visible_item_count(), 0);
    assert!(timeline.cleared_since_raw());
}

#[test]
fn ui_timeline_clear_partial_preserves_release_transcript_and_history() {
    let mut timeline = UntypeUITimelineState::default();

    timeline.commit_final_with("This is what I said.", "committed", Some("10:00:00"));
    timeline.commit_processed_with("This is the refined output.", "refined", Some("10:00:01"));
    timeline.update_partial("stale warm-session partial");

    timeline.clear_partial();

    assert_eq!(timeline.partial(), None);
    assert_eq!(timeline.turns().len(), 1);
    assert_eq!(kinds(&timeline.turns()[0]), RAW_AND_PROCESSED);
    assert_eq!(timeline.turns()[0].bubbles[0].text, "This is what I said.");
    assert_eq!(timeline.turns()[0].bubbles[1].text, "This is the refined output.");
    assert_eq!(timeline.visible_item_count(), 2);

    let history = timeline.conversation_history();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].user_text.as_deref(), Some("This is what I said."));
    assert_eq!(history[0].records.len(), 1);
    assert_eq!(history[0].records[0].text, "This is the refined output.");
}

#[test]
fn ui_timeline_exports_committed_turns_and_live_partial_in_reading_order() {
    let mut timeline = UntypeUITimelineState::default();

    timeline.commit_final_with("Open the design docs.", "en", Some("10:00:00"));
    timeline.commit_processed_with("Open the design documentation.", "refined", Some("10:00:01"));
    timeline.seal_current_turn();
    timeline.update_partial("starting next request");

    assert_eq!(
        timeline.export_plain_text(),
        "Turn 1 | 10:00:00 | closed
[Dictated text | en]
Open the design docs.
[Processed output | refined]
Open the design documentation.

Live partial | Live
[Partial transcript | streaming]
starting next request"
    );
}

#[test]
fn ui_timeline_builds_conversation_history_from_raw_processed_errors_and_partial() {
    let mut timeline = UntypeUITimelineState::default();

    timeline.commit_final_with("Open the design docs.", "en", Some("10:00:00"));
    timeline.commit_processed_with("Open the design documentation.", "refined + translated", Some("10:00:01"));
    timeline.commit_error_with("[untype] Clipboard delivery failed.", "warning", Some("10:00:02"));
    timeline.seal_current_turn();
    timeline.update_partial("next request");

    let history = timeline.conversation_history();

    assert_eq!(history.len(), 2);
    assert_eq!(history[0].title, "Conversation 1");
    assert_eq!(history[0].time, "10:00:00");
    assert_eq!(history[0].status, "closed");
    assert_eq!(history[0].user_text.as_deref(), Some("Open the design docs."));
    assert_eq!(history[0].records.len(), 2);
    assert_eq!(history[0].records[0].kind, UntypeUIConversationHistoryRecordKind::Output);
    assert_eq!(history[0].records[0].label, "Refine / Translate record");
    assert_eq!(history[0].records[0].status, "refined + translated");
    assert_eq!(history[0].records[0].text, "Open the design documentation.");
    assert_eq!(history[0].records[1].kind, UntypeUIConversationHistoryRecordKind::Issue);
    assert_eq!(history[0].records[1].label, "Session record");
    assert_eq!(history[1].title, "Live conversation");
    assert_eq!(history[1].user_text.as_deref(), Some("next request"));
    assert_eq!(timeline.conversation_history_item_count(), 4);
}

#[test]
fn ui_timeline_export_omits_empty_timeline_content() {
    let timeline = UntypeUITimelineState::default();

    assert_eq!(timeline.export_plain_text(), "");
    assert_eq!(UntypeUIExportDocument::transcript(&timeline, jiff::Timestamp::now()), None);
    assert!(timeline.conversation_history().is_empty());
    assert_eq!(timeline.conversation_history_item_count(), 0);
}

/// Not in the Swift tests: the defaults of the optional arguments.
#[test]
fn ui_timeline_defaults_are_swifts() {
    let mut timeline = UntypeUITimelineState::default();
    timeline.commit_final("a");
    timeline.commit_processed("b");
    timeline.commit_error("c");
    let turn = &timeline.turns()[0];
    let statuses: Vec<&str> = turn.bubbles.iter().map(|bubble| bubble.status.as_str()).collect();
    assert_eq!(statuses, ["committed", "processed", "error"]);
    assert!(regex::Regex::new(r"^\d\d:\d\d:\d\d$").unwrap().is_match(&turn.time), "{}", turn.time);
}
