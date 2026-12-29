//! SwiftUI's `.sheet`: a window attached to a chosen parent window as a sheet.
//!
//! GPUI's `WindowKind::Dialog` also begins a sheet, but always on `NSApp.mainWindow` (or on the
//! sheet that window already shows): the parent cannot be chosen, and with an accessory app whose
//! key window is a panel there may be no main window at all (then GPUI shows a free floating
//! panel). Here the sheet is an ordinary GPUI window that is never ordered in by itself;
//! `NSWindow.beginSheet` of the chosen parent presents it, with AppKit's own sheet animation,
//! dimming, key handling and position (centred on the parent's content).

use gpui_kit::{
    AnyWindowHandle, App, Bounds, Entity, Pixels, Render, Size, Task, Window, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, point, px,
};
use objc2::rc::Retained;
use objc2_app_kit::NSWindow;

use super::ns_window;

/// A presented sheet. Keep it for as long as the sheet is shown; close with [`Sheet::close`].
pub struct Sheet {
    pub window: AnyWindowHandle,
    parent: Retained<NSWindow>,
    sheet: Retained<NSWindow>,
}

impl Sheet {
    /// Ends the sheet (AppKit animates it away) and removes its GPUI window.
    pub fn close(self, cx: &mut App) {
        self.parent.endSheet(&self.sheet);
        let _ = self.window.update(cx, |_, window, _| window.remove_window());
    }

    /// The sheet's `NSWindow`.
    pub fn ns_window(&self) -> &NSWindow {
        &self.sheet
    }

    /// Whether AppKit still shows it as the parent's sheet.
    pub fn is_attached(&self) -> bool {
        self.parent.attachedSheet().is_some_and(|attached| *attached == *self.sheet)
    }
}

/// Presents a sheet of `size` points on `parent`, with the root view `build` makes.
///
/// The sheet's window is titled with full-size content and no title-bar controls, as SwiftUI's
/// sheet window is; its content draws its own background.
pub fn present_sheet<V: Render>(
    parent: &Window,
    size: Size<Pixels>,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> Task<gpui_kit::Result<Sheet>> {
    present(parent, size, false, cx, build)
}

/// As [`present_sheet`], for a sheet that stands on AppKit's sheet material, as SwiftUI's do: the
/// window's GPUI layer is clear where the content paints nothing. `build` puts the material behind
/// the GPUI view (`NSVisualEffectMaterial::Sheet`).
pub fn present_clear_sheet<V: Render>(
    parent: &Window,
    size: Size<Pixels>,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> Task<gpui_kit::Result<Sheet>> {
    present(parent, size, true, cx, build)
}

fn present<V: Render>(
    parent: &Window,
    size: Size<Pixels>,
    clear: bool,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> Task<gpui_kit::Result<Sheet>> {
    let parent_window = ns_window(parent);
    let options = WindowOptions {
        // No title-bar options: GPUI then makes a titled window with full-size content.
        titlebar: None,
        show: false,
        focus: false,
        kind: WindowKind::Normal,
        is_movable: false,
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(0.0), px(0.0)), size))),
        window_background: if clear { WindowBackgroundAppearance::Transparent } else { WindowBackgroundAppearance::Opaque },
        ..Default::default()
    };
    let opened = if clear { super::open_clear_window(options, cx, build) } else { gpui_kit::open_window(options, cx, build) };
    cx.spawn(async move |cx| {
        let (handle, _) = opened.await?;
        let parent = parent_window.ok_or_else(|| std::io::Error::other("the parent window has no NSWindow"))?;
        let sheet = cx
            .update(|cx| handle.update(cx, |_, window, _| ns_window(window)))?
            .ok_or_else(|| std::io::Error::other("the sheet has no NSWindow"))?;
        // The standard buttons of a titled window have no place on a sheet.
        for button in [
            objc2_app_kit::NSWindowButton::CloseButton,
            objc2_app_kit::NSWindowButton::MiniaturizeButton,
            objc2_app_kit::NSWindowButton::ZoomButton,
        ] {
            if let Some(button) = sheet.standardWindowButton(button) {
                button.setHidden(true);
            }
        }
        parent.beginSheet_completionHandler(&sheet, None);
        Ok(Sheet { window: handle, parent, sheet })
    })
}
