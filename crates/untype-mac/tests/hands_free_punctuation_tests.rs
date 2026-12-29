//! Port of Tests/UntypeMacTests/HandsFreePunctuationTests.swift
#![cfg(feature = "text")]

use std::cell::Cell;

use untype_mac::hands_free_punctuation::{
    HandsFreePreferences, HandsFreeTextFlow, LiveCaretContext, LiveUtteranceShaper, UserKeystroke, UserTypingTrail,
};
use untype_mac::live_focused_input_typer::LiveFocusedInputTyper;
use untype_mac::turn_field_text::TypedTailModel;
use untype_mac::untype_ui_settings::{UntypeUISettings, UntypeUISettingsPatch};

/// What a field with this text before the caret, at the end of its line,
/// answers.
fn field(before: &str) -> Option<LiveCaretContext> {
    field_ends(before, true)
}

fn field_ends(before: &str, ends_line: bool) -> Option<LiveCaretContext> {
    Some(LiveCaretContext::new(before, Some(ends_line)))
}

fn shape(utterance: &str, before: &str) -> String {
    LiveUtteranceShaper::shape(utterance, field(before).as_ref(), false)
}

fn typed(text: &str) -> UserKeystroke {
    UserKeystroke::Text(text.to_string())
}

#[test]
fn the_providers_closing_full_stop_is_dropped() {
    assert_eq!(LiveUtteranceShaper::without_closing_period(" The plan is ready. "), "The plan is ready");
    assert_eq!(LiveUtteranceShaper::without_closing_period("Is it ready?"), "Is it ready?");
    assert_eq!(LiveUtteranceShaper::without_closing_period("And then..."), "And then...");
    assert_eq!(LiveUtteranceShaper::without_closing_period("Version 2.5 is out."), "Version 2.5 is out");
}

#[test]
fn a_capital_only_after_a_full_stop_or_at_the_start_of_the_text() {
    assert_eq!(shape("The plan is ready.", ""), "The plan is ready");
    assert_eq!(shape("The plan is ready.", "We met today. "), "The plan is ready");
    assert_eq!(shape("the plan is ready.", "We met today. "), "The plan is ready");
    assert_eq!(shape("The plan is ready.", "We met today and "), "the plan is ready");
    assert_eq!(shape("Το σχέδιο είναι έτοιμο.", "Συναντηθήκαμε και "), "το σχέδιο είναι έτοιμο");
    assert_eq!(shape("Έτοιμο είναι.", "Τι λες; "), "Έτοιμο είναι");
    // A semicolon is not the end of an English sentence.
    assert_eq!(shape("The plan is ready.", "We met; "), "the plan is ready");
    // A new line after an unfinished sentence does not start a sentence.
    assert_eq!(shape("The plan.", "We met and\n"), "the plan");
    assert_eq!(shape("The plan.", "We met.\n"), "The plan");
}

#[test]
fn a_space_only_when_the_caret_stands_right_after_text() {
    assert_eq!(shape("The plan.", "We met today."), " The plan");
    assert_eq!(shape("The plan.", "We met today"), " the plan");
    assert_eq!(shape("The plan.", "We met today "), "the plan");
    assert_eq!(shape("The plan.", "We met today.\n"), "The plan");
    assert_eq!(shape("The plan.", ""), "The plan");
    assert_eq!(shape("The plan.", "see ("), "the plan");
}

#[test]
fn words_that_carry_their_own_capital_keep_it() {
    assert_eq!(shape("I think so.", "and "), "I think so");
    assert_eq!(shape("I'm sure.", "and "), "I'm sure");
    assert_eq!(shape("API keys are set.", "the "), "API keys are set");
    assert_eq!(shape("It works.", "and "), "it works");
}

#[test]
fn a_field_that_does_not_tell_keeps_the_words_as_recognised() {
    assert_eq!(LiveUtteranceShaper::shape("The plan is ready.", None, false), "The plan is ready");
}

