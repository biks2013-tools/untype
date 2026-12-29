//! Port of Tests/UntypeMacTests/SentenceContextTests.swift
//!
//! The tests of the protocol controller need the feature `runtime`.
#![cfg(feature = "text")]

#[cfg(feature = "runtime")]
mod runtime_support;

use untype_mac::sentence_context::SentenceSpan;
use untype_mac::untype_turn_context::{SelectionRole, UntypeTurnContext};

fn span(marked: &str) -> Option<SentenceSpan> {
    let (before, after) = marked.split_once('|').unwrap();
    assert!(!after.contains('|'));
    SentenceSpan::around(before.encode_utf16().count() as i64, &format!("{before}{after}"))
}

#[test]
fn sentence_span_takes_both_parts_of_the_sentence_around_the_caret() {
    assert_eq!(
        span("First one. I want |to go home. Last one."),
        Some(SentenceSpan::new(11, "I want ", "to go home."))
    );
}

#[test]
fn sentence_span_stops_at_line_breaks() {
    assert_eq!(span("Title\nthe quick |brown fox\nnext line"), Some(SentenceSpan::new(6, "the quick ", "brown fox")));
}

#[test]
fn sentence_span_at_the_end_of_an_unfinished_sentence_has_only_the_beginning() {
    assert_eq!(span("Done. My name is |"), Some(SentenceSpan::new(6, "My name is ", "")));
}

#[test]
fn sentence_span_is_nil_outside_a_sentence() {
    assert_eq!(span("|"), None);
    assert_eq!(span("Finished sentence.|"), None);
    assert_eq!(span("Finished sentence. |"), None);
    assert_eq!(span("Finished sentence.\n|"), None);
}

#[test]
fn sentence_span_keeps_decimals_and_greek_punctuation() {
    assert_eq!(
        span("Κάτι άλλο; Η τιμή είναι 3.5 |ευρώ· ναι."),
        Some(SentenceSpan::new(11, "Η τιμή είναι 3.5 ", "ευρώ· ναι."))
    );
}

#[test]
fn sentence_span_includes_closing_quotes_and_ignores_too_long_text() {
    assert_eq!(span("He said \"go |now.\" Then left.").unwrap().after, "now.\"");
    assert_eq!(span(&("word ".repeat(400) + "|")), None);
}

#[test]
fn sentence_compose_puts_the_dictation_at_the_caret_with_spaces() {
    let sentence = SentenceSpan::new(0, "I want", "to go home.");
    assert_eq!(sentence.compose(" Really. "), "I want Really to go home.");
    let ending = SentenceSpan::new(0, "My name is ", "");
    assert_eq!(ending.compose("George."), "My name is George.");
    let before_comma = SentenceSpan::new(0, "Hello ", ", how are you?");
    assert_eq!(before_comma.compose("George"), "Hello George, how are you?");
}

#[test]
fn sentence_dictation_only_needs_both_parts_unchanged() {
    let sentence = SentenceSpan::new(0, "I want ", "to go home.");
    assert_eq!(sentence.dictation_only("I want really to go home.").as_deref(), Some("really"));
    assert_eq!(sentence.dictation_only("I really want to go home."), None);
    assert_eq!(sentence.dictation_only("I want to go home."), None);
}

#[test]
fn a_new_turn_forgets_the_sentence() {
    let context = UntypeTurnContext::default();
    context.set_sentence(Some(SentenceSpan::new(0, "a ", "b")));
    context.begin(SelectionRole::Material);
    assert_eq!(context.take_sentence("x"), None);
}

#[cfg(feature = "runtime")]
mod protocol_controller {
    use std::sync::Arc;

    use untype_core::resolved_config::{InteractionMode, OperatorState, TranslationPolicy};
    use untype_mac::sentence_context::SentenceSpan;
    use untype_mac::untype_turn_context::UntypeTurnContext;
    use untype_mac::voice_agent_protocol_controller::VoiceAgentProtocolController;

    use super::runtime_support::{MockRefiner, all_off, markers, no_renderer};

    fn controller(
        operators: OperatorState,
        refiner: &Arc<MockRefiner>,
        turn_context: &Arc<UntypeTurnContext>,
    ) -> VoiceAgentProtocolController {
        VoiceAgentProtocolController::new(
            InteractionMode::Hybrid,
            no_renderer(),
            &markers(&[]),
            operators,
            TranslationPolicy::ToEnglish,
        )
        .with_refiner(Some(refiner.clone()))
        .with_turn_context(Some(turn_context.clone()))
    }

    fn echo() -> Arc<MockRefiner> {
        MockRefiner::new(|text| Ok(format!("refined: {text}")))
    }

    #[tokio::test]
    async fn refine_processes_the_whole_sentence_around_the_caret() {
        let refiner = echo();
        let context = Arc::new(UntypeTurnContext::default());
        context.set_sentence(Some(SentenceSpan::new(4, "I want ", "to go home.")));
        let sut = controller(OperatorState { refine: true, ..all_off() }, &refiner, &context);
        sut.start_session().unwrap();
        sut.r#final("really command send").await.unwrap();
        assert_eq!(refiner.calls(), ["I want really to go home."]);
        assert_eq!(context.take_sentence_delivery().as_deref(), Some("really"));
        assert_eq!(context.take_sentence_delivery(), None);
        // The sentence is used once: later speech is processed alone.
        sut.r#final("more words command send").await.unwrap();
        assert_eq!(refiner.calls().last().unwrap(), "more words");
        assert_eq!(context.take_sentence_delivery(), None);
    }

    #[tokio::test]
    async fn sentence_is_left_alone_without_refine_and_with_ask() {
        let refiner = echo();
        let context = Arc::new(UntypeTurnContext::default());
        context.set_sentence(Some(SentenceSpan::new(0, "I want ", "to go.")));
        let plain = controller(all_off(), &refiner, &context);
        plain.start_session().unwrap();
        plain.r#final("really command send").await.unwrap();
        assert!(refiner.calls().is_empty());
        assert_eq!(context.take_sentence_delivery(), None);

        let asker = echo();
        let asking = controller(OperatorState { refine: true, ask: true, ..all_off() }, &refiner, &context)
            .with_asker(Some(asker.clone()));
        asking.start_session().unwrap();
        asking.r#final("what is this command send").await.unwrap();
        assert!(refiner.calls().is_empty());
        assert_eq!(asker.calls().len(), 1);
        assert!(!asker.calls()[0].contains("I want"));
        assert_eq!(context.take_sentence_delivery(), None);
    }
}
