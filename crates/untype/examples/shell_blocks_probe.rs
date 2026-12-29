//! Probes and usage examples of the shell building blocks (`untype::shell`, and the multi-line text
//! of `untype::design`), for the decisions of docs/design/ui-architecture.md.
//!
//! `PROBE=` selects one:
//! * `menu-context`, `menu-popup`, `menu-pulldown`: a system menu opened from a GPUI element;
//! * `sheet-own`: `shell::sheet::present_sheet` on a chosen (not main) window;
//! * `sheet-dialog`: GPUI's `WindowKind::Dialog` in the same situation;
//! * `popover`: `shell::popover::Popover` under a status item;
//! * `panel-open`, `panel-save`: `shell::panels`;
//! * `overlay`, `key-panel`: `shell::panel` (the dictation overlay's and the Push-to-Act panel's window);
//! * `text`: `swift_text_block`, and `native_selectable_text` side by side.
//!
//! No mouse or keyboard events are made: the probe calls the building block, looks at AppKit's
//! state after a delay (`shell::after_delay_in_common_modes`, which also runs while a menu or a
//! modal panel is open), prints `RESULT` lines and `CAPTURE <name> <window id>` when the capture
//! script should take a picture, and ends by itself. `PROBE_APPEARANCE=light|dark`.
//! Run: `test_scripts/design-gallery/run_shell_probe.sh <probe> light`.
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::*;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSApplication, NSStatusBar, NSStatusItem, NSVariableStatusItemLength, NSWindow};
use objc2_foundation::NSString;
use untype::design::*;
use untype::shell::menu::{Menu, MenuAnchor, MenuItem, open_menu, show_menu};
use untype::shell::panels::{OpenPanelOptions, SavePanelOptions, open_modal_panel, open_panel, save_panel};
use untype::shell::popover::{POPOVER_VEIL, Popover};
use untype::shell::sheet::present_sheet;
use untype::shell::{after_delay_in_common_modes, ns_window};

const LONG: &str = "When your Soniox credit drops below this amount, a warning appears in History (in the untype window) and above the meeting Transcription window: once in History, and again a day later if it is still low. A macOS notification is sent only when the balance is used up.";

struct Plain {
    label: &'static str,
    fill: u32,
}

impl Render for Plain {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::of(window);
        div().size_full().bg(rgb(self.fill)).p(px(16.0)).child(swift_text(self.label, SystemFont::system(13.0), to_hsla(palette.primary)))
    }
}

/// Every window of the process, as AppKit lists them.
fn list_windows(tag: &str) {
    let mtm = MainThreadMarker::new().unwrap();
    let app = NSApplication::sharedApplication(mtm);
    for window in app.windows().iter() {
        if !window.isVisible() {
            continue;
        }
        let frame = window.frame();
        println!(
            "RESULT {tag} window id={} class={} frame=[{} {} {} {}] level={} key={} main={} styleMask={} shadow={} opaque={} sheet={} parent={}",
            window.windowNumber(),
            window.class().name().to_string_lossy(),
            frame.origin.x,
            frame.origin.y,
            frame.size.width,
            frame.size.height,
            window.level(),
            window.isKeyWindow(),
            window.isMainWindow(),
            window.styleMask().0,
            window.hasShadow(),
            window.isOpaque(),
            window.isSheet(),
            window.parentWindow().map_or(0, |parent| parent.windowNumber()),
        );
    }
}

fn capture(name: &str, window: &NSWindow) {
    println!("CAPTURE {name} {}", window.windowNumber());
}

fn capture_class(name: &str, class_part: &str) {
    let mtm = MainThreadMarker::new().unwrap();
    for window in NSApplication::sharedApplication(mtm).windows().iter() {
        if window.isVisible() && window.class().name().to_string_lossy().contains(class_part) {
            capture(name, &window);
        }
    }
}

fn quit_after(seconds: f64) {
    after_delay_in_common_modes(seconds, || {
        println!("DONE");
        std::process::exit(0);
    });
}

fn options(x: f32, y: f32, w: f32, h: f32) -> WindowOptions {
    WindowOptions {
        titlebar: Some(TitlebarOptions { title: Some("probe".into()), ..Default::default() }),
        focus: true,
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(x), px(y)), size(px(w), px(h))))),
        ..Default::default()
    }
}

