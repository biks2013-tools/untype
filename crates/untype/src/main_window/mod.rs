//! The main window and its sheets. See docs/design/ui-architecture.md.
//!
//! Port of `UntypeRootView`, `UntypeMiniView`, `UntypeCredentialsEditorView` and
//! `UntypeOnboardingView` of Sources/UntypeMac/NativeUntypeUILauncher.swift (3715-4436, 6030-6701).
//!
//! What others call: [`open_main_window`], [`present_onboarding`], [`present_credentials`].

mod credentials;
mod mini_view;
mod onboarding;
mod root_view;
mod sheets;
mod support;
mod window;

use std::sync::Arc;

use gpui_kit::{
    App, AppContext as _, Bounds, Entity, Pixels, Task, TitlebarOptions, WindowBackgroundAppearance, WindowBounds, WindowOptions,
    point, px, size,
};
use untype_mac::untype_overlay_controller::UntypeAppWindowRules;
use untype_mac::untype_ui_model::UntypeUIModel;

pub use credentials::UntypeCredentialsEditorView;
pub use mini_view::UntypeMiniView;
pub use onboarding::UntypeOnboardingView;
pub use root_view::UntypeRootView;
pub use sheets::{PresentedSheet, present_credentials, present_onboarding};
#[doc(hidden)]
pub use support::{MainScene, set_main_scene};

/// Binds the keyboard shortcuts of the main window and its sheets. Call once at start, before the
/// windows are opened (with `design::bind_focus_traversal_keys`).
pub fn bind_main_window_keys(cx: &mut App) {
    root_view::bind_keys(cx);
    credentials::bind_keys(cx);
}

/// How [`open_main_window`] makes the window.
#[derive(Clone, Copy, Debug)]
pub struct MainWindowOptions {
    /// Where the window opens, content size included. `None`: centred, at the size of the settings
    /// (`UntypeAppWindowRules::content_size`).
    pub bounds: Option<Bounds<Pixels>>,
    /// Whether it is ordered in at once. The app shows it by its own rule
    /// (`NSWindow.showOnActiveDesktop`), after the frame memory is applied.
    pub show: bool,
}

/// The smallest content of the window. SwiftUI's hosting view adds the height of the toolbar to
/// the smallest size of the content under it.
pub fn content_min_size(compact: bool) -> gpui_kit::Size<Pixels> {
    if compact { size(px(440.0), px(220.0 + window::TITLEBAR_HEIGHT)) } else { size(px(860.0), px(620.0 + window::TITLEBAR_HEIGHT)) }
}

/// Opens the main window (row 1 of the windows table): titled, closable, miniaturizable, resizable,
/// full-size content, hidden title, transparent title bar with the toolbar, the content of
/// [`UntypeRootView`] in the layout the settings ask for.
///
/// The `NSWindow` is `shell::ns_window(window)` of the returned handle's window. Frame memory, hiding
/// on close, the compact switch of the frame and saving the size are the caller's.
pub fn open_main_window(
    model: Arc<UntypeUIModel>,
    options: MainWindowOptions,
    cx: &mut App,
) -> Task<gpui_kit::Result<(gpui_kit::AnyWindowHandle, Entity<UntypeRootView>)>> {
    let settings = support::read_state(&model).settings;
    let bounds = options.bounds.unwrap_or_else(|| {
        let content = UntypeAppWindowRules::content_size(&settings);
        let content = size(px(content.width as f32), px(content.height as f32));
        cx.primary_display().map_or_else(
            || Bounds::new(point(px(0.0), px(0.0)), content),
            |display| {
                // Whole points: AppKit makes a window with a broken origin a point larger.
                let bounds = Bounds::centered_at(display.bounds().center(), content);
                Bounds::new(point(bounds.origin.x.floor(), bounds.origin.y.floor()), content)
            },
        )
    });
    let window_options = WindowOptions {
        titlebar: Some(TitlebarOptions { title: Some("untype".into()), appears_transparent: true, traffic_light_position: None }),
        show: options.show,
        focus: options.show,
        window_background: WindowBackgroundAppearance::Transparent,
        window_min_size: Some(content_min_size(settings.compact_window)),
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        ..Default::default()
    };
    crate::shell::open_clear_window(window_options, cx, move |window, cx| cx.new(|cx| UntypeRootView::new(model, window, cx)))
}
