//! Port of Tests/UntypeMacTests/TranscriptionSessionRuntimeTests.swift
#![cfg(feature = "runtime")]

mod runtime_support;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use runtime_support::{
    Collected, all_off, event_types, markers, no_renderer, output, protocol_events, ready, renderer, writer,
};
use untype_core::protocol_state_machine::ProtocolSettingsSnapshot;
use untype_core::resolved_config::{InteractionMode, OperatorState, TranslationPolicy};
use untype_core::stream_writer::MemoryOutput;
use untype_core::swift_json;
use untype_core::transcription_session_types::{
    AudioActivitySnapshot, AudioSourceEventHandlers, RuntimeAudioGate, RuntimeAudioSource, RuntimeTranscriber,
    TranscriberEventHandlers, TranscriptionSessionEvent, TranscriptionSessionState,
};
use untype_core::user_dictionary::{DictionaryCorrector, DictionaryEntry, UserDictionary};
use untype_mac::focused_input_delivery::{FocusedInputDeliveryError, FocusedInputDeliveryResult};
use untype_mac::release_latency_logger::{ReleaseLatencyLogRecord, ReleaseLatencyLogWriting};
use untype_mac::transcription_session_runtime::{
    SessionEventSink, TranscriptionSessionRuntime, TranscriptionSessionRuntimeOptions,
};
use untype_mac::voice_agent_protocol_controller::VoiceAgentProtocolController;

fn hybrid(rendered: &Arc<MemoryOutput>, protocol_output: &Arc<MemoryOutput>) -> VoiceAgentProtocolController {
    VoiceAgentProtocolController::new(
        InteractionMode::Hybrid,
        renderer(rendered),
        &markers(&["τέλος εντολής"]),
        all_off(),
        TranslationPolicy::Opposite,
    )
    .with_writer(writer(protocol_output))
}

/// `mode: .dictation` without a writer.
fn dictation(rendered: &Arc<MemoryOutput>) -> VoiceAgentProtocolController {
    VoiceAgentProtocolController::new(
        InteractionMode::Dictation,
        renderer(rendered),
        &markers(&["τέλος εντολής"]),
        all_off(),
        TranslationPolicy::Opposite,
    )
}

fn runtime(
    audio: &Arc<MockAudioSource>,
    transcriber: &Arc<MockTranscriber>,
    controller: VoiceAgentProtocolController,
    options: TranscriptionSessionRuntimeOptions,
) -> Arc<TranscriptionSessionRuntime> {
    TranscriptionSessionRuntime::new(audio.clone(), transcriber.clone(), Arc::new(controller), options)
}

fn options() -> TranscriptionSessionRuntimeOptions {
    TranscriptionSessionRuntimeOptions::default()
}

/// `sttProviderLabel: "soniox", submissionDiagnosticsEnabled: true`.
fn soniox() -> TranscriptionSessionRuntimeOptions {
    TranscriptionSessionRuntimeOptions {
        stt_provider_label: "soniox".to_string(),
        submission_diagnostics_enabled: true,
        ..options()
    }
}

/// `emit: { sessionEvents.append($0) }`.
fn emit_to(events: &Collected<TranscriptionSessionEvent>) -> SessionEventSink {
    let events = events.clone();
    Arc::new(move |event| events.append(event))
}

fn state(state: TranscriptionSessionState, reason: Option<&str>) -> TranscriptionSessionEvent {
    TranscriptionSessionEvent::StateChanged(state, reason.map(str::to_string))
}

fn diagnostic(message: &str, warning: bool) -> TranscriptionSessionEvent {
    TranscriptionSessionEvent::Diagnostic { message: message.to_string(), warning }
}

const SUBMITTED: [&str; 3] = ["session.started", "section.submitted", "section.processed"];
const SUBMITTED_AND_ENDED: [&str; 4] =
    ["session.started", "section.submitted", "section.processed", "session.ended"];

