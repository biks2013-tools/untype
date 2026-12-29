//! Port of Tests/UntypeCoreTests/MeetingRoomSpeakersTests.swift
#![cfg(feature = "meeting")]

use jiff::Timestamp;
use untype_core::meeting_transcript::*;

fn token(text: &str, speaker: Option<&str>, start: Option<i64>) -> MeetingToken {
    MeetingToken {
        speaker: speaker.map(str::to_string),
        start_ms: start,
        end_ms: start.map(|start| start + 200),
        ..MeetingToken::new(text, true)
    }
}

fn texts(segments: &[MeetingSegment]) -> Vec<&str> {
    segments.iter().map(|segment| segment.text.as_str()).collect()
}

fn speakers(segments: &[MeetingSegment]) -> Vec<Option<&str>> {
    segments.iter().map(|segment| segment.speaker.as_deref()).collect()
}

fn labels(segments: &[MeetingSegment]) -> Vec<String> {
    segments.iter().map(MeetingTranscriptFormat::speaker_label).collect()
}

#[test]
fn the_microphone_is_one_speaker_unless_room_speakers_is_on() {
    let tokens = [
        token(" Hello", Some("1"), Some(0)),
        token(".", Some("1"), None),
        token(" Hi", Some("2"), Some(900)),
        token(".", Some("2"), None),
        token("<end>", None, None),
    ];

    let mut single = MeetingTokenAggregator::new(MeetingSide::You);
    let one = single.add(&tokens);
    assert_eq!(texts(&one), ["Hello. Hi."]);
    assert_eq!(speakers(&one), [None]);
    assert_eq!(labels(&one), ["You"]);

    let mut room = MeetingTokenAggregator::new(MeetingSide::You).with_room_speakers(true);
    let two = room.add(&tokens);
    assert_eq!(texts(&two), ["Hello.", "Hi."]);
    assert_eq!(speakers(&two), [Some("1"), Some("2")]);
    assert_eq!(labels(&two), ["Person 1", "Person 2"]);
}

#[test]
fn with_a_voice_sample_the_user_is_you_and_the_others_are_numbered_from_two() {
    let mut filter = MeetingUserVoiceFilter::new(4_200).with_keeps_others(true);
    // Soniox calls the user 3; the others are 1 and 5.
    filter.filter(&[
        token(" my", Some("3"), Some(100)),
        token(" voice", Some("3"), Some(600)),
        token("<fin>", None, None),
    ]);
    assert_eq!(filter.user_speaker().as_deref(), Some("3"));

    let heard = filter.filter(&[
        token(" Shall", Some("5"), Some(5_000)),
        token(" we", Some("5"), Some(5_300)),
        token("?", Some("5"), None),
        token(" Yes", Some("3"), Some(6_200)),
        token(".", Some("3"), None),
        token(" Fine", Some("1"), Some(7_000)),
        token(".", Some("1"), None),
        token(" Good", Some("5"), Some(8_000)),
        token(".", Some("5"), None),
        token("<end>", None, None),
    ]);
    // Nobody is dropped.
    assert_eq!(heard.len(), 10);
    assert!(filter.dropped_words() == 0 && filter.room_speaker_count() == 2);

    let mut room = MeetingTokenAggregator::new(MeetingSide::You).with_room_speakers(true);
    let segments = room.add(&heard);
    assert_eq!(texts(&segments), ["Shall we?", "Yes.", "Fine.", "Good."]);
    assert_eq!(labels(&segments), ["Person 2", "You", "Person 3", "Person 2"]);
    // Times count from the microphone's start.
    assert_eq!(segments[0].start_ms, 800);
    // The user stays speaker 1 of the microphone in the per-side files.
    let start = Timestamp::UNIX_EPOCH;
    let sidecar: Vec<Option<String>> =
        segments.iter().map(|segment| MeetingSidecarLine::new(segment, start).speaker).collect();
    assert_eq!(sidecar, ["2", "1", "3", "2"].map(|speaker| Some(speaker.to_string())));
}

#[test]
fn the_call_side_still_ignores_tokens_without_a_speaker() {
    let mut call = MeetingTokenAggregator::new(MeetingSide::Call);
    let segments = call.add(&[
        token(" One", Some("1"), Some(0)),
        token(" two", None, Some(300)),
        token(" three", Some("1"), Some(600)),
        token("<end>", None, None),
    ]);
    assert_eq!(texts(&segments), ["One two three"]);
    assert_eq!(labels(&segments), ["Speaker 1"]);
}
