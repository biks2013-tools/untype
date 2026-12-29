//! Port of Tests/UntypeMacTests/MeetingDictationMuteTests.swift
#![cfg(feature = "audio")]

use untype_core::swift_json::{self, Options};
use untype_mac::untype_ui_settings::MeetingPreferences;

#[test]
fn dictation_is_kept_out_of_the_meeting_by_default() {
    assert!(MeetingPreferences::default().mutes_microphone_while_dictating());
    // A settings file written before the switch existed.
    let old: MeetingPreferences = serde_json::from_str(r#"{"language":"en","silenceMinutes":3}"#).unwrap();
    assert_eq!(old.mute_while_dictating, None);
    assert!(old.mutes_microphone_while_dictating());
}

#[test]
fn mute_while_dictating_switch_is_stored() {
    let meeting = MeetingPreferences { mute_while_dictating: Some(false), ..Default::default() };
    let stored: MeetingPreferences =
        serde_json::from_str(&swift_json::encode(&meeting, Options::NONE).unwrap()).unwrap();
    assert_eq!(stored.mute_while_dictating, Some(false));
    assert!(!stored.mutes_microphone_while_dictating());
}

#[cfg(feature = "recorder")]
mod recorder {
    use bytes::Bytes;
    use untype_mac::meeting_recorder::{MeetingMicrophoneGate, MeetingRecorder};

    const PCM: Bytes = Bytes::from_static(&[1, 2, 3, 4, 5, 6]);

    #[test]
    fn microphone_gate_passes_audio_until_muted() {
        let gate = MeetingMicrophoneGate::new();
        assert!(!gate.is_muted());
        assert_eq!(gate.filter(PCM), PCM);
    }

    #[test]
    fn muted_microphone_gate_gives_silence_of_the_same_length() {
        let gate = MeetingMicrophoneGate::new();
        gate.set_muted(true);
        assert_eq!(gate.filter(PCM), vec![0; 6]);
        gate.set_muted(false);
        assert_eq!(gate.filter(PCM), PCM);
    }

    #[test]
    fn meeting_recorder_mutes_its_microphone_on_request() {
        let recorder = MeetingRecorder::new();
        recorder.set_microphone_muted(true);
        assert!(recorder.microphone_gate.is_muted());
        recorder.set_microphone_muted(false);
        assert!(!recorder.microphone_gate.is_muted());
    }
}
