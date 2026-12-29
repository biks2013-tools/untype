//! Only my voice, decided on the Mac: `voice_judge.rs`.

use std::sync::Arc;

use serde_json::Value;
use untype_core::voice_judge::*;

/// Hears one of two voices: the sign of the sound's average says which. A
/// sound of zeros is one it fails on.
struct SignModel;

impl VoiceModel for SignModel {
    fn print(&self, samples: &[f32]) -> Result<Vec<f32>, String> {
        let mean = samples.iter().sum::<f32>() / samples.len() as f32;
        if mean == 0.0 {
            return Err("nothing heard".to_string());
        }
        let share = (mean * 4.0).clamp(-1.0, 1.0);
        Ok(vec![share, (1.0 - share * share).max(0.0).sqrt()])
    }
}

const MINE: i16 = 16_000;
const OTHER: i16 = -16_000;

fn judge() -> Arc<VoiceJudge> {
    let voice = |share: f32| vec![share, (1.0 - share * share).sqrt()];
    let prints = vec![voice(1.0), voice(0.95), voice(0.9)];
    let learned = LearnedVoice { learned_at: "x".to_string(), seconds: 30.0, level_db: -25.0, prints };
    let profile = VoiceProfile { model: "m".to_string(), voices: vec![learned] };
    let strangers = [voice(-1.0), voice(-0.9), voice(-0.8), voice(-0.7)];
    Arc::new(VoiceJudge::new(Arc::new(SignModel), profile, &strangers).unwrap())
}

fn sound(parts: &[(i16, i64)]) -> Vec<u8> {
    parts.iter().flat_map(|(value, ms)| value.to_le_bytes().repeat((ms * SAMPLE_RATE / 1000) as usize)).collect()
}

fn word(text: &str, speaker: &str, start: i64, end: i64) -> Piece {
    Piece { text: text.to_string(), speaker: Some(speaker.to_string()), time: Some((start, end)) }
}

use Verdict::{Doubtful, Mine, NotMine, Open};

#[test]
fn the_classifier_is_the_one_that_was_measured() {
    let recorded: Value = serde_json::from_str(include_str!("fixtures/voice_judge.json")).unwrap();
    let rows = |key: &str| -> Vec<Vec<f32>> {
        let rows = recorded[key].as_array().unwrap().iter();
        rows.map(|row| row.as_array().unwrap().iter().map(|value| value.as_f64().unwrap() as f32).collect()).collect()
    };
    let (mine, strangers) = (rows("mine"), rows("strangers"));
    let slices = |rows: &'static [Vec<f32>]| rows.iter().map(Vec::as_slice).collect::<Vec<_>>();
    let weights = fit(&slices(mine.leak()), &slices(strangers.leak())).unwrap();
    let theirs = recorded["weights"].as_array().unwrap().iter().chain([&recorded["constant"]]);
    for (ours, theirs) in weights.iter().zip(theirs) {
        assert!((ours - theirs.as_f64().unwrap()).abs() < 1e-3, "{ours} {theirs}");
    }
    assert_eq!(fit(&[], &[]), None);
}

#[test]
fn a_label_that_changes_hands_does_not_take_the_voice_along() {
    let judge = PhraseJudge::new(judge());
    // The provider calls everyone "1": first the user, then someone else.
    judge.append(&sound(&[(MINE, 2_000), (0, 500), (OTHER, 4_000), (0, 500), (MINE, 2_000)]));
    let pieces = [
        word("mine", "1", 0, 1_900),
        word(" theirs", "1", 2_900, 6_200),
        Piece { text: ".".to_string(), speaker: None, time: None },
        word(" mine", "1", 7_200, 8_900),
    ];
    let verdicts = judge.verdicts(&pieces, true);
    assert_eq!(verdicts[..3], [Mine, NotMine, NotMine]);
    // And the user keeps their words when the provider gives them another label.
    let judge = PhraseJudge::new(self::judge());
    judge.append(&sound(&[(MINE, 2_000), (OTHER, 2_000), (MINE, 2_000)]));
    let pieces = [word("a", "1", 0, 1_900), word("b", "2", 2_100, 3_800), word("c", "7", 4_200, 5_900)];
    assert_eq!(judge.verdicts(&pieces, true), [Mine, NotMine, Mine]);
}

