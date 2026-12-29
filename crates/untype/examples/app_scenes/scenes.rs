//! See `../app_scenes.rs`.

#[path = "../../../untype-mac/tests/ui_model_support/mod.rs"]
mod ui_model_support;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use gpui_kit::{App, WindowingRequest};
use objc2::MainThreadMarker;
use objc2::runtime::NSObjectProtocol as _;
use objc2::MainThreadOnly as _;
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSBox, NSBoxType, NSColor, NSTitlePosition, NSWindow, NSWindowStyleMask,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSBundle, NSPoint, NSProcessInfo, NSRect, NSSize, NSUserDefaults};
use serde_json::json;
use ui_model_support::Player;
use untype::app::caret_indicator::GpuiCaretPanel;
use untype::app::clock;
use untype::app::hosted_window::{GpuiAppWindow, HostedWindow, NSApplicationActivation, OnClose, open_view, screens, window_options};
use untype::app::main_thread;
use untype::app::menu_bar_item::GpuiMenuBarItem;
use untype::app::overlay_system::{GpuiOverlaySystem, OverlayModel};
use untype::app::push_to_act::GpuiPushToActSystem;
use untype::app::windows::main_spec;
use untype::design::{Appearance, SystemFont, swift_text};
use untype::shell::after_delay_in_common_modes;
use untype_mac::caret_indicator::CaretIndicatorLayout;
use untype_mac::push_to_act_panel::{
    KeyPress, PushToActPanel, PushToActPanelContent, PushToActPanelController, PushToActPanelRequest, PushToActPanelSystem,
};
use untype_mac::selection_hotkey::PushToActChoice;
use untype_mac::untype_menu_bar_controller::{MenuBarPanelTab, UntypeMenuBarController};
use untype_mac::untype_overlay_controller::{
    CaretIndicatorPanel as _, Cancel, NamingKeys, OverlayNotice, OverlayPanel, OverlaySystem, ProcessingLine, ScreenInfo,
    UntypeOverlayController, UntypeOverlayModel,
};
use untype_mac::untype_ui_model::UntypeUIModel;

/// 2026-12-27 10:30:00 in Athens.
const FIXED_DATE: i64 = 1_798_360_200;

/// The real panel, with a scripted mouse and without the mouse poll and the key tap.
struct SceneOverlay {
    mouse: Mutex<CGPoint>,
    panel: Mutex<Option<Arc<dyn OverlayPanel>>>,
}

struct SceneKeys;

impl NamingKeys for SceneKeys {
    fn start(&self) -> bool {
        true
    }
    fn stop(&self) {}
}

impl OverlaySystem for SceneOverlay {
    fn make_panel(&self, controller: &Arc<UntypeOverlayController>, size: CGSize) -> Arc<dyn OverlayPanel> {
        let panel = GpuiOverlaySystem.make_panel(controller, size);
        *self.panel.lock().unwrap() = Some(panel.clone());
        panel
    }
    fn mouse_location(&self) -> CGPoint {
        *self.mouse.lock().unwrap()
    }
    fn screens(&self) -> Vec<ScreenInfo> {
        GpuiOverlaySystem.screens()
    }
    fn main_screen(&self) -> Option<ScreenInfo> {
        GpuiOverlaySystem.main_screen()
    }
    fn make_naming_keys(&self, _: Arc<dyn Fn(bool) + Send + Sync>) -> Option<Arc<dyn NamingKeys>> {
        Some(Arc::new(SceneKeys))
    }
    fn every(&self, _: f64, _: Arc<dyn Fn() + Send + Sync>) -> Cancel {
        Arc::new(|| {})
    }
}

/// "finalizing" without following the caret of the app in front.
struct NoLine;

impl ProcessingLine for NoLine {
    fn start(&self) {}
    fn stop(&self) {}
    fn set_on_visibility_change(&self, _: Option<Arc<dyn Fn(bool) + Send + Sync>>) {}
}

/// What a scene keeps until the end.
type Kept = Rc<RefCell<Vec<Box<dyn std::any::Any>>>>;