#[test]
fn hands_free_flow_follows_what_the_user_typed_between_utterances() {
    let mut flow = HandsFreeTextFlow::new(None);
    let mut text = "";

    flow.update_partial("We tested", 0.0, || field(text));
    assert_eq!(flow.text(), "We tested");
    flow.commit_final("We tested the new version.", 1.0, || field(text));
    assert_eq!(flow.text(), "We tested the new version");

    // No full stop was typed: the next words continue the sentence.
    text = "We tested the new version";
    flow.update_partial("With three", 2.0, || field(text));
    assert_eq!(flow.text(), "We tested the new version with three");
    flow.commit_final("With three teams.", 3.0, || field(text));
    assert_eq!(flow.text(), "We tested the new version with three teams");

    // The user typed a full stop: a space and a capital follow.
    text = "We tested the new version with three teams.";
    flow.commit_final("The results look good.", 4.0, || field(text));
    assert_eq!(flow.text(), "We tested the new version with three teams The results look good");
    // (the full stop is the user's, in the field, not in what untype typed)
}

#[test]
fn hands_free_flow_reads_the_field_once_per_utterance() {
    let mut flow = HandsFreeTextFlow::new(None);
    let reads = Cell::new(0);
    let read = || {
        reads.set(reads.get() + 1);
        field("Done. ")
    };
    flow.update_partial("the", 0.0, read);
    flow.update_partial("the next", 0.2, read);
    flow.commit_final("The next step.", 1.0, read);
    assert_eq!(reads.get(), 1);
    assert_eq!(flow.text(), "The next step");
    flow.update_partial("", 1.5, read);
    assert_eq!(reads.get(), 1);
}

#[test]
fn hands_free_flow_uses_its_own_text_when_the_field_does_not_tell() {
    let mut flow = HandsFreeTextFlow::new(None);
    flow.commit_final("The plan is ready.", 1.0, || None);
    flow.commit_final("And it works.", 2.0, || None);
    assert_eq!(flow.text(), "The plan is ready and it works");
}

#[test]
fn a_long_pause_closes_the_sentence_only_at_the_end_of_what_was_dictated() {
    fn flow_after_first() -> HandsFreeTextFlow {
        let mut flow = HandsFreeTextFlow::new(Some(3.0));
        flow.commit_final("The plan is ready.", 10.0, || field(""));
        flow
    }
    // A long pause, the caret still after the dictated text: full stop.
    let mut flow = flow_after_first();
    flow.commit_final("Next we test.", 14.0, || field("The plan is ready"));
    assert_eq!(flow.text(), "The plan is ready. Next we test");

    // A short pause: none.
    flow = flow_after_first();
    flow.commit_final("Next we test.", 12.0, || field("The plan is ready"));
    assert_eq!(flow.text(), "The plan is ready next we test");

    // The caret was moved into other text: none.
    flow = flow_after_first();
    flow.commit_final("Next we test.", 14.0, || field_ends("Dear Maria", false));
    assert_eq!(flow.text(), "The plan is ready next we test");
    flow = flow_after_first();
    flow.commit_final("Next we test.", 14.0, || field("some other text"));
    assert_eq!(flow.text(), "The plan is ready next we test");

    // The field does not tell where the caret is: none.
    flow = flow_after_first();
    flow.commit_final("Next we test.", 14.0, || None);
    assert_eq!(flow.text(), "The plan is ready next we test");

    // The switch is off: none.
    let mut plain = HandsFreeTextFlow::new(None);
    plain.commit_final("The plan is ready.", 10.0, || field(""));
    plain.commit_final("Next we test.", 20.0, || field("The plan is ready"));
    assert_eq!(plain.text(), "The plan is ready next we test");
}

#[test]
fn untouched_dictation_is_recognised_whatever_the_spacing() {
    assert!(LiveFocusedInputTyper::same_words(
        "The plan is ready. And it works.",
        " The plan is ready.  And it works.\n"
    ));
    assert!(!LiveFocusedInputTyper::same_words("The plan is ready.", "The plan is ready"));
}

#[test]
fn hands_free_preferences_default_to_off_and_survive_older_settings_files() {
    assert!(!HandsFreePreferences::default().leaves_punctuation_to_user());
    assert!(!HandsFreePreferences::new(None, Some(true)).adds_period_after_pause());
    assert!(HandsFreePreferences::new(Some(true), Some(true)).adds_period_after_pause());
    assert_eq!(UntypeUISettings::default().hands_free, HandsFreePreferences::default());
    let merged = UntypeUISettings::default()
        .merged(&UntypeUISettingsPatch {
            hands_free: Some(HandsFreePreferences::new(Some(true), None)),
            ..Default::default()
        })
        .unwrap();
    assert!(merged.hands_free.leaves_punctuation_to_user());
}

