//! Port of Sources/UntypeMac/TranscriptionSessionRuntime.swift

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use bytes::Bytes;
use futures_util::FutureExt as _;
use tokio::sync::oneshot;
use untype_core::protocol_marker_matcher::normalize_payload_whitespace;
use untype_core::protocol_state_machine::{OperatorKey, ProtocolSettingsSnapshot};
use untype_core::swift_compat::{dispatch_uptime_nanoseconds, localized_description, replacing_occurrences};
use untype_core::transcription_session_types::{
    AudioActivitySnapshot, AudioSourceEventHandlers, RuntimeAudioGate, RuntimeAudioSource, RuntimeTranscriber, TimedAudioHandler,
    TranscriberEventHandlers, TranscriptionSessionEvent, TranscriptionSessionState,
};
use untype_core::untype_error::UntypeError;

use crate::focused_input_delivery::FocusedInputDeliveryError;
use crate::release_latency_logger::{
    ProtocolSubmissionSummary, ReleaseLatencyDurations, ReleaseLatencyFocusedInput, ReleaseLatencyLogRecord,
    ReleaseLatencyLogWriting, ReleaseLatencyReleaseMarker, release_latency_milliseconds, release_latency_timestamp,
};
use crate::voice_agent_protocol_controller::{
    EndProtocolSessionOptions, ProtocolControllerDiagnostics, VoiceAgentProtocolController,
};

/// Counts the final texts of the provider and wakes who waits for the next.
///
/// PORT-NOTE: a Swift actor. Its methods hold the actor only between
/// suspensions, so one `std::sync::Mutex`, never held across an `.await`,
/// gives the same mutual exclusion.
#[derive(Default)]
struct FinalTranscriptWaiter {
    state: Mutex<FinalTranscriptWaiterState>,
}

#[derive(Default)]
struct FinalTranscriptWaiterState {
    generation: i64,
    /// Swift keys the waiters by `UUID()`; a counter is enough here.
    next_id: u64,
    waiters: HashMap<u64, oneshot::Sender<()>>,
}

