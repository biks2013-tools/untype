//! The voice model hears and answers as it did where the method was measured
//! (`test_scripts/voice-lab`, Kaldi's features, ONNX Runtime).
#![cfg(feature = "models")]

use std::path::Path;

use base64::Engine as _;
use serde_json::Value;
use untype_core::voice_judge::{VoiceModel as _, samples};
use untype_mac::voice_model::{CoreMLVoiceModel, features, strangers};

fn likeness(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

#[test]
fn the_same_sound_gives_the_same_print() {
    let recorded: Value = serde_json::from_str(include_str!("fixtures/voice_print.json")).unwrap();
    let pcm = base64::engine::general_purpose::STANDARD.decode(recorded["pcm"].as_str().unwrap()).unwrap();
    let samples = samples(&pcm);
    let numbers = |value: &Value| -> Vec<f32> {
        value.as_array().unwrap().iter().map(|number| number.as_f64().unwrap() as f32).collect()
    };
    let features = features(&samples);
    assert_eq!(features.len(), 148 * 80);
    for frame in recorded["frames"].as_array().unwrap() {
        let frame = numbers(frame);
        let ours = &features[frame[0] as usize * 80..][..80];
        for (band, (ours, theirs)) in ours.iter().zip(&frame[1..]).enumerate() {
            assert!((ours - theirs).abs() < 0.02, "frame {}, band {band}: {ours} {theirs}", frame[0]);
        }
    }
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/voice/VoicePrint.mlmodelc");
    let model = CoreMLVoiceModel::load(&path).unwrap();
    let theirs = numbers(&recorded["print"]);
    let likeness_of_both = likeness(&model.print(&samples).unwrap(), &theirs);
    assert!(likeness_of_both > 0.999, "{likeness_of_both}");
    // A quieter microphone changes nothing.
    let quiet: Vec<f32> = samples.iter().map(|sample| sample * 0.05).collect();
    assert!(likeness(&model.print(&quiet).unwrap(), &theirs) > 0.999);
    assert!(model.print(&samples[1..]).is_err());
    assert!(model.print(&vec![0.0; 24_000]).is_ok(), "silence is no failure");
    assert_eq!(strangers().len(), 460);
    assert!(strangers().iter().all(|stranger| (likeness(stranger, stranger) - 1.0).abs() < 1e-4));
    let start = std::time::Instant::now();
    for _ in 0..20 {
        model.print(&samples).unwrap();
    }
    println!("{:.1} ms a print", start.elapsed().as_secs_f64() * 50.0);
}