fn menu_probe(kind: &'static str, cx: &mut App) {
    let opened = gpui_kit::open_window(options(300.0, 200.0, 420.0, 260.0), cx, |_, cx| cx.new(|_| Plain { label: "menu anchor window", fill: 0xECECEC }));
    cx.spawn(async move |cx| {
        let Ok((handle, _)) = opened.await else { return };
        cx.update(|cx| cx.activate(true));
        cx.background_executor().timer(Duration::from_millis(900)).await;
        let _ = cx.update(|cx| {
            handle.update(cx, |_, window, cx| {
                let chosen = |name: &'static str| move |_: &mut Window, _: &mut App| println!("RESULT {name} callback ran after the menu closed");
                let menu = Menu::new()
                    .item(MenuItem::new("Soniox").on_select(chosen("item 0 (Soniox)")))
                    .item(MenuItem::new("ElevenLabs").on_select(chosen("item 1 (ElevenLabs)")))
                    .item(MenuItem::new("Google").on_select(chosen("item 2 (Google)")).symbol("globe"))
                    .item(MenuItem::separator())
                    .item(MenuItem::new("Disabled").disabled(true))
                    .item(MenuItem::submenu("More", Menu::new().item(MenuItem::new("Inner").checked(true))));
                // The face of a pop-up: where the Speech pane has it, scaled into this window.
                let bounds = Bounds::new(point(px(300.0), px(100.0)), size(px(73.0), px(20.0)));
                let anchor = match kind {
                    "menu-context" => MenuAnchor::Context(point(px(120.0), px(80.0))),
                    "menu-popup" => MenuAnchor::PopUp { bounds, selected: 1 },
                    _ => MenuAnchor::PullDown { bounds },
                };
                let parent = ns_window(window).unwrap();
                println!("RESULT anchor {kind} parent frame {:?}", parent.frame());
                capture("parent", &parent);
                // While the menu is open: what AppKit shows, then choose item 1, as a click would.
                after_delay_in_common_modes(1.2, move || {
                    let Some(menu) = open_menu() else {
                        println!("RESULT no menu is open");
                        return;
                    };
                    println!("RESULT menu open items={} highlighted={:?}", menu.numberOfItems(), menu.highlightedItem().map(|item| item.title().to_string()));
                    list_windows("menu-open");
                    capture_class("menu", "Menu");
                });
                after_delay_in_common_modes(3.2, move || {
                    if let Some(menu) = open_menu() {
                        let index = if kind == "menu-pulldown" { 2 } else { 1 };
                        menu.cancelTracking();
                        menu.performActionForItemAtIndex(index);
                        println!("RESULT performed item {index} and cancelled tracking");
                    }
                });
                show_menu(menu, anchor, window, cx);
            })
        });
        cx.background_executor().timer(Duration::from_millis(5500)).await;
        println!("RESULT gpui task resumed after the menu");
        println!("DONE");
        let _ = cx.update(|cx| cx.quit());
    })
    .detach();
}

