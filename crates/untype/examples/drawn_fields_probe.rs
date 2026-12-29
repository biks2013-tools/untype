//! Behaviour of the drawn text fields (`untype::design::controls`), from inside the process: typing
//! through the window's `NSTextInputClient`, dead keys, undo, the app's own Edit menu, Tab, Return,
//! Escape, the wheel, the secure field, and what Accessibility tells a client of them, beside an
//! `NSTextField` of AppKit in the same window.
//!
//! No keyboard or mouse event of the system is made. Accessibility is asked about this process only,
//! never about the system-wide focused element. The clipboard is put back as it was.
//! Run: `test_scripts/design-gallery/run_fields_probe.sh`. Prints `RESULT <what> <ok|FAILED|info>`.

use std::cell::RefCell;
use std::ffi::c_void;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::*;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSEventType, NSPasteboard, NSPasteboardItem, NSTextField};
use objc2_core_foundation::{CFBoolean, CFRange, CFRetained, CFString, CFType};
use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSString};
use untype::app::main_menu::configure_application_menu;
use untype::design::*;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXUIElementCreateApplication(pid: i32) -> *mut CFType;
    fn AXUIElementCopyAttributeValue(element: &CFType, name: &CFString, value: *mut *mut CFType) -> i32;
    fn AXUIElementIsAttributeSettable(element: &CFType, name: &CFString, settable: *mut u8) -> i32;
    fn AXUIElementSetAttributeValue(element: &CFType, name: &CFString, value: &CFType) -> i32;
    fn AXValueCreate(kind: u32, value: *const c_void) -> *mut CFType;
    fn AXValueGetValue(value: &CFType, kind: u32, into: *mut c_void) -> bool;
}

const RANGE: u32 = 4;

/// Another process asks, as untype's delivery does (its helper process): inside one process the
/// calls would run on the asking thread, where AppKit and the kit do not answer.
struct Asked(CFRetained<CFType>);

impl Asked {
    fn copy(&self, name: &str) -> Result<CFRetained<CFType>, i32> {
        let mut value = std::ptr::null_mut();
        let error = unsafe { AXUIElementCopyAttributeValue(&self.0, &CFString::from_str(name), &mut value) };
        match std::ptr::NonNull::new(value) {
            Some(value) if error == 0 => Ok(unsafe { CFRetained::from_raw(value) }),
            _ => Err(error),
        }
    }

    fn string(&self, name: &str) -> String {
        match self.copy(name) {
            Ok(value) => value.downcast_ref::<CFString>().map_or("(not a text)".into(), |text| text.to_string()),
            Err(error) => format!("(error {error})"),
        }
    }

    fn range(&self) -> Option<(isize, isize)> {
        let value = self.copy("AXSelectedTextRange").ok()?;
        let mut range = CFRange { location: 0, length: 0 };
        unsafe { AXValueGetValue(&value, RANGE, (&raw mut range).cast()) }.then_some((range.location, range.length))
    }

    fn settable(&self, name: &str) -> bool {
        let mut settable = 0;
        let error = unsafe { AXUIElementIsAttributeSettable(&self.0, &CFString::from_str(name), &mut settable) };
        error == 0 && settable != 0
    }

    fn set(&self, name: &str, value: &CFType) -> i32 {
        unsafe { AXUIElementSetAttributeValue(&self.0, &CFString::from_str(name), value) }
    }
}

/// What a client sees of the focused element, and what becomes of its writing.
fn ask_from_another_process(writes: bool) -> Vec<String> {
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command.env("PROBE_ASK", std::process::id().to_string()).env("PROBE_WRITES", if writes { "1" } else { "0" });
    let output = command.output().unwrap();
    String::from_utf8_lossy(&output.stdout).lines().map(String::from).collect()
}

