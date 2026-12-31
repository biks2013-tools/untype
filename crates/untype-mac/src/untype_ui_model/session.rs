//! The session: start, stop, the warm session and its recovery, and what a
//! session reports (Swift lines 2374–2942, 3635–3691).

use std::sync::{Arc, Mutex};

use futures_util::FutureExt as _;
use untype_core::llm_failure_notice::{LLMFailureCause, LLMOperatorFailure, LLMSetupProblem, LLMSlot};
use untype_core::protocol_state_machine::OperatorKey;
use untype_core::provider_account_alert::ProviderAccountAlert;
use untype_core::resolved_config::STTProvider;
use untype_core::swift_compat;
use untype_core::transcription_session_types::{
    AudioActivitySnapshot, RuntimeAudioGate, TranscriptionSessionEvent, TranscriptionSessionState, UITranscriptEvent,
};
use untype_core::voice_filter::SonioxVoiceFilterMode;
use untype_core::warm_session_recovery::WarmSessionRecovery;

use super::collaborators::UntypeUINotice;
use super::main_actor::{Cancellation, MainActor};
use super::system::UntypeUISystem;
use super::{UntypeUIModel, dispatch_to, lock, resolve_config, seconds_since};
use crate::voice_model::CoreMLVoiceModel;
use crate::hotkey_session_control::{HotkeySessionControl, UntypeUISessionOwner};
use crate::live_focused_input_typer::LiveInputReconciliation;
use crate::llm_setup::LLMSetup;
use crate::release_latency_logger::ReleaseLatencyReleaseMarker;
use crate::sentence_context::SentenceDeliveryPlan;
use crate::ui_event_text_output::{UIEventTextOutput, WeakUntypeUIModelBox};
use crate::untype_hotkey_descriptor::ui_diagnostic_line;
use crate::untype_runtime_factory::{UIRuntimeOptions, UntypeRuntimeSession};
use crate::untype_ui_settings::{MacSound, UntypeUIAudioStatusFormatter, UntypeUISettings};

const WARM_SESSION_RECYCLE_SECONDS: f64 = 5.0 * 60.0;
const AUDIO_EVENT_INTERVAL: f64 = 2.0;

/// Swift `sessionTask`: the detached task that makes and starts a runtime.
///
/// PORT-NOTE: `cancel()` stands for `Task.cancel()`. The task is never
/// aborted; it asks `is_cancelled` where Swift asks `Task.isCancelled`, and
/// the runtime it is starting is told through `cancel_start()`.
#[derive(Default)]
pub(super) struct SessionTask {
    cancellation: Cancellation,
    runtime: Mutex<Option<Arc<dyn UntypeRuntimeSession>>>,
}

impl SessionTask {
    fn cancel(&self) {
        self.cancellation.cancel();
        let runtime = lock(&self.runtime).clone();
        if let Some(runtime) = runtime {
            runtime.cancel_start();
        }
    }

    fn is_cancelled(&self) -> bool {
        self.cancellation.is_cancelled()
    }

    /// `try Task.checkCancellation()`.
    fn check(&self) -> Result<(), SessionStartError> {
        if self.is_cancelled() { Err(SessionStartError::Cancelled) } else { Ok(()) }
    }

    fn starts(&self, runtime: &Arc<dyn UntypeRuntimeSession>) {
        *lock(&self.runtime) = Some(runtime.clone());
        if self.is_cancelled() {
            runtime.cancel_start();
        }
    }
}

enum SessionStartError {
    /// `CancellationError`.
    Cancelled,
    Failed(Arc<anyhow::Error>),
}

impl From<anyhow::Error> for SessionStartError {
    fn from(error: anyhow::Error) -> Self {
        Self::Failed(Arc::new(error))
    }
}

/// `dispatchToUI { [modelBox] in modelBox.model?.… }` for the closures of a
/// session.
#[derive(Clone)]
struct ToUI {
    main: MainActor,
    model_box: WeakUntypeUIModelBox,
}

impl ToUI {
    fn send(&self, work: impl FnOnce(&UntypeUIModel) + Send + 'static) {
        dispatch_to(&self.main, &self.model_box, work);
    }

    /// As `send`, but only while the session start `generation` is the
    /// current one.
    fn send_current(&self, generation: u64, work: impl FnOnce(&UntypeUIModel) + Send + 'static) {
        self.send(move |model| {
            let current = model.inner().session_generation;
            if current == generation {
                work(model);
            }
        });
    }

    fn event(&self, line: impl Into<String>) {
        let line = line.into();
        self.send(move |model| model.append_event(&line));
    }
}

