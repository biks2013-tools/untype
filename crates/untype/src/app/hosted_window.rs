//! A GPUI window behind the window traits of `untype-mac` (`OverlayPanel`, `CaretIndicatorPanel`,
//! `PushToActPanel`, `AppWindow`), and the parts of AppKit those need.
//!
//! The traits are synchronous, as `NSPanel` is; GPUI opens a window in a task of its own. So a
//! [`HostedWindow`] exists at once and answers from what was asked of it, and the calls reach the
//! `NSWindow` in their order, through `main_thread::later`, the first of them when it is open.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::Mutex;

use dispatch2::MainThreadBound;
use gpui_kit::{AnyWindowHandle, App, Entity, Render, Task, Window, WindowOptions};
use objc2::rc::Retained;
use objc2::ffi::class_replaceMethod;
use objc2::runtime::{Imp, Sel};
use objc2::{Message, sel};
use objc2_app_kit::{
    NSApplication, NSEvent, NSScreen, NSWindow, NSWindowCollectionBehavior,
    NSWindowDidResizeNotification, NSWindowStyleMask,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSNumber, NSString, NSUserDefaults};
use untype_mac::untype_menu_bar_controller::{AppActivation, AppWindow, AppWindowSpec};
use untype_mac::untype_overlay_controller::ScreenInfo;

use super::main_thread::{NotificationObserver, later, main_thread, with_app};
use crate::shell::{ns_window, open_clear_window};
use crate::shell::panel::LEVEL_FLOATING;
use gpui_lib::appkit::gpui_class;

type Call = Box<dyn FnOnce(&NSWindow)>;

/// Opens a GPUI window, not shown.
pub type OpenWindow = Box<dyn FnOnce(&mut App) -> Task<gpui_kit::Result<AnyWindowHandle>>>;

