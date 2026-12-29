//! A `Text` of several styles on several lines: `Text(AttributedString)` as the assistant's answers
//! and the update window show it (bold, italic, code, strikethrough, links), and the attributed
//! string of the native label that makes it selectable.
//!
//! The lines are broken by TextKit with every run in its own font and drawn with SwiftUI's glyph
//! positions, as `swift_text` does for one style. All lines have the height of the base font, which
//! holds for runs of one point size (the only kind inline Markdown makes).

use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use gpui_kit::{
    App, Bounds, Hsla, IntoElement, Pixels, RenderOnce, Rgba, SharedString, Styled, TextRun, Window, canvas, fill, point, px, size,
};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, msg_send};
use objc2_app_kit::{
    NSColor, NSFontAttributeName, NSForegroundColorAttributeName, NSLayoutManager, NSLineBreakStrategy, NSLinkAttributeName,
    NSMutableParagraphStyle, NSParagraphStyleAttributeName, NSStrikethroughStyleAttributeName, NSTextContainer, NSTextStorage,
};
use objc2_foundation::{NSMutableAttributedString, NSNumber, NSRange, NSSize, NSString, NSURL};

use super::swift_text::{baseline_offset, glyph_steps_per_pixel};
use super::system_colors::{Palette, SystemColor};
use super::system_fonts::SystemFont;

/// A piece of a text with one look.
#[derive(Clone, Debug, PartialEq)]
pub struct StyledRun {
    pub text: String,
    pub font: SystemFont,
    pub strikethrough: bool,
    /// Drawn in the link colour; a click opens it (in the native label).
    pub link: Option<String>,
}

impl StyledRun {
    pub fn plain(text: impl Into<String>, font: SystemFont) -> Self {
        StyledRun { text: text.into(), font, strikethrough: false, link: None }
    }
}

/// The pieces of one line: byte lengths into the line's text.
#[derive(Clone, Debug)]
struct Line {
    text: SharedString,
    pieces: Vec<Piece>,
    /// The spaces at which the line was broken: they count for the width of the text.
    spaces: usize,
}

#[derive(Clone, Debug)]
struct Piece {
    len: usize,
    font: SystemFont,
    strikethrough: bool,
    link: bool,
}

impl Piece {
    fn plain(len: usize, font: SystemFont) -> Self {
        Piece { len, font, strikethrough: false, link: false }
    }
}

/// A text broken into lines for one width.
#[derive(Debug)]
pub struct RichLayout {
    lines: Vec<Line>,
    font: SystemFont,
    pub runs: Vec<StyledRun>,
    /// The width it was broken for.
    pub available: f32,
}

impl RichLayout {
    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// `n` lines of the base font.
    pub fn height(&self) -> f32 {
        self.lines.len().max(1) as f32 * self.font.line_height()
    }

    /// The text without its styles.
    pub fn text(&self) -> String {
        self.runs.iter().map(|run| run.text.as_str()).collect()
    }

    /// The width SwiftUI gives the text: its widest line, with the space at which it was broken,
    /// rounded up to a device pixel and no more than the width that was offered.
    pub fn width(&self, window: &Window) -> f32 {
        let scale = window.scale_factor();
        let space = self.lines.iter().any(|line| line.spaces > 0).then(|| {
            let line = Line { text: " ".into(), pieces: vec![Piece::plain(1, self.font)], spaces: 0 };
            f32::from(shape(&line, self.font.size, window).width)
        });
        self.lines
            .iter()
            .map(|line| {
                let own = f32::from(shape(line, self.font.size, window).width);
                let with_space = (own + space.unwrap_or(0.0) * line.spaces as f32).min(self.available.max(own));
                (with_space * scale - 0.01).ceil() / scale
            })
            .fold(0.0, f32::max)
    }
}

fn shape(line: &Line, font_size: f32, window: &Window) -> std::sync::Arc<gpui_kit::LineLayout> {
    let runs: Vec<TextRun> = line
        .pieces
        .iter()
        .map(|piece| TextRun {
            len: piece.len,
            font: piece.font.gpui_font(),
            color: Hsla::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        })
        .collect();
    window.text_system().layout_line(line.text.clone(), px(font_size), &runs, None)
}

fn attributed(runs: &[StyledRun], color: Option<Rgba>, link_color: Option<Rgba>) -> Retained<NSMutableAttributedString> {
    let whole: String = runs.iter().map(|run| run.text.as_str()).collect();
    let string = NSMutableAttributedString::initWithString(NSMutableAttributedString::alloc(), &NSString::from_str(&whole));
    let paragraph = NSMutableParagraphStyle::new();
    paragraph.setLineBreakStrategy(NSLineBreakStrategy::Standard);
    let ns_color = |color: Rgba| {
        NSColor::colorWithSRGBRed_green_blue_alpha(color.r as f64, color.g as f64, color.b as f64, color.a as f64)
    };
    let mut location = 0;
    for run in runs {
        let range = NSRange::new(location, run.text.encode_utf16().count());
        location += range.length;
        let add = |key: &NSString, value: &AnyObject| unsafe { string.addAttribute_value_range(key, value, range) };
        unsafe {
            add(NSFontAttributeName, &run.font.ns_font());
            add(NSParagraphStyleAttributeName, &paragraph);
            let shown = if run.link.is_some() { link_color.or(color) } else { color };
            if let Some(shown) = shown {
                add(NSForegroundColorAttributeName, &ns_color(shown));
            }
            if run.strikethrough {
                add(NSStrikethroughStyleAttributeName, &NSNumber::new_isize(1));
            }
            if let Some(url) = run.link.as_ref().and_then(|link| NSURL::URLWithString(&NSString::from_str(link))) {
                add(NSLinkAttributeName, &url);
            }
        }
    }
    string
}

