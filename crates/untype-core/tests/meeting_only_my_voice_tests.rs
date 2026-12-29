//! Port of Tests/UntypeMacTests/MeetingOnlyMyVoiceTests.swift
//!
//! Left for the module it needs: `meetingOnlyMyVoiceIsOffByDefaultAndStored`
//! (MeetingPreferences).
#![cfg(feature = "stt")]

use untype_core::voice_filter::VoiceSample;

#[cfg(feature = "meeting")]
mod meeting {
    use untype_core::meeting_transcript::{MeetingToken, MeetingUserVoiceFilter};

    fn token(text: &str, speaker: Option<&str>, start: Option<i64>, is_final: bool) -> MeetingToken {
        MeetingToken {
            speaker: speaker.map(str::to_string),
            start_ms: start,
            end_ms: start.map(|start| start + 200),
            ..MeetingToken::new(text, is_final)
        }
    }

    fn texts(tokens: &[MeetingToken]) -> Vec<&str> {
        tokens.iter().map(|token| token.text.as_str()).collect()
    }

    #[test]
    fn the_microphone_transcript_keeps_the_speaker_of_the_voice_sample() {
        let mut filter = MeetingUserVoiceFilter::new(4_200);
        // The sample is recognised and finished: nothing reaches the transcript.
        let sample = filter.filter(&[
            token(" my", Some("2"), Some(100), true),
            token(" voice", Some("2"), Some(600), true),
            token(".", Some("2"), None, true),
            token("<fin>", None, None, true),
        ]);
        assert_eq!(texts(&sample), ["<fin>"]);
        assert_eq!(filter.user_speaker().as_deref(), Some("2"));

        // The call from the loudspeakers (speaker 1), then the user (speaker 2).
        let kept = filter.filter(&[
            token(" Hello", Some("1"), Some(5_000), true),
            token(" everyone", Some("1"), Some(5_300), true),
            token(".", Some("1"), None, true),
            token(" Yes", Some("2"), Some(6_200), true),
            token(" agreed", Some("2"), Some(6_500), true),
            token(".", Some("2"), None, true),
            token("<end>", None, None, true),
        ]);
        assert_eq!(texts(&kept), [" Yes", " agreed", ".", "<end>"]);
        // Times count from the microphone's start, not from the sample's.
        assert!(kept[0].start_ms == Some(2_000) && kept[0].end_ms == Some(2_200));
        assert!(filter.kept_words() == 2 && filter.dropped_words() == 2);
    }

    #[test]
    fn the_sample_in_progress_already_names_the_user_of_the_meeting() {
        let mut filter = MeetingUserVoiceFilter::new(4_200);
        let kept = filter.filter(&[
            token(" my", Some("1"), Some(100), false),
            token(" hi", Some("1"), Some(4_500), false),
            token(" echo", Some("2"), Some(4_900), false),
        ]);
        assert_eq!(texts(&kept), [" hi"]);
        assert!(filter.kept_words() == 0 && filter.dropped_words() == 0);
    }

    #[test]
    fn nothing_is_dropped_from_the_meeting_while_the_sample_is_not_recognised() {
        let mut filter = MeetingUserVoiceFilter::new(4_200);
        let kept = filter.filter(&[
            token(" one", Some("1"), Some(4_500), true),
            token(" two", Some("2"), Some(4_900), true),
            token(" three", None, Some(5_300), true),
        ]);
        assert_eq!(kept.len(), 3);
        assert_eq!(filter.user_speaker(), None);
    }
}

#[test]
fn the_voice_sample_is_sent_with_a_short_silence_after_it() {
    let sample = VoiceSample::new(vec![0; 32_000], 16_000);
    assert_eq!(sample.lead_ms(), 1_200);
    assert_eq!(sample.lead().len(), 32_000 + 6_400);
}