#[test]
fn a_word_is_open_until_enough_was_heard() {
    let judge = PhraseJudge::new(judge());
    judge.append(&sound(&[(MINE, 700)]));
    assert_eq!(judge.verdicts(&[word("so", "1", 100, 600)], false), [Open]);
    // A pause ends the phrase.
    judge.append(&sound(&[(0, 800)]));
    assert_eq!(judge.verdicts(&[word("so", "1", 100, 600)], false), [Mine]);
    // The next one: judged when a second of it was heard, or at the end.
    judge.append(&sound(&[(OTHER, 900)]));
    let two = [word("so", "1", 100, 600), word(" no", "2", 1_600, 2_350)];
    assert_eq!(judge.verdicts(&two, false), [Mine, Open]);
    assert_eq!(judge.verdicts(&two, true), [Mine, NotMine]);
}

#[test]
fn what_cannot_be_judged_is_kept() {
    let judge = PhraseJudge::new(judge());
    judge.append(&sound(&[(0, 2_000)]));
    assert_eq!(judge.verdicts(&[word("a", "1", 0, 1_500)], true), [Doubtful]);
    assert_eq!(judge.take_failure().as_deref(), Some("nothing heard"));
    assert_eq!(judge.take_failure(), None);
    // Times beyond the audio, and words without a time.
    assert_eq!(judge.verdicts(&[word("a", "1", 90_000, 91_000)], true), [Doubtful]);
    assert_eq!(judge.verdicts(&[Piece { text: "a".to_string(), speaker: None, time: None }], true), [Doubtful]);
    assert_eq!(judge.verdicts(&[], true), []);
}

#[test]
fn a_long_stream_is_judged_by_its_own_time() {
    let judge = PhraseJudge::new(judge());
    for _ in 0..200 {
        judge.append(&sound(&[(OTHER, 1_000)]));
    }
    judge.append(&sound(&[(MINE, 2_000)]));
    let pieces = [word("a", "1", 198_000, 199_800), word("b", "2", 200_100, 201_900)];
    assert_eq!(judge.verdicts(&pieces, true), [NotMine, Mine]);
}

#[test]
fn learning_says_what_is_wrong() {
    // A voice that rises and falls, with pauses.
    let speech = |seconds: usize, loud: f32, room: f32, voice: fn(usize) -> f32| -> Vec<f32> {
        (0..seconds * 16_000)
            .map(|at| {
                let is_pause = at / 8_000 % 5 == 4;
                let sign = if at % 2 == 0 { 1.0 } else { -0.2 };
                if is_pause { room * sign } else { loud * sign * voice(at) }
            })
            .collect()
    };
    let one = |_: usize| 1.0;
    let learn = |heard: Vec<f32>| learn(&SignModel, &heard, "t".to_string());
    let learned = learn(speech(20, 0.3, 0.001, one)).unwrap();
    assert!(learned.seconds > 14.0 && learned.prints.len() > 20, "{} {}", learned.seconds, learned.prints.len());
    assert!(matches!(learn(speech(5, 0.3, 0.001, one)), Err(LearningProblem::TooLittleSpeech { .. })));
    assert!(matches!(learn(speech(20, 0.0005, 0.00001, one)), Err(LearningProblem::TooQuiet { .. })));
    assert!(matches!(learn(speech(20, 0.3, 0.2, one)), Err(LearningProblem::TooNoisy)));
    assert!(matches!(learn(Vec::new()), Err(LearningProblem::TooQuiet { .. })));
    let two = |at: usize| if at / 80_000 % 2 == 0 { 1.0 } else { -1.0 };
    assert_eq!(learn(speech(40, 0.6, 0.001, two)), Err(LearningProblem::SeveralVoices));
}
