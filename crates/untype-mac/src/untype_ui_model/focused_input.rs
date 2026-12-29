//! The app the dictation goes to: what is read there at press time, the
//! live typing, and the delivery (Swift lines 624–1060).

use std::sync::Arc;

use futures_util::FutureExt as _;
use tokio::sync::oneshot;
use untype_core::swift_compat;

use super::system::UntypeUISentenceAnchor;
use super::{RunningApplication, UntypeUIModel, dispatch_to, seconds_since};
use crate::hotkey_session_control::UntypeUISessionOwner;
use crate::keystroke_forwarding_apps::KeystrokeForwardingApps;
use crate::live_focused_input_typer::LiveInputReconciliation;
use crate::selected_text_reader::AccessibilityResult;
use crate::sentence_context::{SentenceAnchorSelection, SentenceDeliveryPlan};
use crate::turn_field_text::{TurnFieldReading, TurnFieldReplacement};
use crate::untype_turn_context::{SelectionRole, WindowScreenshot};

use super::collaborators::UntypeUINotice;

impl UntypeUIModel {
    pub(super) fn install_focused_input_application_tracker(&self) {
        self.remember_focused_input_candidate(self.system.frontmost_application());
        let (main, model_box) = (self.main.clone(), self.model_box());
        self.system.observe_activated_applications(Arc::new(move |application| {
            // Swift `Task { @MainActor [weak self] in … }`.
            dispatch_to(&main, &model_box, move |model| model.remember_focused_input_candidate(Some(application)));
        }));
    }

    fn remember_focused_input_candidate(&self, application: Option<RunningApplication>) {
        // untype itself (its assistant window) is never the app to go back to.
        let Some(application) = application.filter(|application| {
            self.is_external_focused_input_application(Some(application))
                && application.process_identifier() != self.system.own_process_identifier()
        }) else {
            return;
        };
        self.inner().last_external_focused_input_application = Some(application);
    }

    pub(super) fn capture_focused_input_target(&self, reason: &str) {
        if !self.read(|state| state.settings.focused_input) {
            self.inner().session_focused_input_application = None;
            return;
        }
        let frontmost = self.system.frontmost_application();
        self.remember_focused_input_candidate(frontmost.clone());
        let is_external = self.is_external_focused_input_application(frontmost.as_ref());
        let target = {
            let mut inner = self.inner();
            inner.session_focused_input_application =
                if is_external { frontmost } else { inner.last_external_focused_input_application.clone() };
            inner.session_focused_input_application.clone()
        };
        if let Some(name) = target.and_then(|application| application.localized_name()) {
            self.append_event(&format!("diagnostic.info: [untype] focused-input target captured: {name} ({reason})"));
        }
    }

    /// Reads the selection of the app in front before anything is typed
    /// (typing would replace it). Accessibility always (no side effects);
    /// the ⌘C fallback only with the Selection operator on. Live typing is
    /// held meanwhile. Only the length is logged, never the text.
    pub(super) fn capture_selected_text(&self) {
        let frontmost = self.system.frontmost_application();
        if !self.is_external_focused_input_application(frontmost.as_ref()) {
            return;
        }
        match self.system.read_accessibility() {
            AccessibilityResult::Selected(text) => self.apply_captured_selection(Some(&text), "accessibility"),
            AccessibilityResult::NothingSelected => self.capture_sentence_around_caret(frontmost.as_ref()),
            AccessibilityResult::Unsupported => {
                // No readable selection; the control may still report its text
                // and caret.
                self.capture_sentence_around_caret(frontmost.as_ref());
                if !self.read(|state| state.settings.selection) {
                    return;
                }
                let live_typer = self.inner().live_typer.clone();
                if let Some(live_typer) = live_typer {
                    live_typer.hold();
                }
                let (done, finished) = oneshot::channel::<()>();
                let (system, model_box) = (self.system.clone(), self.model_box());
                self.main.task(async move {
                    let text = system.read_by_copying().await;
                    if let Some(model) = model_box.model() {
                        model.apply_captured_selection(text.as_deref(), "copy");
                    }
                    let _ = done.send(());
                });
                self.inner().selection_copy_task = Some(
                    async move {
                        let _ = finished.await;
                    }
                    .boxed()
                    .shared(),
                );
            }
        }
    }

