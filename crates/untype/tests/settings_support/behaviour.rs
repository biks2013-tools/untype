//! The behaviour script of `examples/settings_scenes.rs`: the same table as
//! `tests/settings_bindings.rs`, on the real controls of the window.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::*;
use untype::settings_window::{Operation, SettingsWindow, UntypeSettingsView};
use untype::shell::ns_window;
use untype_mac::pane_scroll_memory::UntypeSettingsPane as Pane;
use untype_mac::untype_ui_model::UntypeUIModel;

use super::settings_support::{Log, Op, cases, set};

/// The script waits for drawings by the clock: `SLOW=<n>` makes every pause n times longer, for a busy
/// machine.
async fn pause(cx: &AsyncApp, millis: u64) {
    let slow = std::env::var("SLOW").ok().and_then(|value| value.parse::<u64>().ok()).unwrap_or(1);
    let millis = millis * slow;
    cx.background_executor().timer(Duration::from_millis(millis)).await;
}

macro_rules! with {
    ($view:ident, $handle:ident, $app:ident, |$v:ident, $window:ident, $cx:ident| $body:expr) => {
        $app.update(|cx| $handle.update(cx, |_, $window, cx| $view.update(cx, |$v, $cx| $body))).unwrap()
    };
}

fn report(ok: bool, line: String) {
    println!("{} {line}", if ok { "PASS" } else { "FAIL" });
}