impl UntypeUIModel {
    pub(super) fn start_session(&self, owner: UntypeUISessionOwner, audio_gate: Option<Arc<HotkeySessionControl>>) {
        if self.has_runtime() || self.session_owner().is_some() {
            return;
        }
        if owner != UntypeUISessionOwner::Hotkey {
            // A sentence captured for a push-to-talk turn never carries over.
            self.inner().sentence_anchor = None;
            self.turn_context.set_sentence(None);
        }
        let generation = {
            let mut inner = self.inner();
            inner.session_generation += 1;
            inner.session_generation
        };
        self.publish(|state| {
            state.session_state = "starting".to_string();
            state.is_running = true;
            state.audio_status = "waiting".to_string();
            state.latest_transcript.clear();
            state.timeline.clear_partial();
        });
        self.inner().session_owner = Some(owner);
        self.append_event("session.state: starting");
        let current_settings = self.settings();
        let to_ui = ToUI { main: self.main.clone(), model_box: self.model_box() };
        let field = to_ui.clone();
        self.turn_context.set_field_text_reader(Some(Arc::new(move || {
            let field = field.clone();
            async move {
                field
                    .main
                    .run_async(move || async move {
                        match field.model_box.model() {
                            Some(model) => model.edited_turn_text().await,
                            None => None,
                        }
                    })
                    .await
                    .flatten()
            }
            .boxed()
        })));
        let voice_filter = self.wanted_voice_filter();
        let words = self.read(|state| state.dictionary.clone());
        {
            let mut inner = self.inner();
            inner.session_voice_filter = voice_filter.clone();
            inner.session_dictionary = words.clone();
        }
        if matches!(voice_filter, Some(SonioxVoiceFilterMode::Filter { .. })) && CoreMLVoiceModel::is_bundled() {
            self.append_event(
                "diagnostic.warning: [untype] only my voice: your voice is not taught yet for the judge on this Mac (Settings → Speech → Add my voice); the speaker labels of Soniox decide",
            );
        }
        self.inner().voice_preview.clear();
        if current_settings.voice_filter.is_on() && voice_filter.is_none() {
            self.append_event(if current_settings.provider == STTProvider::Soniox.as_str() {
                "diagnostic.warning: [untype] only my voice is on but your voice is not learned yet (Settings → Speech → Learn); all voices are transcribed"
            } else {
                "diagnostic.warning: [untype] only my voice works with Soniox only; all voices are transcribed"
            });
        }
        let mut options = self.session_options(owner, generation, &to_ui);
        options.audio_gate = audio_gate.map(|gate| gate as Arc<dyn RuntimeAudioGate>);
        options.voice_filter = voice_filter;
        options.dictionary = words;
        let task = Arc::new(SessionTask::default());
        let previous = self.inner().session_task.replace(task.clone());
        drop(previous);
        let system = self.system.clone();
        self.main.detached(async move {
            let started = run_session(&*system, &current_settings, options, &task, generation, &to_ui).await;
            // The task has ended: it holds its runtime no longer.
            let ended = lock(&task.runtime).take();
            drop(ended);
            let error = match started {
                Ok(()) => return,
                Err(SessionStartError::Failed(error)) if !task.is_cancelled() => error,
                Err(_) => {
                    to_ui.send_current(generation, |model| {
                        model.reset_stopped_session_state("ui-start-cancelled");
                    });
                    return;
                }
            };
            to_ui.send_current(generation, move |model| {
                let line = ui_diagnostic_line(&error);
                model.append_event(&format!("session.error: {line}"));
                model.publish(|state| state.timeline.commit_error(&line));
                model.reset_stopped_session_state("ui-startup-error");
                if owner == UntypeUISessionOwner::Hotkey {
                    model.hotkey_session_start_failed(&error);
                }
            });
        });
    }

