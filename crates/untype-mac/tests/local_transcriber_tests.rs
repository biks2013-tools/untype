//! Dictation with a model that hears whole pieces of sound
//! (`local_speech/transcriber.rs`): with a stand-in, and with the real model
//! when `UNTYPE_LOCAL_SPEECH=<16 kHz mono wav>` is given (`UNTYPE_LOCAL_MODEL`: which).
#![cfg(feature = "cli")]

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use untype_core::transcription_session_types::{RuntimeTranscriber, TranscriberEventHandlers};
use untype_core::untype_error::UntypeError;
use untype_mac::local_speech::{Hearing, LocalSpeechModel, LocalTranscriber, LocalTranscriberOptions};

/// 100 ms of sound of one value.
fn sound(value: i16, tenths: usize) -> Vec<Bytes> {
    vec![Bytes::from(value.to_le_bytes().repeat(1_600)); tenths]
}

/// Speech is what is louder than 0.1; its text is its length in tenths.
#[derive(Default)]
struct Fake {
    asked: Arc<AtomicUsize>,
    broken: bool,
}

impl Hearing for Fake {
    fn speech(&mut self, samples: &[f32]) -> Result<Vec<(usize, usize)>, String> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        if self.broken {
            return Err("no".to_string());
        }
        let mut found: Vec<(usize, usize)> = Vec::new();
        for (at, sample) in samples.iter().enumerate().filter(|(_, sample)| **sample > 0.1) {
            match found.last_mut() {
                Some(last) if last.1 == at => last.1 = at + 1,
                _ => found.push((at, at + 1)),
            }
            let _ = sample;
        }
        Ok(found)
    }

    fn text(&mut self, samples: &[f32], languages: &[String]) -> Result<String, String> {
        assert_eq!(languages, ["el", "en"]);
        Ok(format!("{} tenths.", samples.iter().filter(|sample| **sample > 0.1).count() / 1_600))
    }
}

type Said = Arc<Mutex<Vec<String>>>;

async fn started(ends_at_pauses: bool, fake: Fake) -> (Arc<LocalTranscriber>, Said) {
    let options =
        LocalTranscriberOptions { model: String::new(), languages: vec!["el".into(), "en".into()], enable_endpoint_detection: ends_at_pauses };
    let fake = Mutex::new(Some(fake));
    let transcriber = Arc::new(LocalTranscriber::with_hearing(
        options,
        Arc::new(move || Ok(Box::new(fake.lock().unwrap().take().unwrap()) as Box<dyn Hearing>)),
    ));
    let said = listen(&transcriber);
    transcriber.start().await.unwrap();
    (transcriber, said)
}

fn listen(transcriber: &LocalTranscriber) -> Said {
    let said = Said::default();
    let (partials, finals, errors) = (said.clone(), said.clone(), said.clone());
    transcriber.set_handlers(TranscriberEventHandlers::new(
        Arc::new(move |text| partials.lock().unwrap().push(format!("partial {text}"))),
        Arc::new(move |text| {
            finals.lock().unwrap().push(format!("final {text}"));
            Box::pin(async {})
        }),
        Arc::new(move |error| {
            errors.lock().unwrap().push(format!("error {error}"));
            Box::pin(async {})
        }),
    ));
    said
}

async fn push(transcriber: &LocalTranscriber, chunks: Vec<Bytes>) {
    for chunk in chunks {
        transcriber.push_audio(chunk).await.unwrap();
        tokio::time::sleep(Duration::from_millis(4)).await;
    }
}

