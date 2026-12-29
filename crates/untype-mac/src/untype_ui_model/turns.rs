//! Push-to-talk and hands-free turns, the manual session, the operators
//! (Swift lines 1707–1859, 2148–2255).

use std::sync::Arc;

use untype_core::hotkey_tap_or_hold::{HotkeyTapOrHold, HotkeyTurnFinish};
use untype_core::protocol_state_machine::OperatorKey;
use untype_core::transcription_session_types::TranscriptionSessionState;

use super::collaborators::{UntypeUINotice, UntypeUIReturnEscapeKeys};
use super::{UntypeUIModel, dispatch_to};
use crate::hands_free_punctuation::HandsFreePreferences;
use crate::hotkey_session_control::{HotkeySessionControl, UntypeUISessionOwner};
use crate::release_latency_logger::ReleaseLatencyReleaseMarker;
use crate::turn_shortcuts::TurnShortcut;
use crate::untype_hotkey_descriptor::UntypeHotkeyDescriptor;
use crate::untype_return_escape_key_tap::CaughtShortcut;
use crate::untype_ui_settings::{UntypeUISettings, UntypeUISettingsPatch};

impl UntypeUIModel {
    pub fn start_manual_session(&self) {
        self.stop_hotkey_warm_session(false);
        if !self.has_runtime() && self.session_owner().is_none() {
            self.capture_focused_input_target("manual-session");
            self.start_session(UntypeUISessionOwner::Manual, None);
        }
    }

    pub fn stop_manual_session(&self) {
        self.stop_primary_session();
    }

    pub fn stop_primary_session(&self) {
        self.inner().restart_warm_session_after_stop = false;
        if self.session_owner() == Some(UntypeUISessionOwner::Hotkey) {
            self.stop_hotkey_warm_session(false);
        } else {
            self.stop_session("ui-manual-stop", false, None);
        }
    }