fn sheet_probe(own: bool, cx: &mut App) {
    let first = gpui_kit::open_window(options(200.0, 160.0, 420.0, 300.0), cx, |_, cx| cx.new(|_| Plain { label: "window A (opened first)", fill: 0xECECEC }));
    let second = gpui_kit::open_window(options(700.0, 160.0, 520.0, 420.0), cx, |_, cx| cx.new(|_| Plain { label: "window B (the sheet's parent)", fill: 0xE0E8F0 }));
    cx.spawn(async move |cx| {
        let (Ok((a, _)), Ok((b, _))) = (first.await, second.await) else { return };
        cx.update(|cx| cx.activate(true));
        cx.background_executor().timer(Duration::from_millis(600)).await;
        // A is made main and key; the sheet is asked for on B.
        let _ = cx.update(|cx| a.update(cx, |_, window, _| window.activate_window()));
        cx.background_executor().timer(Duration::from_millis(600)).await;
        let numbers = cx.update(|cx| {
            let a_number = a.update(cx, |_, window, _| ns_window(window).unwrap().windowNumber()).unwrap();
            let b_number = b.update(cx, |_, window, _| ns_window(window).unwrap().windowNumber()).unwrap();
            (a_number, b_number)
        });
        println!("RESULT windows A={} B={}", numbers.0, numbers.1);
        list_windows("before");
        let build = |_: &mut Window, cx: &mut App| cx.new(|_| Plain { label: "sheet content (GPUI)", fill: 0xF6F6F6 });
        if own {
            let sheet = cx.update(|cx| b.update(cx, |_, window, cx| present_sheet(window, size(px(440.0), px(280.0)), cx, build)).unwrap());
            let Ok(sheet) = sheet.await else {
                println!("RESULT present_sheet FAILED");
                return;
            };
            cx.background_executor().timer(Duration::from_millis(1200)).await;
            println!(
                "RESULT own sheet id={} attached={} parent={:?} isSheet={} key={}",
                sheet.ns_window().windowNumber(),
                sheet.is_attached(),
                sheet.ns_window().sheetParent().map(|parent| parent.windowNumber()),
                sheet.ns_window().isSheet(),
                sheet.ns_window().isKeyWindow()
            );
            list_windows("sheet-shown");
            capture("sheet", sheet.ns_window());
            let parent = cx.update(|cx| b.update(cx, |_, window, _| ns_window(window).unwrap()).unwrap());
            capture("parent", &parent);
            cx.background_executor().timer(Duration::from_millis(2500)).await;
            cx.update(|cx| sheet.close(cx));
            cx.background_executor().timer(Duration::from_millis(900)).await;
            println!("RESULT after close: B attachedSheet={}", parent.attachedSheet().is_some());
            list_windows("after-close");
        } else {
            let dialog = WindowOptions {
                titlebar: None,
                kind: WindowKind::Dialog,
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(0.0), px(0.0)), size(px(440.0), px(280.0))))),
                ..Default::default()
            };
            // Opened "from B": GPUI has no parameter for the parent.
            let opened = cx.update(|cx| b.update(cx, |_, _, cx| gpui_kit::open_window(dialog, cx, build)).unwrap());
            let Ok((handle, _)) = opened.await else {
                println!("RESULT Dialog window FAILED to open");
                return;
            };
            cx.background_executor().timer(Duration::from_millis(1200)).await;
            let sheet = cx.update(|cx| handle.update(cx, |_, window, _| ns_window(window).unwrap()).unwrap());
            println!(
                "RESULT gpui Dialog id={} isSheet={} sheetParent={:?} (asked for B={})",
                sheet.windowNumber(),
                sheet.isSheet(),
                sheet.sheetParent().map(|parent| parent.windowNumber()),
                numbers.1
            );
            list_windows("dialog-shown");
            capture("sheet", &sheet);
            cx.background_executor().timer(Duration::from_millis(2500)).await;
            let _ = cx.update(|cx| handle.update(cx, |_, window, _| window.remove_window()));
            cx.background_executor().timer(Duration::from_millis(900)).await;
            list_windows("after-close");
        }
        println!("DONE");
        let _ = cx.update(|cx| cx.quit());
    })
    .detach();
}

