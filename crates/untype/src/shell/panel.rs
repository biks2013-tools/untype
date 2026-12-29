//! The non-activating panels: the dictation overlay, the caret indicator and the Push-to-Act
//! pop-up.
//!
//! GPUI's `WindowKind::PopUp` is the base: an `NSPanel` with the non-activating style, which is
//! shown without activating the app. What GPUI sets differs from the Swift panels in four ways,
//! which the functions here put right through AppKit after the window is opened (measured on the
//! Swift panels with the reference harness and on GPUI's with `shell_blocks_probe`, PROBE=overlay
//! and PROBE=key-panel):
//!
//! | | Swift overlay / caret | Swift Push-to-Act | GPUI `PopUp` as opened |
//! |---|---|---|---|
//! | style mask | 128 (borderless, non-activating) | 128 | 32897 (titled, full-size content, non-activating) |
//! | level | 25 (status bar) | 8 (modal panel) | 101 (pop-up menu) |
//! | collection behaviour | 337 | 329 | 257 |
//! | can become main | no | no | yes |
//!
//! Open the window with [`panel_options`], then call [`make_overlay_panel`] or
//! [`make_key_panel`] with it.

use gpui_kit::{Bounds, Pixels, Window, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions};
use gpui_lib::appkit::restrict;
use objc2::rc::Retained;
use objc2_app_kit::{NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask};

use super::ns_window;

/// `NSWindow.Level.statusBar`.
pub const LEVEL_STATUS_BAR: isize = 25;
/// `NSWindow.Level.modalPanel`.
pub const LEVEL_MODAL_PANEL: isize = 8;
/// `NSWindow.Level.floating`.
pub const LEVEL_FLOATING: isize = 3;

/// The options of a transparent non-activating panel at `bounds` (screen points, top-left origin),
/// not shown yet: show it with `orderFrontRegardless` or `makeKeyAndOrderFront` when it is set up.
pub fn panel_options(bounds: Bounds<Pixels>) -> WindowOptions {
    WindowOptions {
        titlebar: None,
        kind: WindowKind::PopUp,
        focus: false,
        show: false,
        is_movable: false,
        is_resizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        ..Default::default()
    }
}

fn common(window: &NSWindow, level: isize, behavior: NSWindowCollectionBehavior, shadow: bool) {
    // Borderless: a titled window clips its content to the window corner radius.
    window.setStyleMask(NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel);
    window.setLevel(level);
    window.setCollectionBehavior(behavior);
    window.setHasShadow(shadow);
    // An `NSPanel` leaves the screen with its app unless told otherwise; the Swift panels stay.
    window.setHidesOnDeactivate(false);
    window.setOpaque(false);
    window.setBackgroundColor(Some(&objc2_app_kit::NSColor::clearColor()));
}

/// The dictation overlay and the caret indicator: borderless, status-bar level, on every Space and
/// over full-screen apps, stationary, out of the window cycle, clear, no shadow, never key or
/// main. `ignores_mouse` is what the overlay's mouse poll switches (`setIgnoresMouseEvents`).
pub fn make_overlay_panel(window: &Window, ignores_mouse: bool) -> Option<Retained<NSWindow>> {
    let panel = ns_window(window)?;
    common(
        &panel,
        LEVEL_STATUS_BAR,
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::IgnoresCycle,
        false,
    );
    panel.setIgnoresMouseEvents(ignores_mouse);
    restrict(&panel, true);
    Some(panel)
}

/// The Push-to-Act pop-up: borderless, modal-panel level, on every Space and over full-screen
/// apps, transient, out of the window cycle, clear with a shadow; it can become key (to take the
/// keyboard without activating the app) and never main.
pub fn make_key_panel(window: &Window) -> Option<Retained<NSWindow>> {
    let panel = ns_window(window)?;
    common(
        &panel,
        LEVEL_MODAL_PANEL,
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::Transient
            | NSWindowCollectionBehavior::IgnoresCycle,
        true,
    );
    restrict(&panel, false);
    Some(panel)
}
