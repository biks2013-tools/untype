//! Port of Tests/UntypeMacTests/TranscriptionWindowTests.swift
//!
//! Left for the modules they need: every other test of the file
//! (TranscriptionChannel, MeetingTranscriptFeed).
#![cfg(feature = "meeting")]

use untype_core::meeting_transcript::*;

#[test]
fn aggregator_gives_the_words_of_the_sentence_being_spoken() {
    let mut aggregator = MeetingTokenAggregator::new(MeetingSide::You);
    aggregator.add(&[MeetingToken::new("Budget", true), MeetingToken::new(" revue", false)]);
    assert_eq!(aggregator.in_progress_text(&[MeetingToken::new(" revue", false)]), "Budget revue");
    let frame = [MeetingToken::new(" review", true), MeetingToken::new(" with", false)];
    aggregator.add(&frame);
    assert_eq!(aggregator.in_progress_text(&frame), "Budget review with");
    // After the end of the sentence nothing is in progress.
    let end = [MeetingToken::new("<end>", true)];
    assert_eq!(aggregator.add(&end).len(), 1);
    assert_eq!(aggregator.in_progress_text(&end), "");
}