    /// The closures of `UntypeRuntimeFactory.makeForUI` (lines 2435–2509).
    fn session_options(&self, owner: UntypeUISessionOwner, generation: u64, to_ui: &ToUI) -> UIRuntimeOptions {
        let (transcript, protocol, events) = (to_ui.clone(), to_ui.clone(), to_ui.clone());
        let mut options = UIRuntimeOptions::new(
            Arc::new(move |event| transcript.send_current(generation, move |model| model.handle_transcript(event))),
            Arc::new(UIEventTextOutput::new(move |line| {
                protocol.event(format!("protocol.event: {}", swift_compat::trim_whitespaces_and_newlines(line)));
            })),
            Arc::new(UIEventTextOutput::new(|_| {})),
            Arc::new(move |event| {
                events.send_current(generation, move |model| model.handle_session_event(event, owner));
            }),
        );
        if self.settings().sound_while_dictating() == MacSound::Remove {
            let log = to_ui.clone();
            options.speaker_remover = Some(Arc::new(move |line| log.event(line)));
        }
        let (ui, system) = (to_ui.clone(), self.system.clone());
        options.focused_input_preparation = Arc::new(move || {
            let (ui, system) = (ui.clone(), system.clone());
            async move {
                let model_box = ui.model_box.clone();
                let activated = ui
                    .main
                    .run(move || model_box.model().is_some_and(|model| model.prepare_focused_input_delivery()))
                    .await
                    .unwrap_or(false);
                system.sleep(0.15).await;
                if !activated {
                    return;
                }
                // The app the dictation started in was brought back:
                // wait until it is in front (at most a second more).
                let mut in_front = false;
                for _ in 0..20 {
                    let model_box = ui.model_box.clone();
                    in_front = ui
                        .main
                        .run(move || model_box.model().is_none_or(|model| model.focused_input_origin_is_frontmost()))
                        .await
                        .unwrap_or(true);
                    if in_front {
                        break;
                    }
                    system.sleep(0.05).await;
                }
                if !in_front {
                    ui.event(
                        "diagnostic.warning: [untype] the app the dictation started in did not come to the front; the text goes to the app in front",
                    );
                }
                system.sleep(0.1).await;
            }
            .boxed()
        });
        let (ui, system) = (to_ui.clone(), self.system.clone());
        options.focused_input_completion = Arc::new(move |delivered| {
            let (ui, system) = (ui.clone(), system.clone());
            async move {
                // Let the last keystrokes land before Return is
                // pressed or the focus moves.
                system.sleep(0.15).await;
                let model_box = ui.model_box.clone();
                ui.main
                    .run(move || {
                        if let Some(model) = model_box.model() {
                            model.finish_focused_input_delivery(delivered);
                        }
                    })
                    .await;
            }
            .boxed()
        });
        let ui = to_ui.clone();
        options.focused_input_reconciliation = Arc::new(move |text| {
            let ui = ui.clone();
            async move {
                ui.main
                    .run_async(move || async move {
                        match ui.model_box.model() {
                            Some(model) => model.reconcile_live_input(&text).await,
                            None => LiveInputReconciliation::NotLive,
                        }
                    })
                    .await
                    .unwrap_or(LiveInputReconciliation::NotLive)
            }
            .boxed()
        });
        let ui = to_ui.clone();
        options.focused_input_sentence_delivery = Arc::new(move |text| {
            let ui = ui.clone();
            async move {
                ui.main
                    .run_async(move || async move {
                        match ui.model_box.model() {
                            Some(model) => model.prepare_sentence_delivery(&text).await,
                            None => SentenceDeliveryPlan::NotUsed,
                        }
                    })
                    .await
                    .unwrap_or(SentenceDeliveryPlan::NotUsed)
            }
            .boxed()
        });
        let ui = to_ui.clone();
        // DISPLAY ONLY: progressively update the already-existing
        // `finalizing` overlay phase as streamed LLM tokens arrive.
        // Does NOT touch focused-input delivery, which stays
        // atomic on completion of the strictly-parsed final text.
        options.streaming_progress =
            Some(Arc::new(move |_accumulated| ui.send(|model| model.with_overlay(|overlay| overlay.show("finalizing")))));
        options.turn_context = Some(self.turn_context.clone());
        options.ask_conversation = self.ask_conversation.clone();
        let ui = to_ui.clone();
        options.voice_filter_events =
            Some(Arc::new(move |event| ui.send(move |model| model.handle_voice_filter_event(event))));
        options
    }

    pub(super) fn stop_session(
        &self,
        reason: &'static str,
        submit_pending: bool,
        release_marker: Option<ReleaseLatencyReleaseMarker>,
    ) {
        let (session_task, runtime) = {
            let inner = self.inner();
            (inner.session_task.clone(), inner.runtime.clone())
        };
        if let Some(session_task) = session_task {
            session_task.cancel();
        }
        let Some(runtime) = runtime else {
            // The start that was cancelled here has nothing left to change.
            self.inner().session_generation += 1;
            self.reset_stopped_session_state(reason);
            if self.take_restart_warm_session_after_stop() {
                self.start_hotkey_warm_session();
            }
            return;
        };
        self.clear_warm_session_recycle_timer();
        self.set_session_state("stopping");
        self.inner().runtime_stop_in_flight = true;
        let to_ui = ToUI { main: self.main.clone(), model_box: self.model_box() };
        self.main.detached(async move {
            match (release_marker, runtime.as_transcription_session_runtime()) {
                (Some(release_marker), Some(runtime)) => {
                    runtime.stop_with_release_marker(reason, submit_pending, Some(release_marker)).await;
                }
                _ => runtime.stop(reason, submit_pending).await,
            }
            let failure = runtime.recorded_failure();
            to_ui.send(move |model| model.session_stopped(reason, failure));
        });
    }

