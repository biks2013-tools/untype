//! The controls of the app: those of the user's library `gpui-lib` (`gpui_lib::kept`, drawn with GPUI, the look of
//! macOS 26), under the names the windows call them by. Here is only what the library asks an application for: the
//! colours of a window and the fonts.
//!
//! **No number, no colour and no behaviour of a control is written in this app.** What a control lacks is added to the
//! library.

use gpui_kit::{App, Window};
use gpui_lib::controls::{self, Ink, Typing};
pub use gpui_lib::kept::*;

use super::appearance::Appearance;
use super::{Design, SystemFont};

/// Makes the controls ready: their colours, and the keys that go from field to field. Call once at start, before the
/// windows are opened.
pub fn bind_focus_traversal_keys(cx: &mut App) {
    gpui_lib::kept::init(window_ink, cx);
}

/// A window's own appearance (each window follows the Theme setting by itself, some always the system), the accent
/// colour only while it is the key window. The greys are the clear ones, which stand out on every ground the windows have.
fn window_ink(window: &Window) -> Ink {
    controls::ink_of(Appearance::of(window).is_dark(), window.is_window_active()).clear()
}

/// The same for the ground of a form's page, which is the library's own.
pub fn page_ink(appearance: Appearance) -> Ink {
    controls::ink_of(appearance.is_dark(), true)
}

impl From<&SystemFont> for Typing {
    fn from(font: &SystemFont) -> Typing {
        let family = (font.design != Design::Default).then(|| font.design.family());
        Typing { family, size: font.size, line: font.line_height(), ..Typing::default() }
    }
}
