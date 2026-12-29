//! Port of Sources/UntypeMac/HandsFreePunctuation.swift
//!
//! The preferences `untype_ui_settings` stores are always here; the rest is
//! behind the feature `text`.

#[cfg(feature = "text")]
pub use text::*;

use serde::Serialize;
use untype_core::swift_compat::decode_optional;

/// Settings → Push-to-Talk → Hands-free: how the text of a hands-free turn
/// (a tap of the hotkey) is written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HandsFreePreferences {
    /// The user ends the sentences: untype writes no full stop at a pause,
    /// and starts with a capital only after a full stop (nil: the default, off).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_punctuates: Option<bool>,
    /// With `userPunctuates`: a pause of `pausePeriodSeconds` or more still
    /// gets a full stop (nil: the default, off).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub period_after_pause: Option<bool>,
}

untype_core::swift_decodable!(HandsFreePreferences {
    user_punctuates: decode_optional = "userPunctuates",
    period_after_pause: decode_optional = "periodAfterPause",
});

impl HandsFreePreferences {
    /// The pause, measured between the end of one recognised utterance and
    /// the first words of the next. The provider needs about half a second
    /// to end an utterance, so this is 3.5 to 4 seconds of silence.
    pub const PAUSE_PERIOD_SECONDS: f64 = 3.0;

    pub fn new(user_punctuates: Option<bool>, period_after_pause: Option<bool>) -> Self {
        Self { user_punctuates, period_after_pause }
    }

    pub fn leaves_punctuation_to_user(&self) -> bool {
        self.user_punctuates.unwrap_or(false)
    }

    pub fn adds_period_after_pause(&self) -> bool {
        self.leaves_punctuation_to_user() && self.period_after_pause.unwrap_or(false)
    }
}

// PORT-NOTE: outside the module below because the hotkey group
// (`UntypeReturnEscapeKeyTap`) needs it without the feature `text`; in Swift
// it stands between `LiveUtteranceShaper` and `UserTypingTrail`.
/// What the user did on the keyboard or with the mouse during a hands-free
/// turn, as far as it changes what stands before the caret.
#[cfg(any(feature = "hotkeys", feature = "text", feature = "runtime"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UserKeystroke {
    /// Characters were typed.
    Text(String),
    /// Backspace.
    Erase,
    /// The word before the caret was erased (Option+Backspace, Control+W):
    /// the spaces right before the caret go, then the word; the space in
    /// front of that word stays.
    EraseWord,
    /// The caret may be elsewhere now: an arrow key, a click, a shortcut.
    Move,
}

#[cfg(feature = "text")]
mod text {
    use libc::pid_t;
    use untype_core::swift_compat;

    use super::UserKeystroke;
    use crate::caret_indicator::ax::{self, Element};
    use crate::caret_indicator::{CaretLocator, is_newline};
    use crate::sentence_context::{is_terminal_identifier, substring, utf16};
    use crate::turn_field_text::is_all_whitespace;