fn popover_probe(cx: &mut App) {
    let mtm = MainThreadMarker::new().unwrap();
    let item: Retained<NSStatusItem> = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
    if let Some(button) = item.button(mtm) {
        button.setTitle(&NSString::from_str("u2"));
    }
    let closed = Rc::new(RefCell::new(0));
    let closed_in = closed.clone();
    let popover = Popover::new(
        size(px(320.0), px(180.0)), POPOVER_VEIL,
        cx,
        move || {
            *closed_in.borrow_mut() += 1;
            println!("RESULT popover on_close ran");
        },
        |_, cx| cx.new(|_| PopoverContent),
    );
    cx.spawn(async move |cx| {
        let Ok(popover) = popover.await else {
            println!("RESULT Popover::new FAILED");
            return;
        };
        cx.background_executor().timer(Duration::from_millis(800)).await;
        let button = item.button(mtm).unwrap();
        cx.update(|cx| cx.activate(true));
        popover.show(&button);
        cx.background_executor().timer(Duration::from_millis(1500)).await;
        let view = popover.popover.contentViewController().unwrap().view();
        let popover_window = view.window();
        let content_on_screen = popover_window.as_ref().map(|window| window.convertRectToScreen(view.convertRect_toView(view.bounds(), None)));
        let gpui_frame = cx.update(|cx| popover.window.update(cx, |_, window, _| ns_window(window).unwrap().frame()).unwrap());
        println!(
            "RESULT popover shown={} popoverWindow={:?} contentRect={:?} gpuiWindowFrame={:?}",
            popover.is_shown(),
            popover_window.as_ref().map(|window| window.class().name().to_string_lossy().to_string()),
            content_on_screen,
            gpui_frame
        );
        list_windows("popover-shown");
        if let Some(window) = popover_window.as_ref() {
            capture("popover", window);
        }
        cx.update(|cx| popover.window.update(cx, |_, window, _| capture("content", &ns_window(window).unwrap())).unwrap());
        cx.background_executor().timer(Duration::from_millis(2500)).await;
        // The content follows a size change, as the Swift popover follows its SwiftUI content.
        popover.set_content_size(size(px(320.0), px(260.0)));
        cx.background_executor().timer(Duration::from_millis(900)).await;
        let gpui_frame = cx.update(|cx| popover.window.update(cx, |_, window, _| ns_window(window).unwrap().frame()).unwrap());
        println!("RESULT after resize to 320x260: gpuiWindowFrame={gpui_frame:?} popover contentSize={:?}", popover.popover.contentSize());
        popover.close();
        cx.background_executor().timer(Duration::from_millis(900)).await;
        println!("RESULT after close: shown={} on_close count={}", popover.is_shown(), closed.borrow());
        list_windows("after-close");
        // A second show must work as the first.
        popover.show(&button);
        cx.background_executor().timer(Duration::from_millis(900)).await;
        println!("RESULT shown again={}", popover.is_shown());
        popover.close();
        cx.background_executor().timer(Duration::from_millis(700)).await;
        NSStatusBar::systemStatusBar().removeStatusItem(&item);
        println!("DONE");
        let _ = cx.update(|cx| cx.quit());
    })
    .detach();
}

fn frontmost_app() -> String {
    objc2_app_kit::NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .and_then(|app| app.localizedName())
        .map_or_else(|| "?".into(), |name| name.to_string())
}

/// `overlay`: the dictation overlay's panel. `key-panel`: the Push-to-Act pop-up's.
fn panel_probe_kind(key: bool, cx: &mut App) {
    let mtm = MainThreadMarker::new().unwrap();
    let before = frontmost_app();
    let bounds = Bounds::new(point(px(400.0), px(300.0)), if key { size(px(440.0), px(200.0)) } else { size(px(274.0), px(84.0)) });
    let opened = gpui_kit::open_window(untype::shell::panel::panel_options(bounds), cx, move |window, cx| {
        let raw = ns_window(window).unwrap();
        println!(
            "RESULT gpui PopUp as opened: class={} styleMask={} level={} collectionBehavior={} canBecomeKey={} canBecomeMain={} shadow={}",
            raw.class().name().to_string_lossy(),
            raw.styleMask().0,
            raw.level(),
            raw.collectionBehavior().0,
            raw.canBecomeKeyWindow(),
            raw.canBecomeMainWindow(),
            raw.hasShadow()
        );
        cx.new(|_| PanelContent { key })
    });
    cx.spawn(async move |cx| {
        let Ok((handle, _)) = opened.await else { return };
        let panel = cx
            .update(|cx| {
                handle.update(cx, |_, window, _| {
                    if key { untype::shell::panel::make_key_panel(window) } else { untype::shell::panel::make_overlay_panel(window, true) }
                })
            })
            .unwrap()
            .unwrap();
        if key {
            panel.makeKeyAndOrderFront(None);
        } else {
            panel.orderFrontRegardless();
        }
        cx.background_executor().timer(Duration::from_millis(1500)).await;
        let app = NSApplication::sharedApplication(mtm);
        println!(
            "RESULT panel set up: class={} styleMask={} level={} collectionBehavior={} key={} main={} canBecomeKey={} canBecomeMain={} shadow={} ignoresMouse={} visible={} frame={:?}",
            panel.class().name().to_string_lossy(),
            panel.styleMask().0,
            panel.level(),
            panel.collectionBehavior().0,
            panel.isKeyWindow(),
            panel.isMainWindow(),
            panel.canBecomeKeyWindow(),
            panel.canBecomeMainWindow(),
            panel.hasShadow(),
            panel.ignoresMouseEvents(),
            panel.isVisible(),
            panel.frame()
        );
        println!("RESULT app active={} frontmost before={before:?} after={:?}", app.isActive(), frontmost_app());
        capture("panel", &panel);
        cx.background_executor().timer(Duration::from_millis(1500)).await;
        // GPUI still draws and resizes the window after the style and class change.
        panel.setFrame_display(objc2_foundation::NSRect::new(panel.frame().origin, objc2_foundation::NSSize::new(panel.frame().size.width, panel.frame().size.height + 40.0)), true);
        cx.background_executor().timer(Duration::from_millis(700)).await;
        let viewport = cx.update(|cx| handle.update(cx, |_, window, _| window.viewport_size()).unwrap());
        println!("RESULT after setFrame +40: gpui viewport {viewport:?} frame {:?}", panel.frame().size);
        capture("panel-resized", &panel);
        cx.background_executor().timer(Duration::from_millis(1200)).await;
        println!("DONE");
        let _ = cx.update(|cx| cx.quit());
    })
    .detach();
}