impl FinalTranscriptWaiter {
    fn lock(&self) -> MutexGuard<'_, FinalTranscriptWaiterState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn current_generation(&self) -> i64 {
        self.lock().generation
    }

    fn note_final(&self) {
        let waiters = {
            let mut state = self.lock();
            state.generation += 1;
            std::mem::take(&mut state.waiters)
        };
        for waiter in waiters.into_values() {
            let _ = waiter.send(());
        }
    }

    /// Whether a final came after `previous_generation`, waiting for one up
    /// to the timeout.
    ///
    /// PORT-NOTE: tokio's timer counts whole milliseconds and rounds up;
    /// `Task.sleep` counts nanoseconds. The app waits 1500 ms.
    async fn wait_for_next(&self, previous_generation: i64, timeout_nanoseconds: u64) -> bool {
        let (id, next) = {
            let mut state = self.lock();
            if state.generation > previous_generation {
                return true;
            }
            if timeout_nanoseconds == 0 {
                return false;
            }
            let (sender, receiver) = oneshot::channel();
            state.next_id += 1;
            let id = state.next_id;
            state.waiters.insert(id, sender);
            (id, receiver)
        };
        let result = tokio::time::timeout(Duration::from_nanos(timeout_nanoseconds), next).await.is_ok();
        self.lock().waiters.remove(&id);
        result
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AudioActivityCategory {
    Active,
    Silent,
    Muted,
}

/// Swift `(_ event: TranscriptionSessionEvent) -> Void`.
pub type SessionEventSink = Arc<dyn Fn(TranscriptionSessionEvent) + Send + Sync>;

/// Swift `(_ snapshot: ProtocolSettingsSnapshot) throws -> Void`.
pub type SaveProtocolSettings = Arc<dyn Fn(ProtocolSettingsSnapshot) -> anyhow::Result<()> + Send + Sync>;

#[derive(Clone)]
pub struct TranscriptionSessionRuntimeOptions {
    pub verbose: bool,
    pub ready_message: String,
    pub stt_provider_label: String,
    pub diagnostics: ProtocolControllerDiagnostics,
    pub audio_gate: Option<Arc<dyn RuntimeAudioGate>>,
    pub final_transcript_wait_nanoseconds: u64,
    pub quick_close: bool,
    pub submission_diagnostics_enabled: bool,
    pub release_latency_logger: Option<Arc<dyn ReleaseLatencyLogWriting>>,
    pub audio_activity_interval: f64,
    pub audio_activity_now: Arc<dyn Fn() -> jiff::Timestamp + Send + Sync>,
    pub emit: SessionEventSink,
    pub save_protocol_settings: SaveProtocolSettings,
    /// Rewrites every recognised text before anything else sees it (the
    /// user's dictionary); None: the text is used as recognised.
    pub text_corrector: Option<Arc<dyn Fn(&str) -> String + Send + Sync>>,
}

impl Default for TranscriptionSessionRuntimeOptions {
    /// The Swift initializer with every parameter at its default. Set the
    /// others with the struct update syntax.
    fn default() -> Self {
        Self {
            verbose: false,
            ready_message: "[untype] Ready to listen. Press Control-C to stop the listening tool.".to_string(),
            stt_provider_label: "STT provider".to_string(),
            diagnostics: ProtocolControllerDiagnostics::default(),
            audio_gate: None,
            final_transcript_wait_nanoseconds: 1_500_000_000,
            quick_close: false,
            submission_diagnostics_enabled: false,
            release_latency_logger: None,
            audio_activity_interval: 0.25,
            audio_activity_now: Arc::new(jiff::Timestamp::now),
            emit: Arc::new(|_| {}),
            save_protocol_settings: Arc::new(|_| Ok(())),
            text_corrector: None,
        }
    }
}

struct GatedAudioChunk {
    data: Bytes,
    muted_by_gate: bool,
}

struct ReleaseLatencyTurn {
    turn_id: String,
    release_timestamp: String,
    trigger: String,
    started_nanoseconds: u64,
    text_source: String,
    durations: ReleaseLatencyDurations,
    sections_processed: i64,
    focused_input: ReleaseLatencyFocusedInput,
    finished: bool,
}

impl ReleaseLatencyTurn {
    fn new(trigger: &str, marker: Option<&ReleaseLatencyReleaseMarker>) -> Self {
        Self {
            // Swift's `uuidString` is upper case.
            turn_id: uuid::Uuid::new_v4().to_string().to_uppercase(),
            trigger: trigger.to_string(),
            release_timestamp: marker.map_or_else(
                || release_latency_timestamp(jiff::Timestamp::now()),
                |marker| marker.release_timestamp.clone(),
            ),
            started_nanoseconds: marker
                .map_or_else(dispatch_uptime_nanoseconds, |marker| marker.detected_nanoseconds),
            text_source: "unknown".to_string(),
            durations: ReleaseLatencyDurations {
                runtime_scheduling_ms: marker.map(|marker| release_latency_milliseconds(marker.detected_nanoseconds)),
                ..ReleaseLatencyDurations::default()
            },
            sections_processed: 0,
            focused_input: ReleaseLatencyFocusedInput::not_attempted(),
            finished: false,
        }
    }
}

/// One listening session: microphone → speech provider → protocol
/// controller, with the push-to-talk release. Shared as `Arc`; the handlers
/// it gives to the source and the provider hold it weakly.
///
/// PORT-NOTE: the Swift class is `@unchecked Sendable` and takes no lock:
/// provider events, audio chunks and the stop run on whichever threads call
/// them, side by side. The port allows the same: its variables are in one
/// `std::sync::Mutex` held only to read or set them, never while an
/// `emit`, a diagnostic or another object is called, nor across an
/// `.await`. Two overlapping `stop(submit_pending: true)` calls therefore
/// both get past the first check, as in Swift.
pub struct TranscriptionSessionRuntime {
    weak_self: Weak<Self>,
    audio_source: Arc<dyn RuntimeAudioSource>,
    transcriber: Arc<dyn RuntimeTranscriber>,
    protocol_controller: Arc<VoiceAgentProtocolController>,
    options: TranscriptionSessionRuntimeOptions,
    state: Mutex<RuntimeState>,
    start_cancelled: AtomicBool,
    final_transcript_waiter: FinalTranscriptWaiter,
}

/// The `private var`s of the Swift class.
struct RuntimeState {
    state: TranscriptionSessionState,
    transcriber_started: bool,
    audio_started: bool,
    stopping: bool,
    stopped: bool,
    recorded_error: Option<Arc<anyhow::Error>>,
    partial_command_commit_in_flight: bool,
    last_partial_command_commit_signature: Option<String>,
    latest_partial_transcript: Option<String>,
    pending_submission_in_progress: bool,
    suppress_late_provider_partials: bool,
    suppress_late_provider_finals: bool,
    last_audio_activity_category: Option<AudioActivityCategory>,
    last_audio_activity_emitted_at: jiff::Timestamp,
    /// Where the partial handler, called from any thread, starts its commit.
    task_runtime: Option<tokio::runtime::Handle>,
}

impl TranscriptionSessionRuntime {
    pub fn new(
        audio_source: Arc<dyn RuntimeAudioSource>,
        transcriber: Arc<dyn RuntimeTranscriber>,
        protocol_controller: Arc<VoiceAgentProtocolController>,
        options: TranscriptionSessionRuntimeOptions,
    ) -> Arc<Self> {
        Arc::new_cyclic(|weak_self| Self {
            weak_self: weak_self.clone(),
            audio_source,
            transcriber,
            protocol_controller,
            options,
            state: Mutex::new(RuntimeState {
                state: TranscriptionSessionState::Initialized,
                transcriber_started: false,
                audio_started: false,
                stopping: false,
                stopped: false,
                recorded_error: None,
                partial_command_commit_in_flight: false,
                last_partial_command_commit_signature: None,
                latest_partial_transcript: None,
                pending_submission_in_progress: false,
                suppress_late_provider_partials: false,
                suppress_late_provider_finals: false,
                last_audio_activity_category: None,
                // Swift `Date.distantPast`.
                last_audio_activity_emitted_at: jiff::Timestamp::MIN,
                task_runtime: None,
            }),
            start_cancelled: AtomicBool::new(false),
            final_transcript_waiter: FinalTranscriptWaiter::default(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, RuntimeState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts the microphone, then the provider. An error is also kept as
    /// the recorded failure, hence the `Arc`.
    ///
    /// PORT-NOTE: Swift asks `Task.isCancelled` after each step. A tokio
    /// task has no such flag: the owner calls [`cancel_start`](Self::cancel_start)
    /// where Swift cancels the task that runs `start()`, and must not abort
    /// that task (the port would skip the clean-up).
    pub async fn start(&self) -> Result<(), Arc<anyhow::Error>> {
        {
            let mut state = self.lock();
            if state.state != TranscriptionSessionState::Initialized {
                return Ok(());
            }
            state.task_runtime = tokio::runtime::Handle::try_current().ok();
        }
        self.transition(TranscriptionSessionState::Starting, None);

        self.transcriber.set_handlers(self.transcriber_handlers());

        let mut connecting = false;
        if let Err(error) = self.start_steps(&mut connecting).await {
            let error = Arc::new(error);
            self.record(error.clone());
            self.stop("startup-error", false).await;
            if connecting && !self.lock().transcriber_started {
                // A connection that failed half way may still be open.
                self.stop_transcriber().await;
            }
            return Err(error);
        }
        Ok(())
    }

    /// Stands for `Task.cancel()` on the Swift task that runs `start()`.
    pub fn cancel_start(&self) {
        self.start_cancelled.store(true, Ordering::SeqCst);
    }

    /// The handlers Swift `start()` gives to the transcriber.
    fn transcriber_handlers(&self) -> TranscriberEventHandlers {
        let on_partial = self.weak_self.clone();
        let on_final = self.weak_self.clone();
        let on_error = self.weak_self.clone();
        TranscriberEventHandlers::new(
            Arc::new(move |recognised: String| {
                let Some(this) = on_partial.upgrade() else {
                    return;
                };
                let text = this.corrected(recognised);
                if !this.should_accept_provider_partial() {
                    return;
                }
                this.remember_partial_transcript(&text);
                this.protocol_controller.partial(&text);
                this.commit_if_partial_contains_actionable_command(&text);
            }),
            Arc::new(move |recognised: String| {
                let this = on_final.upgrade();
                async move {
                    let Some(this) = this else {
                        return;
                    };
                    let text = this.corrected(recognised);
                    if this.lock().suppress_late_provider_finals {
                        return;
                    }
                    match this.protocol_controller.r#final(&text).await {
                        Ok(()) => {
                            {
                                let mut state = this.lock();
                                state.latest_partial_transcript = None;
                                if state.pending_submission_in_progress {
                                    state.suppress_late_provider_partials = true;
                                }
                            }
                            this.final_transcript_waiter.note_final();
                        }
                        Err(error) => {
                            this.record(Arc::new(error));
                            this.stop("protocol-error", false).await;
                        }
                    }
                }
                .boxed()
            }),
            Arc::new(move |error: anyhow::Error| {
                let this = on_error.upgrade();
                async move {
                    let Some(this) = this else {
                        return;
                    };
                    this.record(Arc::new(error));
                    this.stop("transcriber-error", false).await;
                }
                .boxed()
            }),
        )
    }

    /// The handlers Swift `start()` gives to the audio source.
    fn audio_source_handlers(&self) -> AudioSourceEventHandlers {
        let on_audio = self.weak_self.clone();
        let on_error = self.weak_self.clone();
        let on_end = self.weak_self.clone();
        let on_timed = self.audio_source.is_delayed().then(|| self.weak_self.clone());
        let mut handlers = AudioSourceEventHandlers::new(
            Arc::new(move |pcm: Bytes| {
                let this = on_audio.upgrade();
                async move {
                    if let Some(this) = this {
                        this.take_audio(pcm, None).await;
                    }
                }
                .boxed()
            }),
            Arc::new(move |error: anyhow::Error| {
                let this = on_error.upgrade();
                async move {
                    let Some(this) = this else {
                        return;
                    };
                    this.record(Arc::new(error));
                    this.stop("mic-error", false).await;
                }
                .boxed()
            }),
            Arc::new(move || {
                let this = on_end.upgrade();
                async move {
                    let Some(this) = this else {
                        return;
                    };
                    this.stop("mic-end", false).await;
                }
                .boxed()
            }),
        );
        handlers.timed_audio = on_timed.map(|on_timed| -> TimedAudioHandler {
            Arc::new(move |pcm, captured_at| {
                let this = on_timed.upgrade();
                async move {
                    if let Some(this) = this {
                        this.take_audio(pcm, Some(captured_at)).await;
                    }
                }
                .boxed()
            })
        });
        handlers
    }

    /// `captured_at`: given by a source whose audio comes late.
    async fn take_audio(&self, pcm: Bytes, captured_at: Option<f64>) {
        let gated = self.audio_chunk_for_gate(&pcm, captured_at);
        self.emit_audio_activity(&pcm, gated.muted_by_gate);
        if let Err(error) = self.transcriber.push_audio(gated.data).await {
            self.record(Arc::new(error));
            self.stop("audio-push-error", false).await;
        }
    }

    /// The `do` block of Swift `start()`.
    async fn start_steps(&self, connecting: &mut bool) -> anyhow::Result<()> {
        self.protocol_controller.start_session()?;
        if self.startup_was_stopped() {
            return Ok(());
        }
        self.diagnostic("[untype] starting microphone capture", false);
        self.audio_source.start(self.audio_source_handlers()).await?;
        self.lock().audio_started = true;
        if self.startup_was_stopped() {
            if self.is_stopping() {
                // That stop came before the microphone was open.
                self.stop_audio_source().await;
            } else {
                self.stop("startup-cancelled", false).await;
            }
            return Ok(());
        }
        self.diagnostic("[untype] microphone capture started", false);
        self.diagnostic(
            &format!("[untype] connecting {} realtime stream", self.options.stt_provider_label),
            false,
        );
        *connecting = true;
        self.transcriber.start().await?;
        self.lock().transcriber_started = true;
        if self.startup_was_stopped() {
            if self.is_stopping() {
                // That stop came before the stream was connected.
                self.stop_transcriber().await;
            } else {
                self.stop("startup-cancelled", false).await;
            }
            return Ok(());
        }
        self.diagnostic(
            &format!("[untype] {} realtime stream connected", self.options.stt_provider_label),
            false,
        );
        self.transition(TranscriptionSessionState::Listening, None);
        (self.options.emit)(TranscriptionSessionEvent::Ready { message: self.options.ready_message.clone() });
        if self.options.verbose {
            self.diagnostic("[untype] session runtime started", false);
        }
        Ok(())
    }

    pub async fn submit_pending(&self) -> anyhow::Result<()> {
        let mut latency_turn = self.begin_release_latency_turn("submitPending", None);
        let (state, ready) = {
            let state = self.lock();
            (
                state.state,
                state.state == TranscriptionSessionState::Listening && state.transcriber_started && !state.stopping,
            )
        };
        if !ready {
            self.submission_diagnostic(
                &format!(
                    "[untype] WARNING: push-to-talk release ignored because the session is {}; no transcript was submitted.",
                    state.as_str()
                ),
                true,
            );
            self.finish_release_latency_turn(
                &mut latency_turn,
                "ignored_release",
                Some("session_not_listening"),
                Some("Push-to-talk release ignored because the session was not listening."),
            );
            return Ok(());
        }
        self.submission_diagnostic("[untype] push-to-talk release: requesting provider final text", false);
        if let Err(error) = self.finalize_pending_utterance(&mut latency_turn).await {
            self.finish_failed_release_latency_turn(&mut latency_turn, &error);
            return Err(error);
        }
        Ok(())
    }

    pub async fn toggle_operator(&self, key: OperatorKey) -> anyhow::Result<()> {
        self.protocol_controller.toggle_operator(key).await
    }

    /// Swift `stop(reason:submitPending:)`; the default of `submitPending`
    /// is false.
    pub async fn stop(&self, reason: &str, submit_pending: bool) {
        self.stop_with_release_marker(reason, submit_pending, None).await;
    }

    /// Swift `stop(reason:submitPending:releaseMarker:)`.
    pub async fn stop_with_release_marker(
        &self,
        reason: &str,
        submit_pending: bool,
        release_marker: Option<ReleaseLatencyReleaseMarker>,
    ) {
        {
            let state = self.lock();
            if state.stopping || state.stopped {
                return;
            }
        }
        if submit_pending {
            let mut latency_turn = if reason == "ui-hotkey-release" {
                self.begin_release_latency_turn(reason, release_marker.as_ref())
            } else {
                None
            };
            let ready = {
                let state = self.lock();
                state.state == TranscriptionSessionState::Listening && state.transcriber_started
            };
            if ready {
                self.submission_diagnostic("[untype] push-to-talk release: requesting provider final text", false);
                self.audio_source.settle().await;
                if let Err(error) = self.finalize_pending_utterance(&mut latency_turn).await {
                    self.finish_failed_release_latency_turn(&mut latency_turn, &error);
                    let description = localized_description(&error);
                    self.record(Arc::new(error));
                    self.diagnostic(
                        &format!("[untype] WARNING: failed to submit pending utterance: {description}"),
                        true,
                    );
                }
            } else {
                self.submission_diagnostic(
                    &format!(
                        "[untype] WARNING: push-to-talk release happened before the {} stream was ready; no transcript was submitted.",
                        self.options.stt_provider_label
                    ),
                    true,
                );
                self.finish_release_latency_turn(
                    &mut latency_turn,
                    "no_text",
                    Some("stream_not_ready"),
                    Some("Push-to-talk release happened before the provider stream was ready."),
                );
            }
        }

        self.lock().stopping = true;
        self.transition(TranscriptionSessionState::Stopping, Some(reason));
        if self.options.verbose {
            self.diagnostic(&format!("[untype] shutting down: {reason}"), false);
        }

        // What is still being opened now is closed by start() as soon as it
        // is open.
        let audio_started = self.lock().audio_started;
        if audio_started {
            self.stop_audio_source().await;
        }
        let transcriber_started = self.lock().transcriber_started;
        if transcriber_started {
            self.stop_transcriber().await;
        }

        if let Err(error) = self.finish_protocol_session(reason).await {
            let description = localized_description(&error);
            self.record(Arc::new(error));
            self.diagnostic(&format!("[untype] WARNING: failed to finish protocol session: {description}"), true);
        }

        self.protocol_controller.dispose();
        self.lock().stopped = true;
        self.transition(TranscriptionSessionState::Stopped, Some(reason));
    }

    async fn stop_audio_source(&self) {
        if let Err(error) = self.audio_source.stop().await {
            let description = localized_description(&error);
            self.record(Arc::new(error));
            if self.options.verbose {
                self.diagnostic(&format!("[untype] mic.stop() error: {description}"), true);
            }
        }
    }

    async fn stop_transcriber(&self) {
        if let Err(error) = self.transcriber.stop().await {
            let description = localized_description(&error);
            self.record(Arc::new(error));
            if self.options.verbose {
                self.diagnostic(&format!("[untype] transcriber.stop() error: {description}"), true);
            }
        }
    }

    fn is_stopping(&self) -> bool {
        self.lock().stopping
    }

    async fn finish_protocol_session(&self, reason: &str) -> anyhow::Result<()> {
        self.protocol_controller.end_session(reason, EndProtocolSessionOptions::new(false)).await?;
        (self.options.save_protocol_settings)(self.protocol_controller.settings_snapshot())
    }

    pub fn recorded_failure(&self) -> Option<Arc<anyhow::Error>> {
        self.lock().recorded_error.clone()
    }

    fn record(&self, error: Arc<anyhow::Error>) {
        self.lock().recorded_error.get_or_insert(error);
    }

    fn transition(&self, next: TranscriptionSessionState, reason: Option<&str>) {
        self.lock().state = next;
        (self.options.emit)(TranscriptionSessionEvent::StateChanged(next, reason.map(str::to_string)));
    }

    fn startup_was_stopped(&self) -> bool {
        let state = self.lock();
        state.stopping || state.stopped || self.start_cancelled.load(Ordering::SeqCst)
    }

    /// Swift `options.textCorrector?(recognised) ?? recognised`.
    fn corrected(&self, recognised: String) -> String {
        match &self.options.text_corrector {
            Some(text_corrector) => text_corrector(&recognised),
            None => recognised,
        }
    }

    fn diagnostic(&self, message: &str, warning: bool) {
        (self.options.diagnostics.write)(message, warning);
        (self.options.emit)(TranscriptionSessionEvent::Diagnostic { message: message.to_string(), warning });
    }

    fn submission_diagnostic(&self, message: &str, warning: bool) {
        if !(warning || self.options.verbose || self.options.submission_diagnostics_enabled) {
            return;
        }
        self.diagnostic(message, warning);
    }

    async fn finalize_pending_utterance(&self, latency_turn: &mut Option<ReleaseLatencyTurn>) -> anyhow::Result<()> {
        self.lock().pending_submission_in_progress = true;
        let result = self.finalize_pending_utterance_steps(latency_turn).await;
        // Swift's `defer`.
        self.lock().pending_submission_in_progress = false;
        result
    }

    async fn finalize_pending_utterance_steps(
        &self,
        latency_turn: &mut Option<ReleaseLatencyTurn>,
    ) -> anyhow::Result<()> {
        if self.options.quick_close && !self.protocol_controller.has_pending_content() {
            let fallback = {
                let mut state = self.lock();
                state.suppress_late_provider_partials = true;
                state.suppress_late_provider_finals = true;
                state.latest_partial_transcript.clone()
            };
            if let Some(fallback) = fallback {
                self.submission_diagnostic(
                    "[untype] push-to-talk release: Quick Close submitting latest partial transcript",
                    false,
                );
                set_text_source(latency_turn, "quick_close_partial");
                self.protocol_controller.r#final(&fallback).await?;
                self.submit_pending_transcript(latency_turn).await?;
            } else {
                if self.submit_selection_without_dictation(latency_turn).await? {
                    return Ok(());
                }
                self.diagnostic(
                    "[untype] WARNING: push-to-talk release did not have finalized or partial transcript text available for Quick Close; no text was submitted.",
                    true,
                );
                set_text_source(latency_turn, "no_submitted_text");
                self.finish_release_latency_turn(
                    latency_turn,
                    "no_text",
                    Some("quick_close_no_text"),
                    Some("Quick Close release had no finalized or partial transcript text."),
                );
            }
            return Ok(());
        }
        let should_wait_for_final = !self.protocol_controller.has_pending_content();
        let final_generation = should_wait_for_final.then(|| self.final_transcript_waiter.current_generation());
        let commit_started = dispatch_uptime_nanoseconds();
        self.transcriber.commit().await?;
        if let Some(turn) = latency_turn {
            turn.durations.provider_commit_request_ms = Some(release_latency_milliseconds(commit_started));
        }
        let mut received_final = false;
        if let Some(final_generation) = final_generation {
            let wait_started = dispatch_uptime_nanoseconds();
            received_final = self
                .final_transcript_waiter
                .wait_for_next(final_generation, self.options.final_transcript_wait_nanoseconds)
                .await;
            if let Some(turn) = latency_turn {
                turn.durations.provider_final_wait_ms = Some(release_latency_milliseconds(wait_started));
            }
        }
        if !self.protocol_controller.has_pending_content() {
            if should_wait_for_final && !received_final {
                let fallback = self.lock().latest_partial_transcript.clone();
                if let Some(fallback) = fallback {
                    self.diagnostic(
                        &format!(
                            "[untype] WARNING: push-to-talk release did not receive finalized transcript from {} before timeout; submitting latest partial transcript.",
                            self.options.stt_provider_label
                        ),
                        true,
                    );
                    {
                        let mut state = self.lock();
                        state.suppress_late_provider_partials = true;
                        state.suppress_late_provider_finals = true;
                    }
                    set_text_source(latency_turn, "timeout_fallback_partial");
                    self.protocol_controller.r#final(&fallback).await?;
                } else {
                    if self.submit_selection_without_dictation(latency_turn).await? {
                        return Ok(());
                    }
                    self.diagnostic(
                        &format!(
                            "[untype] WARNING: push-to-talk release did not receive finalized transcript from {} before timeout; no text was submitted.",
                            self.options.stt_provider_label
                        ),
                        true,
                    );
                    set_text_source(latency_turn, "no_submitted_text");
                    self.finish_release_latency_turn(
                        latency_turn,
                        "no_text",
                        Some("provider_final_timeout_no_text"),
                        Some("Provider final text did not arrive before timeout and no partial transcript was available."),
                    );
                    return Ok(());
                }
            } else {
                if self.submit_selection_without_dictation(latency_turn).await? {
                    return Ok(());
                }
                set_text_source(latency_turn, "no_submitted_text");
                self.finish_release_latency_turn(
                    latency_turn,
                    "no_text",
                    Some("no_pending_content"),
                    Some("Provider finalization completed without pending protocol content."),
                );
                return Ok(());
            }
        } else if should_wait_for_final {
            self.submission_diagnostic("[untype] push-to-talk release: provider final text received", false);
            set_text_source(latency_turn, "provider_final_text");
        } else {
            self.submission_diagnostic("[untype] push-to-talk release: provider final text already available", false);
            set_text_source(latency_turn, "provider_final_already_available");
        }
        self.submit_pending_transcript(latency_turn).await
    }

    /// No dictated text, but the selected text alone can be processed
    /// (Selection operator): submit it. Returns false when there is nothing.
    async fn submit_selection_without_dictation(
        &self,
        latency_turn: &mut Option<ReleaseLatencyTurn>,
    ) -> anyhow::Result<bool> {
        let submission_started = dispatch_uptime_nanoseconds();
        let Some(summary) = self.protocol_controller.submit_without_dictation().await? else {
            return Ok(false);
        };
        self.submission_diagnostic(
            "[untype] push-to-talk release: no dictated text; processed the selected text",
            false,
        );
        set_text_source(latency_turn, "selected_text_only");
        self.record_submission(&summary, latency_turn, submission_started);
        Ok(true)
    }

    async fn submit_pending_transcript(&self, latency_turn: &mut Option<ReleaseLatencyTurn>) -> anyhow::Result<()> {
        self.submission_diagnostic("[untype] push-to-talk release: submitting transcript for processing", false);
        let submission_started = dispatch_uptime_nanoseconds();
        let summary = self.protocol_controller.submit_pending().await?;
        self.record_submission(&summary, latency_turn, submission_started);
        Ok(())
    }

    fn record_submission(
        &self,
        summary: &ProtocolSubmissionSummary,
        latency_turn: &mut Option<ReleaseLatencyTurn>,
        submission_started: u64,
    ) {
        if let Some(turn) = latency_turn {
            turn.durations.protocol_submission_ms = Some(release_latency_milliseconds(submission_started));
            turn.durations.protocol_operator_processing_ms = summary.operator_processing_ms;
            turn.durations.refine_ms = summary.refine_ms;
            turn.durations.translate_ms = summary.translate_ms;
            turn.durations.ask_ms = summary.ask_ms;
            turn.durations.clipboard_ms = summary.clipboard_ms;
            turn.durations.focused_input_ms = summary.focused_input_ms;
            turn.sections_processed = summary.sections_processed;
            turn.focused_input =
                summary.focused_input.clone().unwrap_or_else(ReleaseLatencyFocusedInput::not_attempted);
        }
        {
            let mut state = self.lock();
            state.latest_partial_transcript = None;
            state.suppress_late_provider_partials = true;
        }
        self.submission_diagnostic("[untype] push-to-talk release: processing completed", false);
        self.finish_release_latency_turn(latency_turn, release_latency_outcome(summary), None, None);
    }

    fn begin_release_latency_turn(
        &self,
        trigger: &str,
        marker: Option<&ReleaseLatencyReleaseMarker>,
    ) -> Option<ReleaseLatencyTurn> {
        self.options.release_latency_logger.as_ref()?;
        Some(ReleaseLatencyTurn::new(trigger, marker))
    }

    /// The record both Swift `catch` blocks write.
    fn finish_failed_release_latency_turn(
        &self,
        latency_turn: &mut Option<ReleaseLatencyTurn>,
        error: &anyhow::Error,
    ) {
        self.finish_release_latency_turn(
            latency_turn,
            "failed",
            Some(&release_latency_error_code(error)),
            Some(&localized_description(error)),
        );
    }

    fn finish_release_latency_turn(
        &self,
        latency_turn: &mut Option<ReleaseLatencyTurn>,
        outcome: &str,
        error_code: Option<&str>,
        error_message: Option<&str>,
    ) {
        let (Some(turn), Some(logger)) = (latency_turn, &self.options.release_latency_logger) else {
            return;
        };
        if turn.finished {
            return;
        }
        turn.finished = true;
        let record = ReleaseLatencyLogRecord {
            schema_version: 1,
            turn_id: turn.turn_id.clone(),
            release_timestamp: turn.release_timestamp.clone(),
            trigger: turn.trigger.clone(),
            stt_provider: self.options.stt_provider_label.clone(),
            quick_close: self.options.quick_close,
            text_source: turn.text_source.clone(),
            outcome: outcome.to_string(),
            total_ms: release_latency_milliseconds(turn.started_nanoseconds),
            durations_ms: turn.durations,
            sections_processed: turn.sections_processed,
            focused_input: turn.focused_input.clone(),
            error_code: error_code.map(str::to_string),
            error_message: error_message.map(str::to_string),
        };
        if let Err(error) = logger.append(&record) {
            self.diagnostic(
                &format!("[untype] WARNING: failed to write release latency log: {}", localized_description(&error)),
                true,
            );
        }
    }

    fn should_accept_provider_partial(&self) -> bool {
        let state = self.lock();
        state.state == TranscriptionSessionState::Listening
            && !state.stopping
            && !state.stopped
            && !state.suppress_late_provider_partials
    }

    fn remember_partial_transcript(&self, text: &str) {
        let without_end = replacing_occurrences(text, "<end>", "");
        let normalized = normalize_payload_whitespace(&replacing_occurrences(&without_end, "<fin>", ""));
        if normalized.is_empty() {
            return;
        }
        self.lock().latest_partial_transcript = Some(normalized);
    }

    fn commit_if_partial_contains_actionable_command(&self, text: &str) {
        {
            let state = self.lock();
            if state.state != TranscriptionSessionState::Listening || !state.transcriber_started || state.stopping {
                return;
            }
        }
        if !self.protocol_controller.partial_contains_actionable_command(text) {
            return;
        }
        let signature = normalize_payload_whitespace(text);
        let task_runtime = {
            let mut state = self.lock();
            if state.last_partial_command_commit_signature.as_ref() == Some(&signature)
                || state.partial_command_commit_in_flight
            {
                return;
            }
            state.partial_command_commit_in_flight = true;
            state.last_partial_command_commit_signature = Some(signature);
            state.task_runtime.clone()
        };
        if self.options.verbose {
            self.diagnostic("[untype] protocol command detected in partial transcript; committing provider output", false);
        }
        let weak_self = self.weak_self.clone();
        let commit = async move {
            let Some(this) = weak_self.upgrade() else {
                return;
            };
            if let Err(error) = this.transcriber.commit().await {
                this.record(Arc::new(error));
                this.stop("partial-command-commit-error", false).await;
            }
            this.lock().partial_command_commit_in_flight = false;
        };
        // `start()` ran on a tokio runtime, so there is one.
        if let Some(task_runtime) = task_runtime {
            task_runtime.spawn(commit);
        }
    }

    fn audio_chunk_for_gate(&self, pcm: &Bytes, captured_at: Option<f64>) -> GatedAudioChunk {
        let is_open = |gate: &Arc<dyn RuntimeAudioGate>| captured_at.map_or_else(|| gate.is_open(), |at| gate.was_open_at(at));
        match &self.options.audio_gate {
            Some(audio_gate) if !is_open(audio_gate) => {
                GatedAudioChunk { data: Bytes::from(vec![0; pcm.len()]), muted_by_gate: true }
            }
            _ => GatedAudioChunk { data: pcm.clone(), muted_by_gate: false },
        }
    }

    fn emit_audio_activity(&self, raw: &[u8], muted_by_gate: bool) {
        let peak = peak_amplitude(raw);
        if let Some(audio_gate) = &self.options.audio_gate {
            audio_gate.observe_audio_samples(raw);
        }
        let category = audio_activity_category(peak, muted_by_gate);
        let now = (self.options.audio_activity_now)();
        {
            let mut state = self.lock();
            if !self.should_emit_audio_activity(&state, category, now) {
                return;
            }
            state.last_audio_activity_category = Some(category);
            state.last_audio_activity_emitted_at = now;
        }
        (self.options.emit)(TranscriptionSessionEvent::AudioActivity(AudioActivitySnapshot::new(
            peak,
            raw.len() as i64,
            muted_by_gate,
        )));
    }

    fn should_emit_audio_activity(
        &self,
        state: &RuntimeState,
        category: AudioActivityCategory,
        now: jiff::Timestamp,
    ) -> bool {
        if self.options.audio_activity_interval <= 0.0 {
            return true;
        }
        if state.last_audio_activity_category != Some(category) {
            return true;
        }
        now.duration_since(state.last_audio_activity_emitted_at).as_secs_f64() >= self.options.audio_activity_interval
    }
}

fn set_text_source(latency_turn: &mut Option<ReleaseLatencyTurn>, text_source: &str) {
    if let Some(turn) = latency_turn {
        turn.text_source = text_source.to_string();
    }
}

fn release_latency_outcome(summary: &ProtocolSubmissionSummary) -> &'static str {
    let Some(focused_input) = summary.focused_input.as_ref().filter(|focused_input| focused_input.attempted) else {
        return "processed_without_focused_input";
    };
    if focused_input.ok == Some(true) {
        return "delivered_to_focused_input";
    }
    "focused_input_failed"
}

fn release_latency_error_code(error: &anyhow::Error) -> String {
    if let Some(error) = error.downcast_ref::<FocusedInputDeliveryError>() {
        return error.code.clone().unwrap_or_else(|| "focused_input_failed".to_string());
    }
    if let Some(error) = error.downcast_ref::<UntypeError>() {
        return error.code.clone();
    }
    "runtime_error".to_string()
}

fn audio_activity_category(peak: f64, muted_by_gate: bool) -> AudioActivityCategory {
    if muted_by_gate {
        return AudioActivityCategory::Muted;
    }
    if peak <= 0.01 {
        return AudioActivityCategory::Silent;
    }
    AudioActivityCategory::Active
}

/// The highest sample of PCM16 little-endian audio, 0 to 1; an odd last
/// byte is left out.
fn peak_amplitude(pcm: &[u8]) -> f64 {
    let peak = pcm
        .chunks_exact(2)
        .map(|sample| i64::from(i16::from_le_bytes([sample[0], sample[1]])).abs())
        .max()
        .unwrap_or(0);
    (peak as f64 / 32768.0).min(1.0)
}
