//! Port of Tests/UntypeMacTests/EditedTurnTextTests.swift
//!
//! plan-071: the user edits the text in the field while dictating; what
//! stands in the field is processed, not what was spoken in spoken order.
//!
//! The tests of the protocol controller need the feature `runtime`.
#![cfg(feature = "text")]

#[cfg(feature = "runtime")]
mod runtime_support;

use untype_mac::hands_free_punctuation::UserKeystroke;
use untype_mac::live_focused_input_typer::LiveInputEdit;
use untype_mac::terminal_prompt::TerminalPromptParser;
use untype_mac::turn_field_text::{TurnFieldRegion, TypedTailModel, Utf16Range};

// MARK: Where the turn's text stands

#[test]
fn the_turns_text_is_what_stands_between_the_text_around_the_cursor_at_press() {
    let value = "Dear Maria, the report for October is ready. Best, G.";
    let range = TurnFieldRegion::in_field(value, "Dear Maria, ", " Best, G.").unwrap();
    // ASCII, so the UTF-16 range is the byte range.
    let text = &value[range.location as usize..(range.location + range.length) as usize];
    assert_eq!(text, "the report for October is ready.");
    assert_eq!(TurnFieldRegion::in_field("", "", ""), Some(Utf16Range { location: 0, length: 0 }));
}

#[test]
fn a_change_outside_the_turns_text_is_not_followed() {
    assert_eq!(TurnFieldRegion::in_field("Dear Mary, hello Best", "Dear Maria, ", " Best"), None);
    assert_eq!(TurnFieldRegion::in_field("short", "longer than the text", ""), None);
}

#[test]
fn in_a_prompt_the_turns_text_follows_what_was_there_at_press() {
    let pair = |kept: &str, text: &str| (kept.to_string(), text.to_string());
    assert_eq!(
        TurnFieldRegion::in_prompt("fix the bug and add tests", "fix the bug"),
        pair("fix the bug", " and add tests")
    );
    // An empty prompt, or one that showed a suggestion: the whole prompt.
    assert_eq!(TurnFieldRegion::in_prompt("add tests", "").1, "add tests");
    assert_eq!(TurnFieldRegion::in_prompt("add tests", "commit this"), pair("", "add tests"));
    // Nothing of the turn is left.
    assert_eq!(TurnFieldRegion::in_prompt("fix the bug", "fix the bug").1, "");
}

#[test]
fn an_empty_prompt_box_is_not_the_same_as_no_prompt_box() {
    let rule = "─".repeat(40);
    let empty = format!("⏺ Done.\n{rule}\n❯ \n{rule}\n  status");
    assert_eq!(TerminalPromptParser::box_text(&empty).as_deref(), Some(""));
    assert_eq!(
        TerminalPromptParser::box_text(&format!("⏺ Done.\n{rule}\n❯ add tests\n{rule}\n  status")).as_deref(),
        Some("add tests")
    );
    assert_eq!(TerminalPromptParser::box_text("$ ls\nfile.txt\n$ "), None);
    assert_eq!(TerminalPromptParser::prompt(&empty), None);
}

// MARK: What the keys tell in a field that cannot be read

fn text(typed: &str) -> UserKeystroke {
    UserKeystroke::Text(typed.to_string())
}

#[test]
fn the_tail_follows_untypes_keys_and_what_the_user_types_at_the_end() {
    let mut tail = TypedTailModel::default();
    tail.typed(&LiveInputEdit::new(0, "three teams"));
    assert_eq!(tail.text(), Some("three teams"));
    assert!(!tail.touched());
    tail.note(&UserKeystroke::Erase);
    tail.note(&text("s."));
    assert_eq!(tail.text(), Some("three teams."));
    assert!(tail.touched());
    // untype revises its last words: Backspaces from the end.
    tail.typed(&LiveInputEdit::new(6, "groups"));
    assert_eq!(tail.text(), Some("three groups"));
}

#[test]
fn after_the_cursor_moved_the_tail_is_not_known() {
    let mut tail = TypedTailModel::default();
    tail.typed(&LiveInputEdit::new(0, "three teams"));
    tail.note(&UserKeystroke::Move);
    assert_eq!(tail.text(), None);
    tail.note(&text("x"));
    tail.typed(&LiveInputEdit::new(0, " more"));
    assert_eq!(tail.text(), None);
}

