//! Port of Tests/UntypeMacTests/LiveFocusedInputTyperTests.swift, and tests
//! of what `LiveFocusedInputTyper` does without a target in front (so that
//! no key is ever posted).
#![cfg(feature = "text")]

use std::sync::Arc;

use objc2_core_graphics::{CGEvent, CGEventField, CGEventSource, CGEventSourceStateID};
use untype_mac::hands_free_punctuation::{LiveCaretContext, UserKeystroke};
use untype_mac::live_focused_input_typer::{
    LiveFocusedInputTyper, LiveInputEdit, LiveInputReconciliation, LiveKeyboardPoster, LiveTranscriptText,
    UNTYPE_SYNTHETIC_KEYBOARD_EVENT_MARKER, describe, is_untype_synthetic_keyboard_event,
};
use untype_mac::turn_field_text::TurnFieldReading;

#[test]
fn live_input_edit_appends_when_target_extends_typed_text() {
    assert_eq!(LiveInputEdit::between("Hello", "Hello world"), LiveInputEdit::new(0, " world"));
}

#[test]
fn live_input_edit_deletes_only_the_changed_tail() {
    assert_eq!(LiveInputEdit::between("Hello wort", "Hello word."), LiveInputEdit::new(1, "d."));
}

#[test]
fn live_input_edit_replaces_everything_when_nothing_is_shared() {
    assert_eq!(LiveInputEdit::between("Καλημέρα", "Good morning"), LiveInputEdit::new(8, "Good morning"));
}

#[test]
fn live_input_edit_is_empty_for_identical_text() {
    assert!(LiveInputEdit::between("same", "same").is_empty());
    assert!(LiveInputEdit::between("", "").is_empty());
}

#[test]
fn live_input_edit_counts_grapheme_clusters_not_code_units() {
    assert_eq!(LiveInputEdit::between("ok 👍🏽", "ok"), LiveInputEdit::new(2, ""));
}

#[test]
fn live_transcript_accumulates_finals_and_tracks_the_current_partial() {
    let mut transcript = LiveTranscriptText::new();
    transcript.update_partial(" Hello");
    assert_eq!(transcript.text(), "Hello");
    transcript.commit_final("Hello there.");
    assert_eq!(transcript.text(), "Hello there.");
    transcript.update_partial(" How are");
    assert_eq!(transcript.text(), "Hello there. How are");
    transcript.update_partial("How are you");
    assert_eq!(transcript.text(), "Hello there. How are you");
    transcript.commit_final("How are you?");
    assert_eq!(transcript.text(), "Hello there. How are you?");
    assert!(transcript.partial().is_empty());
}

#[test]
fn live_keyboard_chunks_never_split_a_character_or_exceed_the_event_limit() {
    let text = "ab👍🏽".repeat(12);
    let chunks = LiveKeyboardPoster::unicode_chunks(&text);
    assert!(chunks.iter().all(|chunk| chunk.len() <= 20));
    // `from_utf16` refuses half a surrogate pair.
    let rebuilt: String = chunks.iter().map(|chunk| String::from_utf16(chunk).unwrap()).collect();
    assert_eq!(rebuilt, text);
}

#[test]
fn synthetic_keyboard_events_carry_the_untype_marker() {
    let source = CGEventSource::new(CGEventSourceStateID::Private).unwrap();
    let event = CGEvent::new_keyboard_event(Some(&source), 0, true).unwrap();
    assert!(!is_untype_synthetic_keyboard_event(&event));
    CGEvent::set_integer_value_field(
        Some(&event),
        CGEventField::EventSourceUserData,
        UNTYPE_SYNTHETIC_KEYBOARD_EVENT_MARKER,
    );
    assert!(is_untype_synthetic_keyboard_event(&event));
}

// --- Not in the Swift tests ---

/// No process has this identifier, so the target is never in front.
const NOBODY: i32 = -1;

#[tokio::test]
async fn nothing_is_typed_while_the_target_is_not_in_front() {
    let typer = LiveFocusedInputTyper::new(NOBODY)
        .with_read_context(Arc::new(|_| panic!("the field of another app is not read")))
        .with_now(Arc::new(|| 0.0));
    typer.hold();
    typer.partial("Hello");
    typer.resume();
    typer.leave_punctuation_to_user(Some(3.0));
    typer.final_text("Hello there.");
    assert!(!typer.is_target_frontmost());
    assert_eq!(typer.typed_text(), "");
    assert!(!typer.user_touched_field());
    assert_eq!(typer.reading_from_keys(), TurnFieldReading::AsTyped);

    typer.user_keystroke(&UserKeystroke::Text("x".to_string()));
    assert!(typer.user_touched_field());
    assert_eq!(typer.reading_from_keys(), TurnFieldReading::Edited("x".to_string()));
    typer.user_keystroke(&UserKeystroke::Move);
    assert_eq!(
        typer.reading_from_keys(),
        TurnFieldReading::NotFollowed(
            "the cursor was moved during the dictation and this field cannot be read".to_string()
        )
    );
    typer.field_confirmed_as_typed();
    assert_eq!(typer.reading_from_keys(), TurnFieldReading::AsTyped);
    assert_eq!(typer.reconcile("Hello there.").await, LiveInputReconciliation::NotLive);
}

#[test]
fn what_the_field_answers_is_described_without_its_text() {
    let said = |before: &str, ends_line| describe(Some(&LiveCaretContext::new(before, ends_line)));
    assert_eq!(describe(None), "the field does not report its cursor");
    assert_eq!(said("", Some(true)), "before the cursor: nothing (0 characters read), line ends after it");
    assert_eq!(said("a\r\n", Some(false)), "before the cursor: a line break (2 characters read), text follows");
    assert_eq!(said("a ", None), "before the cursor: a space (2 characters read), what follows is not known");
    assert_eq!(said("τέλος", None), "before the cursor: a letter or digit (5 characters read), what follows is not known");
    assert_eq!(said("5.", None), "before the cursor: punctuation (2 characters read), what follows is not known");
}

/// Compiled, never called: the async parts of the group can be spawned.
#[allow(dead_code)]
fn the_futures_can_go_to_another_thread(
    typer: &'static LiveFocusedInputTyper,
    sentence: &'static untype_mac::sentence_context::SentenceAnchor,
    field: &'static untype_mac::turn_field_text::TurnFieldAnchor,
    delivery: &'static untype_mac::focused_input_delivery::FocusedInputDelivery,
) {
    use untype_mac::selected_text_reader::SelectedTextReader;
    use untype_mac::window_screenshot_capture::WindowScreenshotCapture;

    fn spawnable(_: impl Future + Send + 'static) {}
    spawnable(typer.reconcile(""));
    spawnable(sentence.select_region());
    spawnable(field.replace(""));
    spawnable(delivery.deliver(""));
    spawnable(SelectedTextReader::read_by_copying());
    spawnable(WindowScreenshotCapture::capture(0, ""));
}
