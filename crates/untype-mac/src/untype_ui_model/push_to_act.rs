//! Push-to-Act, the selection hotkey (Swift lines 1861–2146).

use std::sync::Arc;

use futures_util::FutureExt as _;
use untype_core::resolved_config::OperatorState;
use untype_core::swift_compat;

use super::collaborators::{PushToActPresentation, UntypeUINotice};
use super::system::{UntypeUISelectionAnchor, UntypeUITerminalPrompt, UntypeUIWholeField};
use super::{RunningApplication, UntypeUIModel, dispatch_to, resolve_config};
use crate::focused_input_delivery::FocusedInputDeliveryResult;
use crate::hotkey_session_control::UntypeUISessionOwner;
use crate::llm_setup::LLMSetup;
use crate::selected_text_reader::AccessibilityResult;
use crate::selection_hotkey::{PushToActChoice, PushToActModel};
use crate::ui_event_text_output::UIEventTextOutput;
use crate::untype_hotkey_descriptor::ui_diagnostic_line;
use crate::untype_runtime_factory::{SelectionHotkeyRun, SelectionReplacer};
use crate::untype_turn_context::WindowScreenshot;

/// What a run works on: the text, where it came from and its app.
#[derive(Clone)]
struct SelectedText {
    text: String,
    anchor: Option<Arc<dyn UntypeUISelectionAnchor>>,
    terminal_prompt: Option<Arc<dyn UntypeUITerminalPrompt>>,
    target: RunningApplication,
}

impl UntypeUIModel {
    /// Push-to-Act (selection hotkey) pressed: the text selected in the app
    /// in front is read, the Push-to-Act pop-up lets the user pick the model,
    /// operators and translation direction for this run, and Enter processes
    /// the text and replaces the selection. No recording; push-to-talk state
    /// is never touched.
    pub fn handle_selection_hotkey(&self, source: &str) {
        if !self.read(|state| state.settings.selection_hotkey_enabled) {
            return;
        }
        if self.inner().selection_hotkey_in_flight {
            self.append_event(
                "diagnostic.info: [untype] push-to-act ignored: the previous one is still open or running",
            );
            return;
        }
        let dictating = {
            let inner = self.inner();
            inner.published.hotkey_pressed
                || inner.runtime_stop_in_flight
                || inner.session_owner == Some(UntypeUISessionOwner::Manual)
        };
        if dictating {
            self.append_event(
                "diagnostic.warning: [untype] push-to-act ignored while a dictation turn is in progress",
            );
            return;
        }
        let frontmost = self.system.frontmost_application();
        let Some(target) = frontmost.filter(|target| self.is_external_focused_input_application(Some(target))) else {
            self.append_event("diagnostic.warning: [untype] push-to-act: select text in another app first");
            self.show_notice(UntypeUINotice::new("Select text in another app first"));
            return;
        };
        self.inner().selection_hotkey_in_flight = true;
        self.append_event(&format!("diagnostic.info: [untype] push-to-act ({source})"));
        let (system, model_box) = (self.system.clone(), self.model_box());
        self.main.task(async move {
            let mut anchor = None;
            let mut whole_field = None;
            let mut terminal_prompt = None;
            let selected: Option<String>;
            let method: &str;
            match system.read_accessibility() {
                AccessibilityResult::Selected(text) => {
                    method = "accessibility";
                    anchor = system.capture_selection_anchor(&text);
                    selected = Some(text);
                }
                AccessibilityResult::NothingSelected => {
                    // Nothing selected: the whole text of the active field,
                    // selected so it is replaced like a selection.
                    whole_field = system.select_whole_focused_field();
                    selected = whole_field.as_ref().map(|field| field.text());
                    method = if whole_field.is_none() { "accessibility" } else { "accessibility, whole field" };
                    if let Some(text) = &selected {
                        anchor = system.capture_selection_anchor(text);
                    }
                }
                AccessibilityResult::Unsupported => {
                    if let Some(copied) = system.read_by_copying().await {
                        selected = Some(copied);
                        method = "copy";
                    } else {
                        // A terminal with nothing selected: the prompt box of a
                        // coding agent (Claude Code), read from the screen text.
                        terminal_prompt = system.read_terminal_prompt();
                        selected = terminal_prompt.as_ref().map(|prompt| prompt.text());
                        method = if terminal_prompt.is_none() { "copy" } else { "terminal prompt" };
                    }
                }
            }
            let Some(model) = model_box.model() else {
                return;
            };
            let Some(selected) = selected else {
                model.append_event(&format!(
                    "diagnostic.warning: [untype] push-to-act: no selected text and no text in the active field ({method})"
                ));
                model.inner().selection_hotkey_in_flight = false;
                model.show_notice(UntypeUINotice::new("No selected text or field text found"));
                return;
            };
            model.append_event(&format!(
                "diagnostic.info: [untype] selected text captured ({} characters, {method}, push-to-act, {}{})",
                swift_compat::count(&selected),
                target.localized_name().unwrap_or_else(|| "unknown app".to_string()),
                if anchor.is_none() { "" } else { ", anchored" }
            ));
            model.show_push_to_act_panel(
                SelectedText { text: selected, anchor, terminal_prompt, target },
                whole_field,
            );
        });
    }