    /// Screenshot operator: captures the front window of the app in front
    /// for this turn and copies it to the clipboard. The turn waits for the
    /// capture before its LLM call; a failure is logged and the turn is not
    /// sent to the LLM.
    pub(super) fn capture_window_screenshot(&self) {
        if !self.read(|state| state.settings.screenshot) {
            return;
        }
        let frontmost = self.system.frontmost_application();
        let Some(app) = frontmost.filter(|app| self.is_external_focused_input_application(Some(app))) else {
            self.append_event("diagnostic.warning: [untype] screenshot: no app window in front to capture");
            return;
        };
        let selection_copy = self.inner().selection_copy_task.clone();
        let (answer, captured) = oneshot::channel::<Option<WindowScreenshot>>();
        let model_box = self.model_box();
        self.main.task(async move {
            let screenshot = match model_box.model() {
                Some(model) => model.capture_screenshot(&app).await,
                None => None,
            };
            // The ⌘C selection read restores the clipboard when it finishes.
            if let Some(selection_copy) = selection_copy {
                selection_copy.await;
            }
            if let (Some(screenshot), Some(model)) = (&screenshot, model_box.model()) {
                model.copy_screenshot_to_clipboard(screenshot);
            }
            let _ = answer.send(screenshot);
        });
        let runtime = self.main.runtime();
        self.turn_context.set_screenshot_capture(runtime.spawn(async move { captured.await.ok().flatten() }));
    }

    /// Window text operator: reads the text of the front window of the app
    /// in front for this turn (off the main thread; the turn waits for it
    /// before its LLM call). A failure is logged and the turn is not sent
    /// to the LLM. Only the length is logged, never the text.
    pub(super) fn capture_window_text(&self) {
        if !self.read(|state| state.settings.window_text) {
            return;
        }
        let frontmost = self.system.frontmost_application();
        let Some(app) = frontmost.filter(|app| self.is_external_focused_input_application(Some(app))) else {
            self.append_event("diagnostic.warning: [untype] window text: no app window in front to read");
            return;
        };
        let pid = app.process_identifier();
        let name = app.localized_name().unwrap_or_else(|| "the active app".to_string());
        let (main, model_box, system) = (self.main.clone(), self.model_box(), self.system.clone());
        self.turn_context.set_window_text_capture(self.main.runtime().spawn_blocking(move || {
            let started = system.now();
            match system.capture_window_text(pid, &name) {
                Ok(captured) => {
                    let milliseconds = (seconds_since(system.now(), started) * 1000.0) as i64;
                    let line = format!(
                        "diagnostic.info: [untype] window text captured ({name}, {} characters{}, {milliseconds} ms)",
                        swift_compat::count(&captured.text),
                        if captured.truncated { ", cut at the limit" } else { "" }
                    );
                    dispatch_to(&main, &model_box, move |model| model.append_event(&line));
                    Some(captured)
                }
                Err(error) => {
                    let line = format!("diagnostic.warning: [untype] window text: {error}");
                    dispatch_to(&main, &model_box, move |model| model.append_event(&line));
                    None
                }
            }
        }));
    }

    /// nil (logged) when the window could not be captured.
    pub(super) async fn capture_screenshot(&self, app: &RunningApplication) -> Option<WindowScreenshot> {
        let name = app.localized_name().unwrap_or_else(|| "the active app".to_string());
        let capture = self.system.capture_window_screenshot(app.process_identifier(), name.clone());
        match self.main.off_main(capture).await {
            Ok(screenshot) => {
                let image = &screenshot.image;
                self.append_event(&format!(
                    "diagnostic.info: [untype] screenshot captured ({name}, {}×{}, {} KB)",
                    image.pixel_width,
                    image.pixel_height,
                    image.data.len() / 1024
                ));
                Some(screenshot)
            }
            Err(error) => {
                self.append_event(&format!("diagnostic.warning: [untype] screenshot: {error}"));
                None
            }
        }
    }