#[tokio::test]
async fn session_runtime_starts_routes_audio_and_transcript_events_then_stops() {
    let audio = MockAudioSource::new();
    let transcriber = MockTranscriber::new();
    let rendered = output();
    let protocol_output = output();
    let session_events = Collected::new();
    let saved_snapshots = Collected::new();
    let saved = saved_snapshots.clone();
    let runtime = runtime(
        &audio,
        &transcriber,
        hybrid(&rendered, &protocol_output),
        TranscriptionSessionRuntimeOptions {
            emit: emit_to(&session_events),
            save_protocol_settings: Arc::new(move |snapshot| {
                saved.append(snapshot);
                Ok(())
            }),
            ..options()
        },
    );

    runtime.start().await.unwrap();
    audio.emit_audio(&[0x00, 0x40, 0x00, 0x00]).await;
    transcriber.emit_partial("hel");
    transcriber.emit_final("hello command send").await;
    runtime.stop("test", false).await;

    let events = protocol_events(&protocol_output.text());
    assert!(audio.started());
    assert!(audio.stopped());
    assert!(transcriber.started());
    assert!(transcriber.stopped());
    assert_eq!(transcriber.pushed_audio(), [vec![0x00, 0x40, 0x00, 0x00]]);
    assert_eq!(event_types(&events), SUBMITTED_AND_ENDED);
    assert_eq!(events[1]["raw_text"], "hello");
    assert_eq!(events[2]["output_text"], "hello");
    assert_eq!(
        saved_snapshots.values(),
        [ProtocolSettingsSnapshot::new(all_off(), TranslationPolicy::Opposite)]
    );
    let session_events = session_events.values();
    for expected in [
        state(TranscriptionSessionState::Starting, None),
        diagnostic("[untype] starting microphone capture", false),
        diagnostic("[untype] microphone capture started", false),
        diagnostic("[untype] connecting STT provider realtime stream", false),
        diagnostic("[untype] STT provider realtime stream connected", false),
        state(TranscriptionSessionState::Listening, None),
        TranscriptionSessionEvent::Ready {
            message: "[untype] Ready to listen. Press Control-C to stop the listening tool.".to_string(),
        },
        TranscriptionSessionEvent::AudioActivity(AudioActivitySnapshot::new(0.5, 4, false)),
        state(TranscriptionSessionState::Stopped, Some("test")),
    ] {
        assert!(session_events.contains(&expected), "{expected:?}");
    }
    assert!(rendered.text().contains("hel\n"));
    assert!(rendered.text().contains("hello\n\n"));
}

#[tokio::test]
async fn session_runtime_submit_pending_commits_provider_and_submits_buffered_section() {
    let transcriber = MockTranscriber::new();
    let protocol_output = output();
    let runtime =
        runtime(&MockAudioSource::new(), &transcriber, hybrid(&output(), &protocol_output), options());

    runtime.start().await.unwrap();
    transcriber.emit_final("pending words").await;
    runtime.submit_pending().await.unwrap();

    let events = protocol_events(&protocol_output.text());
    assert_eq!(transcriber.commit_count(), 1);
    assert_eq!(event_types(&events), SUBMITTED);
    assert_eq!(events[1]["raw_text"], "pending words");
}

#[tokio::test]
async fn session_runtime_corrects_recognised_text_with_the_dictionary() {
    let transcriber = MockTranscriber::new();
    let protocol_output = output();
    let corrector = DictionaryCorrector::new(&UserDictionary::new(vec![
        DictionaryEntry::new("BikS2013").with_heard_as(["bix 2013"]),
    ]));
    let runtime = runtime(
        &MockAudioSource::new(),
        &transcriber,
        hybrid(&output(), &protocol_output),
        TranscriptionSessionRuntimeOptions {
            text_corrector: Some(Arc::new(move |text| corrector.apply(text))),
            ..options()
        },
    );

    runtime.start().await.unwrap();
    transcriber.emit_final("the account is Bix 2013.").await;
    runtime.submit_pending().await.unwrap();

    let events = protocol_events(&protocol_output.text());
    assert_eq!(events[1]["raw_text"], "the account is BikS2013.");
}

#[tokio::test]
async fn session_runtime_submit_pending_waits_for_final_text_from_provider_commit() {
    let transcriber = MockTranscriber::new();
    transcriber.final_after_commit("fresh push to talk text", 10);
    let rendered = output();
    let protocol_output = output();
    let runtime = runtime(
        &MockAudioSource::new(),
        &transcriber,
        hybrid(&rendered, &protocol_output),
        TranscriptionSessionRuntimeOptions { final_transcript_wait_nanoseconds: 250_000_000, ..options() },
    );

    runtime.start().await.unwrap();
    runtime.submit_pending().await.unwrap();

    let events = protocol_events(&protocol_output.text());
    assert_eq!(transcriber.commit_count(), 1);
    assert_eq!(event_types(&events), SUBMITTED);
    assert_eq!(events[1]["raw_text"], "fresh push to talk text");
    assert!(rendered.text().contains("fresh push to talk text\n\n"));
}

