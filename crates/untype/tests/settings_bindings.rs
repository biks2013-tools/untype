//! Every control of the Settings window writes what its Swift binding writes, and nothing else: the
//! pane builders are run without a window and what each control does is called, on the real model
//! with stand-ins for the Mac (`settings_support`). The same table is run on the real
//! controls of the window by `examples/settings_scenes.rs` with `SCENE=behaviour`.
#![cfg(feature = "ui-settings")]

mod settings_support;

use std::collections::VecDeque;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use settings_support::*;
use untype::settings_window::form::{Button, Field, IconButton, Item, PopUp, Row, Section, Segmented, Stepper, Switch};
use untype::settings_window::{PaneContext, Request, Snapshot, pane_content};
use untype_mac::main_queue::MainHop;
use untype_mac::pane_scroll_memory::UntypeSettingsPane as Pane;
use untype_mac::untype_ui_model::UntypeUIModel;

type Queue = Arc<Mutex<VecDeque<Box<dyn FnOnce() + Send>>>>;

/// The model on this thread, with a main queue that the test turns.
struct Bench {
    model: Arc<UntypeUIModel>,
    context: PaneContext,
    log: Log,
    queue: Queue,
    _runtime: tokio::runtime::Runtime,
}

impl Drop for Bench {
    fn drop(&mut self) {
        forget_preferences();
    }
}

impl Bench {
    fn new() -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let queue: Queue = Arc::default();
        let hop: MainHop = {
            let queue = queue.clone();
            Arc::new(move |block| queue.lock().unwrap().push_back(block))
        };
        let log = Log::default();
        let model = UntypeUIModel::new_with(Arc::new(StandInSystem(log.clone())), hop, runtime.handle().clone());
        model.set_overlay(Some(Arc::new(StandInOverlay(log.clone()))));
        // The statuses of the credentials are what `update` finds, not what was loaded.
        set(&model, |_| {});
        Bench { context: PaneContext::new(model.clone()), model, log, queue, _runtime: runtime }
    }

    fn turn(&self) {
        for _ in 0..3 {
            std::thread::sleep(Duration::from_millis(3));
            loop {
                let Some(block) = self.queue.lock().unwrap().pop_front() else { break };
                block();
            }
        }
    }

    fn sections(&self, pane: Pane) -> Vec<Section> {
        pane_content(pane, &Snapshot::read(&self.model, true), &self.context)
    }

    fn control(&self, pane: Pane, key: &str) -> Control {
        let mut found = Vec::new();
        for section in self.sections(pane) {
            for row in section.rows {
                collect(row, &mut found);
            }
        }
        found.into_iter().find(|control| control.key() == key).unwrap_or_else(|| panic!("{pane:?} has no control {key}"))
    }

    fn operate(&self, pane: Pane, key: &str, op: Op) {
        let control = self.control(pane, key);
        assert!(control.enabled(), "{key} is disabled");
        match (control, op) {
            (Control::Switch(switch), Op::Click) => (switch.set)(!switch.on),
            (Control::Button(button), Op::Click) => (button.click)(),
            (Control::Icon(button), Op::Click) => (button.click)(),
            (Control::PopUp(pop_up), Op::Choose(index)) => (pop_up.set)(index),
            (Control::Segmented(segmented), Op::Choose(index)) => (segmented.set)(index),
            (Control::Stepper(stepper), Op::Step(delta)) => (stepper.step)(delta),
            (Control::Field(field), Op::Type(text)) => (field.changed)(text.to_string()),
            (control, op) => panic!("{} cannot do {op:?}", control.key()),
        }
        self.turn();
    }
}

enum Control {
    Switch(Switch),
    Button(Button),
    Icon(IconButton),
    PopUp(PopUp),
    Segmented(Segmented),
    Stepper(Stepper),
    Field(Field),
}

impl Control {
    fn key(&self) -> &str {
        match self {
            Control::Switch(control) => &control.key,
            Control::Button(control) => &control.key,
            Control::Icon(control) => &control.key,
            Control::PopUp(control) => &control.key,
            Control::Segmented(control) => &control.key,
            Control::Stepper(control) => &control.key,
            Control::Field(control) => &control.key,
        }
    }

    fn enabled(&self) -> bool {
        match self {
            Control::Switch(control) => control.enabled,
            Control::Button(control) => control.enabled,
            Control::Icon(control) => control.enabled,
            Control::PopUp(control) => control.enabled,
            Control::Segmented(_) => true,
            Control::Stepper(control) => control.enabled,
            Control::Field(control) => control.enabled,
        }
    }
}