/// A window of these options with the view `build` makes.
pub fn open_view<V: Render>(
    options: WindowOptions,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> OpenWindow {
    Box::new(move |cx| {
        let opening = open_clear_window(options, cx, build);
        cx.spawn(async move |_| opening.await.map(|(handle, _)| handle))
    })
}

struct Opened {
    window: Retained<NSWindow>,
    handle: AnyWindowHandle,
}

/// See the module text. Main thread.
pub struct HostedWindow {
    opened: RefCell<Option<Opened>>,
    /// Calls that came before the window was open.
    waiting: RefCell<VecDeque<Call>>,
    /// Calls on their way through `later`.
    under_way: Cell<usize>,
    closed: Cell<bool>,
    frame: Cell<CGRect>,
    alpha: Cell<f64>,
    ignores_mouse: Cell<bool>,
    visible: Cell<bool>,
}

thread_local! {
    /// Windows of the app that were asked to show and may still be opening.
    static TITLED: RefCell<Vec<std::rc::Weak<HostedWindow>>> = const { RefCell::new(Vec::new()) };
}

impl HostedWindow {
    /// Makes a window that is not shown, with `open`. `set_up` makes it what it is to be (it runs
    /// before any other call reaches it); `frame` is what `frame()` answers until then.
    pub fn open(
        frame: CGRect,
        ignores_mouse: bool,
        open: OpenWindow,
        set_up: impl FnOnce(&mut Window, &mut App) -> Option<Retained<NSWindow>> + 'static,
    ) -> Rc<Self> {
        let this = Rc::new(Self {
            opened: RefCell::new(None),
            waiting: RefCell::new(VecDeque::new()),
            under_way: Cell::new(0),
            closed: Cell::new(false),
            frame: Cell::new(frame),
            alpha: Cell::new(1.0),
            ignores_mouse: Cell::new(ignores_mouse),
            visible: Cell::new(false),
        });
        let me = this.clone();
        later(move || {
            if me.closed.get() {
                return;
            }
            with_app(|cx| {
                let opening = open(cx);
                cx.spawn(async move |cx| {
                    let opened = match opening.await {
                        Ok(handle) => cx
                            .update(|cx| handle.update(cx, |_, window, cx| set_up(window, cx)))
                            .map(|window| window.map(|window| Opened { window, handle })),
                        Err(error) => Err(error),
                    };
                    match opened {
                        Ok(Some(opened)) => me.is_open(opened),
                        Ok(None) => eprintln!("untype: a GPUI window has no NSWindow"),
                        Err(error) => eprintln!("untype: a window could not be opened: {error}"),
                    }
                })
                .detach();
            });
        });
        this
    }

    /// In a task of its own, with GPUI free.
    fn is_open(&self, opened: Opened) {
        let window = opened.window.clone();
        *self.opened.borrow_mut() = Some(opened);
        loop {
            let next = self.waiting.borrow_mut().pop_front();
            let Some(call) = next else { break };
            call(&window);
        }
        if self.closed.get() {
            self.remove();
        }
    }

    /// Sends `call` to the window, in order.
    pub fn call(self: &Rc<Self>, call: impl FnOnce(&NSWindow) + 'static) {
        self.under_way.set(self.under_way.get() + 1);
        let me = self.clone();
        later(move || {
            me.under_way.set(me.under_way.get() - 1);
            let window = me.ns_window();
            match window {
                Some(window) => call(&window),
                None if me.closed.get() => {}
                None => me.waiting.borrow_mut().push_back(Box::new(call)),
            }
        });
    }

    /// The window once it is open.
    pub fn ns_window(&self) -> Option<Retained<NSWindow>> {
        self.opened.borrow().as_ref().map(|opened| opened.window.clone())
    }

    pub fn handle(&self) -> Option<AnyWindowHandle> {
        self.opened.borrow().as_ref().map(|opened| opened.handle)
    }

    /// The window, when nothing asked of it is still under way: what it says is current.
    fn settled(&self) -> Option<Retained<NSWindow>> {
        (self.under_way.get() == 0 && self.waiting.borrow().is_empty()).then(|| self.ns_window()).flatten()
    }

    pub fn frame(&self) -> CGRect {
        if let Some(window) = self.settled() {
            self.frame.set(window.frame());
        }
        self.frame.get()
    }

    /// `setFrame(_:display: true)`.
    pub fn set_frame(self: &Rc<Self>, frame: CGRect) {
        self.frame.set(frame);
        self.call(move |window| window.setFrame_display(frame, true));
    }

    pub fn set_frame_origin(self: &Rc<Self>, origin: CGPoint) {
        self.frame.set(CGRect::new(origin, self.frame().size));
        self.call(move |window| window.setFrameOrigin(origin));
    }

    pub fn alpha(&self) -> f64 {
        self.alpha.get()
    }

    pub fn set_alpha(self: &Rc<Self>, alpha: f64) {
        self.alpha.set(alpha);
        self.call(move |window| window.setAlphaValue(alpha));
    }

    pub fn ignores_mouse(&self) -> bool {
        self.ignores_mouse.get()
    }

    pub fn set_ignores_mouse(self: &Rc<Self>, ignores: bool) {
        self.ignores_mouse.set(ignores);
        self.call(move |window| window.setIgnoresMouseEvents(ignores));
    }

    pub fn is_visible(&self) -> bool {
        if let Some(window) = self.settled() {
            self.visible.set(window.isVisible());
        }
        self.visible.get() && !self.closed.get()
    }

    pub fn order_front_regardless(self: &Rc<Self>) {
        self.visible.set(true);
        self.call(|window| window.orderFrontRegardless());
    }

    pub fn make_key_and_order_front(self: &Rc<Self>) {
        self.visible.set(true);
        self.call(|window| window.makeKeyAndOrderFront(None));
    }

    pub fn order_out(self: &Rc<Self>) {
        self.visible.set(false);
        self.call(|window| window.orderOut(None));
    }

    /// Ends the window: it leaves the screen and GPUI lets go of it.
    pub fn close(self: &Rc<Self>) {
        self.visible.set(false);
        self.closed.set(true);
        self.waiting.borrow_mut().clear();
        let me = self.clone();
        later(move || me.remove());
    }

    fn remove(&self) {
        let opened = self.opened.borrow_mut().take();
        if let Some(Opened { window, handle }) = opened {
            window.orderOut(None);
            forget_events(&window);
            with_app(|cx| {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            });
        }
    }
}

// ---- every event of a window, before the window sees it ----

type EventHandler = Rc<dyn Fn(&NSEvent) -> bool>;

thread_local! {
    static HANDLERS: RefCell<HashMap<usize, EventHandler>> = RefCell::new(HashMap::new());
}

fn key(window: &NSWindow) -> usize {
    std::ptr::from_ref(window) as usize
}

type SendEvent = unsafe extern "C-unwind" fn(&NSWindow, Sel, *const NSEvent);

/// GPUI's own `sendEvent:` of a window class, by the address of the class.
static GPUI_SEND_EVENT: Mutex<Vec<(usize, SendEvent)>> = Mutex::new(Vec::new());

extern "C-unwind" fn send_event(this: &NSWindow, cmd: Sel, event: *const NSEvent) {
    let handler = HANDLERS.with(|handlers| handlers.borrow().get(&key(this)).cloned());
    // SAFETY: AppKit gives an event that lives through the call.
    if let (Some(handler), Some(event)) = (handler, unsafe { event.as_ref() })
        && handler(event)
    {
        return;
    }
    let original = gpui_class(this).and_then(|class| {
        let address = std::ptr::from_ref(class) as usize;
        let originals = GPUI_SEND_EVENT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        originals.iter().find(|(known, _)| *known == address).map(|(_, original)| *original)
    });
    if let Some(original) = original {
        // SAFETY: the implementation this one replaced, with the same signature and arguments.
        unsafe { original(this, cmd, event) }
    }
}

/// `override func sendEvent(_:)` / `mouseDown(with:)` on a window GPUI made: `handler` gets every
/// event first; true, it is handled and goes no further. GPUI's window classes have a `sendEvent:`
/// of their own (for native views), which is replaced once per class by one that asks the handler
/// and then calls it. No window changes its class (see `gpui_lib::appkit::restrict`).
pub fn intercept_events(window: &NSWindow, handler: impl Fn(&NSEvent) -> bool + 'static) {
    let Some(class) = gpui_class(window) else { return };
    {
        let mut originals = GPUI_SEND_EVENT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let address = std::ptr::from_ref(class) as usize;
        if !originals.iter().any(|(known, _)| *known == address) {
            // The class's own implementation, or the one it inherits from NSWindow or NSPanel.
            let Some(method) = class.instance_method(sel!(sendEvent:)) else { return };
            // SAFETY: both have the signature of `-[NSWindow sendEvent:]`.
            unsafe {
                let original = std::mem::transmute::<Imp, SendEvent>(method.implementation());
                let ours = std::mem::transmute::<extern "C-unwind" fn(&NSWindow, Sel, *const NSEvent), Imp>(send_event);
                originals.push((address, original));
                class_replaceMethod(std::ptr::from_ref(class).cast_mut(), sel!(sendEvent:), ours, c"v@:@".as_ptr());
            }
        }
    }
    HANDLERS.with(|handlers| handlers.borrow_mut().insert(key(window), Rc::new(handler)));
}

fn forget_events(window: &NSWindow) {
    HANDLERS.with(|handlers| handlers.borrow_mut().remove(&key(window)));
}

// ---- screens ----

fn screen_info(screen: &NSScreen) -> ScreenInfo {
    let number = screen
        .deviceDescription()
        .objectForKey(&NSString::from_str("NSScreenNumber"))
        .and_then(|number| number.downcast::<NSNumber>().ok())
        .map_or(0, |number| number.unsignedIntValue());
    ScreenInfo { id: number, frame: screen.frame(), visible_frame: screen.visibleFrame() }
}

/// `NSScreen.screens`.
pub fn screens() -> Vec<ScreenInfo> {
    NSScreen::screens(main_thread()).iter().map(|screen| screen_info(&screen)).collect()
}

/// `NSScreen.main`.
pub fn main_screen() -> Option<ScreenInfo> {
    NSScreen::mainScreen(main_thread()).map(|screen| screen_info(&screen))
}

/// `NSEvent.mouseLocation`.
pub fn mouse_location() -> CGPoint {
    NSEvent::mouseLocation()
}

/// The screen a frame is mostly on, as `NSWindow.screen` says it.
pub fn screen_of(frame: CGRect, screens: &[ScreenInfo]) -> Option<u32> {
    let shared = |screen: &ScreenInfo| {
        let (a, b) = (frame, screen.frame);
        let width = (a.origin.x + a.size.width).min(b.origin.x + b.size.width) - a.origin.x.max(b.origin.x);
        let height = (a.origin.y + a.size.height).min(b.origin.y + b.size.height) - a.origin.y.max(b.origin.y);
        width.max(0.0) * height.max(0.0)
    };
    screens
        .iter()
        .map(|screen| (shared(screen), screen.id))
        .filter(|(area, _)| *area > 0.0)
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, id)| id)
}