#[tokio::test]
async fn session_runtime_stop_with_submit_pending_waits_for_final_and_does_not_cancel_buffered_text() {
    let audio = MockAudioSource::new();
    let transcriber = MockTranscriber::new();
    transcriber.final_after_commit("released push to talk text", 10);
    let protocol_output = output();
    let runtime = runtime(
        &audio,
        &transcriber,
        hybrid(&output(), &protocol_output),
        TranscriptionSessionRuntimeOptions { final_transcript_wait_nanoseconds: 250_000_000, ..options() },
    );

    runtime.start().await.unwrap();
    runtime.stop("ui-hotkey-release", true).await;

    let events = protocol_events(&protocol_output.text());
    assert!(audio.stopped());
    assert!(transcriber.stopped());
    assert_eq!(event_types(&events), SUBMITTED_AND_ENDED);
    assert_eq!(events[1]["raw_text"], "released push to talk text");
    assert_eq!(events[3]["reason"], "ui-hotkey-release");
}

#[tokio::test]
async fn session_runtime_stop_with_submit_pending_warns_when_provider_returns_no_final_text() {
    let transcriber = MockTranscriber::new();
    let protocol_output = output();
    let session_events = Collected::new();
    let runtime = runtime(
        &MockAudioSource::new(),
        &transcriber,
        hybrid(&output(), &protocol_output),
        TranscriptionSessionRuntimeOptions {
            final_transcript_wait_nanoseconds: 1_000_000,
            emit: emit_to(&session_events),
            ..soniox()
        },
    );

    runtime.start().await.unwrap();
    runtime.stop("ui-hotkey-release", true).await;

    let events = protocol_events(&protocol_output.text());
    assert_eq!(transcriber.commit_count(), 1);
    assert_eq!(event_types(&events), ["session.started", "session.ended"]);
    assert!(session_events.values().contains(&diagnostic(
        "[untype] WARNING: push-to-talk release did not receive finalized transcript from soniox before timeout; no text was submitted.",
        true
    )));
}

#[tokio::test]
async fn session_runtime_stop_with_submit_pending_falls_back_to_latest_partial_when_final_never_arrives() {
    let transcriber = MockTranscriber::new();
    let protocol_output = output();
    let rendered = output();
    let session_events = Collected::new();
    let runtime = runtime(
        &MockAudioSource::new(),
        &transcriber,
        hybrid(&rendered, &protocol_output),
        TranscriptionSessionRuntimeOptions {
            final_transcript_wait_nanoseconds: 1_000_000,
            emit: emit_to(&session_events),
            ..soniox()
        },
    );

    runtime.start().await.unwrap();
    transcriber.emit_partial("latest visible words");
    runtime.stop("ui-hotkey-release", true).await;

    let events = protocol_events(&protocol_output.text());
    assert_eq!(transcriber.commit_count(), 1);
    assert_eq!(event_types(&events), SUBMITTED_AND_ENDED);
    assert_eq!(events[1]["raw_text"], "latest visible words");
    assert!(rendered.text().contains("latest visible words\n\n"));
    assert!(session_events.values().contains(&diagnostic(
        "[untype] WARNING: push-to-talk release did not receive finalized transcript from soniox before timeout; submitting latest partial transcript.",
        true
    )));
}

#[tokio::test]
async fn session_runtime_quick_close_submits_latest_partial_without_finalization_wait() {
    let transcriber = MockTranscriber::new();
    let protocol_output = output();
    let rendered = output();
    let session_events = Collected::new();
    let runtime = runtime(
        &MockAudioSource::new(),
        &transcriber,
        hybrid(&rendered, &protocol_output),
        TranscriptionSessionRuntimeOptions {
            final_transcript_wait_nanoseconds: 1_500_000_000,
            quick_close: true,
            emit: emit_to(&session_events),
            ..soniox()
        },
    );

    runtime.start().await.unwrap();
    transcriber.emit_partial("quick close words");
    runtime.stop("ui-hotkey-release", true).await;

    let events = protocol_events(&protocol_output.text());
    assert_eq!(transcriber.commit_count(), 0);
    assert_eq!(event_types(&events), SUBMITTED_AND_ENDED);
    assert_eq!(events[1]["raw_text"], "quick close words");
    assert!(rendered.text().contains("quick close words\n\n"));
    assert!(session_events.values().contains(&diagnostic(
        "[untype] push-to-talk release: Quick Close submitting latest partial transcript",
        false
    )));
}

