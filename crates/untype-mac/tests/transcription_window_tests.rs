//! Port of Tests/UntypeMacTests/TranscriptionWindowTests.swift
//!
//! `aggregatorGivesTheWordsOfTheSentenceBeingSpoken` is in untype-core.
#![cfg(feature = "models")]

use untype_core::meeting_transcript::{MeetingSegment, MeetingSide};
use untype_mac::transcription_window::{MeetingTranscriptFeed, TranscriptionChannel, TranscriptionLine};

use MeetingSide::{Call, You};
use TranscriptionChannel::{Both, Microphone, System};

fn segment(side: MeetingSide, text: &str, at: i64, speaker: Option<&str>) -> MeetingSegment {
    MeetingSegment {
        start_ms: at,
        end_ms: at + 1_000,
        side,
        speaker: speaker.map(str::to_string),
        language: Some("en".to_string()),
        text: text.to_string(),
        english: None,
    }
}

fn texts(lines: Vec<TranscriptionLine>) -> Vec<String> {
    lines.into_iter().map(|line| line.segment.text).collect()
}

fn ids(lines: Vec<TranscriptionLine>) -> Vec<i64> {
    lines.into_iter().map(|line| line.id).collect()
}

#[test]
fn transcription_channels_choose_the_sides() {
    assert!(Both.includes(You) && Both.includes(Call));
    assert!(Microphone.includes(You) && !Microphone.includes(Call));
    assert!(System.includes(Call) && !System.includes(You));
}

#[test]
fn transcript_feed_adds_lines_at_the_end_and_filters_by_side() {
    let feed = MeetingTranscriptFeed::new();
    assert!(!feed.is_recording() && feed.lines().is_empty());
    feed.begin("");
    feed.set_meeting_name("recording-2026-11-12-21-44");
    assert!(feed.is_recording());
    feed.add(segment(You, "hello", 1_000, None));
    feed.add(segment(Call, "hi there", 2_000, Some("1")));
    feed.add(segment(You, "how are you", 3_000, None));
    // Lines keep their place and identity: new ones only go at the end.
    assert_eq!(ids(feed.lines()), [0, 1, 2]);
    assert_eq!(texts(feed.lines_for(Both)), ["hello", "hi there", "how are you"]);
    assert_eq!(texts(feed.lines_for(Microphone)), ["hello", "how are you"]);
    assert_eq!(texts(feed.lines_for(System)), ["hi there"]);
    assert_eq!(ids(feed.lines_for(Microphone)), [0, 2]);

    // The transcript stays after the recording ends, until the next one.
    feed.end();
    assert!(!feed.is_recording() && feed.lines().len() == 3);
    assert_eq!(feed.meeting_name(), "recording-2026-11-12-21-44");
    feed.begin("next");
    assert!(feed.lines().is_empty());
}

#[test]
fn transcript_feed_shows_the_words_being_spoken_per_side() {
    let feed = MeetingTranscriptFeed::new();
    feed.begin("m");
    feed.set_in_progress("  so the ", You);
    feed.set_in_progress("yes", Call);
    assert_eq!(feed.in_progress(You).as_deref(), Some("so the"));
    assert_eq!(feed.in_progress_sides(Both), [You, Call]);
    assert_eq!(feed.in_progress_sides(System), [Call]);
    // The finished sentence replaces its words in progress; the other side's stay.
    feed.add(segment(You, "so the plan is ready", 1_000, None));
    assert_eq!(feed.in_progress(You), None);
    assert_eq!(feed.in_progress(Call).as_deref(), Some("yes"));
    feed.set_in_progress("", Call);
    assert!(feed.in_progress_sides(Both).is_empty());
    feed.set_in_progress("left over", Call);
    feed.end();
    assert!(feed.state().in_progress.is_empty());
}

#[test]
fn transcript_feed_gives_the_text_of_the_chosen_side_for_copying() {
    let feed = MeetingTranscriptFeed::new();
    assert!(feed.text(Both).is_empty());
    feed.begin("m");
    feed.add(segment(You, "hello", 1_000, None));
    feed.add(segment(Call, "hi there", 62_000, Some("2")));
    feed.add(segment(You, "how are you", 3_723_000, None));
    // Words still being spoken are not copied.
    feed.set_in_progress("and then", Call);
    assert_eq!(feed.text(Both), "[00:00:01] You: hello\n[00:01:02] Speaker 2: hi there\n[01:02:03] You: how are you");
    assert_eq!(feed.text(Microphone), "[00:00:01] You: hello\n[01:02:03] You: how are you");
    assert_eq!(feed.text(System), "[00:01:02] Speaker 2: hi there");
}

#[test]
fn clearing_empties_the_window_but_not_the_recording() {
    let feed = MeetingTranscriptFeed::new();
    feed.begin("m");
    feed.add(segment(You, "one", 1_000, None));
    feed.add(segment(Call, "two", 2_000, Some("1")));
    feed.set_in_progress("thr", You);
    feed.clear();
    // Nothing shown or copied; the words being spoken stay, the recording goes on.
    assert!(feed.lines_for(Both).is_empty());
    assert!(feed.text(Both).is_empty());
    assert!(feed.is_recording());
    assert_eq!(feed.in_progress(You).as_deref(), Some("thr"));
    // New text appears after the clear, with the ids it would have had.
    feed.add(segment(You, "three", 3_000, None));
    feed.add(segment(Call, "four", 4_000, Some("1")));
    assert_eq!(texts(feed.lines_for(Both)), ["three", "four"]);
    assert_eq!(ids(feed.lines_for(Both)), [2, 3]);
    assert_eq!(texts(feed.lines_for(System)), ["four"]);
    assert_eq!(feed.text(Microphone), "[00:00:03] You: three");
    // A new recording starts with an empty, uncleared window.
    feed.end();
    feed.begin("next");
    assert!(feed.cleared_before() == 0 && feed.lines().is_empty());
    feed.add(segment(You, "new", 1_000, None));
    assert_eq!(feed.lines_for(Both).len(), 1);
}