// ---- the ordinary windows ----

type Coming = Box<dyn Fn() -> bool>;

thread_local! {
    static COMING: RefCell<Vec<Coming>> = const { RefCell::new(Vec::new()) };
}

/// For a window that is not a [`GpuiAppWindow`]: `is_coming` answers whether it was asked for and is
/// not on screen yet.
pub fn count_as_opening(is_coming: impl Fn() -> bool + 'static) {
    COMING.with(|coming| coming.borrow_mut().push(Box::new(is_coming)));
}

/// Whether a window of this title is on screen.
pub fn is_on_screen(title: &str) -> bool {
    NSApplication::sharedApplication(main_thread())
        .windows()
        .iter()
        .any(|window| window.isVisible() && window.title().to_string() == title)
}

/// What closing a window does (Cmd+W, the red button). In no case does the window end.
pub enum OnClose {
    /// The window's own module has seen to it: it hides itself.
    Own,
    /// `isReleasedWhenClosed = false` and nothing else: the window is hidden.
    Hide,
    /// `windowWillClose(_:)`, then hidden.
    WillClose(Rc<dyn Fn()>),
    /// `windowShouldClose(_:)` that says no and does this instead.
    Instead(Rc<dyn Fn()>),
}

/// An ordinary window of untype: `AppWindow` on a GPUI window.
///
/// PORT-NOTE: a GPUI window that AppKit closes is gone. The Swift windows are kept
/// (`isReleasedWhenClosed = false`) and shown again, so closing one only takes it off the screen.
pub struct GpuiAppWindow(MainThreadBound<Rc<HostedWindow>>);