/// `mode: .hybrid` with only Input on and no writer.
fn delivering(
    result: impl Fn() -> anyhow::Result<FocusedInputDeliveryResult> + Send + Sync + 'static,
) -> VoiceAgentProtocolController {
    VoiceAgentProtocolController::new(
        InteractionMode::Hybrid,
        no_renderer(),
        &markers(&["τέλος εντολής"]),
        OperatorState::new(false, false, false, true),
        TranslationPolicy::Opposite,
    )
    .with_focused_input_writer(Some(Arc::new(move |_| ready(result()))))
}

#[tokio::test]
async fn session_runtime_writes_release_latency_record_for_focused_input_success_without_transcript_text() {
    let transcriber = MockTranscriber::new();
    let logger = Arc::new(CapturingReleaseLatencyLogger::default());
    let controller = delivering(|| {
        Ok(FocusedInputDeliveryResult {
            method: Some("ax-value".to_string()),
            target_role: Some("AXTextArea".to_string()),
            accessibility_trusted: Some(true),
            focused_element_available: Some(true),
            ..FocusedInputDeliveryResult::new(true)
        })
    });
    let runtime = runtime(
        &MockAudioSource::new(),
        &transcriber,
        controller,
        TranscriptionSessionRuntimeOptions {
            stt_provider_label: "soniox".to_string(),
            release_latency_logger: Some(logger.clone()),
            ..options()
        },
    );

    runtime.start().await.unwrap();
    transcriber.emit_final("dictated secret words").await;
    runtime.submit_pending().await.unwrap();

    let records = logger.snapshot();
    assert_eq!(records.len(), 1);
    let record = &records[0];
    assert_eq!(record.text_source, "provider_final_already_available");
    assert_eq!(record.outcome, "delivered_to_focused_input");
    assert_eq!(record.sections_processed, 1);
    assert!(record.focused_input.attempted);
    assert_eq!(record.focused_input.ok, Some(true));
    assert_eq!(record.focused_input.method.as_deref(), Some("ax-value"));
    assert!(record.durations_ms.protocol_submission_ms.is_some());
    assert!(record.durations_ms.focused_input_ms.is_some());

    let json = swift_json::encode(record, swift_json::Options::SORTED_KEYS_WITHOUT_ESCAPING_SLASHES).unwrap();
    assert!(!json.contains("dictated secret words"));
    assert!(!json.contains("processed secret words"));
}

#[tokio::test]
async fn session_runtime_writes_release_latency_record_for_focused_input_failure() {
    let transcriber = MockTranscriber::new();
    let logger = Arc::new(CapturingReleaseLatencyLogger::default());
    let controller = delivering(|| {
        let mut error = FocusedInputDeliveryError::new("Grant Accessibility permission.");
        error.code = Some("accessibility_not_trusted".to_string());
        Err(error.into())
    });
    let runtime = runtime(
        &MockAudioSource::new(),
        &transcriber,
        controller,
        TranscriptionSessionRuntimeOptions {
            stt_provider_label: "soniox".to_string(),
            release_latency_logger: Some(logger.clone()),
            ..options()
        },
    );

    runtime.start().await.unwrap();
    transcriber.emit_final("private transcript").await;
    runtime.submit_pending().await.unwrap();

    let records = logger.snapshot();
    let record = records.first().unwrap();
    assert_eq!(record.outcome, "focused_input_failed");
    assert!(record.focused_input.attempted);
    assert_eq!(record.focused_input.ok, Some(false));
    assert_eq!(record.focused_input.code.as_deref(), Some("accessibility_not_trusted"));
    assert_eq!(record.error_code, None);
}

#[tokio::test]
async fn session_runtime_quick_close_keeps_already_available_final_text_preferred() {
    let transcriber = MockTranscriber::new();
    let protocol_output = output();
    let runtime = runtime(
        &MockAudioSource::new(),
        &transcriber,
        hybrid(&output(), &protocol_output),
        TranscriptionSessionRuntimeOptions { quick_close: true, ..soniox() },
    );

    runtime.start().await.unwrap();
    transcriber.emit_partial("partial words");
    transcriber.emit_final("final words").await;
    runtime.stop("ui-hotkey-release", true).await;

    let events = protocol_events(&protocol_output.text());
    assert_eq!(transcriber.commit_count(), 1);
    assert_eq!(events[1]["raw_text"], "final words");
}