    fn take_restart_warm_session_after_stop(&self) -> bool {
        std::mem::take(&mut self.inner().restart_warm_session_after_stop)
    }

    /// What follows a stop of the UI on the main thread (lines 2563–2605).
    fn session_stopped(&self, reason: &str, failure: Option<Arc<anyhow::Error>>) {
        if let Some(failure) = failure {
            let line = ui_diagnostic_line(&failure);
            self.append_event(&format!("session.error: {line}"));
            self.publish(|state| state.timeline.commit_error(&line));
            if self.take_restart_warm_session_after_stop() {
                self.append_event(
                    "diagnostic.warning: [untype] warm push-to-talk restart skipped after runtime failure",
                );
            }
        }
        let ended = {
            let mut inner = self.inner();
            inner.session_owner = None;
            inner.hotkey_session_control = None;
            inner.session_focused_input_application = None;
            inner.runtime.take()
        };
        drop(ended);
        self.publish(|state| {
            state.session_state = "idle".to_string();
            state.capture_state = "idle".to_string();
            state.is_running = false;
        });
        self.set_hotkey_pressed(false);
        let press_queued = {
            let mut inner = self.inner();
            inner.runtime_stop_in_flight = false;
            inner.send_after_delivery = false;
            inner.hotkey_press_queued
        };
        if self.session_owner().is_none() && !press_queued {
            self.end_hands_free();
        }
        self.end_ask_for_this_turn();
        if reason == "ui-hotkey-release" || reason == "ui-hotkey-discard" {
            self.reset_per_turn_operators();
        }
        let press_queued = std::mem::take(&mut self.inner().hotkey_press_queued);
        if press_queued {
            // A press arrived while this turn was being delivered:
            // start its turn now (cold start, like a press with no
            // warm session) instead of re-warming an idle one.
            self.inner().restart_warm_session_after_stop = false;
            self.start_hotkey_session("queued-press");
            if std::mem::take(&mut self.inner().queued_press_asks) {
                self.ask_for_this_turn();
            }
            let toggles = std::mem::take(&mut self.inner().queued_toggles);
            toggles.into_iter().for_each(|key| self.toggle_operator(key));
            return;
        }
        self.finish_turn_overlay();
        if self.take_restart_warm_session_after_stop() {
            self.start_hotkey_warm_session();
        }
    }

    fn reset_stopped_session_state(&self, reason: &str) {
        let ended = {
            let mut inner = self.inner();
            inner.session_owner = None;
            inner.hotkey_session_control = None;
            inner.session_focused_input_application = None;
            inner.runtime.take()
        };
        drop(ended);
        self.set_hotkey_pressed(false);
        self.end_hands_free();
        self.end_ask_for_this_turn();
        self.publish(|state| {
            state.session_state = "idle".to_string();
            state.capture_state = "idle".to_string();
            state.audio_status = "idle".to_string();
            state.is_running = false;
        });
        self.clear_warm_session_recycle_timer();
        self.with_overlay(|overlay| overlay.hide_now());
        self.append_event(&format!("session.state: idle ({reason})"));
    }

    pub(super) fn reconcile_hotkey_warm_session(&self, restart_existing_hotkey_session: bool) {
        if !self.read(|state| state.settings.hotkey_enabled) {
            self.clear_warm_session_rewarm_timer();
            self.stop_hotkey_warm_session(false);
            return;
        }
        let owner = self.session_owner();
        if self.has_runtime() || owner.is_some() {
            if owner == Some(UntypeUISessionOwner::Hotkey) && restart_existing_hotkey_session {
                self.stop_hotkey_warm_session(true);
            }
            return;
        }
        self.start_hotkey_warm_session();
    }

    fn start_hotkey_warm_session(&self) {
        if !self.read(|state| state.settings.hotkey_enabled) || self.has_runtime() || self.session_owner().is_some() {
            return;
        }
        let control = Arc::new(HotkeySessionControl::new());
        control.close();
        self.inner().hotkey_session_control = Some(control.clone());
        self.set_capture_state("warm");
        self.append_event("diagnostic.info: [untype] push-to-talk warmed");
        self.start_session(UntypeUISessionOwner::Hotkey, Some(control));
    }

    pub(super) fn stop_hotkey_warm_session(&self, restart_after_stop: bool) {
        self.inner().hotkey_press_queued = false;
        self.inner().queued_press_asks = false;
        self.inner().queued_toggles.clear();
        self.set_hotkey_pressed(false);
        self.close_audio_gate();
        self.clear_warm_session_recycle_timer();
        let owner = {
            let mut inner = self.inner();
            inner.restart_warm_session_after_stop = restart_after_stop;
            inner.session_owner
        };
        if owner != Some(UntypeUISessionOwner::Hotkey) {
            if !restart_after_stop {
                self.inner().hotkey_session_control = None;
            }
            return;
        }
        self.stop_session(if restart_after_stop { "ui-hotkey-warm-restart" } else { "ui-hotkey-warm-stop" }, false, None);
    }