fn collect(row: Row, found: &mut Vec<Control>) {
    match row {
        Row::Labeled { items, .. } => found.extend(items.into_iter().filter_map(|item| {
            Some(match item {
                Item::Field(field) => Control::Field(field),
                Item::Switch(switch) => Control::Switch(switch),
                Item::PopUp(pop_up) => Control::PopUp(pop_up),
                Item::Segmented(segmented) => Control::Segmented(segmented),
                Item::Button(button) => Control::Button(button),
                Item::Stepper(stepper) => Control::Stepper(stepper),
                _ => return None,
            })
        })),
        Row::Operator(row) => found.extend([Control::PopUp(row.lasts), Control::Switch(row.toggle)]),
        Row::Buttons(buttons) => found.extend(buttons.into_iter().map(Control::Button)),
        Row::AddWord { field, add } => found.extend([Control::Field(field), Control::Button(add)]),
        Row::Word { teach, remove, heard, .. } => {
            found.extend([Control::Button(teach), Control::Icon(remove)]);
            found.extend(heard.into_iter().map(|form| Control::Icon(form.remove)));
        }
        Row::Assistant { provider, model, choose, .. } => {
            found.extend([Control::PopUp(provider), Control::PopUp(model), Control::Button(choose)]);
        }
        Row::Note(_) | Row::Waiting(_) => {}
    }
}