#[tokio::test]
async fn session_runtime_quick_close_suppresses_late_provider_text_after_submission() {
    let transcriber = MockTranscriber::new();
    let protocol_output = output();
    let session_events = Collected::new();
    let runtime = runtime(
        &MockAudioSource::new(),
        &transcriber,
        hybrid(&output(), &protocol_output),
        TranscriptionSessionRuntimeOptions { quick_close: true, emit: emit_to(&session_events), ..soniox() },
    );

    runtime.start().await.unwrap();
    transcriber.emit_partial("first quick close words");
    runtime.submit_pending().await.unwrap();
    transcriber.emit_partial("stale late partial");
    transcriber.emit_final("stale late final").await;
    runtime.stop("test-stop", false).await;

    let events = protocol_events(&protocol_output.text());
    let submitted_text: Vec<_> = events
        .iter()
        .filter(|event| event["type"] == "section.submitted")
        .filter_map(|event| event["raw_text"].as_str())
        .collect();
    assert_eq!(submitted_text, ["first quick close words"]);
    assert!(!session_events.values().contains(&diagnostic("stale late partial", false)));
}

/// A provider partial that arrives after the timeout fallback has already
/// submitted the latest partial must be dropped, and so must a late final.
/// The late events are emitted only after `stop` returns (the fallback
/// submission completes inside `stop`), so the test does not depend on the
/// relative timing of the mock's delayed emission and the runtime's
/// final-wait timeout, which is what made the earlier version flaky under
/// full-suite load.
#[tokio::test]
async fn session_runtime_suppresses_late_partials_after_fallback_submission() {
    let transcriber = MockTranscriber::new();
    let rendered = output();
    let runtime = runtime(
        &MockAudioSource::new(),
        &transcriber,
        dictation(&rendered),
        TranscriptionSessionRuntimeOptions { final_transcript_wait_nanoseconds: 1_000_000, ..soniox() },
    );

    runtime.start().await.unwrap();
    transcriber.emit_partial("latest visible words");
    runtime.stop("ui-hotkey-release", true).await;

    // Late provider traffic, after the fallback submission completed.
    transcriber.emit_partial("stale late partial");
    transcriber.emit_final("stale late final").await;

    assert!(rendered.text().contains("latest visible words\n\n"));
    assert!(!rendered.text().contains("stale late partial"));
    assert!(!rendered.text().contains("stale late final"));
}

/// The counterpart of the test above: a partial that the provider sends
/// after `commit()` but while the runtime is still waiting for the final is
/// newer text and becomes the fallback submission. The final-wait window is
/// far longer than the mock's emission latency, so this holds under load.
#[tokio::test]
async fn session_runtime_fallback_uses_partial_received_during_final_wait() {
    let transcriber = MockTranscriber::new();
    transcriber.partial_after_commit("latest visible words and more");
    let rendered = output();
    let runtime = runtime(
        &MockAudioSource::new(),
        &transcriber,
        dictation(&rendered),
        TranscriptionSessionRuntimeOptions { final_transcript_wait_nanoseconds: 300_000_000, ..soniox() },
    );

    runtime.start().await.unwrap();
    transcriber.emit_partial("latest visible words");
    runtime.stop("ui-hotkey-release", true).await;

    assert!(rendered.text().contains("latest visible words and more\n\n"));
    assert!(!rendered.text().contains("latest visible words\n\n"));
}

#[tokio::test]
async fn session_runtime_commits_provider_when_partial_contains_voice_command() {
    let transcriber = MockTranscriber::new();
    let runtime = runtime(&MockAudioSource::new(), &transcriber, dictation(&output()), options());

    runtime.start().await.unwrap();
    transcriber.emit_partial("draft words command send");
    wait_until(|| transcriber.commit_count() == 1).await;
    transcriber.emit_partial("draft words command send");
    tokio::time::sleep(Duration::from_millis(10)).await;

    assert_eq!(transcriber.commit_count(), 1);
}

#[tokio::test]
async fn session_runtime_does_not_commit_provider_for_incomplete_state_command_partial() {
    let transcriber = MockTranscriber::new();
    let runtime = runtime(&MockAudioSource::new(), &transcriber, dictation(&output()), options());

    runtime.start().await.unwrap();
    transcriber.emit_partial("command");
    tokio::time::sleep(Duration::from_millis(10)).await;

    assert_eq!(transcriber.commit_count(), 0);
}