    /// `Task.detached { sleep; guard !cancelled; dispatchToUI { … } }`.
    fn after(&self, seconds: f64, work: impl FnOnce(&UntypeUIModel) + Send + 'static) -> Cancellation {
        let cancellation = Cancellation::default();
        let cancelled = cancellation.clone();
        let (main, model_box) = (self.main.clone(), self.model_box());
        let sleep = self.system.sleep(seconds);
        self.main.detached(async move {
            sleep.await;
            // A cancelled timer must not fire. As in Swift, one cancelled
            // after its block was sent to the main thread still does.
            if !cancelled.is_cancelled() {
                dispatch_to(&main, &model_box, work);
            }
        });
        cancellation
    }

    /// `Timer.scheduledTimer(withTimeInterval:repeats: true)`.
    pub(super) fn repeating_timer(
        &self,
        interval: f64,
        work: impl Fn(&UntypeUIModel) + Send + Sync + 'static,
    ) -> Cancellation {
        let cancellation = Cancellation::default();
        let (cancelled, work) = (cancellation.clone(), Arc::new(work));
        let (main, model_box, system) = (self.main.clone(), self.model_box(), self.system.clone());
        self.main.detached(async move {
            loop {
                system.sleep(interval).await;
                if cancelled.is_cancelled() {
                    return;
                }
                let (cancelled, work) = (cancelled.clone(), work.clone());
                dispatch_to(&main, &model_box, move |model| {
                    // An invalidated timer does not fire.
                    if !cancelled.is_cancelled() {
                        work(model);
                    }
                });
            }
        });
        cancellation
    }

    fn schedule_warm_session_recycle(&self) {
        self.clear_warm_session_recycle_timer();
        let wanted = {
            let inner = self.inner();
            inner.published.settings.hotkey_enabled
                && inner.session_owner == Some(UntypeUISessionOwner::Hotkey)
                && inner.runtime.is_some()
                && !inner.published.hotkey_pressed
                && inner.hotkey_session_control.is_some()
        };
        if !wanted {
            return;
        }
        let timer = self.after(WARM_SESSION_RECYCLE_SECONDS, |model| model.recycle_warm_session());
        self.inner().warm_session_recycle_task = Some(timer);
    }

    pub(super) fn clear_warm_session_recycle_timer(&self) {
        let timer = self.inner().warm_session_recycle_task.take();
        if let Some(timer) = timer {
            timer.cancel();
        }
    }

    pub(super) fn recycle_warm_session(&self) {
        {
            let mut inner = self.inner();
            if inner.warm_session_recycle_in_flight
                || !inner.published.settings.hotkey_enabled
                || inner.session_owner != Some(UntypeUISessionOwner::Hotkey)
                || inner.runtime.is_none()
                || inner.published.hotkey_pressed
                || inner.published.capture_state != "warm"
            {
                return;
            }
            inner.warm_session_recycle_in_flight = true;
            inner.warm_session_rewarm_attempts = 0;
        }
        self.append_event("diagnostic.info: [untype] recycling warm push-to-talk session");
        self.stop_hotkey_warm_session(true);
        self.inner().warm_session_recycle_in_flight = false;
    }

    /// The hotkey runtime ended on its own (e.g. Soniox closed the idle warm
    /// socket). Drop it, so the next press never records into a dead session,
    /// and warm a new one.
    fn hotkey_session_ended_unexpectedly(&self, reason: &str) {
        let runtime = {
            let inner = self.inner();
            inner.runtime.clone().filter(|_| inner.session_owner == Some(UntypeUISessionOwner::Hotkey))
        };
        let Some(runtime) = runtime else {
            return;
        };
        let failure = runtime.recorded_failure();
        drop(runtime);
        let was_recording = self.is_hotkey_pressed();
        self.append_event(&format!(
            "diagnostic.warning: [untype] push-to-talk session ended unexpectedly ({})",
            failure.as_ref().map_or_else(|| reason.to_string(), |failure| ui_diagnostic_line(failure))
        ));
        let now = self.system.now();
        {
            let mut inner = self.inner();
            let lived = inner.warm_session_listening_since.map_or(0.0, |since| seconds_since(now, since));
            inner.warm_session_rewarm_attempts =
                WarmSessionRecovery::attempts_after_unexpected_stop(inner.warm_session_rewarm_attempts, lived);
            inner.restart_warm_session_after_stop = false;
        }
        self.reset_stopped_session_state("runtime-ended");
        if let Some(failure) = failure.filter(|failure| !WarmSessionRecovery::should_rewarm(Some(failure))) {
            // Billing, auth and configuration failures repeat on every
            // re-warm; stop here and tell the user what to fix.
            self.append_event(
                "diagnostic.warning: [untype] push-to-talk not re-warmed: fix the provider account or configuration, then press the hotkey again",
            );
            if let Some(alert) = ProviderAccountAlert::make_for_error(&failure) {
                self.alert_user(&alert);
            }
            return;
        }
        if was_recording {
            self.publish(|state| {
                state.timeline.commit_error(
                    "The speech provider closed the session during this turn; nothing was submitted. Press again.",
                );
            });
        }
        self.schedule_warm_session_rewarm();
    }