/// Runs `name` of this file in a process of its own, in an empty home and environment.
fn in_a_new_home(name: &str) {
    let home = std::env::temp_dir().join(format!("untype-settings-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args([name, "--exact", "--ignored", "--nocapture"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("CFFIXED_USER_HOME", &home)
        .env("HOME", &home)
        .env("TMPDIR", &home)
        .current_dir(&home)
        .output()
        .unwrap();
    std::fs::remove_dir_all(&home).ok();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn every_control_changes_what_its_swift_binding_changes() {
    in_a_new_home("bindings_child");
}

#[test]
#[ignore = "a child process of every_control_changes_what_its_swift_binding_changes"]
fn bindings_child() {
    require_isolation();
    forget_preferences();
    let bench = Bench::new();
    for case in cases() {
        (case.prepare)(&bench.model);
        bench.turn();
        bench.log.take();
        let mut expected = bench.model.settings();
        (case.expect)(&mut expected);
        bench.operate(case.pane, case.key, case.op);
        assert_eq!(bench.model.settings(), expected, "{} {:?}", case.key, case.op);
        let asked = bench.log.take();
        for ask in case.asks {
            assert!(asked.iter().any(|line| line == ask), "{} {:?}: {ask:?} is not in {asked:?}", case.key, case.op);
        }
        assert_eq!(bench.context.requests.borrow().len(), 0, "{}", case.key);
    }
}

#[test]
fn what_is_not_a_setting_goes_where_swift_sends_it() {
    in_a_new_home("other_child");
}

#[test]
#[ignore = "a child process of what_is_not_a_setting_goes_where_swift_sends_it"]
fn other_child() {
    require_isolation();
    forget_preferences();
    let bench = Bench::new();
    let take = || std::mem::take(&mut *bench.context.requests.borrow_mut());
    let click = |pane, key: &str| bench.operate(pane, key, Op::Click);

    // The window's own work.
    click(Pane::Permissions, "permissions.guide");
    click(Pane::Permissions, "permissions.keys");
    click(Pane::Meetings, "meetings.choose");
    assert_eq!(take(), [Request::ShowOnboarding, Request::ShowCredentials, Request::ChooseMeetingFolder]);
    let mut missing = Snapshot::read(&bench.model, false);
    missing.state.settings.microphone_status = "denied".into();
    missing.state.settings.accessibility_status = "not trusted".into();
    let links: Vec<String> = [Pane::Permissions, Pane::Meetings]
        .into_iter()
        .flat_map(|pane| pane_content(pane, &missing, &bench.context))
        .flat_map(|section| section.rows)
        .flat_map(|row| {
            let mut found = Vec::new();
            collect(row, &mut found);
            found
        })
        .filter_map(|control| match control {
            Control::Button(button) if button.title == "Open System Settings" => {
                (button.click)();
                match take().pop() {
                    Some(Request::OpenUrl(url)) => Some(url),
                    other => panic!("{other:?}"),
                }
            }
            _ => None,
        })
        .collect();
    // A status with the warning tone has the button; Screen Recording has it in Meetings only, and
    // Input Monitoring never.
    let ends: Vec<&str> = links.iter().map(|link| link.rsplit(['?', '/']).next().unwrap()).collect();
    assert_eq!(ends, ["Privacy_Microphone", "Privacy_Accessibility", "Privacy_ScreenCapture"], "{links:?}");
    bench.context.meeting_folder_chosen("/tmp/untype-settings folder".into());
    assert_eq!(bench.model.settings().meeting.folder.as_deref(), Some("/tmp/untype-settings folder"));

    // The windows of the app.
    let shown = bench.log.clone();
    bench.model.set_show_transcription_window(Some(Arc::new(move || shown.add("transcription window"))));
    let shown = bench.log.clone();
    bench.model.set_show_assistant_window(Some(Arc::new(move || shown.add("assistant window"))));
    bench.log.take();
    click(Pane::Meetings, "meetings.transcription");
    click(Pane::Meetings, "meetings.assistant");
    assert_eq!(bench.log.take(), ["transcription window", "assistant window"]);

    // The updater (a program outside an app bundle cannot update: its rows are disabled).
    let updates = &bench.sections(Pane::General)[1];
    assert!(matches!(&updates.rows[0], Row::Labeled { items, .. } if matches!(&items[0], Item::Switch(switch) if !switch.enabled)));
    assert!(matches!(&updates.rows[1], Row::Labeled { label, .. } if label == "This copy of untype is not an installed app"));
    let Control::Switch(automatic) = bench.control(Pane::General, "general.update.automatic") else { panic!() };
    (automatic.set)(false);
    assert!(!bench.model.updater.checks_automatically());
    (automatic.set)(true);
    assert!(bench.model.updater.checks_automatically());

    // The dictionary.
    let words = || {
        bench.model.state().dictionary.entries().iter().map(|entry| (entry.term.clone(), entry.heard_as.clone())).collect::<Vec<_>>()
    };
    let Control::Button(add) = bench.control(Pane::Speech, "speech.add") else { panic!() };
    assert!(!add.enabled, "Add is disabled without a word");
    bench.operate(Pane::Speech, "speech.newWord", Op::Type("  untype "));
    click(Pane::Speech, "speech.add");
    assert_eq!(words(), [("untype".to_string(), Vec::new())]);
    assert_eq!(bench.context.drafts.borrow().new_dictionary_word, "", "an added word leaves the field");
    let Control::Field(field) = bench.control(Pane::Speech, "speech.newWord") else { panic!() };
    (field.changed)("Soniox".into());
    (field.submitted.unwrap())("Soniox".into());
    assert_eq!(words().len(), 2, "Return adds the word");
    // The same word again is refused and stays in the field.
    (field.changed)("Soniox".into());
    bench.context.add_dictionary_word();
    assert_eq!(words().len(), 2);
    assert_eq!(bench.context.drafts.borrow().new_dictionary_word, "Soniox");
    click(Pane::Speech, "speech.remove.Soniox");
    assert_eq!(words().len(), 1);

    // The calendar command: Return in the field is the Use button.
    let Control::Field(field) = bench.control(Pane::Meetings, "meetings.calendar") else { panic!() };
    (field.changed)("/usr/bin/false {from} {to}".into());
    (field.submitted.unwrap())(String::new());
    assert_eq!(bench.model.settings().meeting.calendar_command.as_deref(), Some("/usr/bin/false {from} {to}"));

    // The amount when editing ends: what the field shows is written.
    bench.model.set_balance_alert_threshold(Some(3.499));
    let Control::Field(field) = bench.control(Pane::Speech, "speech.amount") else { panic!() };
    (field.changed)(field.text.clone());
    assert_eq!(bench.model.settings().balance_alert.threshold_usd, Some(3.5));

    // Nothing pressed the hotkey yet: the Test button starts a session, and says why it cannot.
    set(&bench.model, |patch| patch.hotkey_enabled = Some(true));
    let events = bench.model.state().events.len();
    click(Pane::PushToTalk, "ptt.press");
    assert!(bench.model.state().events.len() > events, "{:?}", bench.model.state().events);
}

#[test]
fn a_manual_session_locks_what_shapes_it() {
    in_a_new_home("locked_child");
}

#[test]
#[ignore = "a child process of a_manual_session_locks_what_shapes_it"]
fn locked_child() {
    require_isolation();
    forget_preferences();
    let bench = Bench::new();
    set(&bench.model, |patch| {
        patch.alt_llm_provider = Some("anthropic".into());
        patch.model = Some("stt-rt-preview".into());
    });
    assert_eq!(bench.model.settings().model, "stt-rt-preview", "{:?}", bench.model.state().events);
    let mut snapshot = Snapshot::read(&bench.model, true);
    snapshot.can_reshape_session = false;
    let mut disabled = Vec::new();
    for pane in Pane::form_panes() {
        let free = pane_content(pane, &Snapshot::read(&bench.model, true), &bench.context);
        let locked = pane_content(pane, &snapshot, &bench.context);
        let controls = |sections: Vec<Section>| {
            let mut found = Vec::new();
            sections.into_iter().flat_map(|section| section.rows).for_each(|row| collect(row, &mut found));
            found
        };
        for (free, locked) in controls(free).into_iter().zip(controls(locked)) {
            assert_eq!(free.key(), locked.key());
            if free.enabled() && !locked.enabled() {
                disabled.push(locked.key().to_string());
            }
        }
    }
    assert_eq!(
        disabled,
        [
            "ptt.enabled", "ptt.hotkey", "ptt.askEnabled", "ptt.macSound", "ptt.after.refine",
            "ptt.after.translate",
            "ptt.after.ask",
            "ptt.after.alternative",
            "ptt.after.clipboard",
            "ptt.after.input",
            "ptt.after.settings",
            "ptt.quickClose", "pta.enabled", "pta.hotkey", "speech.provider", "speech.model", "speech.model.name",
            "speech.languages", "speech.sampleRate", "speech.endpoint", "speech.voiceHotkey", "speech.mode", "speech.voiceCommands",
            "operators.direction", "models.enabled", "models.provider", "models.model", "models.alt.provider", "models.alt.model",
            "models.alt2.provider", "models.alt2.model",
        ]
    );
}