pub async fn run(model: &Arc<UntypeUIModel>, log: &Log, view: Entity<UntypeSettingsView>, handle: AnyWindowHandle, app: &mut AsyncApp) {
    set(model, |_| {});
    pause(app, 500).await;
    let shows = |app: &mut AsyncApp, key: &str| -> Option<String> {
        with!(view, handle, app, |view, _window, cx| view
            .control_descriptions(cx)
            .into_iter()
            .find(|(candidate, _)| candidate == key)
            .and_then(|(_, shown)| shown))
    };
    for case in cases() {
        (case.prepare)(model);
        if model.state().settings_tab != case.pane.as_str() {
            model.set_settings_tab(case.pane.as_str());
        }
        pause(app, 120).await;
        log.take();
        let mut expected = model.settings();
        (case.expect)(&mut expected);
        let key = case.key;
        let done = match case.op {
            Op::Click => with!(view, handle, app, |view, window, cx| view.operate(Operation::Click(key), window, cx)),
            Op::Choose(index) => {
                with!(view, handle, app, |view, window, cx| view.operate(Operation::Choose(key, index), window, cx))
            }
            Op::Step(delta) => with!(view, handle, app, |view, window, cx| view.operate(Operation::Step(key, delta), window, cx)),
            Op::Type(text) => {
                with!(view, handle, app, |view, window, cx| view.operate(Operation::Focus(key), window, cx));
                pause(app, 60).await;
                let typed = with!(view, handle, app, |view, window, cx| {
                    view.operate(Operation::Type { key, text, select_all: true }, window, cx)
                });
                pause(app, 60).await;
                with!(view, handle, app, |view, window, cx| view.focus_sidebar(window, cx));
                typed
            }
        };
        pause(app, 120).await;
        let settings = model.settings();
        let asked = log.take();
        let asks = case.asks.iter().all(|ask| asked.iter().any(|line| line == ask));
        let ok = done && settings == expected && asks;
        report(ok, format!("{key} {:?} shows {}", case.op, shows(app, key).unwrap_or_else(|| "a drawn face".into())));
        if !ok {
            println!("     done={done} asked={asked:?}");
        }
    }

    // A text field and its setting (SettingsScenes.swift, `settings-typing-focus`).
    model.set_settings_tab(Pane::PushToTalk.as_str());
    set(model, |patch| patch.hotkey = Some("Control+`".into()));
    pause(app, 150).await;
    let key = "ptt.hotkey";
    with!(view, handle, app, |view, window, cx| view.operate(Operation::Focus(key), window, cx));
    pause(app, 60).await;
    for (text, select_all, field, setting) in [
        ("x", false, "Control+`x", "Control+`"),
        ("z", false, "Control+`xz", "Control+`"),
        ("", true, "", "Control+`"),
        ("F", false, "F", "F"),
        ("5", false, "F5", "F5"),
        ("", true, "", "F5"),
    ] {
        with!(view, handle, app, |view, window, cx| view.operate(Operation::Type { key, text, select_all }, window, cx));
        pause(app, 80).await;
        let shown = shows(app, key).unwrap_or_default();
        let is = model.settings().hotkey;
        report(shown == format!("{field:?}") && is == setting, format!("typing {text:?} (all: {select_all}): field {shown}, setting {is:?}"));
    }
    with!(view, handle, app, |view, window, cx| view.focus_sidebar(window, cx));
    pause(app, 80).await;
    let shown = shows(app, key).unwrap_or_default();
    report(shown == "\"F5\"", format!("editing ended: field {shown}"));

    // Getting the keyboard writes the text: the old default model becomes the new one.
    model.set_settings_tab(Pane::General.as_str());
    pause(app, 150).await;
    let saves = |model: &UntypeUIModel| model.state().events.iter().filter(|line| line.contains("config.saved: settings")).count();
    model.set_settings_tab(Pane::PushToTalk.as_str());
    pause(app, 150).await;
    model.append_event("a line between");
    let before = saves(model);
    with!(view, handle, app, |view, window, cx| view.operate(Operation::Focus(key), window, cx));
    for _ in 0..20 {
        pause(app, 100).await;
        if saves(model) > before {
            break;
        }
    }
    let after = saves(model);
    report(after == before + 1, format!("the keyboard writes the text once: saved {before} then {after}, keyboard {}, last events {:?}", with!(view, handle, app, |view, window, cx| view.keyboard_owner(window, cx)), model.state().events.iter().rev().take(3).collect::<Vec<_>>()));
    with!(view, handle, app, |view, window, cx| view.focus_sidebar(window, cx));
    pause(app, 80).await;

    // A change from elsewhere while the field has the keyboard.
    model.set_settings_tab(Pane::Speech.as_str());
    pause(app, 150).await;
    with!(view, handle, app, |view, window, cx| view.operate(Operation::Choose("speech.model", 1), window, cx));
    pause(app, 80).await;
    with!(view, handle, app, |view, window, cx| view.operate(Operation::Focus("speech.model.name"), window, cx));
    pause(app, 60).await;
    let type_model = Operation::Type { key: "speech.model.name", text: "q", select_all: true };
    with!(view, handle, app, |view, window, cx| view.operate(type_model, window, cx));
    pause(app, 80).await;
    with!(view, handle, app, |view, window, cx| view.operate(Operation::Choose("speech.model", 0), window, cx));
    pause(app, 80).await;
    let (shown, set) = (shows(app, "speech.model.name"), model.settings().model);
    report(shown.is_none() && set == "stt-rt-v6", format!("a listed model while the typed one has the keyboard: field {shown:?}, model {set}"));

    // Return in every kind of field: it answers, the field keeps the keyboard, the app goes on.
    model.set_balance_alert_threshold(Some(5.0));
    pause(app, 150).await;
    for (pane, key, text) in [
        (Pane::Speech, "speech.newWord", "Kubernetes"),
        (Pane::Speech, "speech.amount", "8"),
        (Pane::Speech, "speech.languages", "el, en"),
        (Pane::PushToTalk, "ptt.hotkey", "Option+Space"),
        (Pane::Meetings, "meetings.calendar", "/usr/bin/false {from} {to}"),
    ] {
        model.set_settings_tab(pane.as_str());
        pause(app, 150).await;
        with!(view, handle, app, |view, window, cx| view.operate(Operation::Focus(key), window, cx));
        pause(app, 150).await;
        with!(view, handle, app, |view, window, cx| view.operate(Operation::Type { key, text, select_all: true }, window, cx));
        pause(app, 80).await;
        let pressed = with!(view, handle, app, |view, window, cx| view.operate(Operation::Return(key), window, cx));
        pause(app, 150).await;
        let owner = with!(view, handle, app, |view, window, cx| view.keyboard_owner(window, cx));
        let state = model.state();
        let done = match key {
            "speech.newWord" => state.dictionary.entries().iter().any(|entry| entry.term == text),
            "speech.amount" => state.settings.balance_alert.threshold_usd == Some(8.0),
            "speech.languages" => state.settings.languages == ["el", "en"],
            "ptt.hotkey" => state.settings.hotkey == text,
            _ => state.settings.meeting.calendar_command.as_deref() == Some(text),
        };
        let shown = shows(app, key).unwrap_or_default();
        report(pressed && done && owner == key, format!("Return in {key}: field {shown}, keyboard {owner}, done {done}"));
    }
    // As before: the warning off (its field is no tab stop then), Speech at its top.
    model.set_balance_alert_threshold(None);
    model.set_settings_tab(Pane::Speech.as_str());
    pause(app, 150).await;
    with!(view, handle, app, |view, _window, _cx| view.pane_scroll_view().scroll_to(0.0));
    pause(app, 80).await;

    // What the window does itself.
    model.set_settings_tab(Pane::Permissions.as_str());
    pause(app, 150).await;
    log.take();
    for key in ["permissions.guide", "permissions.keys"] {
        with!(view, handle, app, |view, window, cx| view.operate(Operation::Click(key), window, cx));
        pause(app, 80).await;
    }
    let asked = log.take();
    let sheets: Vec<&String> = asked.iter().filter(|line| line.ends_with("sheet")).collect();
    report(sheets == ["onboarding sheet", "credentials sheet"], format!("the sheets: {asked:?}"));

    // Scroll memory: each pane is found where it was left.
    let offset = |app: &mut AsyncApp| with!(view, handle, app, |view, _window, _cx| view.pane_scroll_view().offset());
    let scroll = |app: &mut AsyncApp, to: f64| with!(view, handle, app, |view, _window, _cx| view.pane_scroll_view().scroll_to(to));
    model.set_settings_tab(Pane::Meetings.as_str());
    pause(app, 150).await;
    scroll(app, 300.0);
    pause(app, 80).await;
    model.set_settings_tab(Pane::Speech.as_str());
    pause(app, 150).await;
    let speech = offset(app);
    scroll(app, 120.0);
    pause(app, 80).await;
    model.set_settings_tab(Pane::PushToAct.as_str());
    pause(app, 150).await;
    let short = offset(app);
    model.set_settings_tab(Pane::Meetings.as_str());
    pause(app, 150).await;
    let meetings = offset(app);
    model.set_settings_tab(Pane::Speech.as_str());
    pause(app, 150).await;
    let again = offset(app);
    report(
        (speech, short, meetings, again) == (0.0, 0.0, 300.0, 120.0),
        format!("scroll memory: speech {speech}, push-to-act {short}, meetings {meetings}, speech again {again}"),
    );

    // Tab goes through the sidebar's list and the fields, and shows a field that is out of view.
    with!(view, handle, app, |view, _window, _cx| view.pane_scroll_view().scroll_to(0.0));
    let mut order = Vec::new();
    for _ in 0..5 {
        app.update(|cx| handle.update(cx, |_, window, cx| untype::design::focus_next_control(window, cx))).unwrap();
        pause(app, 120).await;
        order.push(with!(view, handle, app, |view, window, cx| view.keyboard_owner(window, cx)));
    }
    let wanted = ["sidebar", "speech.languages", "speech.newWord", "sidebar"];
    let start = order.iter().position(|owner| owner == "sidebar").unwrap_or(0);
    let turned: Vec<String> = order[..3].iter().cycle().skip(start).take(4).cloned().collect();
    report(turned == wanted, format!("Tab: {order:?}, scrolled to {}", offset(app)));

    // Prompts.
    model.set_settings_tab(Pane::Prompts.as_str());
    pause(app, 200).await;
    let prompts = with!(view, handle, app, |view, _window, _cx| view.prompts().clone());
    let status = |app: &mut AsyncApp| app.update(|cx| prompts.read(cx).editor().status().text().to_string());
    let before = status(app);
    app.update(|cx| handle.update(cx, |_, window, cx| prompts.update(cx, |prompts, cx| prompts.type_text(" Always.", false, window, cx)))).unwrap();
    pause(app, 300).await;
    let edited = status(app);
    model.set_settings_tab(Pane::General.as_str());
    pause(app, 150).await;
    model.set_settings_tab(Pane::Prompts.as_str());
    pause(app, 150).await;
    let kept = status(app);
    app.update(|cx| handle.update(cx, |_, window, cx| window.dispatch_action(Box::new(untype::settings_window::SavePrompt), cx))).unwrap();
    pause(app, 150).await;
    let saved = status(app);
    let on_disk = std::fs::read_to_string(
        model.prompt_store.url(&untype_core::prompt_file_store::PromptFileStore::DESCRIPTORS[0]),
    )
    .unwrap_or_default();
    report(
        edited.starts_with("Unsaved") && kept == edited && saved.starts_with("Saved") && on_disk.trim_end().ends_with("Always."),
        format!("prompt: {before:?}, edited {edited:?}, after another pane {kept:?}, after ⌘S {saved:?}"),
    );
    app.update(|cx| prompts.update(cx, |prompts, cx| prompts.click("Reset to Default", cx)));
    pause(app, 100).await;
    let reset = status(app);
    app.update(|cx| prompts.update(cx, |prompts, cx| prompts.click("Revert", cx)));
    pause(app, 100).await;
    let reverted = status(app);
    report(reset.starts_with("Unsaved") && !reverted.starts_with("Unsaved"), format!("Reset {reset:?}, Revert {reverted:?}"));
    println!("DONE");
}

