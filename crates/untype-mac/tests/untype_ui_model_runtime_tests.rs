//! Not in the Swift tests: push-to-talk from the hotkey to the delivered
//! text, with the real `UntypeUIModel`, `TranscriptionSessionRuntime` and
//! `VoiceAgentProtocolController`; only the microphone, the speech provider,
//! the field and the clock are stand-ins. It covers what the recorded cases
//! cannot: the audio gate against the audio that reaches the provider, and
//! the release marker, which only a `TranscriptionSessionRuntime` takes.
#![cfg(feature = "app")]

mod ui_model_support;

use std::process::Command;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use futures_util::FutureExt as _;
use serde_json::json;
use ui_model_support::Player;
use untype_core::resolved_config::{InteractionMode, MarkerConfig, OperatorState, TranslationPolicy};
use untype_core::transcription_session_types::{
    AudioSourceEventHandlers, RuntimeAudioSource, RuntimeTranscriber, TranscriberEventHandlers,
};
use untype_mac::focused_input_delivery::FocusedInputDeliveryResult;
use untype_mac::live_focused_input_typer::LiveInputReconciliation;
use untype_mac::release_latency_logger::{ReleaseLatencyLogRecord, ReleaseLatencyLogWriting};
use untype_mac::transcription_session_runtime::{TranscriptionSessionRuntime, TranscriptionSessionRuntimeOptions};
use untype_mac::untype_runtime_factory::UITranscriptRenderer;
use untype_mac::untype_ui_settings::UntypeUISettingsPatch;
use untype_mac::voice_agent_protocol_controller::VoiceAgentProtocolController;

#[derive(Default)]
struct Microphone(Mutex<Option<AudioSourceEventHandlers>>);

#[async_trait::async_trait]
impl RuntimeAudioSource for Microphone {
    async fn start(&self, handlers: AudioSourceEventHandlers) -> anyhow::Result<()> {
        *self.0.lock().unwrap() = Some(handlers);
        Ok(())
    }
    async fn stop(&self) -> anyhow::Result<()> {
        Ok(())
    }
}

#[derive(Default)]
struct Provider {
    handlers: Mutex<Option<TranscriberEventHandlers>>,
    heard: Mutex<Vec<Bytes>>,
}

#[async_trait::async_trait]
impl RuntimeTranscriber for Provider {
    fn set_handlers(&self, handlers: TranscriberEventHandlers) {
        *self.handlers.lock().unwrap() = Some(handlers);
    }
    async fn start(&self) -> anyhow::Result<()> {
        Ok(())
    }
    async fn push_audio(&self, pcm: Bytes) -> anyhow::Result<()> {
        self.heard.lock().unwrap().push(pcm);
        Ok(())
    }
    async fn commit(&self) -> anyhow::Result<()> {
        Ok(())
    }
    async fn stop(&self) -> anyhow::Result<()> {
        Ok(())
    }
}

#[derive(Default)]
struct Latency(Mutex<Vec<ReleaseLatencyLogRecord>>);

impl ReleaseLatencyLogWriting for Latency {
    fn append(&self, record: &ReleaseLatencyLogRecord) -> anyhow::Result<()> {
        self.0.lock().unwrap().push(record.clone());
        Ok(())
    }
}