    /// The text around the caret of the field being dictated into.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct LiveCaretContext {
        /// The text before the caret (only its end matters).
        pub before: String,
        /// Nothing follows the caret on its line (None: not known).
        pub ends_line: Option<bool>,
    }

    impl LiveCaretContext {
        pub fn new(before: impl Into<String>, ends_line: Option<bool>) -> Self {
            Self { before: before.into(), ends_line }
        }
    }

    /// Writes one recognised utterance the way it should enter the text at the
    /// caret when the user ends the sentences themselves.
    pub enum LiveUtteranceShaper {}

    impl LiveUtteranceShaper {
        /// - `context`: the text before the caret; None when the field does not
        ///   tell (then only the provider's closing full stop is dropped).
        /// - `period_first`: a long pause came before this utterance: it closes
        ///   the sentence before it with a full stop.
        pub fn shape(utterance: &str, context: Option<&LiveCaretContext>, period_first: bool) -> String {
            let body = Self::without_closing_period(utterance);
            let Some(context) = context.filter(|_| !body.is_empty()) else {
                return body;
            };
            if period_first {
                return format!(". {}", capitalized(&body));
            }
            let before = &context.before;
            let last_written = {
                use unicode_segmentation::UnicodeSegmentation as _;
                before.graphemes(true).rev().find(|character| !swift_compat::is_whitespace_character(character))
            };
            let starts_sentence = last_written.is_none_or(|last| is_terminator(last, &body));
            let text = if starts_sentence { capitalized(&body) } else { lowercased(&body) };
            let needs_space = swift_compat::last(before)
                .is_some_and(|last| !swift_compat::is_whitespace_character(last) && !is_opener(last));
            if needs_space { format!(" {text}") } else { text }
        }

        /// The utterance without the full stop the provider closes it with (an
        /// ellipsis, a question mark and an exclamation mark stay).
        pub fn without_closing_period(utterance: &str) -> String {
            let text = swift_compat::trim_whitespaces_and_newlines(utterance);
            match swift_compat::strip_suffix(text, ".") {
                Some(open) if !swift_compat::has_suffix(text, "..") => open.to_string(),
                _ => text.to_string(),
            }
        }
    }

    fn is_opener(character: &str) -> bool {
        matches!(character, "(" | "[" | "{" | "«" | "“" | "‘" | "\"" | "'")
    }

    /// The Greek question mark looks like a semicolon: it ends a sentence
    /// only before Greek text.
    fn is_terminator(character: &str, body: &str) -> bool {
        use unicode_segmentation::UnicodeSegmentation as _;

        if matches!(character, "." | "!" | "?" | "…") {
            return true;
        }
        if !matches!(character, ";" | "\u{37E}") {
            return false;
        }
        let first_letter =
            body.graphemes(true).find(|character| character.chars().next().is_some_and(char::is_alphabetic));
        first_letter.is_some_and(|letter| {
            letter.chars().any(|scalar| matches!(scalar, '\u{370}'..='\u{3FF}' | '\u{1F00}'..='\u{1FFF}'))
        })
    }

    /// `character.uppercased()`.
    fn uppercase(character: &str) -> String {
        character.chars().flat_map(char::to_uppercase).collect()
    }

    /// Swift `Character.isCased` and the two that build on it: a single
    /// scalar goes by its Unicode property, anything else by whether its
    /// case mappings change it.
    fn is_uppercase(character: &str) -> bool {
        if is_single_scalar(character, char::is_uppercase) {
            return true;
        }
        swift_compat::strings_equal(character, &uppercase(character))
            && !swift_compat::strings_equal(character, &swift_compat::lowercased(character))
    }

    fn is_lowercase(character: &str) -> bool {
        if is_single_scalar(character, char::is_lowercase) {
            return true;
        }
        swift_compat::strings_equal(character, &swift_compat::lowercased(character))
            && !swift_compat::strings_equal(character, &uppercase(character))
    }

    fn is_single_scalar(character: &str, property: fn(char) -> bool) -> bool {
        let mut scalars = character.chars();
        scalars.next().is_some_and(property) && scalars.next().is_none()
    }

    fn capitalized(text: &str) -> String {
        match swift_compat::first(text) {
            Some(first) if is_lowercase(first) => format!("{}{}", uppercase(first), &text[first.len()..]),
            _ => text.to_string(),
        }
    }

    /// The provider starts every utterance with a capital. Inside a sentence
    /// that capital goes, unless the word carries its own: "I", or a word
    /// with more capitals (an acronym). A name at the start of an utterance
    /// cannot be told apart and is written in lower case.
    fn lowercased(text: &str) -> String {
        use unicode_segmentation::UnicodeSegmentation as _;

        let Some(first) = swift_compat::first(text).filter(|first| is_uppercase(first)) else {
            return text.to_string();
        };
        let word: Vec<&str> =
            text.graphemes(true).take_while(|character| !swift_compat::is_whitespace_character(character)).collect();
        if word[0] == "I" && matches!(word.get(1), None | Some(&"'" | &"’")) {
            return text.to_string();
        }
        if word[1..].iter().any(|character| is_uppercase(character)) {
            return text.to_string();
        }
        format!("{}{}", swift_compat::lowercased(first), &text[first.len()..])
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum Edit {
        Text(String),
        Erase,
        EraseWord,
    }

    /// What the user typed after untype's last words, for fields that do not
    /// report their text: a full stop typed by hand is known from its key.
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct UserTypingTrail {
        /// The user's edits since untype last wrote, or since the caret was
        /// last moved, in order.
        edits: Vec<Edit>,
        typed: String,
        moved: bool,
    }

    impl UserTypingTrail {
        pub fn new() -> Self {
            Self::default()
        }

        /// Typed by the user since then and still there: this is what stands
        /// right before the caret.
        pub fn typed(&self) -> &str {
            &self.typed
        }

        /// The caret may have left the end of untype's text.
        pub fn moved(&self) -> bool {
            self.moved
        }

        pub fn note(&mut self, keystroke: &UserKeystroke) {
            match keystroke {
                UserKeystroke::Text(text) => {
                    self.typed.push_str(text);
                    self.edits.push(Edit::Text(text.clone()));
                }
                UserKeystroke::Erase => {
                    if !self.typed.is_empty() {
                        self.typed = swift_compat::drop_last(&self.typed, 1).to_string();
                        self.edits.push(Edit::Erase);
                    } else if !self.moved {
                        self.edits.push(Edit::Erase);
                    }
                }
                UserKeystroke::EraseWord => {
                    if self.moved && is_all_whitespace(&self.typed) {
                        // A word that is not known was erased. What is left before
                        // the caret ends where a word started: after a space (or at
                        // the start of the line), so no space is to be added.
                        self.typed = " ".to_string();
                        self.edits = vec![Edit::Text(" ".to_string())];
                    } else {
                        self.typed = Self::erasing_word(&self.typed);
                        self.edits.push(Edit::EraseWord);
                    }
                }
                UserKeystroke::Move => {
                    // What was typed before is no longer known to stand before the
                    // caret; what is typed from now on does.
                    self.moved = true;
                    self.typed.clear();
                    self.edits.clear();
                }
            }
        }

        /// `text` after the word at its end is erased as terminals and text
        /// fields do it: the spaces at the end go, then the word.
        pub fn erasing_word(text: &str) -> String {
            let mut rest = text;
            for whitespace in [true, false] {
                while let Some(last) = swift_compat::last(rest)
                    && swift_compat::is_whitespace_character(last) == whitespace
                {
                    rest = &rest[..rest.len() - last.len()];
                }
            }
            rest.to_string()
        }

        /// The end of the text before the caret, given what untype wrote last.
        /// After the caret was moved, what the user typed since then is certain
        /// (a space, a line break: no second space follows) and the text before
        /// it is taken to be untype's; None when nothing was typed since (then
        /// it is not known).
        pub fn before(&self, written: &str) -> Option<String> {
            if self.moved && self.edits.is_empty() {
                return None;
            }
            let mut text = written.to_string();
            for edit in &self.edits {
                match edit {
                    Edit::Text(typed) => text.push_str(typed),
                    Edit::Erase => text = swift_compat::drop_last(&text, 1).to_string(),
                    Edit::EraseWord => text = Self::erasing_word(&text),
                }
            }
            Some(text)
        }
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    struct Utterance {
        context: Option<LiveCaretContext>,
        period_first: bool,
        /// The user's keys before the utterance started.
        trail_before: UserTypingTrail,
    }

    /// The text of a hands-free turn when the user ends the sentences: every
    /// utterance is written once it starts, for the place the caret is at then.
    /// So the user can type a full stop, or move the caret, between utterances
    /// and the next words follow from what is there.
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct HandsFreeTextFlow {
        committed: String,
        partial: String,
        current: Option<Utterance>,
        last_final_at: Option<f64>,
        pause_period_seconds: Option<f64>,
        trail: UserTypingTrail,
    }

    impl HandsFreeTextFlow {
        /// `pause_period_seconds` None: a pause never writes a full stop.
        pub fn new(pause_period_seconds: Option<f64>) -> Self {
            Self { pause_period_seconds, ..Self::default() }
        }

        /// What untype has written for the finished utterances.
        pub fn committed(&self) -> &str {
            &self.committed
        }

        /// A key or click of the user, between or during utterances.
        pub fn note(&mut self, keystroke: &UserKeystroke) {
            if self.partial.is_empty()
                && let Some(begun) = self.current.take()
            {
                // Words were recognised and taken back: nothing of this
                // utterance is in the field. It starts again with its next
                // words, from what stands before the caret then (with this key).
                self.trail = begun.trail_before;
            }
            self.trail.note(keystroke);
        }

        /// Everything to be in the field: the finished utterances and the one
        /// being recognised.
        pub fn text(&self) -> String {
            format!("{}{}", self.committed, self.partial)
        }

        /// `context` reads the text around the caret; called once, when an
        /// utterance starts, before any of it is typed.
        pub fn update_partial(&mut self, text: &str, now: f64, context: impl FnOnce() -> Option<LiveCaretContext>) {
            if swift_compat::trim_whitespaces_and_newlines(text).is_empty() {
                self.partial.clear();
                return;
            }
            let utterance = self.begin(now, context);
            self.partial = LiveUtteranceShaper::shape(text, utterance.context.as_ref(), utterance.period_first);
        }

        pub fn commit_final(&mut self, text: &str, now: f64, context: impl FnOnce() -> Option<LiveCaretContext>) {
            self.partial.clear();
            if swift_compat::trim_whitespaces_and_newlines(text).is_empty() {
                self.current = None;
                return;
            }
            let utterance = self.begin(now, context);
            self.committed += &LiveUtteranceShaper::shape(text, utterance.context.as_ref(), utterance.period_first);
            self.current = None;
            self.last_final_at = Some(now);
        }

        fn begin(&mut self, now: f64, read: impl FnOnce() -> Option<LiveCaretContext>) -> Utterance {
            if let Some(current) = &self.current {
                return current.clone();
            }
            // "Nothing before the caret" after untype wrote into the field: the
            // control does not report its caret (it answers as an empty field
            // would). It is not believed.
            let field = read().filter(|answer| {
                !(answer.before.is_empty() && (!self.committed.is_empty() || !self.trail.typed.is_empty()))
            });
            let period_first = self.closes_sentence(now, field.as_ref());
            // A field that does not tell: before the caret stands what untype
            // wrote last and what the user typed after it (their full stop is
            // known from its key). After a click or an arrow key only what was
            // typed since then, after untype's own text, is left to go by.
            let context = field.or_else(|| {
                let known = self.trail.before(&self.committed).unwrap_or_else(|| self.committed.clone());
                (!known.is_empty()).then(|| LiveCaretContext::new(known, None))
            });
            let utterance = Utterance { context, period_first, trail_before: std::mem::take(&mut self.trail) };
            self.current = Some(utterance.clone());
            utterance
        }

        /// A long pause closes the sentence, but only where that is certainly
        /// meant: the caret still stands right after what untype wrote last, at
        /// the end of its line, and that text ends in a letter or a digit.
        fn closes_sentence(&self, now: f64, field: Option<&LiveCaretContext>) -> bool {
            let (Some(pause), Some(last_final_at), Some(field)) =
                (self.pause_period_seconds, self.last_final_at, field)
            else {
                return false;
            };
            now - last_final_at >= pause
                && field.ends_line == Some(true)
                && !self.committed.is_empty()
                && swift_compat::last(&field.before).is_some_and(swift_compat::contains_letter_or_number)
                && swift_compat::has_suffix(&field.before, swift_compat::suffix(&self.committed, 12))
        }
    }

    /// Reads the text around the caret of the focused control through
    /// Accessibility. No side effects.
    pub enum LiveCaretContextReader {}

    impl LiveCaretContextReader {
        const CHARACTERS_BEFORE: i64 = 80;

        /// None when `pid` has no focused text control that reports its text and
        /// caret (terminals, some web views), or it is a password field.
        pub fn read(pid: pid_t) -> Option<LiveCaretContext> {
            // A terminal's text area holds the screen, not the text being typed.
            if ax::bundle_identifier(pid).is_some_and(|identifier| is_terminal_identifier(&identifier)) {
                return None;
            }
            let element = CaretLocator::focused_element()?;
            element.set_timeout(0.25);
            if element.process_identifier() != Some(pid) {
                return None;
            }
            if element.string(ax::SUBROLE).as_deref() == Some(ax::SECURE_TEXT_FIELD_SUBROLE) {
                return None;
            }
            let selection = element.selected_range()?;
            let location = selection.location as i64;
            if location < 0 {
                return None;
            }
            // Text replaces a selection: what counts is what is before it.
            let start = (location - Self::CHARACTERS_BEFORE).max(0);
            let after = location.saturating_add(selection.length as i64);
            let line_ends = |next: &str| next.is_empty() || swift_compat::first(next).is_some_and(is_newline);
            if let Some(before) = string(&element, start, location - start) {
                let next = string(&element, after, 1);
                return Some(LiveCaretContext::new(before, next.as_deref().map(line_ends)));
            }
            let text = utf16(&element.string(ax::VALUE)?);
            if after > text.len() as i64 {
                return None;
            }
            let before = substring(&text, start, location - start);
            Some(LiveCaretContext::new(before, Some(line_ends(&substring(&text, after, 1)))))
        }
    }

    /// The characters of a range; None when the control does not offer them.
    /// A range that reaches past the end gives None for some controls: the
    /// one character after the caret is then not known.
    fn string(element: &Element, location: i64, length: i64) -> Option<String> {
        if length == 0 {
            return Some(String::new());
        }
        element.string_for_range(location, length)
    }
}
