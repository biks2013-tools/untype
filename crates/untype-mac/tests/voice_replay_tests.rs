//! Only my voice against dialogues that really went through the provider
//! (`test_scripts/voice-lab`). The recordings are not in the repository:
//! `UNTYPE_VOICE_LAB=<folder> cargo test … -- --ignored --nocapture`, with
//! `teach-*.wav` of the user and `dia/*.wav` beside `dia/*.json`.
#![cfg(feature = "models")]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;
use untype_core::voice_judge::{PhraseJudge, Piece, Tuning, Verdict, VoiceJudge, learn, samples};
use untype_mac::voice_model::{CoreMLVoiceModel, strangers};
use untype_mac::voice_profile::VoiceProfileStore;

fn pcm(path: &Path) -> Vec<u8> {
    let bytes = std::fs::read(path).unwrap();
    let at = bytes.windows(4).position(|name| name == b"data").unwrap();
    bytes[at + 8..].to_vec()
}

fn files(folder: &Path, start: &str, end: &str) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()).collect();
    files.retain(|path| {
        let name = path.file_name().unwrap().to_string_lossy();
        name.starts_with(start) && name.ends_with(end)
    });
    files.sort();
    files
}

#[test]
#[ignore = "needs recordings that are not in the repository"]
fn dialogues_with_strangers() {
    let lab = PathBuf::from(std::env::var("UNTYPE_VOICE_LAB").unwrap());
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/voice/VoicePrint.mlmodelc");
    let model = Arc::new(CoreMLVoiceModel::load(&path).unwrap());
    let mut profile = VoiceProfileStore::empty();
    for path in files(&lab, "teach-", ".wav") {
        let voice = learn(&*model, &samples(&pcm(&path)), "x".to_string()).unwrap();
        println!("{}: {:.0} s, {:.0} dB, {} prints", path.display(), voice.seconds, voice.level_db, voice.prints.len());
        profile.voices.push(voice);
        let start = std::time::Instant::now();
        let judge = Arc::new(VoiceJudge::new(model.clone(), profile.clone(), strangers()).unwrap());
        println!("  the judge was ready after {:.1} s", start.elapsed().as_secs_f64());
        let mut tunings = vec![Tuning::default()];
        if std::env::var("UNTYPE_VOICE_SWEEP").is_ok() {
            for (pause_ms, after_ms, limit, memory) in others_to_try() {
                tunings.push(Tuning { pause_ms, after_ms, limit, memory, ..Tuning::default() });
            }
        }
        for tuning in tunings {
        // The two days of the dialogues (the first ten letters of a file's name), each on its own.
        let first = files(&lab.join("dia"), "", ".json").remove(0);
        let first_day: String = first.file_name().unwrap().to_string_lossy().chars().take(10).collect();
        let (mut lost, mut mine, mut let_in, mut others, mut slowest) = ([0; 2], [0; 2], [0; 2], [0; 2], 0f64);
        for file in files(&lab.join("dia"), "", ".json") {
            let recorded: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
            let lead = recorded["lead"].as_f64().unwrap() as i64;
            let day = usize::from(!file.file_name().unwrap().to_string_lossy().starts_with(&first_day));
            let sound = file.with_extension("").with_extension("wav");
            let judging = PhraseJudge::with_tuning(judge.clone(), tuning);
            let sound = pcm(&sound);
            let mut given = 0;
            let tokens = recorded["tokens"].as_array().unwrap().iter();
            let pieces: Vec<Piece> = tokens
                .filter_map(|token| {
                    let (start, end) = (token["start_ms"].as_i64()? - lead, token["end_ms"].as_i64()? - lead);
                    let text = token["text"].as_str()?.to_string();
                    (start >= 0 && text.contains(char::is_alphanumeric)).then(|| Piece {
                        text,
                        speaker: token["speaker"].as_str().map(str::to_string),
                        time: Some((start, end)),
                    })
                })
                .collect();
            let mut here = (0, 0);
            // Utterance after utterance, as the provider ends them.
            for utterance in pieces.chunk_by(|a, b| b.time.unwrap().0 - a.time.unwrap().1 < 700) {
                // The sound as far as it was heard by then.
                let heard = ((utterance.last().unwrap().time.unwrap().1 + 700) as usize * 32).min(sound.len());
                judging.append(&sound[given..heard.max(given)]);
                given = heard.max(given);
                let start = std::time::Instant::now();
                let verdicts = judging.verdicts(utterance, true);
                slowest = slowest.max(start.elapsed().as_secs_f64());
                for (piece, verdict) in utterance.iter().zip(verdicts) {
                    let (start, end) = piece.time.unwrap();
                    let middle = (start + end) as f64 / 2000.0;
                    let turns = recorded["truth"].as_array().unwrap().iter();
                    let far = |turn: &Value| (turn[0].as_f64().unwrap() - middle).max(middle - turn[1].as_f64().unwrap()).max(0.0);
                    let turn = turns.min_by(|a, b| far(a).total_cmp(&far(b))).unwrap();
                    if turn[2].as_i64().unwrap() < 0 {
                        mine[day] += 1;
                        lost[day] += usize::from(verdict == Verdict::NotMine);
                    } else {
                        others[day] += 1;
                        let_in[day] += usize::from(verdict != Verdict::NotMine);
                        here = (here.0 + usize::from(verdict != Verdict::NotMine), here.1 + 1);
                    }
                }
            }
            if here.0 * 5 > here.1 {
                println!("  {}: {} of {} words of others let in", file.file_name().unwrap().to_string_lossy(), here.0, here.1);
            }
        }
        let share = |part: [usize; 2], of: [usize; 2]| [0, 1].map(|day| 100.0 * part[day] as f64 / of[day] as f64);
        let (lost, let_in) = (share(lost, mine), share(let_in, others));
        println!(
            "taught {} pause {} after {} limit {:+.1} memory {:.1}: lost {:4.1} {:4.1}  let in {:4.1} {:4.1}  sum {:.1}  slowest {:.0} ms",
            profile.voices.len(), tuning.pause_ms, tuning.after_ms, tuning.limit, tuning.memory,
            lost[0], lost[1], let_in[0], let_in[1], lost[0] + lost[1] + let_in[0] + let_in[1], slowest * 1000.0
        );
        }
    }
}

/// Other values to compare with, for `UNTYPE_VOICE_SWEEP=1`.
fn others_to_try() -> Vec<(i64, i64, f32, f32)> {
    let mut all = Vec::new();
    for limit in [-0.75, 0.0, 0.25, 0.5, 1.0] {
        for memory in [0.25, 0.5, 1.0] {
            all.push((900, 450, limit, memory));
        }
    }
    all
}