#[tokio::test]
async fn session_runtime_sends_silence_while_audio_gate_is_closed() {
    let audio = MockAudioSource::new();
    let transcriber = MockTranscriber::new();
    let gate = Arc::new(MockAudioGate::new());
    let runtime = runtime(
        &audio,
        &transcriber,
        dictation(&output()),
        TranscriptionSessionRuntimeOptions { audio_gate: Some(gate.clone()), ..options() },
    );

    runtime.start().await.unwrap();
    gate.close();
    audio.emit_audio(&[0x01, 0x02, 0x03]).await;
    gate.open();
    audio.emit_audio(&[0x04, 0x05]).await;
    runtime.stop("test", false).await;

    assert_eq!(transcriber.pushed_audio(), [vec![0x00, 0x00, 0x00], vec![0x04, 0x05]]);
}

#[tokio::test]
async fn session_runtime_reports_muted_audio_activity_when_gate_is_closed() {
    let audio = MockAudioSource::new();
    let gate = Arc::new(MockAudioGate::new());
    let session_events = Collected::new();
    let runtime = runtime(
        &audio,
        &MockTranscriber::new(),
        dictation(&output()),
        TranscriptionSessionRuntimeOptions {
            audio_gate: Some(gate.clone()),
            emit: emit_to(&session_events),
            ..options()
        },
    );

    runtime.start().await.unwrap();
    gate.close();
    audio.emit_audio(&[0x00, 0x40]).await;

    assert!(
        session_events
            .values()
            .contains(&TranscriptionSessionEvent::AudioActivity(AudioActivitySnapshot::new(0.5, 2, true)))
    );
}

#[tokio::test]
async fn session_runtime_throttles_repeated_audio_activity_but_emits_category_changes() {
    let audio = MockAudioSource::new();
    let gate = Arc::new(MockAudioGate::new());
    let clock = Arc::new(Mutex::new(jiff::Timestamp::UNIX_EPOCH));
    let session_events = Collected::new();
    let now = clock.clone();
    let runtime = runtime(
        &audio,
        &MockTranscriber::new(),
        dictation(&output()),
        TranscriptionSessionRuntimeOptions {
            audio_gate: Some(gate.clone()),
            audio_activity_interval: 1.0,
            audio_activity_now: Arc::new(move || *now.lock().unwrap()),
            emit: emit_to(&session_events),
            ..options()
        },
    );

    runtime.start().await.unwrap();
    audio.emit_audio(&[0x00, 0x40]).await;
    audio.emit_audio(&[0x00, 0x40]).await;
    *clock.lock().unwrap() += Duration::from_millis(1100);
    audio.emit_audio(&[0x00, 0x40]).await;
    gate.close();
    audio.emit_audio(&[0x00, 0x40]).await;

    let audio_events: Vec<_> = session_events
        .values()
        .into_iter()
        .filter_map(|event| match event {
            TranscriptionSessionEvent::AudioActivity(snapshot) => Some(snapshot),
            _ => None,
        })
        .collect();
    assert_eq!(
        audio_events,
        [
            AudioActivitySnapshot::new(0.5, 2, false),
            AudioActivitySnapshot::new(0.5, 2, false),
            AudioActivitySnapshot::new(0.5, 2, true),
        ]
    );
}

#[tokio::test]
async fn session_runtime_records_audio_push_failure_and_stops() {
    let audio = MockAudioSource::new();
    let transcriber = MockTranscriber::new();
    transcriber.fail_push("push failed");
    let session_events = Collected::new();
    let runtime = runtime(
        &audio,
        &transcriber,
        hybrid(&output(), &output()),
        TranscriptionSessionRuntimeOptions { emit: emit_to(&session_events), ..options() },
    );

    runtime.start().await.unwrap();
    audio.emit_audio(&[0x01]).await;

    let failure = runtime.recorded_failure().unwrap();
    assert_eq!(failure.downcast_ref::<TestRuntimeError>().unwrap().message, "push failed");
    assert!(audio.stopped());
    assert!(transcriber.stopped());
    assert!(
        session_events.values().contains(&state(TranscriptionSessionState::Stopped, Some("audio-push-error")))
    );
}