struct PanelContent {
    key: bool,
}
impl Render for PanelContent {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // The overlay's shape: its own rounded fill on a clear window, to the very corners.
        div().size_full().rounded(px(if self.key { 16.0 } else { 6.0 })).bg(rgb(0x1C1C1E)).child(
            div().absolute().top_0().left_0().w(px(6.0)).h(px(6.0)).bg(rgb(0xFF0000)),
        )
    }
}

struct PopoverContent;
impl Render for PopoverContent {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::of(window);
        // No background: the popover's material shows through the transparent GPUI window.
        div()
            .size_full()
            .p(px(14.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(swift_text("untype", SystemFont::system(13.0).weight(Weight::Semibold), to_hsla(palette.primary)))
            .child(swift_text("GPUI content in a real NSPopover", SystemFont::system(11.0), to_hsla(palette.secondary)))
            .child(div().w(px(120.0)).h(px(28.0)).rounded(px(6.0)).bg(to_hsla(palette.accent)))
    }
}

fn panel_probe(save: bool, cx: &mut App) {
    let opened = gpui_kit::open_window(options(300.0, 200.0, 420.0, 260.0), cx, |_, cx| cx.new(|_| Plain { label: "panel probe", fill: 0xECECEC }));
    cx.spawn(async move |cx| {
        let Ok((handle, _)) = opened.await else { return };
        cx.update(|cx| cx.activate(true));
        cx.background_executor().timer(Duration::from_millis(800)).await;
        after_delay_in_common_modes(2.0, || {
            let Some(panel) = open_modal_panel() else {
                println!("RESULT no panel is open");
                return;
            };
            let mtm = MainThreadMarker::new().unwrap();
            let app = NSApplication::sharedApplication(mtm);
            println!(
                "RESULT panel class={} visible={} modalWindow={} title={:?} prompt={:?} message={:?} name={:?} frame={:?}",
                panel.class().name().to_string_lossy(),
                panel.isVisible(),
                app.modalWindow().is_some_and(|modal| modal.windowNumber() == panel.windowNumber()),
                panel.title().to_string(),
                panel.prompt().to_string(),
                panel.message().to_string(),
                panel.nameFieldStringValue().to_string(),
                panel.frame()
            );
            capture("panel", &panel);
        });
        after_delay_in_common_modes(4.5, || {
            if let Some(panel) = open_modal_panel() {
                unsafe { panel.cancel(None) };
                println!("RESULT cancelled the panel");
            }
        });
        let _ = cx.update(|cx| {
            handle.update(cx, |_, window, cx| {
                if save {
                    save_panel(
                        SavePanelOptions {
                            title: Some("Export".into()),
                            message: Some("Choose where to save the transcript".into()),
                            prompt: Some("Export".into()),
                            name_field: Some("untype-history.json".into()),
                            can_create_directories: true,
                            directory: Some(std::env::temp_dir()),
                            allowed_extensions: vec!["json".into()],
                        },
                        window,
                        cx,
                        |path, _, _| println!("RESULT save_panel on_done {path:?}"),
                    );
                } else {
                    open_panel(
                        OpenPanelOptions {
                            message: Some("Choose the folder of your prompts".into()),
                            prompt: Some("Choose".into()),
                            can_choose_directories: true,
                            can_create_directories: true,
                            directory: Some(std::env::temp_dir()),
                            ..Default::default()
                        },
                        window,
                        cx,
                        |paths, _, _| println!("RESULT open_panel on_done {paths:?}"),
                    );
                }
            })
        });
        cx.background_executor().timer(Duration::from_millis(6500)).await;
        println!("DONE");
        let _ = cx.update(|cx| cx.quit());
    })
    .detach();
}

struct TextProbe {
    selectable: NativeText,
}

impl Render for TextProbe {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::of(window);
        let fill = palette.window_background;
        self.selectable.set_backing(fill, cx);
        div()
            .size_full()
            .bg(fill)
            .relative()
            // Left: GPUI glyphs on TextKit's line breaks. Right: the same text as a selectable label.
            .child(div().absolute().left(px(20.0)).top(px(20.0)).child(swift_text_block(
                LONG,
                SwiftTextStyle::Caption.font(),
                to_hsla(palette.secondary),
                300.0,
                TextAlignment::Leading,
            )))
            .child(div().absolute().left(px(420.0)).top(px(20.0)).child(self.selectable.element()))
    }
}

