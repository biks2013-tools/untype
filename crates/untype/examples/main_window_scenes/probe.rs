//! The behaviour script: the real model in its temporary home, driven from inside the process.
//! Nothing here sends an input event: buttons are clicked in the process, text comes as `insertText:` of
//! the window's input client, keys are dispatched to the GPUI window. It prints `RESULT` lines.
use super::*;
use gpui_kit::Entity;
use objc2::msg_send;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSAppearanceCustomization, NSView};
use objc2_foundation::NSPoint;
use untype_mac::untype_ui_model::UntypeUILayoutPatch;

fn class_name(view: &NSView) -> String {
    view.class().name().to_string_lossy().into_owned()
}

/// Which view AppKit gives a click at a point of the window (points from the top left).
fn hit(window: &NSWindow, x: f64, y: f64) -> String {
    let Some(content) = window.contentView() else { return "-".into() };
    let Some(frame_view) = (unsafe { content.superview() }) else { return "-".into() };
    let point = NSPoint::new(x, frame_view.bounds().size.height - y);
    let Some(mut view) = frame_view.hitTest(point) else { return "nil".into() };
    let mut names = vec![class_name(&view)];
    while names.len() < 4 {
        let Some(parent) = (unsafe { view.superview() }) else { break };
        names.push(class_name(&parent));
        view = parent;
    }
    names.join(" < ")
}

fn responder(window: &NSWindow) -> String {
    window.firstResponder().map_or("-".into(), |responder| {
        let responder: &AnyObject = &responder;
        responder.class().name().to_string_lossy().into_owned()
    })
}

/// Types into what has the keyboard, as the input method does.
fn typed(window: AnyWindowHandle, text: &str, cx: &mut AsyncApp) {
    cx.update(|cx| window.update(cx, |_, window, _| untype::design::probe_insert_text(text, window))).unwrap();
}

fn key(window: AnyWindowHandle, key: &'static str, cx: &mut AsyncApp) {
    cx.update(|cx| window.update(cx, |_, window, cx| untype::design::probe_key(key, window, cx))).unwrap();
}

fn shapes(model: &UntypeUIModel) -> String {
    model.read(|state| {
        format!(
            "compact={} sidebar={} tab={} filter={} appearance={}",
            state.settings.compact_window,
            state.settings.monitor_sidebar_expanded,
            state.settings.selected_monitor_tab,
            state.settings.selected_events_filter,
            state.settings.appearance
        )
    })
}

pub fn run(scene: &str, appearance: &str, model: Arc<UntypeUIModel>, cx: &mut App) {
    model.update_layout(UntypeUILayoutPatch { appearance: Some(appearance.to_string()), ..Default::default() });
    let only_return = scene == "probe-return";
    cx.spawn(async move |cx| {
        if only_return { return_script(model, cx).await } else { script(model, cx).await }
        println!("DONE");
        finish();
    })
    .detach();
}

/// Return in a field whose sheet stays open (nothing changed, so Save is disabled).
async fn return_script(model: Arc<UntypeUIModel>, cx: &mut AsyncApp) {
    let backdrop = open_backdrop(cx).await;
    let sheet = cx.update(|cx| backdrop.update(cx, |_, window, cx| present_credentials(window, model, cx))).unwrap();
    pause(cx, 1300).await;
    let parent = cx.update(|cx| backdrop.update(cx, |_, window, _| ns_window(window))).unwrap().unwrap();
    let window = parent.attachedSheet().expect("the sheet");
    println!("RESULT before {}", responder(&window));
    key(sheet.window().expect("shown"), "enter", cx);
    println!("RESULT returned {}", responder(&window));
    pause(cx, 1000).await;
    println!("RESULT after-a-second presented={} {}", sheet.is_presented(), responder(&window));
}

