//! Only my voice, judged on the Mac: what of a Soniox stream is shown, what
//! may be delivered and what is final.

use std::sync::{Arc, Mutex};

use bytes::Bytes;
use futures_util::FutureExt as _;
use serde_json::{Value, json};
use untype_core::soniox_transcriber::{SonioxTranscriber, SonioxTranscriberOptions};
use untype_core::transcription_session_types::{RuntimeTranscriber as _, TranscriberEventHandlers};
use untype_core::voice_filter::{SonioxVoiceFilterMode, VoiceFilterEvent};
use untype_core::voice_judge::*;

mod stt_support;
use stt_support::MockRealtimeWebSocket;

/// The user is loud, others are not; zeros make it fail, and a sound at full
/// scale makes it slow.
struct LoudModel;

impl VoiceModel for LoudModel {
    fn print(&self, samples: &[f32]) -> Result<Vec<f32>, String> {
        let loud = samples.iter().fold(0f32, |most, sample| most.max(sample.abs()));
        if loud == 0.0 {
            return Err("nothing heard".to_string());
        }
        if loud > 0.99 {
            std::thread::sleep(std::time::Duration::from_secs(3));
        }
        Ok(if loud > 0.3 { vec![1.0, 0.0] } else { vec![-1.0, 0.0] })
    }
}

fn mode() -> SonioxVoiceFilterMode {
    mode_with(true, VoiceSwitch::new(true))
}

fn mode_with(labels: bool, switch: VoiceSwitch) -> SonioxVoiceFilterMode {
    let prints = vec![vec![1.0, 0.0]; 3];
    let voice = LearnedVoice { learned_at: "x".to_string(), seconds: 30.0, level_db: -20.0, prints };
    let profile = VoiceProfile { model: "m".to_string(), voices: vec![voice] };
    let strangers = vec![vec![-1.0, 0.0]; 3];
    {
        let judge = Arc::new(VoiceJudge::new(Arc::new(LoudModel), profile, &strangers).unwrap());
        SonioxVoiceFilterMode::Judge { judge, labels, switch }
    }
}

struct Stream {
    transcriber: SonioxTranscriber,
    socket: Arc<MockRealtimeWebSocket>,
    log: Arc<Mutex<Vec<String>>>,
}

impl Stream {
    async fn open() -> Self {
        Self::open_with(mode()).await
    }