#[test]
fn a_field_that_answers_as_if_empty_is_not_believed_after_untype_wrote_into_it() {
    let mut flow = HandsFreeTextFlow::new(Some(3.0));
    // Some controls always report the caret at the start of an empty field.
    flow.commit_final("We tested the new version.", 1.0, || field(""));
    flow.commit_final("With three teams.", 2.0, || field(""));
    flow.commit_final("And it works.", 9.0, || field(""));
    assert_eq!(flow.text(), "We tested the new version with three teams and it works");
}

#[test]
fn a_full_stop_typed_by_hand_is_known_from_its_key_where_the_field_does_not_tell() {
    let mut flow = HandsFreeTextFlow::new(None);
    flow.commit_final("We tested the new version.", 1.0, || None);
    flow.note(&typed("."));
    flow.commit_final("The results look good.", 2.0, || None);
    // untype typed: the first phrase, then (after the user's full stop) a space and a capital.
    assert_eq!(flow.text(), "We tested the new version The results look good");

    // Full stop and a space typed by hand: no second space.
    flow.note(&typed(". "));
    flow.commit_final("Next we ship.", 3.0, || None);
    assert!(flow.text().ends_with("goodNext we ship"));

    // A typed character that was erased again does not count.
    flow.note(&typed("."));
    flow.note(&UserKeystroke::Erase);
    flow.commit_final("And then we rest.", 4.0, || None);
    assert!(flow.text().ends_with("ship and then we rest"));
}

#[test]
fn typed_keys_also_correct_a_field_that_answers_as_if_empty() {
    let mut flow = HandsFreeTextFlow::new(None);
    // The user typed before speaking; the field claims to be empty.
    flow.note(&typed("Note: "));
    flow.commit_final("The plan is ready.", 1.0, || field(""));
    assert_eq!(flow.text(), "the plan is ready");
    flow.note(&typed("."));
    flow.commit_final("It works.", 2.0, || field(""));
    assert_eq!(flow.text(), "the plan is ready It works");
}

#[test]
fn after_a_click_or_an_arrow_key_the_typed_keys_are_not_trusted() {
    let mut flow = HandsFreeTextFlow::new(None);
    flow.commit_final("We tested the new version.", 1.0, || None);
    flow.note(&typed("."));
    flow.note(&UserKeystroke::Move);
    flow.commit_final("With three teams.", 2.0, || None);
    assert_eq!(flow.text(), "We tested the new version with three teams");
    // The next phrase starts clean again.
    flow.note(&typed("!"));
    flow.commit_final("Great.", 3.0, || None);
    assert!(flow.text().ends_with("teams Great"));
}

#[test]
fn the_trail_follows_what_the_user_erased() {
    let mut trail = UserTypingTrail::new();
    trail.note(&UserKeystroke::Erase);
    trail.note(&UserKeystroke::Erase);
    trail.note(&typed("s."));
    assert_eq!(trail.before("three teams").as_deref(), Some("three teas."));
    trail.note(&UserKeystroke::Move);
    assert_eq!(trail.before("three teams"), None);
    // Erasing after a move takes away text that is not known.
    trail.note(&UserKeystroke::Erase);
    assert_eq!(trail.before("three teams"), None);
}

#[test]
fn a_space_or_a_line_break_typed_after_moving_the_caret_gets_no_second_space() {
    // A click, an arrow key or a shortcut (switching the keyboard layout
    // with Control+Space), then a space typed by hand.
    let mut flow = HandsFreeTextFlow::new(None);
    flow.commit_final("We tested the new version.", 1.0, || None);
    flow.note(&UserKeystroke::Move);
    flow.note(&typed(" "));
    flow.commit_final("With three teams.", 2.0, || None);
    assert_eq!(flow.text(), "We tested the new versionwith three teams");

    // The same at the start of a new line.
    flow = HandsFreeTextFlow::new(None);
    flow.commit_final("We tested the new version.", 1.0, || None);
    flow.note(&typed("."));
    flow.note(&UserKeystroke::Move);
    flow.note(&typed("\n"));
    flow.commit_final("With three teams.", 2.0, || None);
    assert_eq!(flow.text(), "We tested the new versionwith three teams");

    // Text typed after the move and erased again: not known, as before.
    flow = HandsFreeTextFlow::new(None);
    flow.commit_final("We tested the new version.", 1.0, || None);
    flow.note(&UserKeystroke::Move);
    flow.note(&typed(" "));
    flow.note(&UserKeystroke::Erase);
    flow.commit_final("With three teams.", 2.0, || None);
    assert_eq!(flow.text(), "We tested the new version with three teams");
}

