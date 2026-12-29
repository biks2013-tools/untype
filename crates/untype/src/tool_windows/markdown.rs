//! Port of `UntypeAssistantView.rendered` (Sources/UntypeMac/MeetingAssistant.swift 955-959): the
//! looks SwiftUI gives the inline Markdown that `rendered` finds. Used by the assistant and by the
//! update window.

use untype_mac::untype_menu_bar_controller::rendered;

use crate::design::{Design, StyledRun, SystemFont, Weight};

/// `InlinePresentationIntent` bits that SwiftUI's `Text` shows.
const EMPHASIZED: u64 = 1;
const STRONGLY_EMPHASIZED: u64 = 2;
const CODE: u64 = 4;
const STRIKETHROUGH: u64 = 32;

/// `Text(UntypeAssistantView.rendered(text)).font(font)`.
pub fn markdown_runs(text: &str, font: SystemFont) -> Vec<StyledRun> {
    rendered(text)
        .into_iter()
        .map(|run| {
            let mut shown = font;
            if run.intent & STRONGLY_EMPHASIZED != 0 {
                shown = shown.weight(Weight::Bold);
            }
            if run.intent & EMPHASIZED != 0 {
                shown = shown.italic();
            }
            if run.intent & CODE != 0 {
                shown = shown.design(Design::Monospaced);
            }
            StyledRun { text: run.text, font: shown, strikethrough: run.intent & STRIKETHROUGH != 0, link: run.link }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_markdown_gets_its_looks_and_lists_stay_as_written() {
        let body = SystemFont::system(13.0);
        let runs = markdown_runs("## A\n- **b** *i* `c` ~~s~~ [l](https://example.invalid)", body);
        let find = |text: &str| runs.iter().find(|run| run.text == text).unwrap_or_else(|| panic!("no run {text}: {runs:?}"));
        assert_eq!(runs[0].text, "## A\n- ");
        assert_eq!(find("b").font, body.weight(Weight::Bold));
        assert_eq!(find("i").font, body.italic());
        assert_eq!(find("c").font, body.design(Design::Monospaced));
        assert!(find("s").strikethrough);
        assert_eq!(find("l").link.as_deref(), Some("https://example.invalid"));
    }
}