fn finals(said: &Said) -> Vec<String> {
    said.lock().unwrap().iter().filter(|line| !line.starts_with("partial")).cloned().collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_phrase_is_shown_while_it_grows_and_given_whole_at_the_release() {
    for ends_at_pauses in [true, false] {
        let (transcriber, said) = started(ends_at_pauses, Fake::default()).await;
        push(&transcriber, sound(0, 20)).await;
        push(&transcriber, sound(9_000, 25)).await;
        transcriber.commit().await.unwrap();
        assert_eq!(finals(&said), ["final 25 tenths."]);
        let partials = said.lock().unwrap().iter().filter(|line| line.starts_with("partial")).count();
        assert!(partials >= 2, "{partials}");
        assert!(!said.lock().unwrap().iter().any(|line| line.starts_with("partial") && line.ends_with('.')), "{said:?}");
        // The next turn begins empty.
        push(&transcriber, sound(0, 10)).await;
        push(&transcriber, sound(9_000, 4)).await;
        transcriber.commit().await.unwrap();
        assert_eq!(finals(&said), ["final 25 tenths.", "final 4 tenths."]);
        transcriber.stop().await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pause_ends_a_phrase_by_itself() {
    let (transcriber, said) = started(true, Fake::default()).await;
    push(&transcriber, [sound(9_000, 12), sound(0, 14), sound(9_000, 6)].concat()).await;
    transcriber.commit().await.unwrap();
    assert_eq!(finals(&said), ["final 12 tenths.", "final 6 tenths."]);
}

/// A warm session sends zeros for hours: the model is left alone. And a
/// noise without speech gives no words.
#[tokio::test(flavor = "multi_thread")]
async fn silence_and_noise_give_nothing() {
    let fake = Fake::default();
    let asked = fake.asked.clone();
    let (transcriber, said) = started(true, fake).await;
    push(&transcriber, sound(0, 60)).await;
    assert_eq!(asked.load(Ordering::SeqCst), 0);
    push(&transcriber, sound(500, 10)).await;
    push(&transcriber, sound(0, 40)).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    let so_far = asked.load(Ordering::SeqCst);
    push(&transcriber, sound(0, 60)).await;
    assert_eq!(asked.load(Ordering::SeqCst), so_far);
    push(&transcriber, sound(500, 2)).await;
    transcriber.commit().await.unwrap();
    assert!(said.lock().unwrap().is_empty(), "{said:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_long_dictation_is_given_in_pieces_and_loses_nothing() {
    let (transcriber, said) = started(false, Fake::default()).await;
    // 70 s without a pause that would end a phrase.
    push(&transcriber, sound(9_000, 700)).await;
    transcriber.commit().await.unwrap();
    let pieces: Vec<usize> =
        finals(&said).iter().map(|line| line.split(' ').nth(1).unwrap().parse().unwrap()).collect();
    assert!(pieces.len() >= 3, "{pieces:?}");
    assert_eq!(pieces.iter().sum::<usize>(), 700, "{pieces:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn failures_are_told() {
    let (transcriber, said) = started(true, Fake { broken: true, ..Default::default() }).await;
    push(&transcriber, sound(9_000, 10)).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(finals(&said), ["error local_speech: Speech recognition on this Mac: no"]);

    let options = LocalTranscriberOptions { model: String::new(), languages: Vec::new(), enable_endpoint_detection: true };
    let missing = LocalTranscriber::with_hearing(options, Arc::new(|| Err("not there".to_string())));
    let error = missing.start().await.unwrap_err();
    // Not tried again and again: the user has to do something.
    assert_eq!(error.downcast_ref::<UntypeError>().unwrap().exit_code.raw_value(), 2);
}

/// A final's own handler may stop the session.
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_from_a_final_does_not_hang() {
    let (transcriber, _) = started(true, Fake::default()).await;
    let again = Arc::downgrade(&transcriber);
    transcriber.set_handlers(TranscriberEventHandlers::new(
        Arc::new(|_| {}),
        Arc::new(move |_| {
            let transcriber = again.upgrade().unwrap();
            Box::pin(async move { transcriber.stop().await.unwrap() })
        }),
        Arc::new(|_| Box::pin(async {})),
    ));
    push(&transcriber, sound(9_000, 5)).await;
    tokio::time::timeout(Duration::from_secs(10), transcriber.commit()).await.unwrap().unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_real_model_dictates() {
    let Ok(path) = std::env::var("UNTYPE_LOCAL_SPEECH") else {
        eprintln!("skipped: UNTYPE_LOCAL_SPEECH names no recording");
        return;
    };
    let file = std::fs::read(path).unwrap();
    let pcm = file[file.windows(4).position(|name| name == b"data").unwrap() + 8..].to_vec();
    let transcriber = LocalTranscriber::new(LocalTranscriberOptions {
        model: std::env::var("UNTYPE_LOCAL_MODEL").unwrap_or_else(|_| "cohere-transcribe-2".to_string()),
        languages: vec!["el".into(), "en".into()],
        enable_endpoint_detection: true,
    });
    // Brings the model as the button in Settings does, when asked to.
    if std::env::var("UNTYPE_LOCAL_BRING").is_ok() {
        let model = std::env::var("UNTYPE_LOCAL_MODEL").unwrap();
        LocalSpeechModel::download(&model, &AtomicBool::new(false), &|_| {}).await.unwrap();
        assert!(LocalSpeechModel::is_installed(&model));
    }
    let said = listen(&transcriber);
    let begun = Instant::now();
    transcriber.start().await.unwrap();
    println!("loaded in {:.1} s", begun.elapsed().as_secs_f64());
    // At the pace of speech, 100 ms at a time.
    for seconds in [2.0, 4.6, 9.3, f64::MAX] {
        said.lock().unwrap().clear();
        let part = &pcm[..pcm.len().min((seconds * 10.0) as usize * 3_200)];
        for chunk in part.chunks(3_200) {
            transcriber.push_audio(Bytes::copy_from_slice(chunk)).await.unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let released = Instant::now();
        transcriber.commit().await.unwrap();
        println!("{:.1} s spoken, text {} ms after the release", part.len() as f64 / 32_000.0, released.elapsed().as_millis());
        said.lock().unwrap().iter().for_each(|line| println!("  {line}"));
    }
    transcriber.stop().await.unwrap();
}