impl GpuiAppWindow {
    /// The window of `spec`, not yet on screen, made by `open`.
    pub fn new(spec: &AppWindowSpec, on_close: OnClose, open: OpenWindow) -> Self {
        let floating = spec.floating;
        let frame = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(spec.width, spec.height));
        let host: Rc<RefCell<std::rc::Weak<HostedWindow>>> = Rc::default();
        let hidden = host.clone();
        let window = HostedWindow::open(frame, false, open, move |window, cx| {
            let ns_window = ns_window(window)?;
            if floating {
                ns_window.setLevel(LEVEL_FLOATING);
            }
            let will_close = match on_close {
                OnClose::Own => return Some(ns_window),
                OnClose::Instead(instead) => {
                    // GPUI is borrowed inside this callback: what follows from the click waits a turn.
                    window.on_window_should_close(cx, move |_, _| {
                        let instead = instead.clone();
                        later(move || instead());
                        false
                    });
                    return Some(ns_window);
                }
                OnClose::WillClose(will_close) => Some(will_close),
                OnClose::Hide => None,
            };
            window.on_window_should_close(cx, move |_, _| {
                let (hidden, will_close) = (hidden.clone(), will_close.clone());
                later(move || {
                    if let Some(will_close) = will_close {
                        will_close();
                    }
                    let window = hidden.borrow().upgrade();
                    if let Some(window) = window {
                        window.order_out();
                    }
                });
                false
            });
            Some(ns_window)
        });
        *host.borrow_mut() = Rc::downgrade(&window);
        TITLED.with(|titled| titled.borrow_mut().push(Rc::downgrade(&window)));
        Self(MainThreadBound::new(window, main_thread()))
    }

    pub fn host(&self) -> &Rc<HostedWindow> {
        self.0.get(main_thread())
    }

    /// Calls `resized` after every change of the window's size (`windowDidResize(_:)`), with the
    /// window and GPUI free.
    pub fn on_resize(&self, resized: impl Fn(&NSWindow) + 'static) {
        let host = self.host().clone();
        let resized = Rc::new(resized);
        host.call(move |window| {
            let observed = window.retain();
            let observer = NotificationObserver::new(unsafe { NSWindowDidResizeNotification }, Some(window), move || {
                let (observed, resized) = (observed.clone(), resized.clone());
                later(move || resized(&observed));
            });
            // As long as the window, which is kept as long as the app.
            std::mem::forget(observer);
        });
    }
}