    pub(super) fn copy_screenshot_to_clipboard(&self, screenshot: &WindowScreenshot) {
        match self.system.copy_screenshot_to_clipboard(screenshot) {
            Ok(()) => self.append_event("diagnostic.info: [untype] screenshot copied to the clipboard"),
            Err(error) => self.append_event(&format!("diagnostic.warning: [untype] screenshot: {error}")),
        }
    }

    fn apply_captured_selection(&self, text: Option<&str>, method: &str) {
        self.turn_context.set_selection(text);
        let (selection, role, role_value, focused_input) = self.read(|state| {
            let settings = &state.settings;
            (
                settings.selection,
                settings.selection_role.clone(),
                settings.selection_role_value(),
                settings.focused_input,
            )
        });
        if let Some(text) = text.filter(|_| selection) {
            self.append_event(&format!(
                "diagnostic.info: [untype] selected text captured ({} characters, {method}, {role})",
                swift_compat::count(text)
            ));
            if role_value == SelectionRole::Context && focused_input {
                // Context: the result goes after the selection, not over it.
                self.system.collapse_selection_to_end();
            }
        } else if selection && method == "copy" {
            self.append_event("diagnostic.info: [untype] no selected text found");
        }
        let live_typer = self.inner().live_typer.clone();
        if let Some(live_typer) = live_typer {
            live_typer.resume();
        }
    }

    /// Dictation in the middle of a sentence: remembers the sentence around
    /// the caret, so Refine processes the whole sentence and the result
    /// replaces it. Only lengths are logged, never the text.
    fn capture_sentence_around_caret(&self, app: Option<&RunningApplication>) {
        let Some(app) = app.filter(|_| self.read(|state| state.settings.focused_input)) else {
            return;
        };
        let anchor: Arc<dyn UntypeUISentenceAnchor> = match self.system.capture_sentence(&**app) {
            Ok(anchor) => anchor,
            Err(reason) => {
                self.append_event(&format!(
                    "diagnostic.info: [untype] sentence around the cursor not captured: {reason}"
                ));
                return;
            }
        };
        let span = anchor.span();
        self.inner().sentence_anchor = Some(anchor);
        self.turn_context.set_sentence(Some(span.clone()));
        self.append_event(&format!(
            "diagnostic.info: [untype] sentence around the cursor captured ({} characters before, {} after)",
            swift_compat::count(&span.before),
            swift_compat::count(&span.after)
        ));
    }

