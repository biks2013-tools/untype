//! `Text` on several lines: the lines are broken by TextKit (AppKit's own line breaking, the one
//! `NSTextField` and `NSTextView` use), each line is drawn with `swift_text`.
//!
//! SwiftUI's `Text` breaks lines with CoreText. TextKit gave the same breaks for every wrapped
//! text of the Settings window's Speech pane (three footers, 2 to 6 lines, 10 pt; measured in
//! `docs/design/ui-architecture.md`, decision 7); GPUI's own line wrapper is a different algorithm
//! and is not used. What is not built: `lineLimit` with truncation, mixed styles in one text,
//! selection (use `native_selectable_text` for selectable text).

use gpui_kit::{Div, Hsla, ParentElement, Styled, div, px};
use objc2::rc::Retained;
use objc2::{AnyThread, msg_send};
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSFont, NSFontAttributeName, NSLayoutManager, NSLineBreakStrategy, NSMutableParagraphStyle, NSParagraphStyleAttributeName,
    NSTextContainer, NSTextStorage,
};
use objc2_foundation::{NSDictionary, NSRange, NSSize, NSString};

use super::swift_text::swift_text;
use super::system_fonts::SystemFont;

/// `.multilineTextAlignment`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAlignment {
    Leading,
    Center,
    Trailing,
}

/// The lines TextKit breaks `text` into at `width` points, without the trailing space or newline
/// of each line. Main thread.
pub fn textkit_lines(text: &str, font: &NSFont, width: f32) -> Vec<String> {
    let font_key: &NSString = unsafe { NSFontAttributeName };
    let paragraph_key: &NSString = unsafe { NSParagraphStyleAttributeName };
    // SwiftUI breaks lines with the standard strategy, which does not leave a short last word alone
    // on a paragraph's last line (measured: "… the Homebrew cask / is updated.").
    let paragraph = NSMutableParagraphStyle::new();
    paragraph.setLineBreakStrategy(NSLineBreakStrategy::Standard);
    let (font_value, paragraph_value): (&AnyObject, &AnyObject) = (font, &paragraph);
    let attributes = NSDictionary::from_slices(&[font_key, paragraph_key], &[font_value, paragraph_value]);
    let string = NSString::from_str(text);
    let storage: Retained<NSTextStorage> =
        unsafe { msg_send![NSTextStorage::alloc(), initWithString: &*string, attributes: &*attributes] };
    let layout = NSLayoutManager::new();
    let container = NSTextContainer::initWithSize(NSTextContainer::alloc(), NSSize::new(width as f64, 1.0e7));
    container.setLineFragmentPadding(0.0);
    layout.addTextContainer(&container);
    storage.addLayoutManager(&layout);
    let glyphs = layout.glyphRangeForTextContainer(&container);
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut lines = Vec::new();
    let mut glyph = glyphs.location;
    while glyph < glyphs.location + glyphs.length {
        let mut range = NSRange::new(0, 0);
        unsafe { layout.lineFragmentRectForGlyphAtIndex_effectiveRange(glyph, &mut range) };
        if range.length == 0 {
            break;
        }
        let characters = unsafe { layout.characterRangeForGlyphRange_actualGlyphRange(range, std::ptr::null_mut()) };
        let end = (characters.location + characters.length).min(units.len());
        let line = String::from_utf16_lossy(&units[characters.location.min(end)..end]);
        lines.push(line.trim_end_matches([' ', '\n']).to_string());
        glyph = range.location + range.length;
    }
    lines
}

/// `Text(text)` wrapped to `width` points: a column of lines, each as tall as the font's line
/// height, aligned as given. The column is `width` wide.
pub fn swift_text_block(text: &str, font: SystemFont, color: impl Into<Hsla>, width: f32, alignment: TextAlignment) -> Div {
    let color = color.into();
    let lines = textkit_lines(text, &font.ns_font(), width);
    let mut column = div().flex().flex_col().w(px(width));
    column = match alignment {
        TextAlignment::Leading => column.items_start(),
        TextAlignment::Center => column.items_center(),
        TextAlignment::Trailing => column.items_end(),
    };
    column.children(lines.into_iter().map(|line| swift_text(line, font, color)))
}