    /// Opens the Push-to-Act pop-up over the app holding the selection.
    fn show_push_to_act_panel(&self, selection: SelectedText, whole_field: Option<Arc<dyn UntypeUIWholeField>>) {
        let settings = self.settings();
        let model_of = |provider: &str, model: &str| {
            (!provider.is_empty() && !model.is_empty()).then(|| model.to_string())
        };
        let alternative_model = model_of(&settings.alt_llm_provider, &settings.alt_llm_model);
        let alternative2_model = model_of(&settings.alt2_llm_provider, &settings.alt2_llm_model);
        let choice = PushToActChoice::new(&settings, alternative_model.is_some(), alternative2_model.is_some());
        let panel = super::lock(&self.collaborators).push_to_act_panel.clone();
        let Some(panel) = panel else {
            // Cannot be in the app; see `set_push_to_act_panel`.
            self.inner().selection_hotkey_in_flight = false;
            return;
        };
        let (run_box, cancel_box) = (self.model_box(), self.model_box());
        let system = self.system.clone();
        let target = selection.target.clone();
        panel.show(PushToActPresentation {
            choice,
            selected_text: selection.text.clone(),
            whole_field_name: if whole_field.is_some() {
                Some("whole field")
            } else if selection.terminal_prompt.is_some() {
                Some("terminal prompt")
            } else {
                None
            },
            primary_model: settings.llm_model,
            alternative_model,
            alternative2_model,
            on_run: Arc::new(move |choice| {
                if let Some(model) = run_box.model() {
                    model.run_push_to_act(choice, selection.clone());
                }
            }),
            on_cancel: Arc::new(move || {
                // Put back the caret the whole-field selection replaced.
                if let Some(whole_field) = &whole_field {
                    whole_field.restore();
                }
                if let Some(model) = cancel_box.model() {
                    model.append_event("diagnostic.info: [untype] push-to-act cancelled");
                    model.inner().selection_hotkey_in_flight = false;
                }
                bring_to_front(&*system, &target);
            }),
        });
    }

    /// Closes an open Push-to-Act pop-up (a push-to-talk press takes over).
    pub(super) fn cancel_push_to_act_panel(&self) {
        let panel = super::lock(&self.collaborators).push_to_act_panel.clone();
        if let Some(panel) = panel.filter(|panel| panel.is_visible()) {
            panel.cancel();
        }
    }