pub async fn window(
    settings: &Rc<SettingsWindow>,
    model: &Arc<UntypeUIModel>,
    view: Entity<UntypeSettingsView>,
    handle: AnyWindowHandle,
    app: &mut AsyncApp,
) {
    pause(app, 600).await;
    let ns = app.update(|cx| handle.update(cx, |_, window, _| ns_window(window))).unwrap().unwrap();
    let describe = |ns: &objc2_app_kit::NSWindow| {
        let frame = ns.frame();
        format!("{}x{} visible={} key={} title={:?}", frame.size.width, frame.size.height, ns.isVisible(), ns.isKeyWindow(), ns.title().to_string())
    };
    report(ns.isVisible() && ns.isKeyWindow() && ns.frame().size.width == 860.0 && ns.frame().size.height == 640.0, format!("shown: {}", describe(&ns)));
    let minimum = ns.contentMinSize();
    report((minimum.width, minimum.height) == (760.0, 520.0), format!("minimum {}x{}", minimum.width, minimum.height));
    let centre = ns.frame();

    model.set_settings_tab("speech");
    pause(app, 200).await;
    with!(view, handle, app, |view, _window, _cx| view.pane_scroll_view().scroll_to(200.0));
    pause(app, 100).await;
    let closing = ns.clone();
    untype::shell::after_delay_in_common_modes(0.0, move || closing.performClose(None));
    pause(app, 400).await;
    report(!ns.isVisible() && model.state().settings_tab == "general", format!("closed: {} tab {}", describe(&ns), model.state().settings_tab));
    settings.show(Some("speech"));
    pause(app, 500).await;
    let offset = with!(view, handle, app, |view, _window, _cx| view.pane_scroll_view().offset());
    report(
        ns.isVisible() && ns.isKeyWindow() && model.state().settings_tab == "speech" && offset == 0.0,
        format!("shown again at a pane: {} tab {} scrolled {offset}", describe(&ns), model.state().settings_tab),
    );
    report(ns.frame() == centre, "in the same place".into());
    model.set_settings_tab("general");
    let behaviour = ns.collectionBehavior();
    report(behaviour.contains(objc2_app_kit::NSWindowCollectionBehavior::MoveToActiveSpace), format!("collection behaviour {}", behaviour.0));
    println!("DONE");
}
