//! What the overlay's view is laid out and drawn with: text at a place, text that shrinks or is cut
//! as SwiftUI does it, and the shapes under it.
//!
//! PORT-NOTE: the overlay is 274 x 84 points and never changes its size, so its view places every
//! part by the numbers SwiftUI's stacks give (checked against the view dumps of the reference
//! scenes) instead of using GPUI's flex layout. The frames of the controls are then known while the
//! view is drawn, which is what the controller needs for the mouse.

use gpui_kit::{AnyElement, Div, IntoElement, ParentElement, Rgba, Styled, Window, div, px};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};

use crate::design::{
    CAPSULE_RADIUS, SystemFont, continuous_rounded_rectangle, half_up, swift_text, swift_text_width, textkit_lines, to_hsla,
    with_opacity,
};

/// A frame in points, from the top-left corner of the view.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub const fn frame(x: f32, y: f32, w: f32, h: f32) -> Frame {
    Frame { x, y, w, h }
}

impl Frame {
    pub fn cg(self) -> CGRect {
        CGRect::new(CGPoint::new(self.x.into(), self.y.into()), CGSize::new(self.w.into(), self.h.into()))
    }

    pub fn max_x(self) -> f32 {
        self.x + self.w
    }

    pub fn mid_y(self) -> f32 {
        self.y + self.h / 2.0
    }

    /// A box of this size in the middle.
    pub fn centered(self, w: f32, h: f32) -> Frame {
        frame(self.x + (self.w - w) / 2.0, self.y + (self.h - h) / 2.0, w, h)
    }

    /// The box, positioned in its parent.
    pub fn element(self) -> Div {
        div().absolute().left(at(self.x)).top(at(self.y)).w(px(self.w)).h(px(self.h))
    }
}

/// A position, with SwiftUI's rounding: a place exactly between two device pixels goes to the right
/// or lower one. GPUI takes the left or upper one, and rounds a length in points before
/// `swiftui_pixel_rounding` can move it, so the tie is broken here.
fn at(position: f32) -> gpui_kit::Pixels {
    px(position + 0.004)
}

/// `Text(text).font(font)` on one line at a place; cut at the tail when `w` is too narrow.
pub fn text(place: (f32, f32), w: f32, text: impl Into<String>, font: SystemFont, color: Rgba) -> AnyElement {
    div()
        .absolute()
        .left(at(place.0))
        .top(at(place.1))
        .w(px(w))
        .child(swift_text(text.into(), font, to_hsla(color)))
        .into_any_element()
}

pub fn text_width(text: &str, font: &SystemFont, window: &Window) -> f32 {
    half_up(swift_text_width(text, font, 0.0, window))
}

/// `.truncationMode(.tail)`: the text as it fits in `width`, and the width it then takes.
pub fn fit_tail(text: &str, font: &SystemFont, width: f32, window: &Window) -> (String, f32) {
    let natural = text_width(text, font, window);
    if natural <= width {
        return (text.to_string(), natural);
    }
    cut(text, width, |text| text_width(text, font, window), false)
}

/// The longest beginning (or, `head`, end) of the text that fits together with "…".
fn cut(text: &str, width: f32, measure: impl Fn(&str) -> f32, head: bool) -> (String, f32) {
    let characters = untype_core::swift_compat::count(text);
    let candidate = |count: usize| {
        if head {
            let from = untype_core::swift_compat::prefix(text, characters - count).len();
            format!("…{}", text[from..].trim_start())
        } else {
            format!("{}…", untype_core::swift_compat::prefix(text, count).trim_end())
        }
    };
    let (mut low, mut high) = (0, characters);
    while low < high {
        let middle = (low + high).div_ceil(2);
        if measure(&candidate(middle)) <= width { low = middle } else { high = middle - 1 }
    }
    let text = candidate(low);
    let width = measure(&text);
    (text, width)
}

fn scaled(font: SystemFont, scale: f32) -> SystemFont {
    SystemFont { size: font.size * scale, ..font }
}

/// `.lineLimit(1).minimumScaleFactor(smallest)`: the font shrinks until the text fits, then the
/// text is cut.
pub fn shrink_line(text: &str, font: SystemFont, width: f32, smallest: f32, window: &Window) -> (String, SystemFont, f32) {
    let natural = text_width(text, &font, window);
    if natural <= width {
        return (text.to_string(), font, natural);
    }
    let mut scale = (width / natural).clamp(smallest, 1.0);
    // The system font's spacing changes with its size, so the widths are not proportional.
    while scale > smallest && text_width(text, &scaled(font, scale), window) > width {
        scale = (scale - 0.005).max(smallest);
    }
    let font = scaled(font, scale);
    let (text, width) = fit_tail(text, &font, width, window);
    (text, font, width)
}

/// `cardBody` (5534–5544): up to two lines, shrinking a little before the text is cut. The lines and
/// their font.
pub fn card_lines(text: &str, font: SystemFont, width: f32, smallest: f32, cut_head: bool, window: &Window) -> (Vec<String>, SystemFont) {
    let mut scale = 1.0_f32;
    loop {
        let font = scaled(font, scale);
        let mut lines = textkit_lines(text, &font.ns_font(), width);
        if lines.len() <= 2 {
            return (lines, font);
        }
        if scale <= smallest {
            // The last line holds all that is left, cut to its width.
            let rest = lines.split_off(1).join(" ");
            let measure = |text: &str| text_width(text, &font, window);
            let last = if measure(&rest) <= width { rest } else { cut(&rest, width, measure, cut_head).0 };
            lines.push(last);
            return (lines, font);
        }
        scale = (scale - 0.01).max(smallest);
    }
}

/// `Capsule(style: .continuous).fill(color)`.
pub fn capsule(at: Frame, fill: Rgba) -> Div {
    at.element().child(continuous_rounded_rectangle(f32::from(CAPSULE_RADIUS)).fill(to_hsla(fill)))
}

/// `.opacity(_:)` on the colours of a part, layer by layer as macOS draws it.
pub fn dim(color: Rgba, opacity: f32) -> Rgba {
    with_opacity(color, opacity)
}
