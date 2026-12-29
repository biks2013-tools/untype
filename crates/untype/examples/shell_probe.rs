//! Feasibility probe for the app shell (stage U0 of docs/plans/plan-001-rust-port.md):
//! an agent app (no Dock icon) with a menu-bar item whose click toggles a GPUI
//! panel, a non-activating transparent overlay window, and a tokio task that
//! feeds the overlay. Run: `cargo run -p untype --example shell_probe`.
//! With `PROBE_SECONDS=n` it quits by itself and prints what it observed.
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::label::Label;
use gpui_kit::component::*;
use gpui_kit::*;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSStatusBar, NSStatusItem, NSVariableStatusItemLength, NSView, NSWindow, NSWindowCollectionBehavior, NSWorkspace,
};
use objc2_foundation::{NSObject, NSPoint, NSString};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

struct TargetIvars {
    on_click: Box<dyn Fn()>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "UntypeProbeStatusTarget"]
    #[ivars = TargetIvars]
    struct StatusTarget;

    impl StatusTarget {
        #[unsafe(method(clicked:))]
        fn clicked(&self, _sender: Option<&AnyObject>) {
            (self.ivars().on_click)();
        }
    }
);

impl StatusTarget {
    fn new(mtm: MainThreadMarker, on_click: Box<dyn Fn()>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(TargetIvars { on_click });
        unsafe { msg_send![super(this), init] }
    }
}

fn ns_window(window: &Window) -> Option<Retained<NSWindow>> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else { return None };
    let view: &NSView = unsafe { appkit.ns_view.cast::<NSView>().as_ref() };
    view.window()
}

fn frontmost() -> String {
    NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .and_then(|app| app.localizedName())
        .map(|name| name.to_string())
        .unwrap_or_default()
}

struct Overlay {
    text: SharedString,
}

impl Render for Overlay {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().items_center().justify_center().child(
            div()
                .px_4()
                .py_2()
                .rounded_xl()
                .bg(rgba(0x1c1c1eE6))
                .text_color(rgb(0xffffff))
                .child(self.text.clone()),
        )
    }
}

struct Panel;

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .v_flex()
            .size_full()
            .p_3()
            .gap_2()
            .bg(cx.theme().background)
            .child(Label::new("untype — menu-bar panel (GPUI)"))
            .child(Label::new("Click the menu-bar item again to close."))
    }
}

fn main() {
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let (tick_tx, tick_rx) = tokio::sync::mpsc::unbounded_channel::<u64>();
    runtime.spawn(async move {
        let mut n = 0u64;
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            n += 1;
            if tick_tx.send(n).is_err() {
                break;
            }
        }
    });
    let probe_seconds: Option<u64> = std::env::var("PROBE_SECONDS").ok().and_then(|v| v.parse().ok());

    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        cx.set_activation_policy(ActivationPolicy::Accessory);
        let mtm = MainThreadMarker::new().expect("main thread");
        let before = frontmost();

        // --- menu-bar item ---
        let (click_tx, mut click_rx) = tokio::sync::mpsc::unbounded_channel::<()>();
        let target = StatusTarget::new(mtm, Box::new(move || { let _ = click_tx.send(()); }));
        let item: Retained<NSStatusItem> =
            NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        if let Some(button) = item.button(mtm) {
            button.setTitle(&NSString::from_str("u2"));
            unsafe {
                button.setTarget(Some(&target));
                button.setAction(Some(sel!(clicked:)));
            }
        }
        let item_for_panel = item.clone();
        let panel: Rc<RefCell<Option<AnyWindowHandle>>> = Rc::new(RefCell::new(None));
        cx.spawn(async move |cx| {
            // Keep the Objective-C objects alive as long as the task runs.
            let _keep = (target, item);
            while click_rx.recv().await.is_some() {
                let existing = panel.borrow_mut().take();
                if let Some(handle) = existing {
                    let _ = cx.update(|cx| handle.update(cx, |_, window, _| window.remove_window()));
                    continue;
                }
                let item = item_for_panel.clone();
                let opened = cx.update(|cx| {
                    let options = WindowOptions {
                        titlebar: None,
                        kind: WindowKind::PopUp,
                        focus: true,
                        is_movable: false,
                        is_resizable: false,
                        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                            point(px(0.), px(0.)),
                            size(px(320.), px(120.)),
                        ))),
                        ..Default::default()
                    };
                    gpui_kit::open_window(options, cx, move |window, cx| {
                        if let (Some(ns), Some(button)) = (ns_window(window), item.button(MainThreadMarker::new().unwrap())) {
                            if let Some(button_window) = button.window() {
                                let frame = button_window.frame();
                                ns.setFrameTopLeftPoint(NSPoint::new(frame.origin.x, frame.origin.y - 4.0));
                            }
                        }
                        cx.new(|_| Panel)
                    })
                });
                if let Ok((handle, _)) = opened.await {
                    *panel.borrow_mut() = Some(handle);
                }
            }
        })
        .detach();

        // --- overlay: on top, transparent, never takes focus, ignores the mouse ---
        let overlay_options = WindowOptions {
            titlebar: None,
            kind: WindowKind::PopUp,
            focus: false,
            is_movable: false,
            is_resizable: false,
            window_background: WindowBackgroundAppearance::Transparent,
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(200.), px(200.)), size(px(360.), px(80.))))),
            ..Default::default()
        };
        let overlay = gpui_kit::open_window(overlay_options, cx, |window, cx| {
            if let Some(ns) = ns_window(window) {
                ns.setIgnoresMouseEvents(true);
                ns.setHasShadow(false);
                ns.setCollectionBehavior(
                    NSWindowCollectionBehavior::CanJoinAllSpaces
                        | NSWindowCollectionBehavior::FullScreenAuxiliary
                        | NSWindowCollectionBehavior::Stationary,
                );
            }
            cx.new(|_| Overlay { text: "overlay: waiting for tokio…".into() })
        });
        let mut tick_rx = tick_rx;
        cx.spawn(async move |cx| {
            let Ok((_, entity)) = overlay.await else {
                println!("overlay: FAILED to open");
                return;
            };
            println!("frontmost before: {before:?}; after overlay: {:?}", frontmost());
            while let Some(n) = tick_rx.recv().await {
                let _ = entity.update(cx, |overlay, cx| {
                    overlay.text = format!("overlay: tokio tick {n}").into();
                    cx.notify();
                });
                if probe_seconds.is_some_and(|limit| n >= limit * 2) {
                    println!("ticks received: {n}; frontmost at end: {:?}", frontmost());
                    let _ = cx.update(|cx| cx.quit());
                    break;
                }
            }
        })
        .detach();
    });
    drop(runtime);
}
