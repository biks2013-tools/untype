//! Port of `UntypeSettingsWindowController` (UntypeSettingsWindow.swift 9-61, 1420-1432) for GPUI.
//! The rules are `untype_mac::pane_scroll_memory::UntypeSettingsWindowController`; here is the
//! window it asks for.
//!
//! PORT-NOTE: GPUI opens a window asynchronously and closing one destroys it. The Swift window is
//! kept (`isReleasedWhenClosed = false`): its drafts survive a close. So the close button orders
//! the window out after the closing rule ran, and calls that come before the window is open wait
//! for it.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use dispatch2::MainThreadBound;
use gpui_kit::{App, AppContext, AsyncApp, Bounds, Entity, TitlebarOptions, WindowBounds, WindowOptions, point, px, size};
use objc2::rc::Retained;
use objc2::{MainThreadMarker, Message};
use objc2_app_kit::{NSWindow, NSWindowCollectionBehavior, NSWindowTitleVisibility};
use objc2_foundation::{NSString, NSUserDefaults};
use untype_mac::main_queue::main_hop;
use untype_mac::pane_scroll_memory::{PaneScrollView, SettingsTabModel, UntypePaneScrollStore, UntypeSettingsWindowController};
use untype_mac::untype_menu_bar_controller::{AppActivation, AppWindow};
use untype_mac::untype_ui_model::UntypeUIModel;

use super::context::SettingsHost;
use super::sheets::SettingsSheets;
use super::view::UntypeSettingsView;
use crate::shell::ns_window;

/// The Mac untype runs on.
pub struct MacSettingsHost;

impl SettingsHost for MacSettingsHost {
    fn screen_recording_granted(&self) -> Arc<dyn Fn() -> bool + Send + Sync> {
        Arc::new(|| {
            #[link(name = "CoreGraphics", kind = "framework")]
            unsafe extern "C" {
                fn CGPreflightScreenCaptureAccess() -> bool;
            }
            // SAFETY: takes nothing, may be called on any thread; it never asks the user.
            unsafe { CGPreflightScreenCaptureAccess() }
        })
    }

    fn open_url(&self, url: &str) {
        untype_mac::workspace::open_address(url);
    }

    fn reveal(&self, path: &Path) {
        untype_mac::workspace::reveal(path);
    }
}

/// `model.settingsTab`.
struct Tab(Arc<UntypeUIModel>);

impl SettingsTabModel for Tab {
    fn set_settings_tab(&self, tab: &str) {
        self.0.set_settings_tab(tab);
    }
}

type Waiting = Box<dyn FnOnce(&NSWindow)>;

/// The window once GPUI has opened it, and what was asked of it before.
#[derive(Default)]
struct Opened {
    window: Option<Retained<NSWindow>>,
    view: Option<Entity<UntypeSettingsView>>,
    waiting: Vec<Waiting>,
}

/// The `NSWindow` of the Settings window, for the controller.
struct SettingsAppWindow {
    opened: MainThreadBound<Rc<RefCell<Opened>>>,
}

impl SettingsAppWindow {
    fn opened(&self) -> &Rc<RefCell<Opened>> {
        self.opened.get(MainThreadMarker::new().expect("the Settings window is used on the main thread"))
    }

    /// Now, or when the window is open.
    ///
    /// AppKit answers some of these calls by calling GPUI's window back (it becomes key, it is
    /// resized), and the caller may be inside a GPUI update: the call goes through the main queue.
    fn call(&self, call: impl FnOnce(&NSWindow) + 'static) {
        self.opened().borrow_mut().waiting.push(Box::new(call));
        let opened = MainThreadBound::new(self.opened().clone(), MainThreadMarker::new().expect("main thread"));
        main_hop()(Box::new(move || {
            run_waiting(opened.get(MainThreadMarker::new().expect("the main queue runs on the main thread")));
        }));
    }
}

fn run_waiting(opened: &Rc<RefCell<Opened>>) {
    loop {
        let next = {
            let mut opened = opened.borrow_mut();
            match opened.window.clone() {
                Some(window) if !opened.waiting.is_empty() => Some((window, opened.waiting.remove(0))),
                _ => None,
            }
        };
        let Some((window, call)) = next else { return };
        call(&window);
    }
}

impl AppWindow for SettingsAppWindow {
    fn set_title(&self, title: &str) {
        let title = title.to_string();
        self.call(move |window| window.setTitle(&NSString::from_str(&title)));
    }
    fn move_to_active_space(&self) {
        self.call(|window| {
            window.setCollectionBehavior(window.collectionBehavior() | NSWindowCollectionBehavior::MoveToActiveSpace);
        });
    }
    fn make_key_and_order_front(&self) {
        self.call(|window| window.makeKeyAndOrderFront(None));
    }
    fn order_front_regardless(&self) {
        self.call(|window| window.orderFrontRegardless());
    }
    fn order_out(&self) {
        self.call(|window| window.orderOut(None));
    }
    fn close(&self) {
        self.call(|window| window.performClose(None));
    }
    fn is_key_window(&self) -> bool {
        self.opened().borrow().window.as_ref().is_some_and(|window| window.isKeyWindow())
    }
    fn set_frame_using_name(&self, name: &str) -> bool {
        // What `NSWindow` keeps under a name; asked before the window is open.
        let key = NSString::from_str(&format!("NSWindow Frame {name}"));
        let is_kept = NSUserDefaults::standardUserDefaults().stringForKey(&key).is_some();
        let name = name.to_string();
        self.call(move |window| {
            window.setFrameUsingName(&NSString::from_str(&name));
        });
        is_kept
    }
    fn set_frame_autosave_name(&self, name: &str) {
        let name = name.to_string();
        self.call(move |window| {
            window.setFrameAutosaveName(&NSString::from_str(&name));
        });
    }
    fn center(&self) {
        self.call(|window| window.center());
    }
}

