//! One line of SwiftUI `Text`, laid out and drawn as SwiftUI does on macOS.
//!
//! Port of `Text(…).font(…).foregroundStyle(…).tracking(…).textCase(…).lineLimit(1)` as the Swift UI
//! uses it for labels. A custom element, because GPUI's own text has no tracking and places the
//! baseline differently. Measured against SwiftUI (macOS 27.3.1, display scale 2):
//!
//! - frame width = the CoreText typographic width (plus the tracking after every glyph) rounded up
//!   to a device pixel; frame height = [`super::system_fonts::line_height`];
//! - the baseline lies `round(ascent)` … see [`baseline_offset`] below the top of the frame;
//! - when the frame is narrower than the text, the tail is cut and "…" is added (`.truncationMode(.tail)`).
//!
//! Multi-line, selectable and editable text is not this element's job (windows stage).

use std::sync::Arc;

use gpui_kit::{
    App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId, Hsla, InspectorElementId,
    LayoutId, LineLayout, Pixels, SharedString, Size, Style, TextRun, Window, point, px,
};

use super::system_fonts::SystemFont;

/// `Text(_:)` on one line.
pub struct SwiftText {
    text: SharedString,
    font: SystemFont,
    color: Hsla,
    tracking: f32,
    in_control: bool,
    nudge: f32,
}

/// `Text(text).font(font).foregroundStyle(color)`.
pub fn swift_text(text: impl Into<SharedString>, font: SystemFont, color: impl Into<Hsla>) -> SwiftText {
    SwiftText { text: text.into(), font, color: color.into(), tracking: 0.0, in_control: false, nudge: 0.0 }
}

impl SwiftText {
    /// `.tracking(_:)`: extra space after every glyph, in points.
    pub fn tracking(mut self, tracking: f32) -> Self {
        self.tracking = tracking;
        self
    }

    /// The label SwiftUI draws in an AppKit button: its glyphs stand on quarter device pixels, not
    /// on the half pixels of text elsewhere (measured on the update window's buttons).
    pub fn in_control(mut self) -> Self {
        self.in_control = true;
        self
    }

    /// Draws the line `dx` points to the right of its frame, exactly. GPUI puts a frame on a whole
    /// device pixel; SwiftUI starts the lines of centred and trailing text at a fraction of one.
    pub fn nudge(mut self, dx: f32) -> Self {
        self.nudge = dx;
        self
    }

    /// `.textCase(.uppercase)`.
    pub fn uppercase(mut self) -> Self {
        // PORT-NOTE: SwiftUI uppercases with the current locale; Rust's `to_uppercase` is the
        // locale-independent Unicode mapping. They differ only for Turkish, Azeri and Lithuanian.
        self.text = self.text.to_uppercase().into();
        self
    }
}

/// Where SwiftUI puts the baseline of a line of `Text`, measured from the top of its frame.
///
/// Measured in SwiftUI (`d[.firstTextBaseline]`, and the glyph rows of the gallery captures at
/// scale 2) for the system font in its three designs at 24 sizes from 6.5 to 32 pt: the first
/// baseline is the font's ascent rounded to a whole POINT (not to a device pixel), e.g. 13 pt →
/// 13, 12.5 → 12, 10.5 → 10, 9.5 → 9, 16 → 15; the line height does not enter.
pub fn baseline_offset(ascent: f32, _descent: f32, _line_height: f32, _scale: f32) -> f32 {
    ascent.round()
}

/// SwiftUI's horizontal glyph positions per device pixel; see `paint`. CoreGraphics uses fewer
/// positions the larger the glyphs are in device pixels. Measured at scale 2: 6.5 to 8 pt → 4,
/// 9 to 17 pt → 2, 18 to 26 pt → 1 (the thresholds lie between 16 and 18, and 34 and 36, device
/// pixels).
pub(super) fn glyph_steps_per_pixel(font_size: f32, scale: f32) -> f32 {
    let device_size = font_size * scale;
    if device_size < 17.0 {
        4.0
    } else if device_size < 35.0 {
        2.0
    } else {
        1.0
    }
}

fn glyph_count(layout: &LineLayout) -> usize {
    layout.runs.iter().map(|run| run.glyphs.len()).sum()
}

fn natural_width(layout: &LineLayout, tracking: f32, scale: f32) -> f32 {
    let width = f32::from(layout.width) + tracking * glyph_count(layout) as f32;
    (width * scale - 0.01).ceil() / scale
}