#[test]
#[ignore = "a child process of a_held_hotkey_records_and_delivers_through_the_real_runtime"]
fn child() {
    let Ok(home) = std::env::var("CFFIXED_USER_HOME") else { return };
    assert!(home.contains("untype-ui-model"), "never the user's home");
    let mut player = Player::new(&home, &json!({"name": "real runtime"}));
    let (microphone, provider, latency) =
        (Arc::new(Microphone::default()), Arc::new(Provider::default()), Arc::new(Latency::default()));
    let (mic, stt, log) = (microphone.clone(), provider.clone(), latency.clone());
    // For each session made: whether its microphone goes through the remover of the Mac's sound.
    let made = Arc::new(Mutex::new(Vec::new()));
    let sessions = made.clone();
    player.set_make(Arc::new(move |options| {
        sessions.lock().unwrap().push(options.speaker_remover.is_some());
        let emit = options.transcript.clone();
        let renderer = UITranscriptRenderer::new(emit);
        let focused = options.clone();
        let controller = VoiceAgentProtocolController::new(
            InteractionMode::Dictation,
            Arc::new(renderer),
            &MarkerConfig::new("command", "command send", vec![], "command cancel", "literal phrase"),
            OperatorState::new(false, false, false, true),
            TranslationPolicy::Opposite,
        )
        .with_turn_context(options.turn_context.clone())
        .with_focused_input_writer(Some(Arc::new(move |text| {
            let focused = focused.clone();
            async move {
                (focused.focused_input_preparation)().await;
                (focused.focused_input_sentence_delivery)(text.clone()).await;
                let reconciled = (focused.focused_input_reconciliation)(text).await;
                assert_eq!(reconciled, LiveInputReconciliation::Completed);
                (focused.focused_input_completion)(true).await;
                Ok(FocusedInputDeliveryResult::success("live-typed"))
            }
            .boxed()
        })));
        TranscriptionSessionRuntime::new(
            mic.clone(),
            stt.clone(),
            Arc::new(controller),
            TranscriptionSessionRuntimeOptions {
                audio_gate: options.audio_gate.clone(),
                emit: options.event_sink.clone(),
                release_latency_logger: Some(log.clone()),
                stt_provider_label: "soniox".to_string(),
                ..Default::default()
            },
        )
    }));
    let sound = Bytes::from_static(&[1, 2, 3, 4]);
    let silence = Bytes::from_static(&[0; 4]);
    let speak = |player: &Player| {
        let handlers = microphone.0.lock().unwrap().clone().unwrap();
        player.runtime().block_on((handlers.audio)(sound.clone()));
        provider.heard.lock().unwrap().pop().unwrap()
    };

    player.step(json!({"op": "configure"}));
    // Warm: the microphone runs, the provider hears silence.
    assert_eq!(speak(&player), silence);

    let pressed = player.step(json!({"op": "press", "source": "event-tap"}));
    assert_eq!(pressed.state["capture"], "recording");
    assert_eq!(speak(&player), sound);
    let handlers = provider.handlers.lock().unwrap().clone().unwrap();
    (handlers.partial)("hello".to_string());
    player.runtime().block_on((handlers.r#final)("hello there".to_string()));
    let typed = player.step(json!({"op": "advance", "s": 1}));
    assert!(typed.log.contains(&"typer final hello there".to_string()), "{:?}", typed.log);

    let released = player.step(json!({"op": "release", "source": "event-tap"}));
    assert_eq!(released.state["gate"], "false");
    assert_eq!(speak(&player), silence);
    assert!(released.log.iter().any(|line| line.starts_with("overlay show finalizing")), "{:?}", released.log);

    // The pauses of the delivery are on the model's clock.
    let delivered = player.step(json!({"op": "advance", "s": 1}));
    assert!(delivered.log.contains(&"typer reconcile hello there".to_string()), "{:?}", delivered.log);
    assert!(delivered.log.iter().any(|line| line.starts_with("overlay hide after delay")), "{:?}", delivered.log);
    assert_eq!(delivered.state["capture"], "warm");
    // The next turn finds a warm session again.
    assert_eq!(speak(&player), silence);

    let records = latency.0.lock().unwrap().clone();
    assert_eq!(records.len(), 1, "{:?}", delivered.log);
    let record = &records[0];
    assert_eq!(record.trigger, "ui-hotkey-release");
    assert_eq!(record.outcome, "delivered_to_focused_input");
    assert!(record.focused_input.attempted);
    assert_eq!(record.focused_input.ok, Some(true));
    // Measured from the release marker of the model, taken before the stop.
    assert!(record.durations_ms.runtime_scheduling_ms.is_some());

    // Push-to-ask: the same turn with Ask on, which goes off when the turn is delivered.
    let asks = |player: &Player| player.model().settings().ask;
    let say = |player: &mut Player, text: &str| {
        let handlers = provider.handlers.lock().unwrap().clone().unwrap();
        player.runtime().block_on((handlers.r#final)(text.to_string()));
        player.step(json!({"op": "advance", "s": 1}));
    };
    // Also when the user keeps Ask's changes for later turns: only the hotkey's own change goes back.
    for per_turn in [true, false] {
        player.step(json!({"op": "perTurn", "key": "ask", "value": per_turn}));
        assert!(!asks(&player));
        let pressed = player.step(json!({"op": "askPress", "source": "event-tap"}));
        assert_eq!(pressed.state["capture"], "recording");
        assert!(asks(&player));
        assert_eq!(speak(&player), sound);
        say(&mut player, "what is the capital of Australia");
        player.step(json!({"op": "release", "source": "event-tap"}));
        // The delivery still runs with it.
        let delivered = player.step(json!({"op": "advance", "s": 1}));
        assert_eq!(delivered.state["capture"], "warm");
        assert!(!asks(&player), "per turn: {per_turn}");
    }
    // An Ask the user has switched on stays on.
    player.step(json!({"op": "toggle", "key": "ask"}));
    player.step(json!({"op": "askPress", "source": "event-tap"}));
    say(&mut player, "and of Austria");
    player.step(json!({"op": "release", "source": "event-tap"}));
    player.step(json!({"op": "advance", "s": 1}));
    assert!(asks(&player));
    player.step(json!({"op": "toggle", "key": "ask"}));

    // A tap records hands-free with Ask; the second press ends the turn.
    player.step(json!({"op": "burst", "ops": [{"op": "askPress", "source": "event-tap"}, {"op": "release", "source": "event-tap"}]}));
    assert!(player.model().read(|state| state.hotkey_hands_free) && asks(&player));
    say(&mut player, "what time is it");
    player.step(json!({"op": "askPress", "source": "event-tap"}));
    player.step(json!({"op": "advance", "s": 1}));
    assert!(!player.model().read(|state| state.hotkey_hands_free) && !asks(&player));

    // The hotkey tapped, then its modifiers with A: Ask is on for the turn that runs, which goes on; again: off, and on.
    player.step(json!({"op": "perTurn", "key": "ask", "value": true}));
    player.step(json!({"op": "burst", "ops": [{"op": "press", "source": "event-tap"}, {"op": "release", "source": "event-tap"}]}));
    assert!(player.model().read(|state| state.hotkey_hands_free) && !asks(&player));
    for on in [true, false, true] {
        let pressed = player.step(json!({"op": "shortcut", "text": "Control+A"}));
        assert_eq!(asks(&player), on);
        assert!(player.model().read(|state| state.hotkey_hands_free), "{:?}", pressed.log);
    }
    // Another operator, whose change is kept.
    for on in [true, false] {
        player.step(json!({"op": "shortcut", "text": "Control+C"}));
        assert_eq!(player.model().settings().clipboard, on);
    }
    say(&mut player, "who wrote it");
    player.step(json!({"op": "enter"}));
    player.step(json!({"op": "advance", "s": 1}));
    assert!(!player.model().read(|state| state.hotkey_hands_free) && !asks(&player));

    // The settings: a turn without a word was only the way there; one with words goes on.
    let opened: Arc<Mutex<usize>> = Arc::default();
    let opens = opened.clone();
    player.model().set_show_settings_window(Some(Arc::new(move |_: Option<&str>| *opens.lock().unwrap() += 1)));
    let tap = json!({"op": "burst", "ops": [{"op": "press", "source": "event-tap"}, {"op": "release", "source": "event-tap"}]});
    let settings = json!({"op": "shortcut", "text": "Command+,"});
    player.step(tap.clone());
    player.step(settings.clone());
    player.step(json!({"op": "advance", "s": 1}));
    assert!(*opened.lock().unwrap() == 1 && !player.model().read(|state| state.hotkey_hands_free));
    player.step(tap);
    say(&mut player, "words that must not be lost");
    player.step(settings);
    assert!(*opened.lock().unwrap() == 2 && player.model().read(|state| state.hotkey_hands_free));
    player.step(json!({"op": "enter"}));
    player.step(json!({"op": "advance", "s": 1}));

    // The next push-to-talk is plain dictation, and every turn was delivered to the field.
    player.step(json!({"op": "press", "source": "event-tap"}));
    assert!(!asks(&player));
    say(&mut player, "plain words");
    player.step(json!({"op": "release", "source": "event-tap"}));
    player.step(json!({"op": "advance", "s": 1}));
    let records = latency.0.lock().unwrap().clone();
    assert_eq!(records.len(), 8);
    assert!(records.iter().all(|record| record.focused_input.ok == Some(true)));

    // The hotkey of Only my voice. Without a voice it says what is missing.
    use untype_core::voice_filter::VoiceFilterPreferences;
    use untype_mac::untype_hotkey_event::UntypeHotkeyEvent;
    let is_on = |player: &Player| player.model().settings().voice_filter.is_on();
    let turn_switch = |player: &mut Player, seconds: f64| {
        player.model().handle_hotkey_event(UntypeHotkeyEvent::VoiceHotkey { source: "event-tap".to_string() });
        player.step(json!({"op": "advance", "s": seconds})).log.join("\n")
    };
    let said = turn_switch(&mut player, 1.0);
    assert!(!is_on(&player) && said.contains("Add your voice first"), "{said}");
    player.model().set_voice_filter_preferences(VoiceFilterPreferences::new(Some(true)));
    let said = turn_switch(&mut player, 1.0);
    assert!(!is_on(&player) && said.contains("Only my voice: off"), "{said}");
    // Within a dictation the overlay goes back to it.
    player.model().set_voice_filter_preferences(VoiceFilterPreferences::new(Some(true)));
    player.step(json!({"op": "press", "source": "event-tap"}));
    let said = turn_switch(&mut player, 3.0);
    let notice = said.find("Only my voice: off from the next dictation").expect(&said);
    assert!(said[notice..].contains("overlay show recording"), "{said}");
    assert_eq!(player.model().state().capture_state, "recording");
    say(&mut player, "still here");
    player.step(json!({"op": "release", "source": "event-tap"}));
    let ended = player.step(json!({"op": "advance", "s": 6})).log.join("\n");
    assert!(!ended.contains("overlay show recording"), "{ended}");

    // The Mac's sound: left alone, silenced from the press to the release, and not while a meeting is recorded.
    player.step(json!({"op": "cfg", "set": {"volume": 0.62}}));
    let volumes = |player: &mut Player| {
        let mut set = player.step(json!({"op": "press", "source": "event-tap"})).log;
        // Held, not tapped.
        set.extend(player.step(json!({"op": "advance", "s": 1})).log);
        set.push("release".to_string());
        set.extend(player.step(json!({"op": "release", "source": "event-tap"})).log);
        set.extend(player.step(json!({"op": "advance", "s": 1})).log);
        set.retain(|line| line.starts_with("volume set") || line == "release");
        set
    };
    let choose = |player: &Player, sound: &str| {
        player.model().update(UntypeUISettingsPatch { mac_sound: Some(sound.to_string()), ..Default::default() });
    };
    assert_eq!(volumes(&mut player), ["release"]);
    choose(&player, "silence");
    player.step(json!({"op": "advance", "s": 1}));
    assert_eq!(volumes(&mut player), ["volume set 0", "release", "volume set 62"]);
    // A choice counts at once: the warm session, whose microphone is made with or without the remover, is made anew.
    made.lock().unwrap().clear();
    for (sound, sessions) in [("remove", vec![true]), ("silence", vec![false]), ("leave", vec![]), ("remove", vec![true]), ("silence", vec![false])] {
        choose(&player, sound);
        player.step(json!({"op": "advance", "s": 1}));
        assert_eq!(std::mem::take(&mut *made.lock().unwrap()), sessions, "{sound}");
    }
    // While a meeting starts or runs.
    player.step(json!({"op": "meeting"}));
    assert!(player.model().read(|state| state.meeting_recording || state.meeting_busy));
    assert_eq!(volumes(&mut player), ["release"]);
    player.step(json!({"op": "meeting"}));
    player.step(json!({"op": "advance", "s": 1}));
    choose(&player, "leave");
    assert_eq!(player.model().settings().mac_sound, None);
    player.step(json!({"op": "advance", "s": 1}));
}

#[test]
fn a_held_hotkey_records_and_delivers_through_the_real_runtime() {
    let home = tempfile::Builder::new().prefix("untype-ui-model").tempdir().unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["child", "--exact", "--ignored", "--nocapture"])
        .env_clear()
        .env("CFFIXED_USER_HOME", home.path())
        .env("HOME", home.path())
        .env("PATH", "/usr/bin:/bin")
        .env("TZ", "Europe/Athens")
        .current_dir(home.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
}

/// The parts of the real system that only read: nothing is typed, asked or
/// opened.
#[test]
fn the_mac_writes_times_as_the_user_does() {
    use untype_mac::untype_ui_model::system::{UntypeUIMac, UntypeUISystem as _};

    let date = jiff::Timestamp::from_second(1_773_133_200).unwrap();
    let local = date.to_zoned_datetime(jiff::tz::TimeZone::system());
    assert_eq!(UntypeUIMac.hours_and_minutes(date), local.strftime("%H:%M").to_string());
    let short = UntypeUIMac.short_time(date);
    assert!(short.contains(&format!(":{:02}", local.minute())), "{short}");
    assert_eq!(UntypeUIMac.own_process_identifier(), std::process::id() as i32);
    assert!(UntypeUIMac.uptime() > 0.0);
}