/// The controller the closing window tells; filled once it exists.
type Closing = Rc<RefCell<Option<Arc<UntypeSettingsWindowController>>>>;

/// The Settings window of the app: made when it is first shown, then kept.
pub struct SettingsWindow {
    controller: Arc<UntypeSettingsWindowController>,
    opened: Rc<RefCell<Opened>>,
}

impl SettingsWindow {
    /// Nothing is shown yet. `app` is the app's activation (the launcher's); `bind_settings_keys`
    /// and `design::bind_focus_traversal_keys` must have been called.
    pub fn new(
        model: Arc<UntypeUIModel>,
        host: Rc<dyn SettingsHost>,
        sheets: SettingsSheets,
        app: Arc<dyn AppActivation>,
        cx: &App,
    ) -> Self {
        let mtm = MainThreadMarker::new().expect("GPUI runs on the main thread");
        let scroll_memory = UntypePaneScrollStore::new();
        let opened: Rc<RefCell<Opened>> = Rc::default();
        let closing: Closing = Rc::default();
        let make = {
            let (model, scroll_memory) = (model.clone(), scroll_memory.clone());
            let parts = MainThreadBound::new((opened.clone(), closing.clone(), host, sheets, cx.to_async()), mtm);
            Arc::new(move |_: &_| {
                let mtm = MainThreadMarker::new().expect("the Settings window is made on the main thread");
                let (opened, closing, host, sheets, cx) = parts.get(mtm);
                open(model.clone(), scroll_memory.clone(), host.clone(), sheets.clone(), opened.clone(), closing.clone(), cx);
                Arc::new(SettingsAppWindow { opened: MainThreadBound::new(opened.clone(), mtm) }) as Arc<dyn AppWindow>
            })
        };
        let controller = Arc::new(UntypeSettingsWindowController::new(Arc::new(Tab(model)), scroll_memory, make, app));
        *closing.borrow_mut() = Some(controller.clone());
        SettingsWindow { controller, opened }
    }

    /// Shows the window on the desktop the user is on, at `tab` or where it is.
    pub fn show(&self, tab: Option<&str>) {
        self.controller.show(tab);
    }

    /// The view, once the window is open.
    pub fn view(&self) -> Option<Entity<UntypeSettingsView>> {
        self.opened.borrow().view.clone()
    }
}

/// `makeWindow()` (30-60).
fn open(
    model: Arc<UntypeUIModel>,
    scroll_memory: Arc<UntypePaneScrollStore>,
    host: Rc<dyn SettingsHost>,
    sheets: SettingsSheets,
    opened: Rc<RefCell<Opened>>,
    closing: Closing,
    cx: &AsyncApp,
) {
    let spec = UntypeSettingsWindowController::SPEC;
    cx.spawn(async move |cx| {
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions { title: Some(spec.title.into()), appears_transparent: true, traffic_light_position: None }),
            focus: false,
            show: false,
            window_min_size: spec.min_size.map(|(width, height)| size(px(width as f32), px(height as f32))),
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(0.0), px(0.0)),
                size(px(spec.width as f32), px(spec.height as f32)),
            ))),
            ..Default::default()
        };
        let task = cx.update(|cx| {
            gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| UntypeSettingsView::new(model, scroll_memory, host, sheets, main_hop(), window, cx))
            })
        });
        let Ok((handle, view)) = task.await else { return };
        let window = cx.update(|cx| {
            handle.update(cx, |_, window, cx| {
                let scroll_view: Arc<dyn PaneScrollView> = view.read(cx).pane_scroll_view();
                let for_close = ns_window(window);
                window.on_window_should_close(cx, move |_, _| {
                    // `windowWillClose(_:)` (1427-1431).
                    if let Some(controller) = closing.borrow().clone() {
                        controller.window_will_close(Some(&*scroll_view));
                    }
                    if let Some(window) = for_close.clone() {
                        let window = MainThreadBound::new(window, MainThreadMarker::new().expect("main thread"));
                        main_hop()(Box::new(move || {
                            window.get(MainThreadMarker::new().expect("main thread")).orderOut(None);
                        }));
                    }
                    false
                });
                ns_window(window)
            })
        });
        if let Ok(Some(window)) = window {
            window.setTitle(&NSString::from_str(spec.title));
            window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
            {
                let mut opened = opened.borrow_mut();
                opened.window = Some(window.retain());
                opened.view = Some(view);
            }
            // Outside of GPUI's update: the calls that waited for the window.
            let opened = MainThreadBound::new(opened, MainThreadMarker::new().expect("main thread"));
            main_hop()(Box::new(move || run_waiting(opened.get(MainThreadMarker::new().expect("main thread")))));
        }
    })
    .detach();
}