    fn run_push_to_act(&self, choice: PushToActChoice, selection: SelectedText) {
        let Some(operators) = choice.operators() else {
            self.inner().selection_hotkey_in_flight = false;
            return;
        };
        self.append_event(&format!(
            "diagnostic.info: [untype] push-to-act run ({} LLM, translation {}{})",
            push_to_act_model_label(choice.model()),
            choice.translation_policy.as_str(),
            if choice.screenshot { ", screenshot" } else { "" }
        ));
        self.remember_push_to_act_choice(&choice);
        self.with_overlay(|overlay| overlay.show("finalizing"));
        if !choice.screenshot {
            self.start_push_to_act_run(choice, operators, selection, None);
            return;
        }
        // The pop-up is closed; only the target's window is captured.
        let model_box = self.model_box();
        self.main.task(async move {
            let Some(model) = model_box.model() else {
                return;
            };
            let Some(screenshot) = model.capture_screenshot(&selection.target).await else {
                model.inner().selection_hotkey_in_flight = false;
                model.show_notice(UntypeUINotice::new("Screenshot failed — see the event log"));
                return;
            };
            model.copy_screenshot_to_clipboard(&screenshot);
            model.start_push_to_act_run(choice, operators, selection, Some(screenshot));
        });
    }

    fn start_push_to_act_run(
        &self,
        choice: PushToActChoice,
        operators: OperatorState,
        selection: SelectedText,
        screenshot: Option<WindowScreenshot>,
    ) {
        let current_settings = self.settings();
        let ask_conversation = self.ask_conversation.clone();
        let SelectedText { text: selected, anchor, terminal_prompt, target } = selection;
        let mut replacer: Option<SelectionReplacer> = None;
        if let Some(anchor) = anchor {
            replacer = Some(self.anchor_replacer(anchor));
        }
        if let Some(terminal_prompt) = terminal_prompt {
            replacer = Some(self.terminal_prompt_replacer(terminal_prompt, target.clone()));
        }
        let (main, model_box, system) = (self.main.clone(), self.model_box(), self.system.clone());
        self.main.detached(async move {
            // `dispatchToUI { [modelBox] in modelBox.model?.… }`.
            let to_ui = {
                let (main, model_box) = (main.clone(), model_box.clone());
                move |work: Box<dyn FnOnce(&UntypeUIModel) + Send>| dispatch_to(&main, &model_box, work)
            };
            let run = async {
                let (config, llm_problems) = LLMSetup::session_config(&current_settings, &resolve_config)?;
                to_ui(Box::new(move |model| model.llm_setup_changed(llm_problems)));
                let (protocol, diagnostics, failures) = (to_ui.clone(), to_ui.clone(), to_ui.clone());
                let (preparation_main, preparation_system) = (main.clone(), system.clone());
                let mut run = SelectionHotkeyRun::new(
                    operators,
                    selected,
                    ask_conversation,
                    Arc::new(UIEventTextOutput::new(move |line| {
                        let line = format!("protocol.event: {}", swift_compat::trim_whitespaces_and_newlines(line));
                        protocol(Box::new(move |model| model.append_event(&line)));
                    })),
                    Arc::new(move |line, warning| {
                        let line = format!(
                            "{}: {}",
                            if warning { "diagnostic.warning" } else { "diagnostic.info" },
                            swift_compat::trim_whitespaces_and_newlines(line)
                        );
                        diagnostics(Box::new(move |model| model.append_event(&line)));
                    }),
                );
                run.translation_policy = Some(choice.translation_policy);
                run.second_alternative = choice.model() == PushToActModel::Alternative2;
                run.screenshot = screenshot;
                run.llm_failure =
                    Arc::new(move |failure| failures(Box::new(move |model| model.handle_llm_failure(&failure))));
                run.selection_replacer = replacer;
                run.focused_input_preparation = Arc::new(move || {
                    let (main, system, target) = (preparation_main.clone(), preparation_system.clone(), target.clone());
                    async move {
                        main.run(move || bring_to_front(&*system, &target)).await;
                    }
                    .boxed()
                });
                system.run_selection_hotkey(config, run).await?;
                anyhow::Ok(())
            };
            if let Err(error) = run.await {
                let line = format!("session.error: {}", ui_diagnostic_line(&error));
                to_ui(Box::new(move |model| model.append_event(&line)));
            }
            to_ui(Box::new(|model| model.finish_selection_hotkey()));
        });
    }