thread_local! {
    /// A window was named for its picture.
    static ANNOUNCED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn announce(name: &str, window: &NSWindow) {
    ANNOUNCED.set(true);
    let frame = window.frame();
    println!(
        "WINDOW {} {}x{} key={} main={} level={} styleMask={} collectionBehavior={} hasShadow={}",
        window.windowNumber(),
        frame.size.width,
        frame.size.height,
        window.isKeyWindow(),
        window.isMainWindow(),
        window.level(),
        window.styleMask().0,
        window.collectionBehavior().0,
        window.hasShadow()
    );
    println!("CAPTURE {name} {}", window.windowNumber());
}

fn overlay_window() -> Option<objc2::rc::Retained<NSWindow>> {
    let mtm = MainThreadMarker::new().unwrap();
    NSApplication::sharedApplication(mtm)
        .windows()
        .iter()
        .find(|window| window.isVisible() && window.isKindOfClass(objc2::class!(NSPanel)) && window.level() != 0)
}

fn overlay_scene(name: &str, model: &Arc<UntypeUIModel>, kept: &Kept) {
    let date = clock::now();
    let system = Arc::new(SceneOverlay { mouse: Mutex::new(CGPoint::new(1.0, 1.0)), panel: Mutex::new(None) });
    let overlay_model: Arc<dyn UntypeOverlayModel> = Arc::new(OverlayModel(Arc::downgrade(model)));
    let overlay = UntypeOverlayController::new(Arc::downgrade(&overlay_model), system.clone(), Arc::new(NoLine));
    match name {
        "overlay-recording" | "overlay-tooltip" => overlay.show("recording"),
        "overlay-handsfree" => {
            overlay.show("recording");
            overlay.set_hands_free_hint(Some("⏎ send · ⌃` type · esc discard"));
        }
        "overlay-processing" => overlay.show("finalizing"),
        "overlay-notice" => overlay.show_notice(OverlayNotice { seconds: 60.0, ..OverlayNotice::new("Select some text first") }),
        "overlay-notice-detail" => overlay.show_notice(OverlayNotice {
            seconds: 60.0,
            detail: Some("The language model's key was refused".to_string()),
            ..OverlayNotice::new("Refine did not run")
        }),
        "overlay-saved" => overlay.show_notice(OverlayNotice {
            seconds: 60.0,
            detail: Some("2026-12-27 10.30 Weekly sync".to_string()),
            action: Some(Arc::new(|| {})),
            rename_action: Some(Arc::new(|| {})),
            rename_label: "Rename".to_string(),
            ..OverlayNotice::new("Meeting saved")
        }),
        "overlay-saved-long" | "overlay-saved-longer" => {
            let more = if name == "overlay-saved-longer" { ", and what is left of the migration to the new data centre" } else { "" };
            overlay.show_notice(OverlayNotice {
                seconds: 60.0,
                detail: Some(format!("2026-12-27 10.30 Quarterly planning with the platform and the payments teams{more}")),
                action: Some(Arc::new(|| {})),
                rename_action: Some(Arc::new(|| {})),
                ..OverlayNotice::new("Meeting saved")
            });
        }
        "overlay-notice-long" => overlay.show_notice(OverlayNotice {
            seconds: 60.0,
            ..OverlayNotice::new("The selected text could not be read from this application, select it again")
        }),
        "overlay-naming-long" => {
            overlay.show_naming();
            overlay.set_naming_heard("Quarterly planning with the platform and the payments teams, and what is left of the migration to the new data centre");
        }
        "overlay-meeting" | "overlay-tray-attach" => overlay.set_meeting(Some(date - std::time::Duration::from_secs(75))),
        "overlay-reminder" => {
            overlay.show_reminder("reference-meeting", "Starting now", "Weekly sync with the platform team", "10:30 – 11:00");
        }
        "overlay-naming" => {
            overlay.show_naming();
            overlay.set_naming_heard("Weekly sync");
        }
        _ => overlay.show("idle"),
    }
    // The mouse on the Refine chip (72, 71 from the top left), then beside the chips.
    let hover = matches!(name, "overlay-tooltip") || name.starts_with("overlay-tray");
    if hover {
        let (moved, system) = (overlay.clone(), system.clone());
        let away = name == "overlay-tray";
        after_delay_in_common_modes(0.5, move || {
            let frame = system.panel.lock().unwrap().as_ref().unwrap().frame();
            let at = |x: f64, y: f64| CGPoint::new(frame.origin.x + x, frame.origin.y + frame.size.height - y);
            *system.mouse.lock().unwrap() = at(72.0, 71.0);
            moved.follow_mouse();
            if away {
                *system.mouse.lock().unwrap() = at(30.0, 72.0);
                moved.follow_mouse();
            }
        });
    }
    // On another control of the tray, by the frame it reported once the tray was drawn.
    let control = match name {
        "overlay-tray-attach" => Some("attach"),
        "overlay-tray-record" => Some("meeting"),
        _ => None,
    };
    if let Some(key) = control {
        let (moved, system) = (overlay.clone(), system.clone());
        after_delay_in_common_modes(0.8, move || {
            let frame = system.panel.lock().unwrap().as_ref().unwrap().frame();
            let control = moved.chip_frame(key).unwrap();
            *system.mouse.lock().unwrap() = CGPoint::new(
                frame.origin.x + control.origin.x + 4.0,
                frame.origin.y + frame.size.height - control.origin.y - 4.0,
            );
            moved.follow_mouse();
        });
    }
    kept.borrow_mut().push(Box::new((overlay, overlay_model)));
    let name = name.to_string();
    after_delay_in_common_modes(1.3, move || {
        if let Some(window) = overlay_window() {
            announce(&name, &window);
        }
    });
}

fn push_to_act_scene(name: &str, model: &Arc<UntypeUIModel>, kept: &Kept) {
    let system = Arc::new(ScenePushToAct { on_key_down: Mutex::new(None) });
    let controller = PushToActPanelController::new(system.clone());
    let translate = matches!(name, "push-to-act-translate" | "push-to-act-toggled-off");
    let mut choice = PushToActChoice::new(&model.settings(), translate, false);
    choice.refine = translate;
    choice.translate = translate;
    let content = PushToActPanelContent {
        choice,
        selected_text: if translate {
            "Καλημέρα σας, σας στέλνω την αναθεωρημένη προσφορά."
        } else {
            "Please find attached the revised offer. We kept the delivery date and changed the payment terms as discussed on Tuesday."
        }
        .to_string(),
        whole_field_name: translate.then(|| "whole field".to_string()),
        primary_model: "gpt-5.4".to_string(),
        alternative_model: translate.then(|| "claude-sonnet-4-5".to_string()),
        alternative2_model: None,
    };
    controller.show(content, Box::new(|_| {}), Box::new(|| println!("NOTE push-to-act cancelled (the panel lost the keyboard)")));
    // Two scenes change the choice while the panel is open, by the handler of its keys.
    if name.starts_with("push-to-act-toggled") {
        let keys: &[&str] = if translate { &["r", "t"] } else { &["r"] };
        after_delay_in_common_modes(0.6, move || {
            let press = system.on_key_down.lock().unwrap().clone().unwrap();
            for key in keys {
                press(&KeyPress { key_code: 1, characters_ignoring_modifiers: Some(key.to_string()), ..Default::default() });
            }
        });
    }
    // A window of four colours behind the panel: a material shows what is behind it only when the
    // two are captured together (`over.swift`).
    if name == "push-to-act-over" {
        after_delay_in_common_modes(0.5, || {
            let Some(panel) = overlay_window() else { return };
            let frame = panel.frame();
            let mtm = MainThreadMarker::new().unwrap();
            let around = NSRect::new(
                NSPoint::new(frame.origin.x - 40.0, frame.origin.y - 40.0),
                NSSize::new(frame.size.width + 80.0, frame.size.height + 80.0),
            );
            let back = unsafe {
                NSWindow::initWithContentRect_styleMask_backing_defer(
                    NSWindow::alloc(mtm),
                    around,
                    NSWindowStyleMask::Borderless,
                    NSBackingStoreType::Buffered,
                    false,
                )
            };
            unsafe { back.setReleasedWhenClosed(false) };
            let content = back.contentView().unwrap();
            for (index, (r, g, b)) in [(1.0, 0.0, 0.0), (1.0, 1.0, 1.0), (0.0, 0.0, 1.0), (0.0, 0.0, 0.0)].into_iter().enumerate() {
                let width = around.size.width / 4.0;
                let stripe = NSBox::initWithFrame(
                    NSBox::alloc(mtm),
                    NSRect::new(NSPoint::new(index as f64 * width, 0.0), NSSize::new(width, around.size.height)),
                );
                stripe.setBoxType(NSBoxType::Custom);
                stripe.setTitlePosition(NSTitlePosition::NoTitle);
                stripe.setBorderWidth(0.0);
                stripe.setFillColor(&NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, 1.0));
                content.addSubview(&stripe);
            }
            back.orderFrontRegardless();
            println!("BACK {}", back.windowNumber());
            std::mem::forget(back);
        });
    }
    if std::env::var("SCENE_CANCEL").is_ok() {
        let cancelled = controller.clone();
        after_delay_in_common_modes(1.8, move || cancelled.cancel());
    }
    kept.borrow_mut().push(Box::new(controller));
    let name = name.to_string();
    after_delay_in_common_modes(1.3, move || {
        if let Some(window) = overlay_window() {
            announce(&name, &window);
        }
    });
}