    pub fn primary_session_button_title(&self) -> &'static str {
        self.read(|state| {
            if !state.is_running {
                return "Start Listening";
            }
            match state.capture_state.as_str() {
                "recording" => "Stop Recording",
                "warm" => "Stop Warm Session",
                _ => "Stop Listening",
            }
        })
    }

    /// Hotkey pressed: recording starts at once. In a hands-free turn the
    /// press finishes it instead (the text is typed only).
    pub fn handle_hotkey_press(&self, source: &str) {
        self.cancel_push_to_act_panel();
        if self.is_hands_free() {
            self.finish_hands_free_turn(HotkeyTurnFinish::TypeOnly, source);
            return;
        }
        self.inner().hotkey_pressed_at = Some(self.system.uptime());
        self.start_hotkey_session(source);
    }

    /// The push-to-ask hotkey pressed (not in the Swift app): push-to-talk with Ask switched on, as if the
    /// user had pressed A right after it, for this turn alone. The rest of the turn (its release, a tap,
    /// Enter, Esc) is push-to-talk's own; in a hands-free turn the press ends it.
    pub fn handle_ask_hotkey_press(&self, source: &str) {
        let ends_a_turn = self.is_hands_free();
        self.handle_hotkey_press(source);
        if ends_a_turn {
            return;
        }
        let (queued, pressed) = {
            let inner = self.inner();
            (inner.hotkey_press_queued, inner.published.hotkey_pressed)
        };
        if queued {
            // The turn before is still being delivered, with its own operators.
            self.inner().queued_press_asks = true;
        } else if pressed {
            self.ask_for_this_turn();
        }
    }

    /// A shortcut after a tap of the hotkey (`turn_shortcuts`; not in the Swift app). An operator is switched as by its
    /// letter while the hotkey is held, or by a click on its chip: on, or off again; how long that stays is its setting
    /// (Settings → Operators). The turn goes on.
    pub(super) fn handle_turn_shortcut(&self, shortcut: TurnShortcut) {
        if !self.is_hands_free() {
            return;
        }
        let key = match shortcut {
            TurnShortcut::Operator(key) => key,
            TurnShortcut::Settings => return self.open_settings_from_turn(),
        };
        let queued = {
            let mut inner = self.inner();
            if inner.hotkey_press_queued {
                // The turn before is still being delivered, with its own operators.
                match inner.queued_toggles.iter().position(|queued| *queued == key) {
                    Some(at) => _ = inner.queued_toggles.remove(at),
                    None => inner.queued_toggles.push(key),
                }
            }
            inner.hotkey_press_queued
        };
        if !queued {
            self.toggle_operator(key);
        }
        self.append_event(&format!(
            "diagnostic.info: [untype] {} switched by its shortcut after the hotkey{}",
            shortcut.title(),
            if queued { " (when the turn before is delivered)" } else { "" }
        ));
    }

    /// A turn in which nothing was said yet was only the way to the settings and is discarded; one with words goes
    /// on, and its text still goes to the app it was begun in.
    fn open_settings_from_turn(&self) {
        if self.read(|state| state.latest_transcript.is_empty()) {
            self.finish_hands_free_turn(HotkeyTurnFinish::Discard, "settings shortcut");
        }
        self.show_settings_window(None);
    }

    pub(super) fn ask_for_this_turn(&self) {
        if self.read(|state| state.settings.ask) {
            return;
        }
        self.inner().ask_for_this_turn = true;
        self.toggle_operator(OperatorKey::Ask);
        self.append_event("diagnostic.info: [untype] push-to-ask: Ask is on for this turn");
    }

    /// Ask goes back off when the turn it was switched on for is over, however it ended.
    pub(super) fn end_ask_for_this_turn(&self) {
        let was_on = std::mem::take(&mut self.inner().ask_for_this_turn);
        if was_on && self.read(|state| state.settings.ask) {
            self.update(UntypeUISettings::operator_patch(OperatorKey::Ask, false));
        }
    }

    /// Hotkey released. After a hold the turn is submitted (push-to-talk);
    /// after a tap it keeps recording hands-free.
    pub fn handle_hotkey_release(&self, source: &str) {
        if self.is_hands_free() {
            return;
        }
        let pressed_at = self.inner().hotkey_pressed_at.take();
        if self.is_hotkey_pressed()
            && let Some(pressed_at) = pressed_at
            && HotkeyTapOrHold::is_tap(self.system.uptime() - pressed_at)
        {
            self.begin_hands_free_turn(source);
            return;
        }
        self.stop_hotkey_session(source);
    }

    fn is_hands_free(&self) -> bool {
        self.read(|state| state.hotkey_hands_free)
    }

    /// Swift `lazy var handsFreeKeys`.
    fn hands_free_keys(&self) -> Arc<dyn UntypeUIReturnEscapeKeys> {
        let made = self.inner().hands_free_keys.clone();
        if let Some(keys) = made {
            return keys;
        }
        let (main, model_box) = (self.main.clone(), self.model_box());
        let keys = self.system.make_hands_free_keys(Arc::new(move |confirm| {
            dispatch_to(&main, &model_box, move |model| {
                if confirm {
                    model.finish_hands_free_turn(HotkeyTurnFinish::TypeAndSend, "enter");
                } else {
                    model.finish_hands_free_turn(HotkeyTurnFinish::Discard, "esc");
                }
            });
        }));
        self.inner().hands_free_keys = Some(keys.clone());
        keys
    }

    /// The shortcuts of the operators that are offered, and of the settings.
    fn caught_turn_shortcuts(&self) -> Vec<CaughtShortcut> {
        let settings = self.settings();
        let is_offered = |shortcut: &TurnShortcut| match shortcut {
            TurnShortcut::Operator(key) => settings.is_available(*key),
            TurnShortcut::Settings => true,
        };
        TurnShortcut::ALL
            .into_iter()
            .filter(is_offered)
            .filter_map(|shortcut| {
                // An empty one is switched off.
                let keys = UntypeHotkeyDescriptor::new(&settings.turn_shortcut(shortcut)).ok()?;
                let (main, model_box) = (self.main.clone(), self.model_box());
                let pressed: Arc<dyn Fn() + Send + Sync> =
                    Arc::new(move || dispatch_to(&main, &model_box, move |model| model.handle_turn_shortcut(shortcut)));
                Some((keys, pressed))
            })
            .collect()
    }

    /// A tap: the turn goes on recording; Enter, Esc and the hotkey end it.
    fn begin_hands_free_turn(&self, source: &str) {
        self.publish(|state| state.hotkey_hands_free = true);
        let live_typer = self.inner().live_typer.clone();
        let (hotkey, hands_free) = self.read(|state| (state.settings.hotkey.clone(), state.settings.hands_free));
        let keys = self.hands_free_keys();
        keys.set_shortcuts(self.caught_turn_shortcuts());
        if live_typer.is_some() {
            // The user's own keys tell what stands before the cursor where
            // the field does not (a full stop typed by hand), and whether
            // the cursor was moved during the turn. The hotkey that ends
            // the turn is not one of them.
            keys.set_ignored_shortcut_key(
                UntypeHotkeyDescriptor::new(&hotkey)
                    .ok()
                    .and_then(|descriptor| descriptor.key_code)
                    .map(i64::from),
            );
            let (main, model_box) = (self.main.clone(), self.model_box());
            keys.set_on_user_keystroke(Some(Arc::new(move |keystroke| {
                dispatch_to(&main, &model_box, move |model| {
                    if !model.is_hands_free() {
                        return;
                    }
                    let live_typer = model.inner().live_typer.clone();
                    if let Some(live_typer) = live_typer {
                        live_typer.user_keystroke(&keystroke);
                    }
                });
            })));
        }
        let keys_caught = keys.start();
        self.with_overlay(|overlay| {
            overlay.set_hands_free_hint(Some(if keys_caught {
                "Enter send · tap again type · Esc cancel"
            } else {
                "Tap again to finish"
            }));
        });
        self.append_event(&format!(
            "diagnostic.info: [untype] push-to-talk tapped: recording hands-free until Enter (type and send), {hotkey} (type only) or Esc (discard) ({source})"
        ));
        if !keys_caught {
            self.append_event(&format!(
                "diagnostic.warning: [untype] Enter and Esc cannot be caught (macOS did not allow the key tap); press {hotkey} to finish the turn"
            ));
        }
        if let Some(live_typer) = live_typer.filter(|_| hands_free.leaves_punctuation_to_user()) {
            let pause = hands_free.adds_period_after_pause().then_some(HandsFreePreferences::PAUSE_PERIOD_SECONDS);
            // PORT-NOTE: Swift appends the event at once. The Rust typer
            // calls this observer with its own lock held; appending does not
            // call the typer, so that is safe here too.
            let model_box = self.model_box();
            live_typer.set_on_caret_context(Some(Arc::new(move |answer| {
                if let Some(model) = model_box.model() {
                    model.append_event(&format!("diagnostic.info: [untype] hands-free: {answer}"));
                }
            })));
            live_typer.leave_punctuation_to_user(pause);
            self.append_event(&format!(
                "diagnostic.info: [untype] hands-free: you end the sentences (no full stop at a pause{}, a capital only after one)",
                if pause.is_none() {
                    String::new()
                } else {
                    format!(" shorter than {} s", HandsFreePreferences::PAUSE_PERIOD_SECONDS as i64)
                }
            ));
        }
    }

    /// Ends a hands-free turn the way the user chose.
    pub fn finish_hands_free_turn(&self, finish: HotkeyTurnFinish, source: &str) {
        if !self.is_hands_free() {
            return;
        }
        self.end_hands_free();
        self.append_event(&format!(
            "diagnostic.info: [untype] hands-free turn finished: {} ({source})",
            finish.as_str()
        ));
        match finish {
            HotkeyTurnFinish::TypeOnly => self.stop_hotkey_session(source),
            HotkeyTurnFinish::TypeAndSend => {
                let focused_input = self.read(|state| state.settings.focused_input);
                self.inner().send_after_delivery = focused_input;
                self.stop_hotkey_session(source);
            }
            HotkeyTurnFinish::Discard => self.discard_hotkey_session(source),
        }
    }

    pub(super) fn end_hands_free(&self) {
        if !self.is_hands_free() {
            return;
        }
        self.publish(|state| state.hotkey_hands_free = false);
        let keys = self.hands_free_keys();
        keys.set_on_user_keystroke(None);
        keys.set_shortcuts(Vec::new());
        keys.stop();
        self.with_overlay(|overlay| overlay.set_hands_free_hint(None));
    }

    /// Esc in a hands-free turn: nothing is submitted, and the text typed
    /// live into the field is removed.
    pub(super) fn discard_hotkey_session(&self, source: &str) {
        if self.unqueue_press() {
            self.append_event(&format!(
                "diagnostic.info: [untype] push-to-talk discarded before it started ({source})"
            ));
            return;
        }
        if !self.is_hotkey_pressed() {
            return;
        }
        self.set_hotkey_pressed(false);
        self.set_capture_state("finalizing");
        self.close_audio_gate();
        let typer = self.inner().live_typer.take();
        if let Some(typer) = typer {
            typer.hold();
            self.main.task(async move {
                typer.reconcile("").await;
            });
        }
        self.append_event(&format!("diagnostic.info: [untype] push-to-talk discarded ({source})"));
        self.restart_warm_session_after_stop_if_enabled();
        self.stop_session("ui-hotkey-discard", false, None);
        self.show_notice(UntypeUINotice::new("Discarded").with_seconds(1.0));
    }

    /// A press that waited for the previous turn is over before it began.
    fn unqueue_press(&self) -> bool {
        if !std::mem::take(&mut self.inner().hotkey_press_queued) {
            return false;
        }
        self.inner().queued_press_asks = false;
        self.inner().queued_toggles.clear();
        self.set_hotkey_pressed(false);
        true
    }

    /// `hotkeySessionControl?.close()`.
    pub(super) fn close_audio_gate(&self) {
        let control = self.inner().hotkey_session_control.clone();
        if let Some(control) = control {
            control.close();
        }
    }

    /// `restartWarmSessionAfterStop = settings.hotkeyEnabled`.
    fn restart_warm_session_after_stop_if_enabled(&self) {
        let mut inner = self.inner();
        inner.restart_warm_session_after_stop = inner.published.settings.hotkey_enabled;
    }

    pub fn start_hotkey_session(&self, source: &str) {
        if !self.read(|state| state.settings.hotkey_enabled) {
            self.append_event("diagnostic.warning: [untype] push-to-talk ignored because the hotkey is disabled");
            return;
        }
        if self.session_owner() == Some(UntypeUISessionOwner::Manual) {
            self.append_event("diagnostic.warning: [untype] push-to-talk ignored while a manual session is running");
            return;
        }
        let queue = {
            let mut inner = self.inner();
            let queue = inner.runtime_stop_in_flight && inner.session_owner == Some(UntypeUISessionOwner::Hotkey);
            if queue {
                // The previous turn is still being delivered (or the warm session
                // recycled). Its runtime and live typing must stay untouched, so
                // the new turn starts when that stop completes.
                inner.hotkey_press_queued = true;
            }
            queue
        };
        if queue {
            self.set_hotkey_pressed(true);
            self.clear_warm_session_recycle_timer();
            self.append_event(&format!(
                "diagnostic.info: [untype] push-to-talk queued until the previous turn is delivered ({source})"
            ));
            return;
        }
        self.set_hotkey_pressed(true);
        {
            let mut inner = self.inner();
            inner.send_after_delivery = false;
            inner.pending_turn_notice = None;
        }
        self.set_capture_state("recording");
        self.publish(|state| state.latest_transcript.clear());
        self.publish(|state| state.timeline.clear_partial());
        self.capture_focused_input_target("hotkey-press");
        self.turn_context.begin(self.read(|state| state.settings.selection_role_value()));
        {
            let mut inner = self.inner();
            inner.selection_copy_task = None;
            inner.sentence_anchor = None;
            inner.turn_field_anchor = None;
            inner.replaces_edited_field_text = false;
            inner.turn_text_is_processed = false;
        }
        self.start_live_typing();
        self.capture_selected_text();
        self.capture_window_screenshot();
        self.capture_window_text();
        self.clear_warm_session_recycle_timer();
        let existing = self.inner().hotkey_session_control.clone();
        let control = existing.unwrap_or_else(|| Arc::new(HotkeySessionControl::new()));
        control.waveform.configure(self.read(|state| state.settings.sample_rate));
        control.open();
        self.inner().hotkey_session_control = Some(control.clone());
        self.with_overlay(|overlay| overlay.show("recording"));
        let found_stopped = {
            let inner = self.inner();
            inner.runtime.is_some()
                && inner.session_owner == Some(UntypeUISessionOwner::Hotkey)
                && inner.published.session_state == TranscriptionSessionState::Stopped.as_str()
        };
        if found_stopped {
            // The runtime ended on its own before its stop event was handled;
            // never record into it.
            self.append_event(
                "diagnostic.warning: [untype] push-to-talk found a stopped session; starting a new one",
            );
            let ended = {
                let mut inner = self.inner();
                inner.session_owner = None;
                inner.runtime.take()
            };
            drop(ended);
        }
        if !self.has_runtime() && self.session_owner().is_none() {
            self.clear_warm_session_rewarm_timer();
            self.start_session(UntypeUISessionOwner::Hotkey, Some(control));
        }
        self.append_event(&format!("diagnostic.info: [untype] push-to-talk started ({source})"));
    }

    pub fn stop_hotkey_session(&self, source: &str) {
        if self.unqueue_press() {
            self.append_event(&format!(
                "diagnostic.warning: [untype] push-to-talk released before the previous turn was delivered; nothing was recorded ({source})"
            ));
            return;
        }
        if !self.is_hotkey_pressed() {
            return;
        }
        let release_marker = ReleaseLatencyReleaseMarker::default();
        self.set_hotkey_pressed(false);
        self.set_capture_state("finalizing");
        self.close_audio_gate();
        self.append_event(&format!("diagnostic.info: [untype] push-to-talk stopped ({source})"));
        self.restart_warm_session_after_stop_if_enabled();
        self.stop_session("ui-hotkey-release", true, Some(release_marker));
        // The processing wave stays until the turn is delivered (the stop
        // completion hides it), however long the model takes.
        self.with_overlay(|overlay| overlay.show("finalizing"));
    }

    pub fn toggle_operator(&self, key: OperatorKey) {
        let Some(value) = self.read(|state| state.settings.is_available(key).then(|| state.settings.value_of(key)))
        else {
            // An experimental operator while they are switched off.
            return;
        };
        self.update(UntypeUISettings::operator_patch(key, !value));
        // Switched on mid-turn: capture the window now.
        let (screenshot, window_text, pressed) =
            self.read(|state| (state.settings.screenshot, state.settings.window_text, state.hotkey_pressed));
        if key == OperatorKey::Screenshot && screenshot && pressed && !self.turn_context.has_screenshot() {
            self.capture_window_screenshot();
        }
        if key == OperatorKey::WindowText && window_text && pressed && !self.turn_context.has_window_text() {
            self.capture_window_text();
        }
    }

    /// Settings → Operators: whether a change lasts one push-to-talk turn.
    pub fn set_operator_per_turn(&self, key: OperatorKey, per_turn: bool) {
        let operators = self.read(|state| state.settings.setting_per_turn(key, per_turn));
        self.update(UntypeUISettingsPatch { per_turn_operators: Some(operators), ..Default::default() });
    }

    /// After a delivered push-to-talk turn, operators set to "this turn only"
    /// switch off again (before the next session is warmed with them).
    pub(super) fn reset_per_turn_operators(&self) {
        let settings = self.settings();
        let Some(patch) = settings.per_turn_reset_patch() else {
            return;
        };
        let names: Vec<&str> = OperatorKey::ALL_CASES
            .into_iter()
            .filter(|key| settings.is_per_turn(*key) && settings.value_of(*key))
            .map(OperatorKey::as_str)
            .collect();
        self.append_event(&format!(
            "diagnostic.info: [untype] per-turn operators switched off: {}",
            names.join(", ")
        ));
        self.update(patch);
    }
}