fn ask_focused(pid: i32, writes: bool) -> Vec<String> {
    let app = Asked(unsafe { CFRetained::from_raw(std::ptr::NonNull::new(AXUIElementCreateApplication(pid)).unwrap()) });
    // The kit builds its tree after the first question.
    let _ = app.copy("AXFocusedUIElement");
    std::thread::sleep(Duration::from_millis(500));
    let element = match app.copy("AXFocusedUIElement") {
        Ok(element) => Asked(element),
        Err(error) => return vec![format!("no focused element: error {error}")],
    };
    let mut told = vec![format!(
        "role={} subrole={} value={:?} selectedText={:?} range={:?} settable: value={} selectedText={} range={} focused={}",
        element.string("AXRole"),
        element.string("AXSubrole"),
        element.string("AXValue"),
        element.string("AXSelectedText"),
        element.range(),
        element.settable("AXValue"),
        element.settable("AXSelectedText"),
        element.settable("AXSelectedTextRange"),
        element.copy("AXFocused").is_ok_and(|value| value.downcast_ref::<CFBoolean>().is_some_and(|value| value.as_bool())),
    )];
    if writes {
        let range = CFRange { location: 0, length: 3 };
        let value = unsafe { CFRetained::from_raw(std::ptr::NonNull::new(AXValueCreate(RANGE, (&raw const range).cast())).unwrap()) };
        let error = element.set("AXSelectedTextRange", &value);
        std::thread::sleep(Duration::from_millis(200));
        told.push(format!("set range 0,3: error={error} now={:?}", element.range()));
        let error = element.set("AXSelectedText", &CFString::from_str("NEW"));
        std::thread::sleep(Duration::from_millis(200));
        told.push(format!("set selectedText NEW: error={error} value now={:?}", element.string("AXValue")));
    }
    told
}

struct Page {
    plain: Rc<TextField>,
    other: Rc<TextField>,
    secret: Rc<TextField>,
    off: Rc<TextField>,
    growing: Rc<GrowingField>,
    editor: Rc<TextEditor>,
    scroll: ScrollHandle,
    /// What the plain field's model holds; the page follows it in every drawing.
    model: Rc<RefCell<String>>,
}

impl Render for Page {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let model = self.model.borrow().clone();
        self.plain.follow(&model, window, cx);
        let page = div()
            .id("page")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .bg(if Appearance::of(window).is_dark() { rgb(0x323232) } else { rgb(0xECECEC) })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .p(px(20.0))
                    .child(self.plain.element(window, cx))
                    .child(self.other.element(window, cx))
                    .child(self.secret.element(window, cx))
                    .child(self.off.element(window, cx))
                    .child(self.growing.element(260.0, 48.0, window, cx))
                    .child(self.editor.element(260.0, 80.0, window, cx))
                    .child(div().flex_none().h(px(900.0))),
            );
        with_focus_traversal(page)
    }
}

type Log = Rc<RefCell<Vec<String>>>;

fn check(what: &str, ok: bool, detail: impl std::fmt::Debug) {
    println!("RESULT {what} {} {detail:?}", if ok { "ok" } else { "FAILED" });
}