fn text_probe(cx: &mut App) {
    let opened = gpui_kit::open_window(options(300.0, 200.0, 760.0, 300.0), cx, |window, cx| {
        cx.new(|cx| {
            let palette = Palette::of(window);
            let selectable =
                native_selectable_text(LONG, &SwiftTextStyle::Caption.font().ns_font(), palette.secondary, 300.0, window, cx).expect("label");
            TextProbe { selectable }
        })
    });
    cx.spawn(async move |cx| {
        let Ok((handle, probe)) = opened.await else { return };
        cx.update(|cx| cx.activate(true));
        cx.background_executor().timer(Duration::from_millis(1200)).await;
        let _ = cx.update(|cx| {
            handle.update(cx, |_, window, cx| {
                let lines = textkit_lines(LONG, &SwiftTextStyle::Caption.font().ns_font(), 300.0);
                println!("RESULT textkit lines {}: {:?}", lines.len(), lines.iter().map(|line| line.len()).collect::<Vec<_>>());
                let probe = probe.read(cx);
                println!("RESULT selectable label frame {:?} (lines x 13 = {})", probe.selectable.control.frame().size, lines.len() as f32 * 13.0);
                capture("text", &ns_window(window).unwrap());
            })
        });
        cx.background_executor().timer(Duration::from_millis(2000)).await;
        println!("DONE");
        let _ = cx.update(|cx| cx.quit());
    })
    .detach();
}

fn main() {
    let probe = std::env::var("PROBE").expect("set PROBE (see the top of this file)");
    let appearance = std::env::var("PROBE_APPEARANCE").ok();
    gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(move |cx| {
        gpui_kit::init(cx);
        bind_focus_traversal_keys(cx);
        cx.set_activation_policy(ActivationPolicy::Accessory);
        if let (Some(name), Some(mtm)) = (appearance.as_deref(), MainThreadMarker::new()) {
            let wanted = if name == "dark" { Appearance::Dark } else { Appearance::Light };
            NSApplication::sharedApplication(mtm).setAppearance(Some(&wanted.ns_appearance()));
        }
        // A probe that hangs must not stay on the screen.
        quit_after(25.0);
        match probe.as_str() {
            "menu-context" => menu_probe("menu-context", cx),
            "menu-popup" => menu_probe("menu-popup", cx),
            "menu-pulldown" => menu_probe("menu-pulldown", cx),
            "sheet-own" => sheet_probe(true, cx),
            "sheet-dialog" => sheet_probe(false, cx),
            "popover" => popover_probe(cx),
            "panel-open" => panel_probe(false, cx),
            "panel-save" => panel_probe(true, cx),
            "text" => text_probe(cx),
            "overlay" => panel_probe_kind(false, cx),
            "key-panel" => panel_probe_kind(true, cx),
            other => panic!("unknown PROBE {other}"),
        }
    });
}