#[test]
fn erasing_past_the_start_of_the_turn_is_not_followed() {
    let mut tail = TypedTailModel::default();
    tail.typed(&LiveInputEdit::new(0, "a"));
    tail.note(&UserKeystroke::Erase);
    assert_eq!(tail.text(), Some(""));
    tail.note(&UserKeystroke::Erase);
    assert_eq!(tail.text(), None);
}

#[cfg(feature = "runtime")]
mod protocol_controller {
    use std::sync::Arc;

    use untype_core::resolved_config::{InteractionMode, OperatorState, TranslationPolicy};
    use untype_core::stream_writer::MemoryOutput;
    use untype_mac::sentence_context::SentenceSpan;
    use untype_mac::untype_turn_context::UntypeTurnContext;
    use untype_mac::voice_agent_protocol_controller::VoiceAgentProtocolController;

    use super::runtime_support::{
        Collected, MockRefiner, all_off, markers, no_renderer, output, processed_output, ready, writer,
    };

    fn controller(
        operators: OperatorState,
        output: &Arc<MemoryOutput>,
        turn_context: &Arc<UntypeTurnContext>,
    ) -> VoiceAgentProtocolController {
        VoiceAgentProtocolController::new(
            InteractionMode::Hybrid,
            no_renderer(),
            &markers(&[]),
            operators,
            TranslationPolicy::ToEnglish,
        )
        .with_writer(writer(output))
        .with_translation_user_prompt_template("To {target_language}: {text}")
        .with_turn_context(Some(turn_context.clone()))
    }

    /// A turn whose field reads `text` (None: not edited).
    fn field(text: Option<&'static str>) -> Arc<UntypeTurnContext> {
        let context = UntypeTurnContext::default();
        context.set_field_text_reader(Some(Arc::new(move || ready(text.map(str::to_string)))));
        Arc::new(context)
    }

    fn translate() -> OperatorState {
        OperatorState { translate: true, ..all_off() }
    }

    #[tokio::test]
    async fn the_text_edited_in_the_field_is_what_gets_translated() {
        let output = output();
        let translator = MockRefiner::reply("translated");
        // Spoken: first sentence, an insertion made in the middle, last sentence.
        let context = field(Some("η αναφορά του Οκτωβρίου είναι έτοιμη. Τα αποτελέσματα είναι καλά."));
        let sut = controller(translate(), &output, &context).with_translator(Some(translator.clone()));
        sut.start_session().unwrap();
        sut.r#final("η αναφορά είναι έτοιμη. του Οκτωβρίου Τα αποτελέσματα είναι καλά. command send")
            .await
            .unwrap();
        assert_eq!(
            translator.calls(),
            ["To English: η αναφορά του Οκτωβρίου είναι έτοιμη. Τα αποτελέσματα είναι καλά."]
        );
        assert_eq!(processed_output(&output).unwrap(), "translated");
    }

    #[tokio::test]
    async fn an_unedited_turn_is_processed_as_spoken() {
        let translator = MockRefiner::reply("translated");
        let sut = controller(translate(), &output(), &field(None)).with_translator(Some(translator.clone()));
        sut.start_session().unwrap();
        sut.r#final("γεια σου command send").await.unwrap();
        assert_eq!(translator.calls(), ["To English: γεια σου"]);
    }

    #[tokio::test]
    async fn the_field_is_not_read_when_nothing_processes_the_text() {
        let output = output();
        let reads = Collected::new();
        let context = Arc::new(UntypeTurnContext::default());
        let counted = reads.clone();
        context.set_field_text_reader(Some(Arc::new(move || {
            counted.append(());
            ready(Some("edited".to_string()))
        })));
        let sut = controller(all_off(), &output, &context);
        sut.start_session().unwrap();
        sut.r#final("as spoken command send").await.unwrap();
        assert_eq!(reads.len(), 0);
        assert_eq!(processed_output(&output).unwrap(), "as spoken");
    }

    #[tokio::test]
    async fn an_edited_turn_is_refined_without_the_sentence_around_the_cursor() {
        let refiner = MockRefiner::new(|text| Ok(format!("clean: {text}")));
        let context = field(Some("the four teams"));
        context.set_sentence(Some(SentenceSpan::new(0, "We met ", " yesterday.")));
        let sut = controller(OperatorState { refine: true, ..all_off() }, &output(), &context)
            .with_refiner(Some(refiner.clone()));
        sut.start_session().unwrap();
        sut.r#final("the three teams command send").await.unwrap();
        assert_eq!(refiner.calls(), ["the four teams"]);
        // The sentence was not taken, so the delivery does not replace it.
        assert_eq!(context.take_sentence_delivery(), None);
    }
}