    /// Called by focused-input delivery with the final (processed) text.
    /// When that text is a whole sentence (the dictation refined with the
    /// sentence around the caret), selects the sentence in the field so the
    /// insertion replaces it. When the sentence cannot be selected, the
    /// dictation part alone is delivered instead.
    ///
    /// Awaited on the main thread only (see `MainActor::run_async`).
    pub async fn prepare_sentence_delivery(&self, text: &str) -> SentenceDeliveryPlan {
        let replaces_edited = std::mem::take(&mut self.inner().replaces_edited_field_text);
        if replaces_edited {
            // The model processed the turn's text as the user left it in
            // the field: the result replaces it there.
            let anchor = self.inner().turn_field_anchor.clone();
            let Some(anchor) = anchor else {
                return SentenceDeliveryPlan::NotUsed;
            };
            self.flush_live_typer().await;
            let replacement = anchor.replace(text).await;
            self.discard_live_typer();
            return match replacement {
                TurnFieldReplacement::Selected(method) => {
                    self.append_event(&format!(
                        "diagnostic.info: [untype] the edited text in the field is replaced with the processed text (selected with {method})"
                    ));
                    SentenceDeliveryPlan::RegionSelected
                }
                TurnFieldReplacement::Typed => {
                    self.append_event(&format!(
                        "diagnostic.info: [untype] the edited text in the {} was erased and the processed text typed",
                        anchor.name()
                    ));
                    SentenceDeliveryPlan::Typed
                }
                TurnFieldReplacement::Paste(rest) => {
                    self.append_event(&format!(
                        "diagnostic.info: [untype] the edited text in the {} was erased; the processed text has a line break and is pasted",
                        anchor.name()
                    ));
                    SentenceDeliveryPlan::Paste(rest)
                }
                TurnFieldReplacement::Failed(reason) => {
                    self.note_edited_text_left(reason);
                    SentenceDeliveryPlan::Untouched(reason.to_string())
                }
            };
        }
        let Some(dictation) = self.turn_context.take_sentence_delivery() else {
            return SentenceDeliveryPlan::NotUsed;
        };
        let anchor = self.inner().sentence_anchor.take();
        if let Some(anchor) = &anchor {
            // Every live keystroke must have landed in the field first.
            self.flush_live_typer().await;
            let mut length = anchor.value_length();
            for _ in 0..6 {
                self.system.sleep(0.05).await;
                let next = anchor.value_length();
                if next == length {
                    break;
                }
                length = next;
            }
            match anchor.select_region().await {
                SentenceAnchorSelection::Selected(method) => {
                    self.discard_live_typer();
                    self.append_event(&format!(
                        "diagnostic.info: [untype] the sentence around the cursor is replaced with the refined sentence (selected with {method})"
                    ));
                    return SentenceDeliveryPlan::RegionSelected;
                }
                SentenceAnchorSelection::Failed(reason) => {
                    self.append_event(&format!("diagnostic.info: [untype] sentence not selected: {reason}"));
                }
            }
        }
        if let Some(part) = anchor.and_then(|anchor| anchor.span().dictation_only(text)) {
            self.append_event(
                "diagnostic.warning: [untype] the sentence around the cursor could not be selected in the field; only the dictated part is delivered",
            );
            return SentenceDeliveryPlan::DictationOnly(part);
        }
        self.append_event(
            "diagnostic.warning: [untype] the sentence around the cursor could not be selected in the field; the dictation is delivered as spoken",
        );
        SentenceDeliveryPlan::DictationOnly(dictation)
    }

    /// `await liveTyper?.flush()`.
    async fn flush_live_typer(&self) {
        let live_typer = self.inner().live_typer.clone();
        if let Some(live_typer) = live_typer {
            live_typer.flush().await;
        }
    }

    /// `liveTyper?.discard()`.
    fn discard_live_typer(&self) {
        let live_typer = self.inner().live_typer.clone();
        if let Some(live_typer) = live_typer {
            live_typer.discard();
        }
    }

    /// Live typing needs focused-input delivery on and an external app in
    /// front at press time; that app is the only one ever typed into.
    pub(super) fn start_live_typing(&self) {
        self.inner().live_typer = None;
        if !self.read(|state| state.settings.focused_input) {
            return;
        }
        let frontmost = self.system.frontmost_application();
        let Some(frontmost) = frontmost.filter(|app| self.is_external_focused_input_application(Some(app))) else {
            return;
        };
        if KeystrokeForwardingApps::contains(frontmost.bundle_identifier().as_deref()) {
            // A virtual machine or remote desktop drops the text of typed
            // keystrokes; the text is pasted at release instead.
            self.append_event(
                "diagnostic.info: [untype] a virtual machine or remote desktop is in front: the text is pasted at release, not typed live",
            );
            return;
        }
        let live_typer = self.system.make_live_typer(frontmost.process_identifier());
        self.inner().live_typer = Some(live_typer);
        let anchor = self.system.capture_turn_field(&*frontmost);
        let name = anchor.as_ref().map(|anchor| anchor.name());
        self.inner().turn_field_anchor = anchor;
        self.append_event(&format!(
            "diagnostic.info: [untype] the dictated text can{}",
            match name {
                Some(name) => format!(" be read back from the field ({name})"),
                None => "not be read back from the field".to_string(),
            }
        ));
    }

