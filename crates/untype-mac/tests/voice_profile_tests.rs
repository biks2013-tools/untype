//! The taught voices on disk.
#![cfg(feature = "models")]

use std::os::unix::fs::PermissionsExt as _;

use untype_core::voice_judge::VoiceModel;
use untype_mac::voice_profile::*;

struct OneVoice;

impl VoiceModel for OneVoice {
    fn print(&self, _: &[f32]) -> Result<Vec<f32>, String> {
        Ok(vec![1.0, 0.0])
    }
}

fn speech(seconds: usize) -> Vec<f32> {
    let wave = |at: usize| if at / 8_000 % 5 == 4 { 0.0005 } else { 0.2 };
    (0..seconds * 16_000).map(|at| if at % 2 == 0 { wave(at) } else { -wave(at) }).collect()
}

#[test]
fn voices_are_added_and_kept_private() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("a/voice-profile.json");
    assert_eq!(VoiceProfileStore::load(&path).unwrap(), VoiceProfileStore::empty());
    for number in 0..MOST_VOICES + 2 {
        let (profile, voice) = teach_with(&OneVoice, &speech(20), number.to_string(), &path).unwrap();
        assert_eq!(profile.voices.last(), Some(&voice));
        assert_eq!(VoiceProfileStore::load(&path).unwrap(), profile);
    }
    let voices = VoiceProfileStore::load(&path).unwrap().voices;
    assert_eq!((voices.len(), voices[0].learned_at.as_str()), (MOST_VOICES, "2"), "the oldest are gone");
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
}

#[test]
fn what_cannot_be_used_is_said_and_not_written_over() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("voice-profile.json");
    let problem = teach_with(&OneVoice, &speech(4), "x".to_string(), &path).unwrap_err();
    assert!(problem.starts_with("Only 3 s of speech were heard") || problem.starts_with("Only 4 s"), "{problem}");
    assert!(teach_with(&OneVoice, &vec![0.0; 320_000], "x".to_string(), &path).unwrap_err().contains("Turn up the microphone"));
    assert!(!path.exists());
    for text in ["garbage", r#"{"model":"another","voices":[]}"#] {
        std::fs::write(&path, text).unwrap();
        assert!(teach_with(&OneVoice, &speech(20), "x".to_string(), &path).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    }
}