#[test]
fn words_taken_back_do_not_fix_the_place_of_the_next_words() {
    let mut flow = HandsFreeTextFlow::new(None);
    flow.commit_final("We tested the new version.", 1.0, || None);
    flow.note(&typed("."));
    // A sound is recognised as a word and taken back.
    flow.update_partial("Mm", 2.0, || None);
    assert_eq!(flow.text(), "We tested the new version Mm");
    flow.update_partial("", 2.2, || None);
    // Then the user types a space and goes on speaking.
    flow.note(&typed(" "));
    flow.update_partial("With three", 3.0, || None);
    assert_eq!(flow.text(), "We tested the new versionWith three");
    flow.commit_final("With three teams.", 4.0, || None);
    assert_eq!(flow.text(), "We tested the new versionWith three teams");
}

// 2026-11-22: the last word erased as a word (Option+Backspace, Control+W)
// leaves its space in the field; the next words got a second one.

#[test]
fn after_the_last_word_is_erased_as_a_word_its_space_is_not_written_again() {
    let mut flow = HandsFreeTextFlow::new(None);
    flow.commit_final("We ship the report on Monday", 0.0, || None);
    assert_eq!(flow.committed(), "We ship the report on Monday");
    // The field now holds "We ship the report on ".
    flow.note(&UserKeystroke::EraseWord);
    flow.commit_final("Friday", 1.0, || None);
    assert_eq!(flow.committed(), "We ship the report on Mondayfriday");
    // (`committed` is what untype typed: "…Monday" then "friday", no space.)

    // Two words erased, then a word typed by hand and erased again.
    let mut trail = UserTypingTrail::new();
    trail.note(&UserKeystroke::EraseWord);
    trail.note(&UserKeystroke::EraseWord);
    assert_eq!(trail.before("the report on Monday").as_deref(), Some("the report "));
    trail.note(&typed("by next"));
    trail.note(&UserKeystroke::EraseWord);
    assert_eq!(trail.before("the report on Monday").as_deref(), Some("the report by "));
    // Erased letter by letter down to the space: the same.
    let mut letters = UserTypingTrail::new();
    for _ in 0..6 {
        letters.note(&UserKeystroke::Erase);
    }
    assert_eq!(letters.before("on Monday").as_deref(), Some("on "));
    // A space at the end goes with the word, as terminals do it.
    assert_eq!(UserTypingTrail::erasing_word("on Monday  "), "on ");
    assert_eq!(UserTypingTrail::erasing_word("Monday"), "");
    assert_eq!(UserTypingTrail::erasing_word(""), "");
}

#[test]
fn a_word_erased_where_the_text_is_not_known_still_leaves_no_second_space() {
    let mut flow = HandsFreeTextFlow::new(None);
    flow.commit_final("First part", 0.0, || None);
    // A click: what stands before the caret is no longer known.
    flow.note(&UserKeystroke::Move);
    flow.note(&UserKeystroke::EraseWord);
    flow.commit_final("second", 1.0, || None);
    // No space in front: the erased word left its own.
    assert_eq!(flow.committed(), "First partsecond");
}

#[test]
fn the_turns_text_follows_a_word_erase() {
    let mut tail = TypedTailModel::new("three teams");
    tail.note(&UserKeystroke::EraseWord);
    assert_eq!(tail.text(), Some("three "));
    tail.note(&UserKeystroke::EraseWord);
    assert_eq!(tail.text(), Some(""));
    // The next one erases a word that was there before the turn.
    tail.note(&UserKeystroke::EraseWord);
    assert_eq!(tail.text(), None);
}