/// The real panels, with a hand on the key handler they are given: a scene presses a key by calling
/// it. No event is made, for this window or any other.
struct ScenePushToAct {
    on_key_down: Mutex<Option<Arc<dyn Fn(&KeyPress) -> bool + Send + Sync>>>,
}

impl PushToActPanelSystem for ScenePushToAct {
    fn make_panel(&self, request: PushToActPanelRequest) -> Arc<dyn PushToActPanel> {
        *self.on_key_down.lock().unwrap() = Some(request.on_key_down.clone());
        GpuiPushToActSystem.make_panel(request)
    }
    fn mouse_location(&self) -> CGPoint {
        GpuiPushToActSystem.mouse_location()
    }
    fn screens(&self) -> Vec<ScreenInfo> {
        GpuiPushToActSystem.screens()
    }
    fn main_screen(&self) -> Option<ScreenInfo> {
        GpuiPushToActSystem.main_screen()
    }
    fn beep(&self) {
        println!("NOTE beep");
    }
}

struct Empty;

impl gpui_kit::Render for Empty {
    fn render(&mut self, _: &mut gpui_kit::Window, _: &mut gpui_kit::Context<Self>) -> impl gpui_kit::IntoElement {
        swift_text("", SystemFont::system(13.0), gpui_kit::transparent_black())
    }
}