/// The attributed string of the native label that stands for the same text.
pub fn attributed_text(runs: &[StyledRun], color: Rgba, link_color: Rgba) -> Retained<NSMutableAttributedString> {
    attributed(runs, Some(color), Some(link_color))
}

fn break_lines(runs: &[StyledRun], font: SystemFont, width: f32) -> Vec<Line> {
    let whole: String = runs.iter().map(|run| run.text.as_str()).collect();
    if whole.is_empty() {
        return Vec::new();
    }
    let string = attributed(runs, None, None);
    let storage: Retained<NSTextStorage> = unsafe { msg_send![NSTextStorage::alloc(), initWithAttributedString: &*string] };
    let layout = NSLayoutManager::new();
    let container = NSTextContainer::initWithSize(NSTextContainer::alloc(), NSSize::new(width as f64, 1.0e7));
    container.setLineFragmentPadding(0.0);
    layout.addTextContainer(&container);
    storage.addLayoutManager(&layout);
    // UTF-16 offset -> byte offset, and the runs' ends in bytes.
    let mut bytes = Vec::with_capacity(whole.len() + 1);
    for (index, character) in whole.char_indices() {
        for _ in 0..character.len_utf16() {
            bytes.push(index);
        }
    }
    bytes.push(whole.len());
    let mut ends = Vec::with_capacity(runs.len());
    let mut end = 0;
    for run in runs {
        end += run.text.len();
        ends.push(end);
    }
    let glyphs = layout.glyphRangeForTextContainer(&container);
    let mut lines = Vec::new();
    let mut glyph = glyphs.location;
    while glyph < glyphs.location + glyphs.length {
        let mut range = NSRange::new(0, 0);
        unsafe { layout.lineFragmentRectForGlyphAtIndex_effectiveRange(glyph, &mut range) };
        if range.length == 0 {
            break;
        }
        let characters = unsafe { layout.characterRangeForGlyphRange_actualGlyphRange(range, std::ptr::null_mut()) };
        glyph = range.location + range.length;
        let last = bytes.len() - 1;
        let from = bytes[characters.location.min(last)];
        let to = bytes[(characters.location + characters.length).min(last)];
        let text = whole[from..to].trim_end_matches([' ', '\n', '\r', '\u{2028}', '\u{2029}']);
        let spaces = if whole[from..to].ends_with(' ') { to - from - text.len() } else { 0 };
        let to = from + text.len();
        let mut pieces = Vec::new();
        let mut at = from;
        for (run, end) in runs.iter().zip(&ends) {
            if *end > at && at < to {
                let stop = (*end).min(to);
                pieces.push(Piece {
                    len: stop - at,
                    font: run.font,
                    strikethrough: run.strikethrough,
                    link: run.link.is_some(),
                });
                at = stop;
            }
        }
        lines.push(Line { text: text.to_string().into(), pieces, spaces });
    }
    // A text that ends with a line break has an empty last line in SwiftUI too.
    if whole.ends_with('\n') {
        lines.push(Line { text: SharedString::default(), pieces: Vec::new(), spaces: 0 });
    }
    let _ = font;
    lines
}

/// The most layouts kept; the cache starts over when it is full.
const CACHE_LIMIT: usize = 20_000;

thread_local! {
    static CACHE: RefCell<HashMap<u64, Rc<RichLayout>>> = RefCell::new(HashMap::new());
}

fn key(runs: &[StyledRun], font: SystemFont, width: f32) -> u64 {
    let mut hasher = DefaultHasher::new();
    let hash_font = |font: &SystemFont, hasher: &mut DefaultHasher| {
        (font.size.to_bits(), font.weight, font.design.as_str(), font.monospaced_digit, font.italic).hash(hasher);
    };
    hash_font(&font, &mut hasher);
    width.to_bits().hash(&mut hasher);
    for run in runs {
        run.text.hash(&mut hasher);
        hash_font(&run.font, &mut hasher);
        (run.strikethrough, &run.link).hash(&mut hasher);
    }
    hasher.finish()
}

/// Breaks `runs` for `width` points (or takes the result from the cache). `font`: the base font,
/// which gives the line height. Main thread.
pub fn rich_layout(runs: &[StyledRun], font: SystemFont, width: f32) -> Rc<RichLayout> {
    let key = key(runs, font, width);
    if let Some(found) = CACHE.with(|cache| cache.borrow().get(&key).cloned()) {
        return found;
    }
    let made = Rc::new(RichLayout { lines: break_lines(runs, font, width), font, runs: runs.to_vec(), available: width });
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= CACHE_LIMIT {
            cache.clear();
        }
        cache.insert(key, made.clone());
    });
    made
}

