//! Port of Tests/UntypeMacTests/MeetingPauseTests.swift
//!
//! plan-074: the user pauses and resumes one side of a meeting recording.
#![cfg(any(feature = "models", feature = "recorder"))]

#[cfg(feature = "models")]
use std::collections::HashSet;
#[cfg(feature = "models")]
use std::sync::{Arc, Mutex};

#[cfg(feature = "models")]
use untype_core::meeting_transcript::MeetingSide::{self, Call, You};
#[cfg(feature = "models")]
use untype_mac::transcription_window::MeetingTranscriptFeed;

#[cfg(feature = "models")]
#[test]
fn the_window_asks_for_a_pause_only_while_recording_and_shows_the_answer() {
    let feed = MeetingTranscriptFeed::new();
    let requests: Arc<Mutex<Vec<String>>> = Arc::default();
    let (asked, answer) = (requests.clone(), Arc::downgrade(&feed));
    feed.set_on_pause_request(Some(Arc::new(move |side: MeetingSide, paused| {
        asked.lock().unwrap().push(format!("{}:{paused}", side.as_str()));
        answer.upgrade().unwrap().set_paused(paused, side);
    })));
    feed.toggle_pause(You);
    assert!(requests.lock().unwrap().is_empty());

    feed.begin("meeting");
    feed.toggle_pause(You);
    assert_eq!(feed.paused(), HashSet::from([You]));
    feed.toggle_pause(Call);
    assert_eq!(feed.paused(), HashSet::from([You, Call]));
    feed.toggle_pause(You);
    assert_eq!(feed.paused(), HashSet::from([Call]));
    assert_eq!(*requests.lock().unwrap(), ["you:true", "call:true", "you:false"]);

    // A pause ends with the recording and never carries over.
    feed.end();
    assert!(feed.paused().is_empty());
    feed.set_paused(true, Call);
    feed.begin("next");
    assert!(feed.paused().is_empty());
}

#[cfg(feature = "recorder")]
mod recorder {
    use bytes::Bytes;
    use untype_core::meeting_transcript::MeetingSide;
    use untype_mac::meeting_recorder::{MeetingMicrophoneGate, MeetingRecorder};

    #[test]
    fn a_paused_side_gives_silence_of_the_same_length() {
        let gate = MeetingMicrophoneGate::new();
        let pcm = Bytes::from_static(&[1, 2, 3, 4, 5, 6]);
        assert_eq!(gate.filter(pcm.clone()), pcm);
        gate.set_paused(true);
        assert_eq!(gate.filter(pcm.clone()), vec![0; 6]);
        gate.set_paused(false);
        assert_eq!(gate.filter(pcm.clone()), pcm);
    }

    #[test]
    fn pause_and_dictation_mute_are_independent() {
        let gate = MeetingMicrophoneGate::new();
        let pcm = Bytes::from_static(&[9, 9]);
        gate.set_paused(true);
        gate.set_muted(true);
        // The dictation turn ends: the side stays paused.
        gate.set_muted(false);
        assert_eq!(gate.filter(pcm.clone()), vec![0; 2]);
        assert!(gate.is_paused());
        gate.set_paused(false);
        assert_eq!(gate.filter(pcm.clone()), pcm);
    }

    #[test]
    fn a_side_cannot_be_paused_when_nothing_is_recorded() {
        let recorder = MeetingRecorder::new();
        assert!(!recorder.set_paused(true, MeetingSide::You));
        assert!(!recorder.is_paused(MeetingSide::You));
        assert!(!recorder.is_paused(MeetingSide::Call));
    }
}