fn menu_bar(model: &Arc<UntypeUIModel>, kept: &Kept) -> (Arc<UntypeMenuBarController>, Arc<GpuiMenuBarItem>) {
    use gpui_kit::AppContext as _;
    let spec = main_spec(&model.settings());
    let window = GpuiAppWindow::new(&spec, OnClose::Hide, open_view(window_options(&spec), |_, cx| cx.new(|_| Empty)));
    let item = GpuiMenuBarItem::new(model.clone());
    let controller = Arc::new(UntypeMenuBarController::new(
        Arc::new(window),
        item.clone(),
        Arc::new(NSApplicationActivation),
        NSUserDefaults::standardUserDefaults(),
        Arc::new(|_| {}),
        Arc::new(|| {}),
    ));
    item.set_controller(&controller);
    kept.borrow_mut().push(Box::new((controller.clone(), item.clone())));
    (controller, item)
}

fn menu_bar_scene(name: &str, model: &Arc<UntypeUIModel>, kept: &Kept) {
    let (controller, item) = menu_bar(model, kept);
    let shown = item.clone();
    let (operators, name) = (name == "menubar-operators", name.to_string());
    after_delay_in_common_modes(0.7, move || {
        controller.status_item_clicked(false, false);
        when(
            {
                let item = shown.clone();
                move || item.popover().is_some_and(|popover| popover.is_shown())
            },
            move || {
                if operators {
                    select_operators(&shown);
                }
                announce_menu_bar(name, shown);
            },
        );
    });
}