    async fn open_with(mode: SonioxVoiceFilterMode) -> Self {
        let options =
            SonioxTranscriberOptions::new("k", "m", "wss://x", vec!["el".to_string()], 16_000, true)
                .with_finalize_drain_nanoseconds(0)
                .with_voice_filter(Some(mode));
        let socket = MockRealtimeWebSocket::new();
        let transcriber = SonioxTranscriber::new(options, socket.clone());
        let log: Arc<Mutex<Vec<String>>> = Arc::default();
        let (partial, r#final, error, events) = (log.clone(), log.clone(), log.clone(), log.clone());
        transcriber.set_handlers(TranscriberEventHandlers::new(
            Arc::new(move |text| partial.lock().unwrap().push(format!("partial:{text}"))),
            Arc::new(move |text| {
                r#final.lock().unwrap().push(format!("final:{text}"));
                async {}.boxed()
            }),
            Arc::new(move |failure| {
                error.lock().unwrap().push(format!("error:{failure}"));
                async {}.boxed()
            }),
        ));
        transcriber.set_on_voice_filter_event(Some(Arc::new(move |event| {
            events.lock().unwrap().push(match event {
                VoiceFilterEvent::Preview(text) => format!("shown:{text}"),
                VoiceFilterEvent::Judged { mine, doubtful, dropped } => format!("judged:{mine}/{doubtful}/{dropped}"),
                VoiceFilterEvent::JudgeFailed(message) => format!("failed:{message}"),
                other => format!("{other:?}"),
            });
        })));
        transcriber.start().await.unwrap();
        Self { transcriber, socket, log }
    }

    async fn hear(&self, level: i16, ms: usize) {
        self.transcriber.push_audio(Bytes::from(level.to_le_bytes().repeat(ms * 16))).await.unwrap();
    }

    /// Tokens of one frame: text, label, start, end, finished.
    async fn say(&self, tokens: &[(&str, &str, i64, i64, bool)]) -> Vec<String> {
        let tokens: Vec<Value> = tokens
            .iter()
            .map(|(text, speaker, start, end, is_final)| {
                json!({"text": text, "speaker": speaker, "start_ms": start, "end_ms": end, "is_final": is_final})
            })
            .collect();
        self.transcriber.handle_text_frame(&json!({"tokens": tokens}).to_string()).await;
        std::mem::take(&mut *self.log.lock().unwrap())
    }
}

const ME: i16 = 16_000;
const OTHER: i16 = 3_000;

#[tokio::test(flavor = "multi_thread")]
async fn text_is_shown_at_once_and_delivered_when_it_was_judged() {
    let stream = Stream::open().await;
    let config = stream.socket.sent_texts();
    assert!(config[0].contains("\"enable_speaker_diarization\":true"));
    assert_eq!((config.len(), stream.socket.sent_binaries().len()), (1, 0), "no sample of the voice is sent");

    stream.hear(ME, 700).await;
    assert_eq!(stream.say(&[("Let", "1", 0, 600, false)]).await, ["shown:Let"], "too short to tell");
    stream.hear(ME, 800).await;
    let heard = stream.say(&[("Let", "1", 0, 600, true), (" me", "1", 650, 1_400, false)]).await;
    assert_eq!(heard, ["shown:Let me", "partial:Let me"]);

    // Someone else, under the user's label.
    stream.hear(0, 1_000).await;
    stream.hear(OTHER, 700).await;
    let heard = stream.say(&[(" me", "1", 650, 1_400, true), (" no", "1", 2_550, 3_100, false)]).await;
    assert_eq!(heard, ["shown:Let me no", "partial:Let me"]);
    stream.hear(OTHER, 800).await;
    let heard = stream.say(&[(" no", "1", 2_550, 3_100, true), (" way", "1", 3_150, 3_950, false)]).await;
    assert_eq!(heard, ["shown:Let me", "partial:Let me"]);

    // The user again, under another label.
    stream.hear(0, 500).await;
    stream.hear(ME, 600).await;
    let end = [(" way", "1", 3_150, 3_950, true), (" see", "3", 4_550, 5_000, true), (".", "3", 5_000, 5_020, true), ("<fin>", "", 0, 0, true)];
    let heard = stream.say(&end).await;
    assert_eq!(heard.last().unwrap(), "final:Let me see.");
    assert!(heard.contains(&"judged:3/0/2".to_string()), "{heard:?}");
    assert!(!heard.iter().any(|line| line.contains("way") && !line.starts_with("shown")), "{heard:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_final_when_only_others_spoke() {
    let stream = Stream::open().await;
    stream.hear(OTHER, 2_000).await;
    let heard = stream.say(&[("Not", "1", 0, 800, true), (" me", "1", 850, 1_900, true), ("<end>", "", 0, 0, true)]).await;
    assert_eq!(heard, ["shown:", "shown:", "judged:0/0/2"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_judge_that_fails_or_is_slow_loses_no_word() {
    let stream = Stream::open().await;
    stream.hear(0, 2_000).await;
    let heard = stream.say(&[("a", "1", 0, 1_900, true), ("<fin>", "", 0, 0, true)]).await;
    assert_eq!(heard.iter().filter(|line| line.starts_with("failed:nothing heard")).count(), 1);
    assert_eq!(heard.last().unwrap(), "final:a");

    let stream = Stream::open().await;
    stream.hear(i16::MAX, 2_000).await;
    let start = std::time::Instant::now();
    let heard = stream.say(&[("a", "1", 0, 1_900, true), ("<fin>", "", 0, 0, true)]).await;
    assert_eq!(heard.last().unwrap(), "final:a");
    assert!(heard.contains(&"failed:the judge took too long".to_string()));
    assert!(start.elapsed().as_secs_f64() < 4.0);
}

#[tokio::test]
async fn audio_of_another_rate_is_refused() {
    let options = SonioxTranscriberOptions::new("k", "m", "wss://x", vec!["el".to_string()], 48_000, true)
        .with_voice_filter(Some(mode()));
    let error = SonioxTranscriber::new(options, MockRealtimeWebSocket::new()).start().await.unwrap_err();
    assert!(error.to_string().contains("16000 Hz"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn it_is_switched_in_the_middle_of_a_dictation() {
    let switch = VoiceSwitch::new(false);
    let stream = Stream::open_with(mode_with(false, switch.clone())).await;
    assert!(!stream.socket.sent_texts()[0].contains("diarization"), "off: the provider is asked as ever");
    // Off: everyone's words, at once, however short.
    stream.hear(OTHER, 500).await;
    assert_eq!(stream.say(&[("They", "", 0, 400, false)]).await, ["shown:They", "partial:They"]);
    stream.hear(0, 1_000).await;
    // On: what was said before stays.
    switch.set(true);
    stream.hear(OTHER, 1_500).await;
    let heard = stream.say(&[("They", "", 0, 400, true), (" do", "", 1_600, 2_900, false)]).await;
    assert_eq!(heard, ["shown:They", "partial:They"]);
    stream.hear(0, 1_000).await;
    stream.hear(ME, 1_500).await;
    let heard = stream.say(&[(" do", "", 1_600, 2_900, true), (" I", "", 4_100, 5_400, false)]).await;
    assert_eq!(heard, ["shown:They I", "partial:They I"]);
    // Off again.
    stream.hear(0, 1_000).await;
    switch.set(false);
    stream.hear(OTHER, 1_000).await;
    let heard = stream.say(&[(" I", "", 4_100, 5_400, true), (" all", "", 6_600, 7_300, true), ("<fin>", "", 0, 0, true)]).await;
    assert_eq!(heard.last().unwrap(), "final:They I all");
}

#[test]
fn a_stream_is_made_again_only_when_it_cannot_serve() {
    let on = mode_with(true, VoiceSwitch::new(true));
    assert_eq!(on, mode_with(true, VoiceSwitch::new(false)), "the switch is turned in a running one");
    assert_ne!(on, mode_with(false, VoiceSwitch::new(true)));
    assert_ne!(on, SonioxVoiceFilterMode::Learn);
}
