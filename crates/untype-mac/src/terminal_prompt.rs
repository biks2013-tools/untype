//! Port of Sources/UntypeMac/TerminalPrompt.swift

use std::sync::LazyLock;

use regex::Regex;
use untype_core::swift_compat;

use crate::caret_indicator::ax::{self, Element};

/// The prompt box of a terminal coding agent such as Claude Code: the lines
/// starting with `❯` between two horizontal rules (`────`) near the bottom of
/// the screen. Terminals expose only the screen text through Accessibility,
/// so Push-to-Act reads the prompt from it when nothing is selected.
pub enum TerminalPromptParser {}

impl TerminalPromptParser {
    /// The text in the last prompt box of `screen`, or None when there is no
    /// prompt box or it is empty. Lines the terminal wrapped are joined with
    /// a space, lines the user broke with a newline.
    pub fn prompt(screen: &str) -> Option<String> {
        Self::box_text(screen).filter(|text| !text.is_empty())
    }

    /// Swift `box(in:)`: the text in the last prompt box of `screen`; empty
    /// for an empty box, None when there is no prompt box.
    pub fn box_text(screen: &str) -> Option<String> {
        let cleaned = Self::spaces_for_empty_cells(screen);
        let lines = lines(&cleaned, cleaned != screen);
        let mut bottom = lines.len() - 1;
        while bottom > 0 {
            if !is_rule(lines[bottom]) {
                bottom -= 1;
                continue;
            }
            let top = (0..bottom).rev().find(|line| is_rule(lines[*line]))?;
            let content = &lines[top + 1..bottom];
            if content.first().is_some_and(|first| swift_compat::has_prefix(first, "❯")) {
                return Some(text(content, swift_compat::count(lines[top]) as i64));
            }
            bottom = top;
        }
        None
    }

    /// The screen with each empty cell as a space. A terminal reports a
    /// cell nothing was written to as U+0000, and Claude Code's renderer
    /// moves the cursor over a space instead of writing it, so in iTerm2
    /// its words come separated by NULs. Read as they are, a dictation
    /// looked edited (its words no longer matched) and, retyped, lost its
    /// spaces: the terminal drops the NULs (plan-085).
    #[doc(hidden)]
    pub fn spaces_for_empty_cells(screen: &str) -> String {
        swift_compat::replacing_occurrences(screen, "\u{0}", " ")
    }
}

/// `components(separatedBy: "\n")` of the screen.
///
/// PORT-NOTE: in a string that came from another process Foundation does not
/// take a line feed before a combining mark for a separator; in one Swift
/// made itself (`replaced`: empty cells were replaced in it) it does.
fn lines(screen: &str, replaced: bool) -> Vec<&str> {
    static EXTENDS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\p{gcb=Extend}").expect("valid pattern"));
    let mut lines = Vec::new();
    let mut start = 0;
    for (at, _) in screen.match_indices('\n') {
        if replaced || !EXTENDS.is_match(&screen[at + 1..]) {
            lines.push(&screen[start..at]);
            start = at + 1;
        }
    }
    lines.push(&screen[start..]);
    lines
}

/// A horizontal rule, possibly with a label in it
/// (`──────── project-name ─`).
fn is_rule(line: &str) -> bool {
    let trimmed = swift_compat::trim_whitespaces(line);
    swift_compat::count(trimmed) >= 10
        && swift_compat::has_prefix(trimmed, "──────────")
        && swift_compat::has_suffix(trimmed, "─")
}

fn text(content: &[&str], width: i64) -> String {
    let available = width - 2;
    let mut pieces: Vec<&str> = Vec::new();
    for (index, raw) in content.iter().enumerate() {
        let mut line = *raw;
        if index == 0 {
            line = swift_compat::drop_first(line, 1); // ❯
            // Claude Code puts a no-break space after the ❯.
            if matches!(swift_compat::first(line), Some(" " | "\u{A0}")) {
                line = swift_compat::drop_first(line, 1);
            }
        } else {
            let mut dropped = 0;
            while dropped < 2 && swift_compat::first(line) == Some(" ") {
                line = swift_compat::drop_first(line, 1);
                dropped += 1;
            }
        }
        // `\s+$` replaced with nothing.
        pieces.push(line.trim_end_matches(char::is_whitespace));
    }
    let mut result = pieces.first().copied().unwrap_or_default().to_string();
    for pair in pieces.windows(2) {
        let (previous, next) = (pair[0], pair[1]);
        let first_word = swift_compat::split_character(next, " ").first().copied().unwrap_or_default();
        // The terminal wraps a line when the next word does not fit.
        let wrapped = !previous.is_empty()
            && !first_word.is_empty()
            && (swift_compat::count(previous) + 1 + swift_compat::count(first_word)) as i64 > available;
        result.push(if wrapped { ' ' } else { '\n' });
        result.push_str(next);
    }
    swift_compat::trim_whitespaces_and_newlines(&result).to_string()
}

/// A terminal prompt read by Push-to-Act: the terminal's text area (to check
/// the prompt again) and the prompt text.
#[derive(Clone, Debug)]
pub struct TerminalPromptAnchor {
    element: Element,
    pub text: String,
}

impl TerminalPromptAnchor {
    pub(crate) fn new(element: Element, text: String) -> Self {
        Self { element, text }
    }

    /// The prompt now on screen; None when the prompt box is empty or gone.
    pub fn current_prompt(&self) -> Option<String> {
        TerminalPromptParser::prompt(&self.element.string(ax::VALUE)?)
    }

    /// The prompt box now on screen: empty for an empty box, None when no
    /// prompt box is on screen.
    pub fn current_box(&self) -> Option<String> {
        TerminalPromptParser::box_text(&self.element.string(ax::VALUE)?)
    }
}