/// The options of the window of `spec` (the content is centred on the screen when it is shown for
/// the first time).
pub fn window_options(spec: &AppWindowSpec) -> WindowOptions {
    use gpui_kit::{Bounds, TitlebarOptions, WindowBounds, WindowKind, point, px, size};
    let content = size(px(spec.width as f32), px(spec.height as f32));
    WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some(spec.title.into()),
            appears_transparent: spec.full_size_content,
            traffic_light_position: None,
        }),
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(0.0), px(0.0)), content))),
        window_min_size: spec.min_size.map(|(width, height)| size(px(width as f32), px(height as f32))),
        kind: WindowKind::Normal,
        is_resizable: spec.resizable,
        is_minimizable: spec.resizable,
        focus: false,
        show: false,
        ..Default::default()
    }
}

impl AppWindow for GpuiAppWindow {
    fn set_title(&self, title: &str) {
        let title = NSString::from_str(title);
        self.host().call(move |window| window.setTitle(&title));
    }

    fn move_to_active_space(&self) {
        self.host().call(|window| {
            window.setCollectionBehavior(window.collectionBehavior() | NSWindowCollectionBehavior::MoveToActiveSpace);
        });
    }

    fn make_key_and_order_front(&self) {
        self.host().make_key_and_order_front();
    }

    fn order_front_regardless(&self) {
        self.host().order_front_regardless();
    }

    fn order_out(&self) {
        self.host().order_out();
    }

    fn close(&self) {
        self.host().order_out();
    }

    fn is_key_window(&self) -> bool {
        self.host().ns_window().is_some_and(|window| window.isKeyWindow())
    }

    /// PORT-NOTE: the answer is whether a frame is kept in the defaults, where AppKit looks too; the
    /// window takes it when it is open.
    fn set_frame_using_name(&self, name: &str) -> bool {
        if !frame_is_kept(name) {
            return false;
        }
        let name = NSString::from_str(name);
        self.host().call(move |window| {
            window.setFrameUsingName(&name);
        });
        true
    }

    fn set_frame_autosave_name(&self, name: &str) {
        let name = NSString::from_str(name);
        self.host().call(move |window| {
            window.setFrameAutosaveName(&name);
        });
    }

    fn center(&self) {
        self.host().call(|window| window.center());
    }
}

/// AppKit keeps the frame of an autosave name as "NSWindow Frame <name>".
fn frame_is_kept(name: &str) -> bool {
    NSUserDefaults::standardUserDefaults().stringForKey(&NSString::from_str(&format!("NSWindow Frame {name}"))).is_some()
}

/// `NSApp`.
///
/// PORT-NOTE: activating and hiding the app go through `later` like the calls to its windows, so
/// that `move_to_active_space`, activation and `make_key_and_order_front` keep their order.
pub struct NSApplicationActivation;

impl AppActivation for NSApplicationActivation {
    fn activate_ignoring_other_apps(&self) {
        later(|| {
            #[allow(deprecated)]
            NSApplication::sharedApplication(main_thread()).activateIgnoringOtherApps(true);
        });
    }

    fn is_active(&self) -> bool {
        NSApplication::sharedApplication(main_thread()).isActive()
    }

    fn hide(&self) {
        later(|| NSApplication::sharedApplication(main_thread()).hide(None));
    }

    fn terminate(&self) {
        later(|| NSApplication::sharedApplication(main_thread()).terminate(None));
    }

    /// Also a window that was asked to show and is still opening.
    fn has_visible_titled_window(&self) -> bool {
        let opening = TITLED.with(|titled| {
            let mut titled = titled.borrow_mut();
            titled.retain(|window| window.strong_count() > 0);
            titled.iter().filter_map(std::rc::Weak::upgrade).any(|window| window.is_visible())
        }) || COMING.with(|coming| coming.borrow().iter().any(|is_coming| is_coming()));
        opening
            || NSApplication::sharedApplication(main_thread())
                .windows()
                .iter()
                .any(|window| window.isVisible() && window.styleMask().contains(NSWindowStyleMask::Titled))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_belongs_to_the_screen_it_covers_most() {
        let screen = |id, x: f64| {
            let frame = CGRect::new(CGPoint::new(x, 0.0), CGSize::new(1000.0, 800.0));
            ScreenInfo { id, frame, visible_frame: frame }
        };
        let screens = [screen(1, 0.0), screen(2, 1000.0)];
        let at = |x: f64| screen_of(CGRect::new(CGPoint::new(x, 46.0), CGSize::new(274.0, 84.0)), &screens);
        assert_eq!(at(100.0), Some(1));
        assert_eq!(at(800.0), Some(1));
        assert_eq!(at(900.0), Some(2));
        assert_eq!(at(3000.0), None);
    }
}