    /// A hotkey session failed to start. Retry with backoff, except for
    /// configuration and authentication errors, which need the user.
    fn hotkey_session_start_failed(&self, error: &anyhow::Error) {
        if !WarmSessionRecovery::should_retry_startup(error) {
            self.append_event(
                "diagnostic.warning: [untype] push-to-talk not re-warmed: fix the configuration, then toggle the hotkey",
            );
            if let Some(alert) = ProviderAccountAlert::make_for_error(error) {
                self.alert_user(&alert);
            }
            return;
        }
        self.inner().warm_session_rewarm_attempts += 1;
        self.schedule_warm_session_rewarm();
    }

    /// Tells the user about a provider problem they must fix, also with the
    /// untype window closed: a History row and a notice on the overlay
    /// every time (the answer to the press), and a macOS notification at most
    /// once per `AlertThrottle.interval` for the same problem.
    fn alert_user(&self, alert: &ProviderAccountAlert) {
        self.publish(|state| state.timeline.commit_error(&alert.body));
        self.show_alert_notice(alert);
        self.notify_user(alert);
    }

    fn show_alert_notice(&self, alert: &ProviderAccountAlert) {
        self.show_notice(UntypeUINotice::new(&alert.short).with_detail(alert.detail.clone()).with_seconds(6.0));
    }

    /// The macOS notification of an alert, at most once per
    /// `AlertThrottle.interval` for the same problem.
    fn notify_user(&self, alert: &ProviderAccountAlert) {
        if alert.notifies {
            self.notify_throttled(alert);
        }
    }

    /// Lines 2772–2776 and 3383–3386.
    pub(super) fn notify_throttled(&self, alert: &ProviderAccountAlert) {
        let now = self.system.now();
        if !self.inner().provider_alert_throttle.should_show_at(&alert.key, now) {
            return;
        }
        self.system.notify(&alert.title, &alert.body, &alert.key);
        self.append_event(&format!("diagnostic.info: [untype] user alerted: {}", alert.key));
    }

    /// A language model step of the turn did not run (plan-085): a History
    /// row now, a notification when the user has to fix something, and the
    /// overlay notice when the turn ends (shown now, the end of the turn
    /// would hide it at once).
    pub(super) fn handle_llm_failure(&self, failure: &LLMOperatorFailure) {
        let setup_problem = if failure.cause == LLMFailureCause::NotConfigured {
            let slot = failure.llm.as_ref().map_or(LLMSlot::Primary, |llm| llm.slot);
            self.inner().llm_setup_problems.iter().find(|problem| problem.slot == slot).cloned()
        } else {
            None
        };
        let alert = ProviderAccountAlert::make_for_operator_failure(failure, setup_problem.as_ref());
        self.append_event(&format!(
            "diagnostic.info: [untype] language model step not run: {} ({})",
            failure.cause.tag(),
            failure
                .llm
                .as_ref()
                .map_or_else(|| "no model".to_string(), |llm| format!("{}/{}", llm.provider.as_str(), llm.model))
        ));
        self.publish(|state| state.timeline.commit_error(&alert.body));
        self.inner().pending_turn_notice = Some(alert.clone());
        self.notify_user(&alert);
    }

    /// The end of a turn: the notice of a language model step that did not
    /// run, or the usual fade.
    pub(super) fn finish_turn_overlay(&self) {
        let alert = self.inner().pending_turn_notice.take();
        match alert {
            Some(alert) => self.show_alert_notice(&alert),
            None => self.with_overlay(|overlay| overlay.hide_after_delay()),
        }
    }

    /// The language models left out of the session because they are not
    /// set up correctly. Told when that changes (a new problem), not at
    /// every warm restart; each turn that needs one tells it again.
    pub(super) fn llm_setup_changed(&self, problems: Vec<LLMSetupProblem>) {
        let known = std::mem::replace(&mut self.inner().llm_setup_problems, problems.clone());
        for problem in problems.iter().filter(|problem| !known.contains(problem)) {
            self.append_event(&format!(
                "diagnostic.warning: [untype] {} is not set up correctly; the {} is left out of the session: {}",
                problem.provider,
                problem.slot.label(),
                problem.reason
            ));
            self.alert_user(&ProviderAccountAlert::make_for_setup_problem(problem));
        }
    }

