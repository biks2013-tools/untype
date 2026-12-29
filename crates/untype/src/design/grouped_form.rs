//! The chrome of a grouped form (`Form { Section { … } }.formStyle(.grouped)`) as the Settings
//! window shows it. The page's ground, the boxes and the lines between rows are the library's
//! (`gpui_lib::controls`: `group_shell`, `group_rule`, `header`); the two dividers of the window
//! are the Swift app's, measured on its captures.
//!
//! Geometry (points): the form's content is inset 20 from the scroll view's edges; a section header
//! starts 10 further in, 26 above its box; rows are padded 10 on each side; the lines between them
//! are 1 pt tall; the footer (caption) starts 10 below the box at the box's left edge.

use gpui_kit::{Div, Rgba, Styled, px};
use gpui_lib::controls;

use super::appearance::Appearance;
use super::controls::page_ink;
use super::system_colors::srgb;

/// The composited colours of the Settings window's form, all opaque.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroupedFormColors {
    /// The scroll view's background.
    pub form_background: Rgba,
    /// The inside of a group box.
    pub group_fill: Rgba,
    /// The divider under the pane's header.
    pub header_divider: Rgba,
    /// The divider between the sidebar and the detail pane.
    pub sidebar_divider: Rgba,
}

const fn rgb8(r: u8, g: u8, b: u8) -> Rgba {
    srgb(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
}

impl GroupedFormColors {
    pub fn of(appearance: Appearance) -> Self {
        let page = page_ink(appearance);
        let (header_divider, sidebar_divider) = match appearance {
            Appearance::Light => (rgb8(213, 213, 213), rgb8(217, 217, 217)),
            Appearance::Dark => (rgb8(70, 70, 70), rgb8(71, 69, 68)),
        };
        GroupedFormColors { form_background: page.window.into(), group_fill: page.group.into(), header_divider, sidebar_divider }
    }
}

/// The inset of the form's content from the scroll view's edges.
pub const FORM_INSET: f32 = 20.0;
/// The horizontal padding of a row inside its box.
pub const ROW_INSET: f32 = 10.0;

/// A group box at `(x, y)` of its (relative) parent, `width` by `height` points.
pub fn grouped_form_box(x: f32, y: f32, width: f32, height: f32, appearance: Appearance) -> Div {
    controls::group_shell(&page_ink(appearance)).absolute().left(px(x)).top(px(y)).w(px(width)).h(px(height))
}

/// The line between two rows at `(x, y)` of its (relative) parent, `width` points wide.
pub fn grouped_form_separator(x: f32, y: f32, width: f32, appearance: Appearance) -> Div {
    controls::group_rule(&page_ink(appearance)).absolute().left(px(x)).top(px(y)).w(px(width))
}