fn events(name: &'static str, log: &Log, model: Option<Rc<RefCell<String>>>) -> impl Fn(TextFieldEvent, &mut Window, &mut App) + 'static {
    let log = log.clone();
    move |event, window, _| {
        if let (Some(model), TextFieldEvent::Changed(text)) = (&model, &event) {
            *model.borrow_mut() = text.clone();
            window.refresh();
        }
        log.borrow_mut().push(match event {
            TextFieldEvent::Changed(text) => format!("{name} changed {text}"),
            TextFieldEvent::Submitted(text) => format!("{name} submitted {text}"),
            TextFieldEvent::EditingEnded(text) => format!("{name} ended {text}"),
        });
    }
}

/// The clipboard with every type of every item, to put it back.
struct Clipboard(Vec<Retained<NSPasteboardItem>>);

impl Clipboard {
    fn keep() -> Self {
        let items = NSPasteboard::generalPasteboard().pasteboardItems();
        Clipboard(
            items
                .iter()
                .flat_map(|items| items.iter())
                .map(|item| {
                    let copy = NSPasteboardItem::new();
                    for kind in item.types().iter() {
                        if let Some(data) = item.dataForType(&kind) {
                            copy.setData_forType(&data, &kind);
                        }
                    }
                    copy
                })
                .collect(),
        )
    }

    fn put_back(self) {
        let board = NSPasteboard::generalPasteboard();
        board.clearContents();
        if !self.0.is_empty() {
            let items: Vec<_> = self.0.into_iter().map(objc2::runtime::ProtocolObject::from_retained).collect();
            board.writeObjects(&NSArray::from_retained_slice(&items));
        }
    }
}

fn copied() -> String {
    NSPasteboard::generalPasteboard().stringForType(unsafe { objc2_app_kit::NSPasteboardTypeString }).map_or(String::new(), |text| text.to_string())
}

/// Chooses a line of the app's Edit menu as a click does; says whether it could be chosen.
fn choose_edit(title: &str) -> bool {
    let app = NSApplication::sharedApplication(MainThreadMarker::new().unwrap());
    let menu = app.mainMenu().unwrap().itemWithTitle(&NSString::from_str("Edit")).and_then(|item| item.submenu());
    let menu = menu.or_else(|| app.mainMenu().unwrap().itemArray().iter().filter_map(|item| item.submenu()).find(|menu| menu.title().to_string() == "Edit"));
    let menu = menu.expect("the Edit menu");
    menu.update();
    let index = menu.indexOfItemWithTitle(&NSString::from_str(title));
    let able = menu.itemAtIndex(index).unwrap().isEnabled();
    if able {
        menu.performActionForItemAtIndex(index);
    }
    able
}

/// A key with Command as the app gets it from the window server: through `sendEvent:` of the
/// application, so that the window and then the menu are asked (`code` is the key's place).
fn command_key(letter: &str, code: u16) {
    let app = NSApplication::sharedApplication(MainThreadMarker::new().unwrap());
    let window = app.keyWindow().map_or(0, |window| window.windowNumber());
    let letter = NSString::from_str(letter);
    let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        NSEventType::KeyDown, NSPoint::new(0.0, 0.0), NSEventModifierFlags::Command, 0.0, window, None, &letter, &letter, false, code,
    );
    untype::app::main_thread::later(move || app.sendEvent(&event.expect("an event")));
}

fn main() {
    if let Ok(pid) = std::env::var("PROBE_ASK") {
        let writes = std::env::var("PROBE_WRITES").as_deref() == Ok("1");
        println!("{}", ask_focused(pid.parse().unwrap(), writes).join("\n"));
        return;
    }
    let home = std::env::var("CFFIXED_USER_HOME").expect("CFFIXED_USER_HOME must be a temporary folder");
    assert!(home.contains("untype-fields-probe"), "CFFIXED_USER_HOME must be a temporary folder with untype-fields-probe in its name");
    let dark = std::env::var("PROBE_APPEARANCE").as_deref() == Ok("dark");
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(50));
        println!("TIMEOUT");
        std::process::exit(3);
    });
    gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(move |cx| {
        gpui_kit::init(cx);
        untype::app::main_thread::install(cx);
        bind_focus_traversal_keys(cx);
        cx.set_activation_policy(ActivationPolicy::Accessory);
        let ns_app = NSApplication::sharedApplication(MainThreadMarker::new().unwrap());
        ns_app.setAppearance(Some(&if dark { Appearance::Dark } else { Appearance::Light }.ns_appearance()));
        std::mem::forget(configure_application_menu(Rc::new(|| {}), Rc::new(|| {})));
        let log: Log = Rc::default();
        let model = Rc::new(RefCell::new("start".to_string()));
        let page: Rc<RefCell<Option<Entity<Page>>>> = Rc::default();
        let (logs, models, made) = (log.clone(), model.clone(), page.clone());
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions { title: Some("fields".into()), ..Default::default() }),
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(300.0), px(200.0)), size(px(320.0), px(420.0))))),
            ..Default::default()
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            let font = SystemFont::system(13.0);
            let border = TextFieldStyle::RoundedBorder;
            let plain = text_field(border, "start", None, &font, window, cx, events("plain", &logs, Some(models.clone())));
            let commands = logs.clone();
            plain.on_command(move |command, _, _| commands.borrow_mut().push(match command {
                FieldCommand::Return => "plain return".into(),
                FieldCommand::Escape => "plain escape".into(),
            }));
            let other = text_field(border, "", Some("Placeholder"), &font, window, cx, events("other", &logs, None));
            let secret = secure_field(border, "s3cret-value", None, &font, window, cx, events("secret", &logs, None));
            let off = text_field(border, "off", None, &font, window, cx, events("off", &logs, None));
            off.set_enabled(false);
            let growing = growing_field("Ask", &font, 6, window, cx, events("growing", &logs, None));
            let editor = text_editor("one\ntwo", &font, window, cx, |_, _, _| {});
            for field in [&plain, &other, &secret, &off] {
                field.set_width(260.0);
            }
            let entity = cx.new(|_| Page {
                plain: Rc::new(plain),
                other: Rc::new(other),
                secret: Rc::new(secret),
                off: Rc::new(off),
                growing: Rc::new(growing),
                editor: Rc::new(editor),
                scroll: ScrollHandle::new(),
                model: models,
            });
            *made.borrow_mut() = Some(entity.clone());
            entity
        });
        cx.spawn(async move |cx| {
            let (handle, _) = opened.await.expect("the window");
            let page = page.borrow().clone().unwrap();
            run(handle.into(), page, log, model, cx).await;
            println!("DONE");
            std::process::exit(0);
        })
        .detach();
    });
}