/// Not in the Swift tests: Swift cancels the task that runs `start()`, the
/// port calls `cancel_start()`.
#[tokio::test]
async fn a_cancelled_start_stops_what_it_started() {
    let audio = MockAudioSource::new();
    let transcriber = MockTranscriber::new();
    let session_events = Collected::new();
    let runtime = runtime(
        &audio,
        &transcriber,
        dictation(&output()),
        TranscriptionSessionRuntimeOptions { emit: emit_to(&session_events), ..options() },
    );
    let cancelled = runtime.clone();
    *audio.on_start.lock().unwrap() = Some(Box::new(move || cancelled.cancel_start()));

    runtime.start().await.unwrap();

    assert!(audio.stopped());
    assert!(!transcriber.started());
    assert_eq!(
        session_events.values().last(),
        Some(&state(TranscriptionSessionState::Stopped, Some("startup-cancelled")))
    );
}

#[derive(Default)]
struct CapturingReleaseLatencyLogger {
    records: Mutex<Vec<ReleaseLatencyLogRecord>>,
}

impl CapturingReleaseLatencyLogger {
    fn snapshot(&self) -> Vec<ReleaseLatencyLogRecord> {
        self.records.lock().unwrap().clone()
    }
}

impl ReleaseLatencyLogWriting for CapturingReleaseLatencyLogger {
    fn append(&self, record: &ReleaseLatencyLogRecord) -> anyhow::Result<()> {
        self.records.lock().unwrap().push(record.clone());
        Ok(())
    }
}

/// Lets a test act while `start` is under way.
#[derive(Default)]
struct StartPause {
    reached: tokio::sync::Notify,
    released: tokio::sync::Notify,
}

impl StartPause {
    async fn pause(&self) {
        self.reached.notify_one();
        self.released.notified().await;
    }
}

#[tokio::test]
async fn a_stop_while_the_microphone_opens_closes_it() {
    let pause = Arc::new(StartPause::default());
    let audio = MockAudioSource::new();
    *audio.start_pause.lock().unwrap() = Some(pause.clone());
    let transcriber = MockTranscriber::new();
    let sut = runtime(&audio, &transcriber, hybrid(&output(), &output()), options());

    let starting = sut.clone();
    let start = tokio::spawn(async move { starting.start().await });
    pause.reached.notified().await;
    sut.stop("ui-hotkey-release", false).await;
    assert!(!audio.stopped());
    pause.released.notify_one();
    start.await.unwrap().unwrap();

    assert!(audio.stopped());
    assert!(!transcriber.started());
}

#[tokio::test]
async fn a_stop_while_the_provider_connects_closes_the_stream() {
    let pause = Arc::new(StartPause::default());
    let audio = MockAudioSource::new();
    let transcriber = MockTranscriber::new();
    *transcriber.start_pause.lock().unwrap() = Some(pause.clone());
    let sut = runtime(&audio, &transcriber, hybrid(&output(), &output()), options());

    let starting = sut.clone();
    let start = tokio::spawn(async move { starting.start().await });
    pause.reached.notified().await;
    sut.stop("ui-hotkey-release", false).await;
    assert!(audio.stopped());
    assert!(!transcriber.stopped());
    pause.released.notify_one();
    start.await.unwrap().unwrap();

    assert!(transcriber.stopped());
}

#[derive(Default)]
struct MockAudioSource {
    handlers: Mutex<Option<AudioSourceEventHandlers>>,
    on_start: Mutex<Option<Box<dyn Fn() + Send>>>,
    start_pause: Mutex<Option<Arc<StartPause>>>,
    started: AtomicBool,
    stopped: AtomicBool,
}

impl MockAudioSource {
    fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    fn started(&self) -> bool {
        self.started.load(Ordering::SeqCst)
    }

    fn stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    async fn emit_audio(&self, data: &'static [u8]) {
        let handlers = self.handlers.lock().unwrap().clone();
        if let Some(handlers) = handlers {
            (handlers.audio)(Bytes::from_static(data)).await;
        }
    }
}

#[async_trait::async_trait]
impl RuntimeAudioSource for MockAudioSource {
    async fn start(&self, handlers: AudioSourceEventHandlers) -> anyhow::Result<()> {
        *self.handlers.lock().unwrap() = Some(handlers);
        let pause = self.start_pause.lock().unwrap().clone();
        if let Some(pause) = pause {
            pause.pause().await;
        }
        self.started.store(true, Ordering::SeqCst);
        if let Some(on_start) = &*self.on_start.lock().unwrap() {
            on_start();
        }
        Ok(())
    }

