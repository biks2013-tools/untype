//! The texts of the Settings window that are more than one plain line: footers, wrapped values,
//! texts cut in the middle.

use gpui_kit::{Div, Hsla, ParentElement, Styled, Window, div, px};

use crate::design::{SystemFont, half_up, swift_text, swift_text_exact_width, swift_text_width, textkit_lines};

/// Widths are sums of half points: a text that has exactly its own width is not cut.
const TOLERANCE: f32 = 0.05;

/// A wrapped text, ready to be drawn.
pub(super) struct WrappedText {
    lines: Vec<String>,
    /// How far right of the block's left edge each line starts.
    starts: Vec<f32>,
    /// The width of the block: its longest line, with the space the line was broken at.
    pub width: f32,
    pub height: f32,
    font: SystemFont,
}

/// Breaks `text` at `width` points. `trailing`: the lines end at the same place, as SwiftUI sets the
/// footers and the values of a grouped form.
///
/// Measured in the Swift app (view dumps and captures of every pane): the block is as wide as its
/// longest line INCLUDING a space at its end (but not wider than `width`), and stands at the leading edge; trailing
/// lines end (without their space) at the block's right edge. So the longest line of a footer
/// starts one space (about 3 points) to the right of a footer of one line.
pub(super) fn wrap(text: &str, font: SystemFont, width: f32, max_lines: Option<usize>, trailing: bool, window: &Window) -> WrappedText {
    let mut lines = textkit_lines(text, &font.ns_font(), width);
    let limit = max_lines.unwrap_or(usize::MAX).max(1);
    if lines.len() > limit {
        // `.lineLimit(n)`: the last line takes the rest of the text, cut at the end.
        let rest = lines.split_off(limit - 1).join(" ");
        lines.push(truncate_tail(&rest, font, width, window));
    }
    let space = swift_text_exact_width("n n", &font, window) - 2.0 * swift_text_exact_width("n", &font, window);
    let widths: Vec<f32> = lines.iter().map(|line| swift_text_exact_width(line, &font, window)).collect();
    let last = lines.len().saturating_sub(1);
    // Every line but the last counts with a space, also one that was broken after a hyphen.
    let block = widths.iter().enumerate().map(|(index, own)| if index < last { own + space } else { *own }).fold(0.0, f32::max);
    let block = half_up(block).min(width);
    let starts = widths.iter().map(|own| if trailing { block - own } else { 0.0 }).collect();
    WrappedText { height: font.line_height() * lines.len() as f32, lines, starts, width: block, font }
}

impl WrappedText {
    /// The block as an element of its own size.
    pub fn element(self, color: impl Into<Hsla>) -> Div {
        let color = color.into();
        let height = self.font.line_height();
        let mut block = div().relative().flex_none().w(px(self.width)).h(px(self.height));
        for (index, (line, start)) in self.lines.into_iter().zip(self.starts).enumerate() {
            // The frame stands on a whole device pixel and the rest of the distance is drawn.
            let left = (start * 2.0).floor() / 2.0;
            block = block.child(
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(index as f32 * height))
                    .w(px(self.width - left + 40.0))
                    .child(swift_text(line, self.font, color).nudge(start - left)),
            );
        }
        block
    }
}

/// `.truncationMode(.tail)` as a string.
fn truncate_tail(text: &str, font: SystemFont, width: f32, window: &Window) -> String {
    if swift_text_width(text, &font, 0.0, window) <= width + TOLERANCE {
        return text.to_string();
    }
    let characters: Vec<char> = text.chars().collect();
    let cut = |count: usize| format!("{}…", characters[..count].iter().collect::<String>().trim_end());
    let fits = longest(characters.len(), |count| swift_text_exact_width(&cut(count), &font, window) <= width);
    cut(fits)
}

/// `.lineLimit(1).truncationMode(.middle)`: the text, or its two ends around "…".
///
/// The room left of the sign is half of what the sign leaves; the rest goes to the end of the text
/// (compared on the monospaced paths of the Prompts pane and on a proportional status text).
pub(super) fn truncate_middle(text: &str, font: SystemFont, width: f32, window: &Window) -> String {
    if swift_text_width(text, &font, 0.0, window) <= width + TOLERANCE {
        return text.to_string();
    }
    let characters: Vec<char> = text.chars().collect();
    let measure = |part: &[char]| swift_text_exact_width(&part.iter().collect::<String>(), &font, window);
    let room = width - measure(&['…']);
    let head = longest(characters.len(), |count| measure(&characters[..count]) <= room / 2.0);
    let left = room - measure(&characters[..head]);
    let tail = longest(characters.len() - head, |count| measure(&characters[characters.len() - count..]) <= left);
    let mut result: String = characters[..head].iter().collect();
    result.push('…');
    result.extend(&characters[characters.len() - tail..]);
    result
}

/// The largest count up to `limit` for which `fits` holds (it holds for all smaller ones).
fn longest(limit: usize, fits: impl Fn(usize) -> bool) -> usize {
    let (mut low, mut high) = (0, limit);
    while low < high {
        let middle = (low + high).div_ceil(2);
        if fits(middle) { low = middle } else { high = middle - 1 }
    }
    low
}