    /// The captured selection is replaced in its element (lines 2031–2041).
    fn anchor_replacer(&self, anchor: Arc<dyn UntypeUISelectionAnchor>) -> SelectionReplacer {
        let (main, model_box) = (self.main.clone(), self.model_box());
        Arc::new(move |text| {
            let (main, model_box, anchor) = (main.clone(), model_box.clone(), anchor.clone());
            async move {
                let result = main.run(move || anchor.replace(&text)).await.flatten();
                if result.is_none() {
                    dispatch_to(&main, &model_box, |model| {
                        model.append_event(
                            "diagnostic.info: [untype] push-to-act: the selection could not be replaced in place; using focused-input delivery",
                        );
                    });
                }
                result
            }
            .boxed()
        })
    }

    /// Push-to-Act in a terminal prompt: deletes the prompt with one
    /// Backspace per character (the cursor is expected at its end), then
    /// checks the screen. Empty: nil, so ordinary delivery types the result.
    /// Not empty (the cursor was elsewhere): a failure, nothing is typed and
    /// the result goes to the clipboard.
    fn terminal_prompt_replacer(
        &self,
        prompt: Arc<dyn UntypeUITerminalPrompt>,
        target: RunningApplication,
    ) -> SelectionReplacer {
        let (main, model_box, system) = (self.main.clone(), self.model_box(), self.system.clone());
        Arc::new(move |text| {
            let (main, model_box, system) = (main.clone(), model_box.clone(), system.clone());
            let (prompt, target) = (prompt.clone(), target.clone());
            async move {
                let front = system.clone();
                main.run(move || bring_to_front(&*front, &target)).await;
                system.sleep(0.08).await;
                let characters = swift_compat::count(&prompt.text());
                let keys = system.clone();
                main.run_async(move || async move { keys.press_backspace(characters).await }).await;
                for _ in 0..15 {
                    system.sleep(0.1).await;
                    let screen = prompt.clone();
                    if main.run(move || screen.current_prompt()).await.flatten().is_none() {
                        dispatch_to(&main, &model_box, move |model| {
                            model.append_event(&format!(
                                "diagnostic.info: [untype] push-to-act: terminal prompt cleared ({characters} characters)"
                            ));
                        });
                        return None;
                    }
                }
                let _ = system.write_to_clipboard(&text);
                Some(FocusedInputDeliveryResult::failure(
                    "terminal_prompt_not_cleared",
                    &format!(
                        "The terminal prompt was not empty after {characters} Backspaces (was the cursor at the end of the prompt?). The result was not typed; it is on the clipboard."
                    ),
                ))
            }
            .boxed()
        })
    }

    fn finish_selection_hotkey(&self) {
        let dictating = {
            let mut inner = self.inner();
            inner.selection_hotkey_in_flight = false;
            inner.published.hotkey_pressed || inner.runtime_stop_in_flight
        };
        if !dictating {
            self.finish_turn_overlay();
        }
    }
}

/// Activates `target` with all its windows unless it is in front.
fn bring_to_front(system: &dyn super::system::UntypeUISystem, target: &RunningApplication) {
    let frontmost = system.frontmost_application().map(|app| app.process_identifier());
    if frontmost != Some(target.process_identifier()) {
        target.activate(true);
    }
}

fn push_to_act_model_label(model: PushToActModel) -> &'static str {
    match model {
        PushToActModel::Primary => "primary",
        PushToActModel::Alternative => "alternative",
        PushToActModel::Alternative2 => "second alternative",
    }
}