fn shape(text: &SharedString, font: &SystemFont, color: Hsla, window: &Window) -> Arc<LineLayout> {
    let run = TextRun {
        len: text.len(),
        font: font.gpui_font(),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window.text_system().layout_line(text.clone(), px(font.size), &[run], None)
}

/// The width SwiftUI gives `Text(text).font(font)` (with `.tracking`), in points.
pub fn swift_text_width(text: &str, font: &SystemFont, tracking: f32, window: &Window) -> f32 {
    let text: SharedString = text.to_string().into();
    let layout = shape(&text, font, Hsla::default(), window);
    natural_width(&layout, tracking, window.scale_factor())
}

/// The typographic width of a line, not rounded to a device pixel.
pub fn swift_text_exact_width(text: &str, font: &SystemFont, window: &Window) -> f32 {
    let text: SharedString = text.to_string().into();
    f32::from(shape(&text, font, Hsla::default(), window).width)
}

pub struct SwiftTextLayout {
    natural: Arc<LineLayout>,
}

impl Element for SwiftText {
    type RequestLayoutState = SwiftTextLayout;
    type PrepaintState = Arc<LineLayout>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let natural = shape(&self.text, &self.font, self.color, window);
        let width = natural_width(&natural, self.tracking, window.scale_factor());
        let height = self.font.line_height();
        let mut style = Style::default();
        style.flex_shrink = 1.0;
        style.min_size.width = px(0.0).into();
        let layout_id = window.request_measured_layout(style, move |known, available, _window, _cx| {
            let limit = match (known.width, available.width) {
                (Some(known), _) => f32::from(known),
                (None, AvailableSpace::Definite(available)) => f32::from(available),
                _ => f32::INFINITY,
            };
            Size { width: px(width.min(limit)), height: px(height) }
        });
        (layout_id, SwiftTextLayout { natural })
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
        let scale = window.scale_factor();
        let available = f32::from(bounds.size.width);
        if natural_width(&request_layout.natural, self.tracking, scale) <= available + 0.01 {
            return request_layout.natural.clone();
        }
        // `.truncationMode(.tail)`: the longest prefix that fits together with the ellipsis.
        let boundaries: Vec<usize> = self.text.char_indices().map(|(index, _)| index).collect();
        let mut best = shape(&SharedString::new_static("…"), &self.font, self.color, window);
        let (mut low, mut high) = (0usize, boundaries.len());
        while low < high {
            let middle = (low + high + 1) / 2;
            let end = boundaries.get(middle).copied().unwrap_or(self.text.len());
            let candidate: SharedString = format!("{}…", self.text[..end].trim_end()).into();
            let layout = shape(&candidate, &self.font, self.color, window);
            if natural_width(&layout, self.tracking, scale) <= available + 0.01 {
                best = layout;
                low = middle;
            } else {
                high = middle - 1;
            }
        }
        best
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        layout: &mut Self::PrepaintState,
        window: &mut Window,
        _cx: &mut App,
    ) {
        let scale = window.scale_factor();
        let font_size = px(self.font.size);
        let baseline = baseline_offset(
            f32::from(layout.ascent),
            f32::from(layout.descent),
            self.font.line_height(),
            scale,
        );
        let origin = point(bounds.origin.x, bounds.origin.y + px(baseline));
        let steps = glyph_steps_per_pixel(self.font.size, scale);
        let mut index = 0usize;
        for run in &layout.runs {
            for glyph in run.glyphs.iter() {
                // SwiftUI's text layer places each glyph on the half device pixel at or before its
                // exact position (measured on the captures: positions with a device fraction of
                // 0.457…0.494 are drawn at .0, 0.555 and 0.605 at .5, 0.752 and 0.787 at .5). GPUI
                // would round to the nearest quarter, so the position is quantised here first.
                let exact = f32::from(origin.x + glyph.position.x) + self.nudge + self.tracking * index as f32;
                // GPUI's own rounding is to the nearest quarter.
                let quantised =
                    if self.in_control { exact } else { (exact * scale * steps + 0.001).floor() / steps / scale };
                let at = point(px(quantised), origin.y + glyph.position.y);
                let _ = if glyph.is_emoji {
                    window.paint_emoji(at, run.font_id, glyph.id, font_size)
                } else {
                    window.paint_glyph(at, run.font_id, glyph.id, font_size, self.color)
                };
                index += 1;
            }
        }
    }
}

/// Rounded up to half a point, as SwiftUI rounds the width of a text at scale 2.
pub fn half_up(value: f32) -> f32 {
    (value * 2.0 - 0.001).ceil() / 2.0
}

/// The nearest half point, ties up: where SwiftUI puts an edge at scale 2.
pub fn half_nearest(value: f32) -> f32 {
    (value * 2.0 + 0.5 + 0.001).floor() / 2.0
}