    fn schedule_warm_session_rewarm(&self) {
        self.clear_warm_session_rewarm_timer();
        if !self.read(|state| state.settings.hotkey_enabled) {
            return;
        }
        let seconds = WarmSessionRecovery::delay_seconds(self.inner().warm_session_rewarm_attempts);
        self.append_event(&format!("diagnostic.info: [untype] re-warming push-to-talk in {seconds} s"));
        let timer = self.after(seconds as f64, |model| {
            if !model.read(|state| state.settings.hotkey_enabled)
                || model.has_runtime()
                || model.session_owner().is_some()
            {
                return;
            }
            model.inner().warm_session_rewarm_task = None;
            model.start_hotkey_warm_session();
        });
        self.inner().warm_session_rewarm_task = Some(timer);
    }

    pub(super) fn clear_warm_session_rewarm_timer(&self) {
        let timer = self.inner().warm_session_rewarm_task.take();
        if let Some(timer) = timer {
            timer.cancel();
        }
    }

    pub(super) fn apply_runtime_operator_changes(&self, previous: &UntypeUISettings, next: &UntypeUISettings) {
        let runtime = self.inner().runtime.clone();
        let Some(runtime) = runtime else {
            return;
        };
        for key in OperatorKey::ALL_CASES {
            if previous.value_of(key) == next.value_of(key) {
                continue;
            }
            let runtime = runtime.clone();
            let to_ui = ToUI { main: self.main.clone(), model_box: self.model_box() };
            self.main.detached(async move {
                if let Err(error) = runtime.toggle_operator(key).await {
                    to_ui.event(format!("diagnostic.warning: {error}"));
                }
            });
        }
    }

    fn handle_transcript(&self, event: UITranscriptEvent) {
        let live_typer = self.inner().live_typer.clone();
        let is_teaching = self.read(|state| state.dictionary_teaching.is_some());
        match event {
            UITranscriptEvent::Partial(text) => {
                // With a judge `text` is what may be delivered; what was
                // heard since then is shown too.
                let shown = Some(self.inner().voice_preview.clone()).filter(|preview| !preview.is_empty());
                let shown = shown.unwrap_or_else(|| text.clone());
                self.publish(|state| {
                    state.latest_transcript = shown.clone();
                    state.timeline.update_partial(&shown);
                });
                self.append_event(&format!("transcript.partial: {text}"));
                if let Some(live_typer) = live_typer {
                    live_typer.partial(&text);
                }
                if is_teaching {
                    self.inner().teach_transcript.update_partial(&text);
                }
            }
            UITranscriptEvent::Final(text) => {
                self.publish(|state| {
                    state.latest_transcript = text.clone();
                    state.timeline.commit_final(&text);
                });
                self.append_event(&format!("transcript.final: {text}"));
                if let Some(live_typer) = live_typer {
                    live_typer.final_text(&text);
                }
                if is_teaching {
                    self.inner().teach_transcript.commit_final(&text);
                }
            }
            UITranscriptEvent::TurnBoundary => {
                self.publish(|state| state.timeline.seal_current_turn());
                self.append_event("transcript.turn_boundary");
            }
            UITranscriptEvent::Processed(text) => {
                self.publish(|state| {
                    let status = processed_transcript_status(&state.settings);
                    state.latest_transcript = text.clone();
                    state.timeline.commit_processed_with(&text, status, None);
                });
                self.append_event(&format!("transcript.processed: {text}"));
            }
        }
    }