async fn run(window: AnyWindowHandle, page: Entity<Page>, log: Log, model: Rc<RefCell<String>>, cx: &mut AsyncApp) {
    macro_rules! on {
        ($work:expr) => {
            cx.update(|cx| window.update(cx, |_, window, cx| { let _ = &cx; ($work)(window, cx) })).unwrap()
        };
    }
    macro_rules! wait {
        ($seconds:expr) => {
            cx.background_executor().timer(Duration::from_secs_f64($seconds)).await
        };
    }
    macro_rules! key {
        ($key:expr) => {{
            on!(|window: &mut Window, cx: &mut App| probe_key($key, window, cx));
            wait!(0.12);
        }};
    }
    macro_rules! insert {
        ($text:expr) => {{
            on!(|window: &mut Window, _: &mut App| probe_insert_text($text, window));
            wait!(0.12);
        }};
    }
    macro_rules! ask {
        ($writes:expr) => {
            cx.background_executor().spawn(async move { ask_from_another_process($writes) }).await
        };
    }
    let (plain, other, secret, growing, editor, scroll) = page.read_with(cx, |page, _| {
        (page.plain.clone(), page.other.clone(), page.secret.clone(), page.growing.clone(), page.editor.clone(), page.scroll.clone())
    });
    let ns = on!(|window: &mut Window, _: &mut App| untype::shell::ns_window(window)).unwrap();
    for _ in 0..20 {
        #[allow(deprecated)]
        NSApplication::sharedApplication(MainThreadMarker::new().unwrap()).activateIgnoringOtherApps(true);
        ns.makeKeyAndOrderFront(None);
        wait!(0.15);
        if ns.isKeyWindow() {
            break;
        }
    }
    check("the window is key", ns.isKeyWindow(), ());
    let text = |field: &Rc<TextField>, cx: &mut AsyncApp| cx.update(|cx| field.text(cx));

    // Focus selects; typing replaces; nothing typed is lost while the model answers late.
    on!(|window: &mut Window, cx: &mut App| plain.focus(window, cx));
    wait!(0.2);
    insert!("a");
    for letter in ["b", "c", "d", "e", "f"] {
        on!(|window: &mut Window, _: &mut App| probe_insert_text(letter, window));
    }
    wait!(0.3);
    let now = text(&plain, cx);
    check("focus selects all and fast typing loses nothing", now == "abcdef" && *model.borrow() == "abcdef", (&now, model.borrow().clone()));

    // The model changes while the field is edited.
    *model.borrow_mut() = "from the model".into();
    on!(|window: &mut Window, _: &mut App| window.refresh());
    wait!(0.2);
    let now = text(&plain, cx);
    check("a change of the model reaches the edited field", now == "from the model", &now);

    // Undo and redo, by the keys.
    key!("cmd-a");
    insert!("first");
    key!("cmd-z");
    let undone = text(&plain, cx);
    key!("cmd-shift-z");
    let redone = text(&plain, cx);
    check("undo and redo by the keys", undone == "from the model" && redone == "first", (&undone, &redone));

    // Greek accents: the tonos as marked text, then the letter.
    key!("cmd-a");
    insert!("καλημ");
    on!(|window: &mut Window, _: &mut App| probe_mark_text("´", window));
    wait!(0.15);
    let marked = text(&plain, cx);
    insert!("έ");
    insert!("ρα");
    let now = text(&plain, cx);
    check("a dead key is composed", marked == "καλημ´" && now == "καλημέρα", (&marked, &now));

    // The app's own Edit menu.
    let kept = Clipboard::keep();
    let all = choose_edit("Select All");
    wait!(0.15);
    let copy = choose_edit("Copy");
    wait!(0.15);
    let got = copied();
    check("Edit menu: Select All, Copy", all && copy && got == "καλημέρα", (all, copy));
    let cut = choose_edit("Cut");
    wait!(0.15);
    let after_cut = text(&plain, cx);
    let paste = choose_edit("Paste");
    wait!(0.15);
    let after_paste = text(&plain, cx);
    check("Edit menu: Cut, Paste", cut && paste && after_cut.is_empty() && after_paste == "καλημέρα", (cut, paste, &after_cut, &after_paste));
    let undo = choose_edit("Undo");
    wait!(0.15);
    let after_undo = text(&plain, cx);
    let redo = choose_edit("Redo");
    wait!(0.15);
    let after_redo = text(&plain, cx);
    check("Edit menu: Undo, Redo", undo && redo && after_undo.is_empty() && after_redo == "καλημέρα", (undo, redo, &after_undo, &after_redo));

    // The same keys as events, which the menu may hear too: each is done once.
    command_key("a", 0);
    wait!(0.15);
    insert!("typed");
    command_key("a", 0);
    wait!(0.15);
    command_key("c", 8);
    wait!(0.15);
    let got = copied();
    // As untype's own delivery pastes: at the end of the text, once.
    key!("cmd-right");
    command_key("v", 9);
    wait!(0.15);
    let pasted = text(&plain, cx);
    command_key("z", 6);
    wait!(0.15);
    command_key("z", 6);
    wait!(0.15);
    let after_undo = text(&plain, cx);
    check("Command keys as events", got == "typed" && pasted == "typedtyped" && after_undo == "καλημέρα", (&got, &pasted, &after_undo));

    // Nothing has the keyboard: a line cannot be chosen, and its key does no harm.
    on!(|window: &mut Window, cx: &mut App| window.blur(cx));
    wait!(0.2);
    let able = choose_edit("Copy");
    command_key("c", 8);
    command_key("a", 0);
    wait!(0.2);
    check("Edit menu without a field", !able && copied() == "typed", able);

    // The secure field gives nothing away.
    on!(|window: &mut Window, cx: &mut App| secret.focus(window, cx));
    wait!(0.2);
    let before = copied();
    let copy = choose_edit("Copy");
    wait!(0.1);
    key!("cmd-c");
    key!("cmd-x");
    let after = copied();
    check("the secure field is not copied or cut", before == after && text(&secret, cx) == "s3cret-value", ("copy line enabled", copy));
    let told = ask!(false);
    check("the secure field's text is not told to Accessibility", !told[0].contains("s3cret") && told[0].contains("AXSecureTextField"), &told);
    kept.put_back();

    // Tab, Shift-Tab, over the disabled field; Return and Escape.
    on!(|window: &mut Window, cx: &mut App| plain.focus(window, cx));
    wait!(0.1);
    let focus = |cx: &mut AsyncApp| {
        cx.update(|cx| window.update(cx, |_, window, cx| {
            [("plain", plain.is_focused(window, cx)), ("other", other.is_focused(window, cx)), ("secret", secret.is_focused(window, cx)), ("growing", growing.is_focused(window, cx)), ("editor", editor.is_focused(window, cx))]
                .iter().find(|(_, focused)| *focused).map_or("none", |(name, _)| name)
        })).unwrap()
    };
    let mut way = vec![focus(cx)];
    for _ in 0..4 {
        key!("tab");
        way.push(focus(cx));
    }
    check("Tab goes through the fields, over the disabled one", way == ["plain", "other", "secret", "growing", "editor"], &way);
    let mut back = vec![];
    for _ in 0..4 {
        key!("shift-tab");
        back.push(focus(cx));
    }
    check("Shift-Tab goes back", back == ["growing", "secret", "other", "plain"], &back);
    log.borrow_mut().clear();
    key!("enter");
    key!("escape");
    let said = log.borrow().clone();
    check("Return submits, Escape is told", said == ["plain return", "plain submitted καλημέρα", "plain ended καλημέρα", "plain escape"], &said);

    // The growing field: Option-Return is a line, Return submits.
    on!(|window: &mut Window, cx: &mut App| growing.focus(window, cx));
    wait!(0.15);
    insert!("one");
    key!("alt-enter");
    insert!("two");
    log.borrow_mut().clear();
    key!("enter");
    let said = log.borrow().clone();
    check("Option-Return makes a line, Return submits", said == ["growing submitted one\ntwo"], &said);

    // The wheel over a field scrolls the page.
    on!(|window: &mut Window, cx: &mut App| {
        window.dispatch_event(
            PlatformInput::Scroll(ScrollEvent {
                position: point(px(100.0), px(68.0)),
                delta: ScrollDelta::Pixels(point(px(0.0), px(-60.0))),
                modifiers: Modifiers::default(),
                touch_phase: TouchPhase::Moved,
                source: ScrollSource::Pointer,
            }),
            cx,
        );
    });
    wait!(0.2);
    let offset = scroll.offset().y;
    check("the wheel over a field scrolls the page", offset == px(-60.0), offset);

    // Accessibility: a field, the editor, and AppKit's own field for comparison.
    on!(|window: &mut Window, cx: &mut App| {
        other.set_text("hello world", window, cx);
        other.focus(window, cx);
    });
    wait!(0.3);
    let told = ask!(true);
    check(
        "Accessibility finds and reads the drawn field",
        told[0].starts_with("role=AXTextField") && told[0].contains("value=\"hello world\" selectedText=\"hello world\" range=Some((0, 11))"),
        &told,
    );
    println!("RESULT accessibility drawn field info its text is now {:?}", text(&other, cx));
    on!(|window: &mut Window, cx: &mut App| window.focus(&editor.state().focus_handle(cx), cx));
    wait!(0.3);
    let told = ask!(false);
    check("Accessibility finds and reads the drawn editor", told[0].starts_with("role=AXTextArea") && told[0].contains("value=\"one\\ntwo\""), &told);
    let mtm = MainThreadMarker::new().unwrap();
    let native = NSTextField::initWithFrame(mtm.alloc(), NSRect::new(NSPoint::new(20.0, 20.0), NSSize::new(200.0, 24.0)));
    native.setStringValue(&NSString::from_str("hello world"));
    ns.contentView().unwrap().addSubview(&native);
    let _: &AnyObject = &native;
    check("AppKit's field has the keyboard", ns.makeFirstResponder(Some(&native)), ());
    wait!(0.3);
    for line in ask!(true) {
        println!("RESULT accessibility AppKit field info {line}");
    }
    ns.makeFirstResponder(None);
    native.removeFromSuperview();
}