    /// Called before a turn's text is processed: the turn's text as it
    /// stands in the field, when the user changed it or moved the caret
    /// while dictating (plan-071). nil: the field holds what was dictated,
    /// or the field cannot tell. Only lengths are logged, never the text.
    ///
    /// Awaited on the main thread only.
    pub async fn edited_turn_text(&self) -> Option<String> {
        let (owner, live_typer) = {
            let mut inner = self.inner();
            inner.replaces_edited_field_text = false;
            inner.turn_text_is_processed = true;
            (inner.session_owner, inner.live_typer.clone())
        };
        // In another app the live text is not up to date; the delivery
        // brings the app back and writes it the regular way.
        let typer = live_typer.filter(|typer| {
            owner == Some(UntypeUISessionOwner::Hotkey)
                && !typer.typed_text().is_empty()
                && typer.is_target_frontmost()
        })?;
        typer.flush().await;
        let anchor = self.inner().turn_field_anchor.clone();
        if let Some(anchor) = anchor {
            // The last keystrokes may still be on their way into the field:
            // read until it holds what was typed, or stops changing.
            let mut reading = anchor.read(&typer.typed_text(), typer.user_touched_field());
            let mut unchanged = 0;
            for _ in 0..12 {
                if reading == TurnFieldReading::AsTyped || unchanged >= 2 {
                    continue;
                }
                self.system.sleep(0.05).await;
                let next = anchor.read(&typer.typed_text(), typer.user_touched_field());
                unchanged = if next == reading { unchanged + 1 } else { 0 };
                reading = next;
            }
            match reading {
                TurnFieldReading::AsTyped => {
                    typer.field_confirmed_as_typed();
                    return None;
                }
                TurnFieldReading::Edited(text) => {
                    self.inner().replaces_edited_field_text = true;
                    self.append_event(&format!(
                        "diagnostic.info: [untype] the text was edited in the field during the dictation: the field's text is processed ({}, {} characters; {} were dictated)",
                        anchor.name(),
                        swift_compat::count(&text),
                        swift_compat::count(&typer.typed_text())
                    ));
                    return Some(text);
                }
                TurnFieldReading::NotFollowed(reason) => {
                    self.append_event(&format!(
                        "diagnostic.info: [untype] the dictated text was not read back from the field: {reason}"
                    ));
                }
            }
        }
        // A field that cannot be read: what the keys tell.
        if let TurnFieldReading::Edited(text) = typer.reading_from_keys() {
            self.append_event(&format!(
                "diagnostic.info: [untype] the text was typed over during the dictation: the text as typed is processed ({} characters; {} were dictated)",
                swift_compat::count(&text),
                swift_compat::count(&typer.typed_text())
            ));
            return Some(text);
        }
        None
    }

    /// The edited text in the field could not be replaced: it stays as the
    /// user left it, and the overlay says so.
    fn note_edited_text_left(&self, reason: &str) {
        self.append_event(&format!(
            "diagnostic.warning: [untype] the text edited during the dictation was left as it is in the field: {reason}"
        ));
        self.show_notice(UntypeUINotice::new("Edited by hand: left as it is").with_seconds(3.0));
    }

    /// Called by focused-input delivery with the final (processed) text:
    /// edits the live text in place when this turn was typed live.
    ///
    /// Awaited on the main thread only.
    pub async fn reconcile_live_input(&self, text: &str) -> LiveInputReconciliation {
        let live_typer = self.inner().live_typer.clone();
        let Some(live_typer) = live_typer else {
            return LiveInputReconciliation::NotLive;
        };
        let reconciliation = live_typer.reconcile(text).await;
        if let LiveInputReconciliation::Untouched(reason) = &reconciliation {
            if !self.inner().turn_text_is_processed {
                // Nothing processed the text: the field as the user has it
                // is the result.
                self.append_event(
                    "diagnostic.info: [untype] the text was edited by hand during the dictation and nothing processes it: the field is left as it is",
                );
                return LiveInputReconciliation::Completed;
            }
            self.note_edited_text_left(reason);
        }
        reconciliation
    }