/// `Text(text).font(font)` for `width` points.
pub fn plain_layout(text: &str, font: SystemFont, width: f32) -> Rc<RichLayout> {
    rich_layout(&[StyledRun::plain(text, font)], font, width)
}

/// Draws a [`RichLayout`]; as wide as the layout's text and as tall as its lines.
#[derive(IntoElement)]
pub struct RichText {
    layout: Rc<RichLayout>,
    color: Hsla,
}

/// `Text(attributed)` with leading alignment.
pub fn rich_text(layout: Rc<RichLayout>, color: impl Into<Hsla>) -> RichText {
    RichText { layout, color: color.into() }
}

impl RenderOnce for RichText {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let width = self.layout.width(window);
        let height = self.layout.height();
        let (layout, color) = (self.layout, self.color);
        canvas(|_, _, _| (), move |bounds, _, window, _| paint(&layout, color, bounds, window)).flex_none().w(px(width)).h(px(height))
    }
}

fn paint(layout: &RichLayout, color: Hsla, bounds: Bounds<Pixels>, window: &mut Window) {
    let scale = window.scale_factor();
    let line_height = layout.font.line_height();
    let link: Hsla = SystemColor::Link.resolve(Palette::of(window).appearance).into();
    let mask = window.content_mask().bounds;
    for (index, line) in layout.lines.iter().enumerate() {
        let top = bounds.origin.y + px(index as f32 * line_height);
        if line.text.is_empty() || top + px(line_height) < mask.origin.y || top > mask.origin.y + mask.size.height {
            continue;
        }
        let shaped = shape(line, layout.font.size, window);
        let baseline = baseline_offset(f32::from(shaped.ascent), f32::from(shaped.descent), line_height, scale);
        let origin = point(bounds.origin.x, top + px(baseline));
        let steps = glyph_steps_per_pixel(layout.font.size, scale);
        let mut ends = Vec::with_capacity(line.pieces.len());
        let mut end = 0;
        for piece in &line.pieces {
            end += piece.len;
            ends.push(end);
        }
        for run in &shaped.runs {
            for glyph in run.glyphs.iter() {
                let piece = ends.iter().position(|end| glyph.index < *end).map(|at| &line.pieces[at]);
                let shown = if piece.is_some_and(|piece| piece.link) { link } else { color };
                let exact = f32::from(origin.x + glyph.position.x);
                let quantised = (exact * scale * steps + 0.001).floor() / steps / scale;
                let at = point(px(quantised), origin.y + glyph.position.y);
                let _ = if glyph.is_emoji {
                    window.paint_emoji(at, run.font_id, glyph.id, px(layout.font.size))
                } else {
                    window.paint_glyph(at, run.font_id, glyph.id, px(layout.font.size), shown)
                };
            }
        }
        let mut start = 0;
        for piece in &line.pieces {
            let stop = start + piece.len;
            if piece.strikethrough {
                let (from, to) = (shaped.x_for_index(start), shaped.x_for_index(stop));
                let middle = origin.y - px((layout.font.size * 0.3 * scale).ceil() / scale);
                let bar = Bounds::new(point(origin.x + from, middle), size(to - from, px(1.0)));
                window.paint_quad(fill(bar, if piece.link { link } else { color }));
            }
            start = stop;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::system_fonts::Weight;
    use super::*;

    fn texts(layout: &RichLayout) -> Vec<String> {
        layout.lines.iter().map(|line| line.text.to_string()).collect()
    }

    #[test]
    fn lines_break_as_in_the_swift_captures() {
        let body = SystemFont::system(13.0);
        let runs = [
            StyledRun::plain("Build ", body),
            StyledRun::plain("112", body.weight(Weight::Bold)),
            StyledRun::plain(" is packaged and notarized, and the Homebrew cask is updated.\n\n- The test plan is ready for Thursday.", body),
        ];
        let layout = rich_layout(&runs, body, 436.0);
        assert_eq!(
            texts(&layout),
            ["Build 112 is packaged and notarized, and the Homebrew cask", "is updated.", "", "- The test plan is ready for Thursday."]
        );
        assert_eq!(layout.height(), 64.0);
        assert_eq!(layout.lines[0].pieces.iter().map(|piece| piece.len).collect::<Vec<_>>(), [6, 3, 49]);
    }

    #[test]
    fn greek_text_keeps_its_byte_offsets() {
        let body = SystemFont::system(13.0);
        let layout = plain_layout("Ωραία, στείλε μου τη λίστα μετά τη συνάντηση 🙂 και τα λέμε.", body, 200.0);
        assert!(layout.line_count() >= 2);
        assert_eq!(texts(&layout).join(" "), "Ωραία, στείλε μου τη λίστα μετά τη συνάντηση 🙂 και τα λέμε.");
    }
}