    fn handle_session_event(&self, event: TranscriptionSessionEvent, owner: UntypeUISessionOwner) {
        match event {
            TranscriptionSessionEvent::StateChanged(state, reason) => {
                self.set_session_state(state.as_str());
                if state == TranscriptionSessionState::Listening {
                    let pressed = self.is_hotkey_pressed();
                    self.set_capture_state(match (owner, pressed) {
                        (UntypeUISessionOwner::Hotkey, true) => "recording",
                        (UntypeUISessionOwner::Hotkey, false) => "warm",
                        (UntypeUISessionOwner::Manual, _) => "listening",
                    });
                    if owner == UntypeUISessionOwner::Hotkey {
                        self.inner().warm_session_listening_since = Some(self.system.now());
                        if !pressed {
                            self.schedule_warm_session_recycle();
                        }
                    }
                }
                if state == TranscriptionSessionState::Stopped {
                    self.set_capture_state("idle");
                }
                self.append_event(&format!(
                    "session.state: {}{}",
                    state.as_str(),
                    reason.as_ref().map(|reason| format!(" ({reason})")).unwrap_or_default()
                ));
                if state == TranscriptionSessionState::Stopped
                    && owner == UntypeUISessionOwner::Hotkey
                    && WarmSessionRecovery::is_runtime_initiated_stop(reason.as_deref())
                {
                    self.hotkey_session_ended_unexpectedly(reason.as_deref().unwrap_or("unknown"));
                }
            }
            TranscriptionSessionEvent::Ready { message } => self.append_event(&format!("ready: {message}")),
            TranscriptionSessionEvent::Diagnostic { message, warning } => {
                self.append_event(&format!(
                    "{}: {message}",
                    if warning { "diagnostic.warning" } else { "diagnostic.info" }
                ));
                if warning && should_surface_diagnostic_in_timeline(&message) {
                    self.publish(|state| state.timeline.commit_error(&message));
                }
            }
            TranscriptionSessionEvent::LlmFailure(failure) => self.handle_llm_failure(&failure),
            TranscriptionSessionEvent::AudioActivity(snapshot) => {
                let label = UntypeUIAudioStatusFormatter::label(&snapshot);
                self.publish(|state| state.audio_status = label.clone());
                self.append_audio_activity_event(&snapshot, &label);
            }
        }
    }

    fn append_audio_activity_event(&self, snapshot: &AudioActivitySnapshot, label: &str) {
        let category = audio_activity_category(snapshot);
        let now = self.system.now();
        {
            let mut inner = self.inner();
            let due = inner.last_audio_event_category != Some(category)
                || inner.last_audio_event_logged_at.is_none_or(|last| seconds_since(now, last) >= AUDIO_EVENT_INTERVAL);
            if !due {
                return;
            }
            inner.last_audio_event_category = Some(category);
            inner.last_audio_event_logged_at = Some(now);
        }
        let route =
            if snapshot.muted_by_gate { "provider receives silence" } else { "provider receives microphone audio" };
        self.append_event(&format!("audio.input: {label}; mic bytes {}; {route}", snapshot.byte_count));
    }
}

/// The body of the detached task of `startSession` up to the end of
/// `runtime.start()` (lines 2408–2519).
async fn run_session(
    system: &dyn UntypeUISystem,
    settings: &UntypeUISettings,
    options: UIRuntimeOptions,
    task: &SessionTask,
    generation: u64,
    to_ui: &ToUI,
) -> Result<(), SessionStartError> {
    to_ui.event("diagnostic.info: [untype] preparing UI session arguments");
    to_ui.event("diagnostic.info: [untype] resolving UI session configuration");
    // A language model that is not set up correctly is left
    // out, so dictation still starts (plan-085).
    let (config, llm_problems) = LLMSetup::session_config(settings, &resolve_config)?;
    task.check()?;
    to_ui.send(move |model| model.llm_setup_changed(llm_problems));
    for warning in &config.warnings {
        to_ui.event(format!("diagnostic.warning: {warning}"));
    }
    task.check()?;
    to_ui.event("diagnostic.info: [untype] creating UI runtime");
    let runtime = system.make_for_ui(&config, options)?;
    task.starts(&runtime);
    task.check()?;
    let made = runtime.clone();
    to_ui.send_current(generation, move |model| {
        let previous = model.inner().runtime.replace(made);
        drop(previous);
        model.append_event("diagnostic.info: [untype] starting UI runtime");
    });
    runtime.start().await.map_err(SessionStartError::Failed)?;
    if task.is_cancelled() {
        runtime.stop("ui-start-cancelled", false).await;
    }
    Ok(())
}

fn processed_transcript_status(settings: &UntypeUISettings) -> &'static str {
    if settings.ask {
        return if settings.translate { "answered + translated" } else { "answered" };
    }
    match (settings.refine, settings.translate) {
        (true, true) => "refined + translated",
        (true, false) => "refined",
        (false, true) => "translated",
        (false, false) => "processed",
    }
}

/// Warnings that get a History row as they are. A language model step
/// that did not run (refine, translate, Ask) gets its row from
/// `handle_llm_failure`, in plain words, instead of the raw warning.
fn should_surface_diagnostic_in_timeline(message: &str) -> bool {
    let normalized = swift_compat::lowercased(message);
    [
        "push-to-talk release",
        "failed to submit pending utterance",
        "clipboard operator failed",
        "input operator failed",
    ]
    .iter()
    .any(|part| swift_compat::contains(&normalized, part))
}

fn audio_activity_category(snapshot: &AudioActivitySnapshot) -> &'static str {
    if snapshot.muted_by_gate {
        "muted"
    } else if snapshot.peak <= 0.01 {
        "silent"
    } else {
        "active"
    }
}