    /// Before a turn's text is delivered: makes sure the right app is in
    /// front. A push-to-talk turn goes to the app it started in, even when
    /// the user moved to another app meanwhile; that other app is returned,
    /// to get the focus back after delivery (`finish_focused_input_delivery`).
    /// Returns whether an app was activated (the caller waits for it).
    pub fn prepare_focused_input_delivery(&self) -> bool {
        self.inner().focused_input_return_application = None;
        if !self.read(|state| state.settings.focused_input) {
            return false;
        }
        let frontmost = self.system.frontmost_application();
        self.remember_focused_input_candidate(frontmost.clone());
        let (owner, session_target, last_external) = {
            let inner = self.inner();
            (
                inner.session_owner,
                inner.session_focused_input_application.clone(),
                inner.last_external_focused_input_application.clone(),
            )
        };
        if owner == Some(UntypeUISessionOwner::Hotkey)
            && let Some(origin) =
                session_target.clone().filter(|origin| self.is_external_focused_input_application(Some(origin)))
        {
            if frontmost.as_ref().map(|app| app.process_identifier()) == Some(origin.process_identifier()) {
                return false;
            }
            let name = origin.localized_name().unwrap_or_else(|| "external app".to_string());
            if !origin.activate(false) {
                self.append_event(&format!(
                    "diagnostic.warning: [untype] could not bring back the app the dictation started in: {name}"
                ));
                return false;
            }
            if self.is_external_focused_input_application(frontmost.as_ref()) {
                self.inner().focused_input_return_application = frontmost;
            }
            self.append_event(&format!(
                "diagnostic.info: [untype] focused-input target brought back (dictation started there): {name}"
            ));
            return true;
        }
        if self.is_external_focused_input_application(frontmost.as_ref()) {
            return false;
        }
        let Some(target) = session_target
            .or(last_external)
            .filter(|target| self.is_external_focused_input_application(Some(target)))
        else {
            self.append_event(
                "diagnostic.warning: [untype] focused-input target unavailable; focus the target edit control before releasing push-to-talk",
            );
            return false;
        };
        let activated = target.activate(true);
        let name = target.localized_name().unwrap_or_else(|| "external app".to_string());
        self.append_event(&if activated {
            format!("diagnostic.info: [untype] focused-input target restored: {name}")
        } else {
            format!("diagnostic.warning: [untype] could not restore focused-input target: {name}")
        });
        activated
    }

    /// Whether the app a push-to-talk turn started in is in front.
    pub fn focused_input_origin_is_frontmost(&self) -> bool {
        let origin = self.inner().session_focused_input_application.clone();
        let Some(origin) = origin else {
            return true;
        };
        self.system.frontmost_application().map(|app| app.process_identifier()) == Some(origin.process_identifier())
    }

    /// After delivery: a turn finished with Enter gets Return pressed in the
    /// field (sending the message), then the app the user had moved to gets
    /// the focus back.
    pub fn finish_focused_input_delivery(&self, delivered: bool) {
        let send_after_delivery = std::mem::take(&mut self.inner().send_after_delivery);
        if send_after_delivery {
            if delivered && self.focused_input_origin_is_frontmost() {
                self.system.post_return();
                self.append_event("diagnostic.info: [untype] Return pressed after delivery (turn finished with Enter)");
            } else {
                self.append_event(
                    "diagnostic.warning: [untype] Return not pressed: the text was not delivered to the app the dictation started in",
                );
            }
        }
        let application = self.inner().focused_input_return_application.take();
        let Some(application) = application.filter(|application| !application.is_terminated()) else {
            return;
        };
        if application.activate(false) {
            self.append_event(&format!(
                "diagnostic.info: [untype] focus returned to {}",
                application.localized_name().unwrap_or_else(|| "the app in use".to_string())
            ));
        }
    }

    pub(super) fn is_external_focused_input_application(&self, application: Option<&RunningApplication>) -> bool {
        let Some(application) = application else {
            return false;
        };
        if application.process_identifier() == self.system.own_process_identifier() {
            // untype's own windows are not a place to dictate into, except
            // the assistant window: its question field takes dictation like
            // any other app's field (plan-078).
            return self.assistant_window_is_key();
        }
        !application.is_terminated()
    }

    /// `overlay?.showNotice(…)`.
    pub(super) fn show_notice(&self, notice: UntypeUINotice) {
        self.with_overlay(|overlay| overlay.show_notice(notice));
    }
}