async fn script(model: Arc<UntypeUIModel>, cx: &mut AsyncApp) {
    let for_window = model.clone();
    let opened = cx.update(|cx| open_main_window(for_window, MainWindowOptions { bounds: None, show: false }, cx));
    let (handle, view): (AnyWindowHandle, Entity<UntypeRootView>) = opened.await.expect("the main window");
    let ns = cx.update(|cx| handle.update(cx, |_, window, _| ns_window(window))).unwrap().unwrap();
    println!(
        "RESULT window mask={} title={:?} hidden={} transparent={} opaque={} min={:?} frame={:?}",
        ns.styleMask().0, ns.title().to_string(), ns.titleVisibility().0, ns.titlebarAppearsTransparent(), ns.isOpaque(), ns.contentMinSize(), ns.frame().size
    );
    ns.makeKeyAndOrderFront(None);
    cx.update(|cx| cx.activate(true));
    pause(cx, 1500).await;

    // The welcome sheet opened by itself: the temporary home has no key.
    let sheet = view.read_with(cx, |view, _| view.onboarding_sheet().cloned());
    println!(
        "RESULT onboarding-by-itself presented={:?} attached={:?} parent-has-sheet={} status={:?}",
        sheet.as_ref().map(PresentedSheet::is_presented),
        sheet.as_ref().map(PresentedSheet::is_attached),
        ns.attachedSheet().is_some(),
        model.read(|state| state.settings.api_key_status.clone())
    );
    let Some(sheet) = sheet else { return };
    let onboarding = sheet.window().expect("shown");
    let root = |cx: &mut AsyncApp, window: AnyWindowHandle| {
        cx.update(|cx| window.update(cx, |_, window, cx| gpui_kit::base::Root::read(window, cx).view().clone())).unwrap()
    };
    let onboarding_view = root(cx, onboarding).downcast::<UntypeOnboardingView>().expect("the onboarding view");

    // Credentials on onboarding: a sheet on a sheet.
    cx.update(|cx| onboarding.update(cx, |_, window, cx| onboarding_view.update(cx, |view, cx| view.show_credentials(window, cx)))).unwrap();
    pause(cx, 1300).await;
    let second = onboarding_view.read_with(cx, |view, _| view.credentials_sheet().cloned()).expect("asked for");
    let first_ns = ns.attachedSheet().expect("onboarding");
    let second_ns = first_ns.attachedSheet();
    println!(
        "RESULT sheet-on-sheet attached={} second-key={:?} parent-of-second-is-onboarding={:?} first-responder={:?} appearance={:?}",
        second.is_attached(),
        second_ns.as_ref().map(|window| window.isKeyWindow()),
        second_ns.as_ref().map(|window| window.sheetParent().is_some_and(|parent| parent == first_ns)),
        second_ns.as_ref().map(|window| responder(window)),
        second_ns.as_ref().and_then(|window| window.effectiveAppearance().name().to_string().into()),
    );
    if second_ns.is_none() {
        return;
    }
    let credentials = second.window().expect("shown");
    let editor = root(cx, credentials).downcast::<UntypeCredentialsEditorView>().expect("the editor");
    let summary = |cx: &mut AsyncApp| editor.read_with(cx, |view, _| (view.probe().3.changed_summary(), view.probe().1.is_enabled()));

    typed(credentials, "abc", cx);
    pause(cx, 200).await;
    println!("RESULT typed-in-secure-field {:?}", summary(cx));
    cx.update(|cx| credentials.update(cx, |_, window, cx| untype::design::probe_key("tab", window, cx))).unwrap();
    pause(cx, 200).await;
    typed(credentials, "org", cx);
    pause(cx, 200).await;
    let organization = editor.read_with(cx, |view, _| view.probe().3.value("SONIOX_ORGANIZATION_API_KEY").to_string());
    println!("RESULT tab-to-next-field value={organization:?} {:?}", summary(cx));

    // "Show": the secure fields become plain ones and keep their text.
    editor.update(cx, |view, cx| view.probe().2.perform_click(cx));
    pause(cx, 400).await;
    let field = editor.read_with(cx, |view, cx| view.probe_field("SONIOX_API_KEY").map(|(field, secure)| (secure, field.text(cx))));
    println!("RESULT revealed {field:?}");

    // The last field is scrolled into view when it gets the keyboard.
    cx.update(|cx| credentials.update(cx, |_, window, cx| editor.update(cx, |view, cx| view.focus_field("DEEPSEEK_API_KEY", window, cx)))).unwrap();
    pause(cx, 500).await;
    let focused = cx.update(|cx| credentials.update(cx, |_, window, cx| editor.read(cx).probe_field("DEEPSEEK_API_KEY").is_some_and(|(field, _)| field.is_focused(window, cx)))).unwrap();
    println!("RESULT last-field-focused {focused}");

    // Return in a field saves; the .env is the temporary home's.
    key(credentials, "enter", cx);
    pause(cx, 1300).await;
    let env = std::fs::read_to_string(untype_home_directory().join(".tool-agents/untype/.env")).unwrap_or_default();
    println!(
        "RESULT return-saves presented={} attached={} env={:?} key-window-is-onboarding={} status={:?}",
        second.is_presented(), first_ns.attachedSheet().is_some(), env, first_ns.isKeyWindow(),
        model.read(|state| state.settings.api_key_status.clone())
    );

    // Escape in a field closes without saving.
    cx.update(|cx| onboarding.update(cx, |_, window, cx| onboarding_view.update(cx, |view, cx| view.show_credentials(window, cx)))).unwrap();
    pause(cx, 1200).await;
    if first_ns.attachedSheet().is_some() {
        let sheet = onboarding_view.read_with(cx, |view, _| view.credentials_sheet().and_then(PresentedSheet::window)).expect("shown");
        typed(sheet, "zzz", cx);
        pause(cx, 100).await;
        key(sheet, "escape", cx);
    }
    pause(cx, 1200).await;
    let after = std::fs::read_to_string(untype_home_directory().join(".tool-agents/untype/.env")).unwrap_or_default();
    println!("RESULT escape-cancels attached={} env-unchanged={}", first_ns.attachedSheet().is_some(), after == env);

    // "Skip for now".
    onboarding_view.update(cx, |view, cx| view.probe_buttons().0.perform_click(cx));
    pause(cx, 1300).await;
    println!("RESULT skip presented={} parent-has-sheet={} main-key={}", sheet.is_presented(), ns.attachedSheet().is_some(), ns.isKeyWindow());
    view.update(cx, |view, cx| view.probe_button("refresh").unwrap().perform_click(cx));
    pause(cx, 500).await;
    println!("RESULT not-again-after-skip parent-has-sheet={}", ns.attachedSheet().is_some());

    // What a click in the title-bar band reaches.
    for (name, x, y) in [
        ("sidebar-button", 90.0, 19.0), ("brand", 232.0, 19.0), ("empty-title-bar", 500.0, 10.0), ("record-top", 900.0, 20.0),
        ("record-bottom", 900.0, 42.0), ("refresh", 1003.0, 30.0), ("appearance", 1069.0, 30.0), ("compact", 1138.0, 30.0),
        ("sidebar-row", 100.0, 92.0), ("clear", 1127.0, 111.0), ("empty-sidebar", 100.0, 500.0),
    ] {
        println!("RESULT hit {name}: {}", hit(&ns, x, y));
    }

    // The toolbar's sidebar button, and the shortcuts.
    let press_toolbar = |index: usize| {
        let item = ns.toolbar().unwrap().items().objectAtIndex(index);
        let _: bool = unsafe { msg_send![&*NSApplication::sharedApplication(MainThreadMarker::new().unwrap()), sendAction: item.action().unwrap(), to: &*item.target().unwrap(), from: &*item] };
    };
    press_toolbar(0);
    pause(cx, 60).await;
    let halfway = sidebar_width(&ns);
    pause(cx, 400).await;
    println!("RESULT sidebar-button {} halfway={halfway:?} end={:?}", shapes(&model), sidebar_width(&ns));
    press_toolbar(0);
    pause(cx, 400).await;
    println!("RESULT sidebar-button-again {} width={:?}", shapes(&model), sidebar_width(&ns));
    let dispatch = |cx: &mut AsyncApp, keys: &'static str| {
        let keys = gpui_kit::Keystroke::parse(keys).unwrap();
        cx.update(|cx| handle.update(cx, |_, window, cx| window.dispatch_keystroke(keys, cx))).unwrap()
    };
    let handled = dispatch(cx, "cmd-alt-m");
    pause(cx, 500).await;
    println!("RESULT cmd-alt-m handled={handled} {} toolbar-items={} sidebar={:?}", shapes(&model), ns.toolbar().unwrap().items().count(), sidebar_width(&ns));
    press_toolbar(0);
    press_toolbar(1);
    pause(cx, 500).await;
    println!("RESULT exit-compact-button {} toolbar-items={}", shapes(&model), ns.toolbar().unwrap().items().count());
    let handled = dispatch(cx, "cmd-r");
    pause(cx, 500).await;
    println!("RESULT cmd-r handled={handled} (the stand-in has no session) last-events={:?}", model.read(|state| state.events.iter().rev().take(2).cloned().collect::<Vec<_>>()));
    let handled = dispatch(cx, "cmd-alt-p");
    pause(cx, 1300).await;
    println!("RESULT cmd-alt-p handled={handled} parent-has-sheet={}", ns.attachedSheet().is_some());
    // Compact mode takes the sheet away.
    model.update_layout(UntypeUILayoutPatch { compact_window: Some(true), ..Default::default() });
    pause(cx, 1300).await;
    println!("RESULT compact-closes-sheet parent-has-sheet={}", ns.attachedSheet().is_some());
    model.update_layout(UntypeUILayoutPatch { compact_window: Some(false), ..Default::default() });

    // Events: the list follows its end.
    model.update_layout(UntypeUILayoutPatch { selected_monitor_tab: Some("events".into()), ..Default::default() });
    pause(cx, 300).await;
    println!("RESULT events-first-shown offset={}", view.read_with(cx, |view, _| view.scroll_offset()));
    for index in 0..80 {
        model.append_event(&format!("probe.line {index}"));
    }
    pause(cx, 500).await;
    println!("RESULT events-follow-end offset={}", view.read_with(cx, |view, _| view.scroll_offset()));
    model.update_layout(UntypeUILayoutPatch { selected_events_filter: Some("warnings".into()), ..Default::default() });
    pause(cx, 400).await;
    println!("RESULT events-filtered offset={} {}", view.read_with(cx, |view, _| view.scroll_offset()), shapes(&model));

    // The Theme setting changes the window while it is open.
    let other = if model.read(|state| state.settings.appearance == "dark") { "light" } else { "dark" };
    model.update_layout(UntypeUILayoutPatch { appearance: Some(other.into()), ..Default::default() });
    pause(cx, 500).await;
    println!("RESULT theme {} window={}", other, ns.effectiveAppearance().name());
    model.update_layout(UntypeUILayoutPatch { appearance: Some("system".into()), ..Default::default() });
    pause(cx, 300).await;
    println!("RESULT theme system window-own={:?}", ns.appearance().map(|own| own.name().to_string()));
    view.update(cx, |view, cx| view.probe_button("settings").unwrap().perform_click(cx));
    view.update(cx, |view, cx| view.probe_button("permissions").unwrap().perform_click(cx));
    pause(cx, 1200).await;
    println!("RESULT permissions-button parent-has-sheet={}", ns.attachedSheet().is_some());
}

/// The width of the sidebar's material, 0 when it is hidden.
fn sidebar_width(window: &NSWindow) -> Option<f64> {
    let content = window.contentView()?;
    content.subviews().iter().find(|view| class_name(view) == "NSVisualEffectView").map(|view| {
        if view.isHidden() { 0.0 } else { view.frame().size.width }
    })
}