    async fn stop(&self) -> anyhow::Result<()> {
        self.stopped.store(true, Ordering::SeqCst);
        Ok(())
    }
}

#[derive(Default)]
struct MockTranscriber {
    handlers: Mutex<Option<TranscriberEventHandlers>>,
    started: AtomicBool,
    stopped: AtomicBool,
    commit_count: AtomicUsize,
    pushed_audio: Mutex<Vec<Vec<u8>>>,
    push_error: Mutex<Option<TestRuntimeError>>,
    /// The text and the delay in milliseconds.
    final_after_commit: Mutex<Option<(String, u64)>>,
    partial_after_commit: Mutex<Option<String>>,
    start_pause: Mutex<Option<Arc<StartPause>>>,
}

impl MockTranscriber {
    fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    fn started(&self) -> bool {
        self.started.load(Ordering::SeqCst)
    }

    fn stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    fn commit_count(&self) -> usize {
        self.commit_count.load(Ordering::SeqCst)
    }

    fn pushed_audio(&self) -> Vec<Vec<u8>> {
        self.pushed_audio.lock().unwrap().clone()
    }

    fn fail_push(&self, message: &str) {
        *self.push_error.lock().unwrap() = Some(TestRuntimeError { message: message.to_string() });
    }

    fn final_after_commit(&self, text: &str, delay_milliseconds: u64) {
        *self.final_after_commit.lock().unwrap() = Some((text.to_string(), delay_milliseconds));
    }

    fn partial_after_commit(&self, text: &str) {
        *self.partial_after_commit.lock().unwrap() = Some(text.to_string());
    }

    fn handlers(&self) -> Option<TranscriberEventHandlers> {
        self.handlers.lock().unwrap().clone()
    }

    fn emit_partial(&self, text: &str) {
        if let Some(handlers) = self.handlers() {
            (handlers.partial)(text.to_string());
        }
    }

    async fn emit_final(&self, text: &str) {
        if let Some(handlers) = self.handlers() {
            (handlers.r#final)(text.to_string()).await;
        }
    }
}

#[async_trait::async_trait]
impl RuntimeTranscriber for MockTranscriber {
    fn set_handlers(&self, handlers: TranscriberEventHandlers) {
        *self.handlers.lock().unwrap() = Some(handlers);
    }

    async fn start(&self) -> anyhow::Result<()> {
        let pause = self.start_pause.lock().unwrap().clone();
        if let Some(pause) = pause {
            pause.pause().await;
        }
        self.started.store(true, Ordering::SeqCst);
        Ok(())
    }

    async fn push_audio(&self, pcm: Bytes) -> anyhow::Result<()> {
        if let Some(error) = self.push_error.lock().unwrap().clone() {
            return Err(error.into());
        }
        self.pushed_audio.lock().unwrap().push(pcm.to_vec());
        Ok(())
    }

    async fn commit(&self) -> anyhow::Result<()> {
        self.commit_count.fetch_add(1, Ordering::SeqCst);
        let handlers = self.handlers().unwrap();
        if let Some((text, delay)) = self.final_after_commit.lock().unwrap().clone() {
            let handlers = handlers.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(delay)).await;
                (handlers.r#final)(text).await;
            });
        }
        if let Some(text) = self.partial_after_commit.lock().unwrap().clone() {
            tokio::spawn(async move { (handlers.partial)(text) });
        }
        Ok(())
    }

    async fn stop(&self) -> anyhow::Result<()> {
        self.stopped.store(true, Ordering::SeqCst);
        Ok(())
    }
}

struct MockAudioGate {
    open_state: AtomicBool,
}

impl MockAudioGate {
    fn new() -> Self {
        Self { open_state: AtomicBool::new(true) }
    }

    fn open(&self) {
        self.open_state.store(true, Ordering::SeqCst);
    }

    fn close(&self) {
        self.open_state.store(false, Ordering::SeqCst);
    }
}

impl RuntimeAudioGate for MockAudioGate {
    fn is_open(&self) -> bool {
        self.open_state.load(Ordering::SeqCst)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
struct TestRuntimeError {
    message: String,
}

/// Waits up to 250 ms, as the Swift helper.
async fn wait_until(condition: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_millis(250);
    while Instant::now() < deadline {
        if condition() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}