fn select_operators(item: &Arc<GpuiMenuBarItem>) {
    let popover = item.popover().unwrap();
    main_thread::with_app(|cx| {
        popover.window.update(cx, |root, _, cx| {
            let root = root.downcast::<gpui_kit::base::Root>().unwrap();
            let view = root.read(cx).view().clone();
            let panel = view.downcast::<untype::app::menu_bar_panel::UntypeMenuBarPanel>().unwrap();
            panel.update(cx, |panel, cx| panel.select_tab(MenuBarPanelTab::Operators, cx));
        })
    })
    .unwrap()
    .unwrap();
}

/// Runs `then` when `holds`, looked at every 50 ms for at most 20 s. On a busy machine timers set at
/// the start all come at once, before what the first of them asked for.
fn when(holds: impl Fn() -> bool + 'static, then: impl FnOnce() + 'static) {
    fn look(holds: Box<dyn Fn() -> bool>, then: Box<dyn FnOnce()>, left: usize) {
        if left == 0 || holds() {
            return then();
        }
        after_delay_in_common_modes(0.05, move || look(holds, then, left - 1));
    }
    look(Box::new(holds), Box::new(then), 400);
}

fn announce_menu_bar(name: String, item: Arc<GpuiMenuBarItem>) {
    after_delay_in_common_modes(1.3, move || {
        let popover = item.popover().unwrap();
        println!("RESULT popover shown={}", popover.is_shown());
        let content = main_thread::with_app(|cx| popover.window.update(cx, |_, window, _| untype::shell::ns_window(window)));
        let content = content.unwrap().unwrap().unwrap();
        if let Some(window) = content.parentWindow() {
            announce(&name, &window);
        }
        announce(&format!("{name}-content"), &content);
        let button = item.button().unwrap();
        println!("RESULT icon template={} toolTip={:?}", button.image().unwrap().isTemplate(), button.toolTip().map(|tip| tip.to_string()));
    });
}

fn status_menu_scene(name: &str, model: &Arc<UntypeUIModel>, kept: &Kept) {
    let (controller, _item) = menu_bar(model, kept);
    after_delay_in_common_modes(0.7, move || controller.status_item_clicked(true, false));
    let name = name.to_string();
    after_delay_in_common_modes(1.6, move || {
        let mtm = MainThreadMarker::new().unwrap();
        for window in NSApplication::sharedApplication(mtm).windows().iter() {
            if window.isVisible() && window.class().name().to_string_lossy().contains("Menu") {
                announce(&name, &window);
            }
        }
    });
}

fn caret_scene(name: &str, kept: &Kept) {
    let panel = GpuiCaretPanel::new();
    let caret = CGRect::new(CGPoint::new(600.0, 400.0), CGSize::new(2.0, 18.0));
    let screens = screens();
    let visible: Vec<CGRect> = screens.iter().map(|screen| screen.visible_frame).collect();
    if let Some(frame) = CaretIndicatorLayout::frame(caret, screens[0].frame.size.height, &visible) {
        panel.set_frame(frame);
    }
    panel.order_front_regardless();
    let host: Rc<HostedWindow> = panel.host().clone();
    kept.borrow_mut().push(Box::new(panel));
    let name = name.to_string();
    after_delay_in_common_modes(1.0, move || announce(&name, &host.ns_window().unwrap()));
}

fn settings(name: &str, appearance: &str) -> serde_json::Value {
    let mut settings = json!({
        "provider": "soniox", "llmProvider": "azure-openai", "llmModel": "gpt-5.4",
        "hotkeyEnabled": false, "focusedInput": false, "appearance": appearance,
    });
    let on: &[&str] = match name {
        "overlay-idle" | "menubar-overlay-visible" => &["overlayAlwaysVisible"],
        "overlay-idle-operators" => &["overlayAlwaysVisible", "refine", "translate", "focusedInput"],
        "overlay-recording" | "overlay-processing" | "overlay-tooltip" | "menubar-operators" => &["refine", "focusedInput"],
        "overlay-handsfree" => &["focusedInput"],
        "overlay-tray" | "overlay-tray-hover" => &["overlayAlwaysVisible", "refine", "focusedInput"],
        "overlay-tray-attach" | "overlay-tray-record" => &["overlayAlwaysVisible"],
        "menubar-recording" => &["hotkeyEnabled"],
        _ => &[],
    };
    for key in on {
        settings[*key] = true.into();
    }
    settings
}

fn run(name: String, appearance: Appearance, home: String, cx: &mut App) {
    gpui_kit::init(cx);
    untype::design::bind_focus_traversal_keys(cx);
    main_thread::install(cx);
    let mtm = MainThreadMarker::new().unwrap();
    NSApplication::sharedApplication(mtm).setAppearance(Some(&appearance.ns_appearance()));

    let mut player = Player::new(&home, &json!({
        "name": name,
        "settings": settings(&name, appearance.as_str()),
        "cfg": {"auto.recorder.start": null},
        "env": "SONIOX_API_KEY=scene\nAZURE_OPENAI_API_KEY=scene\nAZURE_OPENAI_ENDPOINT=https://scene.invalid\nAZURE_OPENAI_DEPLOYMENT=gpt-5.4\n",
    }));
    if name == "menubar-recording" {
        player.step(json!({"op": "configure"}));
        let started = player.step(json!({"op": "meeting"}));
        let state = player.model().state();
        assert!(state.meeting_recording && !state.meeting_busy, "{:?}", started.log);
    }
    let model = player.model().clone();
    if name == "overlay-idle-operators" {
        model.toggle_pinned_operator("R");
        model.toggle_pinned_operator("I");
    }
    let kept: Kept = Rc::default();
    match name.as_str() {
        "caret-indicator" => caret_scene(&name, &kept),
        "status-menu" => status_menu_scene(&name, &model, &kept),
        name if name.starts_with("overlay") => overlay_scene(name, &model, &kept),
        name if name.starts_with("menubar") => menu_bar_scene(name, &model, &kept),
        name if name.starts_with("push-to-act") => push_to_act_scene(name, &model, &kept),
        _ => panic!("no scene {name}"),
    }
    std::mem::forget((player, kept));
    let seconds = std::env::var("SCENE_SECONDS").ok().and_then(|seconds| seconds.parse().ok()).unwrap_or(3.5_f64);
    // From the moment the picture can be taken; a second is for taking it.
    when(|| ANNOUNCED.get(), move || {
        after_delay_in_common_modes(f64::max(seconds - 1.6, 1.0), || {
            empty_defaults();
            println!("DONE");
            std::process::exit(0);
        });
    });
}

/// The defaults are not in the scene's home: they go to the user's Library under the name of this
/// process or of its bundle. Nothing of a scene is left there.
fn empty_defaults() {
    let bundle = NSBundle::mainBundle().bundleIdentifier();
    let domain = bundle.unwrap_or_else(|| NSProcessInfo::processInfo().processName());
    let name = domain.to_string();
    assert!(name == "com.local.untype-scenes" || name == "app_scenes", "not a domain of the scenes: {name}");
    let defaults = NSUserDefaults::standardUserDefaults();
    defaults.removePersistentDomainForName(&domain);
    defaults.synchronize();
}

pub fn main() {
    let home = std::env::var("CFFIXED_USER_HOME").unwrap_or_default();
    assert!(home.contains("untype-scenes"), "set CFFIXED_USER_HOME to a new folder with `untype-scenes` in its name");
    let name = std::env::var("SCENE").expect("SCENE");
    let appearance = match std::env::var("SCENE_APPEARANCE").as_deref() {
        Ok("dark") => Appearance::Dark,
        _ => Appearance::Light,
    };
    let uptime: f64 = std::env::var("SCENE_UPTIME").map_or(1000.0, |uptime| uptime.parse().unwrap());
    let date = jiff::Timestamp::from_nanosecond(i128::from(FIXED_DATE) * 1_000_000_000 + ((uptime - 1000.0) * 1e9).round() as i128);
    clock::freeze(Some((uptime, date.unwrap())));
    empty_defaults();
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let _entered = runtime.enter();
    gpui_kit::application()
        .with_windowing(WindowingRequest::Headless)
        .with_quit_mode(gpui_kit::QuitMode::Explicit)
        .run(move |cx| run(name, appearance, home, cx));
}
