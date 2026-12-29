//! Port of Sources/UntypeMac/TurnFieldText.swift

use std::sync::{Mutex, PoisonError};

use objc2_app_kit::NSRunningApplication;
use objc2_core_foundation::CFRange;
use objc2_core_graphics::CGEventFlags;
use untype_core::swift_compat;

use crate::caret_indicator::CaretLocator;
use crate::caret_indicator::ax::{self, Element};
use crate::hands_free_punctuation::{UserKeystroke, UserTypingTrail};
use crate::live_focused_input_typer::{LiveFocusedInputTyper, LiveInputEdit, LiveKeyboardPoster, contains_newline};
use crate::selected_text_reader::SelectedTextReader;
use crate::sentence_context::{is_selected, is_terminal, sleep_milliseconds, substring, utf16};
use crate::terminal_prompt::{TerminalPromptAnchor, TerminalPromptParser};

/// What the field holds of a turn's dictated text when the turn ends
/// (plan-071). The user may have moved the caret and typed during the turn,
/// so the text in the field is not always what was spoken, in that order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnFieldReading {
    /// What untype typed, with the caret right after it.
    AsTyped,
    /// The user changed it or moved the caret: the turn's text as it stands
    /// in the field now.
    Edited(String),
    /// It changed in a way untype cannot follow; why (never text).
    NotFollowed(String),
}

impl TurnFieldReading {
    fn not_followed(reason: &str) -> Self {
        Self::NotFollowed(reason.to_string())
    }
}

/// A range of UTF-16 units: Swift's `NSRange`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Utf16Range {
    pub location: i64,
    pub length: i64,
}

/// Where a turn's text stands in the field. Pure.
pub enum TurnFieldRegion {}

impl TurnFieldRegion {
    /// The range (UTF-16) of the turn's text in `value`, the field's text
    /// now: what stands between the text that was before the caret and the
    /// text that was after it when the turn started. None when either of
    /// them is no longer there unchanged.
    pub fn in_field(value: &str, before: &str, after: &str) -> Option<Utf16Range> {
        let text = utf16(value);
        let size = text.len() as i64;
        let head_length = utf16(before).len() as i64;
        let tail_length = utf16(after).len() as i64;
        if size < head_length + tail_length
            || !swift_compat::strings_equal(&substring(&text, 0, head_length), before)
            || !swift_compat::strings_equal(&substring(&text, size - tail_length, tail_length), after)
        {
            return None;
        }
        Some(Utf16Range { location: head_length, length: size - head_length - tail_length })
    }

    /// The turn's text in a terminal prompt box, where the caret is not
    /// reported: what follows the prompt as it was when the turn started
    /// (`kept`, the first of the two). When the prompt no longer starts with
    /// it (it was a suggestion shown in an empty prompt, or the user changed
    /// it), the whole prompt is the turn's text.
    pub fn in_prompt(now: &str, at_press: &str) -> (String, String) {
        if !at_press.is_empty()
            && let Some(text) = swift_compat::strip_prefix(now, at_press)
        {
            return (at_press.to_string(), text.to_string());
        }
        (String::new(), now.to_string())
    }
}

/// For fields that cannot be read: the turn's text as it follows from
/// untype's own keystrokes and the keys the user pressed, as long as the
/// caret stayed at the end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypedTailModel {
    text: Option<String>,
    touched: bool,
}

impl Default for TypedTailModel {
    /// Swift `TypedTailModel()`: an empty text, not an unknown one.
    fn default() -> Self {
        Self::new("")
    }
}

impl TypedTailModel {
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: Some(text.into()), touched: false }
    }

    /// The turn's text in the field; None once it cannot be told (the caret
    /// was moved, a shortcut was used).
    pub fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }

    /// The user pressed a key or clicked during the turn.
    pub fn touched(&self) -> bool {
        self.touched
    }

    /// untype typed: Backspaces, then characters.
    pub fn typed(&mut self, edit: &LiveInputEdit) {
        if let Some(current) = &self.text {
            self.text = Some(format!("{}{}", swift_compat::drop_last(current, edit.delete_count), edit.insert));
        }
    }

    pub fn note(&mut self, keystroke: &UserKeystroke) {
        self.touched = true;
        let Some(current) = self.text.take() else {
            return;
        };
        self.text = match keystroke {
            UserKeystroke::Text(typed) => Some(current + typed),
            // Erased text that was there before the turn.
            UserKeystroke::Erase if current.is_empty() => None,
            UserKeystroke::Erase => Some(swift_compat::drop_last(&current, 1).to_string()),
            // The word erased was there before the turn.
            UserKeystroke::EraseWord if is_all_whitespace(&current) => None,
            UserKeystroke::EraseWord => Some(UserTypingTrail::erasing_word(&current)),
            UserKeystroke::Move => None,
        };
    }
}

/// Swift `text.allSatisfy(\.isWhitespace)`.
pub(crate) fn is_all_whitespace(text: &str) -> bool {
    use unicode_segmentation::UnicodeSegmentation as _;
    text.graphemes(true).all(swift_compat::is_whitespace_character)
}

/// How the turn's text in the field was replaced with the processed text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnFieldReplacement {
    /// The turn's text is selected (how): inserting the text replaces it.
    Selected(&'static str),
    /// The turn's text was erased and the processed text typed.
    Typed,
    /// The turn's text was erased; this text (it has a line break) is to be
    /// pasted.
    Paste(String),
    /// Nothing usable was done; why (never text).
    Failed(&'static str),
}

enum Kind {
    Field { element: Element, before: String, after: String },
    Prompt { anchor: TerminalPromptAnchor, at_press: String },
}

/// The place a turn's text goes to, captured when the turn starts, so the
/// text can be read back when the turn ends and replaced with the processed
/// text: a control that reports its text and caret through Accessibility,
/// or the prompt box of a terminal coding agent (read from the screen).
pub struct TurnFieldAnchor {
    kind: Kind,
    /// The prompt as last read and the part of it that is not the turn's
    /// (`now`, `kept`).
    last_prompt: Mutex<Option<(String, String)>>,
}

impl TurnFieldAnchor {
    fn new(kind: Kind) -> Self {
        Self { kind, last_prompt: Mutex::new(None) }
    }

    /// For the event log.
    pub fn name(&self) -> &'static str {
        match self.kind {
            Kind::Field { .. } => "text field",
            Kind::Prompt { .. } => "terminal prompt",
        }
    }

    /// None when the focused control of `app` offers neither: no focused
    /// control, a password field, a control without text or caret, text
    /// selected, or a terminal that shows no prompt box.
    pub fn capture(app: &NSRunningApplication) -> Option<Self> {
        let element = CaretLocator::focused_element()?;
        element.set_timeout(0.25);
        if element.process_identifier() != Some(app.processIdentifier()) {
            return None;
        }
        if is_terminal(app) {
            if element.string(ax::ROLE).as_deref() != Some(ax::TEXT_AREA_ROLE) {
                return None;
            }
            let prompt_box = TerminalPromptParser::box_text(&element.string(ax::VALUE)?)?;
            return Some(Self::new(Kind::Prompt {
                anchor: TerminalPromptAnchor::new(element, prompt_box.clone()),
                at_press: prompt_box,
            }));
        }
        if element.string(ax::SUBROLE).as_deref() == Some(ax::SECURE_TEXT_FIELD_SUBROLE) {
            return None;
        }
        let text = utf16(&element.string(ax::VALUE)?);
        let size = text.len() as i64;
        let range = element.selected_range()?;
        let caret = range.location as i64;
        if range.length != 0 || caret < 0 || caret > size {
            return None;
        }
        Some(Self::new(Kind::Field {
            element,
            before: substring(&text, 0, caret),
            after: substring(&text, caret, size - caret),
        }))
    }

    /// The turn's text in the field now, against `typed` (what untype
    /// typed). `user_touched`: the user pressed a key or clicked during the
    /// turn (a terminal does not report its caret, so only that tells that
    /// the caret may have moved).
    pub fn read(&self, typed: &str, user_touched: bool) -> TurnFieldReading {
        match &self.kind {
            Kind::Field { element, before, after } => {
                if !has_focus(element) {
                    return TurnFieldReading::not_followed("another control has the focus");
                }
                let Some(value) = element.string(ax::VALUE) else {
                    return TurnFieldReading::not_followed("the control's text cannot be read");
                };
                let Some(range) = TurnFieldRegion::in_field(&value, before, after) else {
                    return TurnFieldReading::not_followed("the text around the dictation changed");
                };
                let region = substring(&utf16(&value), range.location, range.length);
                if swift_compat::strings_equal(&region, typed) {
                    if element.selected_range().is_some_and(|caret| {
                        caret.length != 0 || caret.location as i64 != range.location + range.length
                    }) {
                        return TurnFieldReading::Edited(region);
                    }
                    return TurnFieldReading::AsTyped;
                }
                if swift_compat::trim_whitespaces_and_newlines(&region).is_empty() {
                    return TurnFieldReading::not_followed("nothing of the dictation is left in the field");
                }
                TurnFieldReading::Edited(region)
            }
            Kind::Prompt { anchor, at_press } => {
                let Some(now) = anchor.current_box() else {
                    return TurnFieldReading::not_followed("the prompt box is not on screen");
                };
                let (kept, text) = TurnFieldRegion::in_prompt(&now, at_press);
                *self.last_prompt.lock().unwrap_or_else(PoisonError::into_inner) = Some((now, kept));
                if !user_touched && LiveFocusedInputTyper::same_words(&text, typed) {
                    return TurnFieldReading::AsTyped;
                }
                let trimmed = swift_compat::trim_whitespaces_and_newlines(&text);
                if trimmed.is_empty() {
                    return TurnFieldReading::not_followed("nothing of the dictation is left in the prompt");
                }
                TurnFieldReading::Edited(trimmed.to_string())
            }
        }
    }

    /// Replaces the turn's text in the field with `text`, or prepares it
    /// (see `TurnFieldReplacement`).
    pub async fn replace(&self, text: &str) -> TurnFieldReplacement {
        match &self.kind {
            Kind::Field { element, before, after } => select(element, before, after).await,
            Kind::Prompt { anchor, .. } => self.rewrite(anchor, text).await,
        }
    }

    // MARK: A terminal prompt box

    /// Extra key presses that make up for characters the screen text does
    /// not show exactly (a wrapped line). Harmless at either end of the prompt.
    const KEY_MARGIN: usize = 8;

    /// The caret is taken to the end of the prompt with Right, the turn's
    /// text is erased with Backspace, and `text` is typed.
    async fn rewrite(&self, anchor: &TerminalPromptAnchor, text: &str) -> TurnFieldReplacement {
        let last_prompt = self.last_prompt.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let Some((now, kept)) = last_prompt else {
            return TurnFieldReplacement::Failed("the prompt was not read");
        };
        let now_count = swift_compat::count(&now);
        let kept_count = swift_compat::count(&kept);
        let turn = swift_compat::drop_first(&now, kept_count);
        SelectedTextReader::press_key(124, CGEventFlags::empty(), now_count + Self::KEY_MARGIN).await;
        if kept.is_empty() {
            SelectedTextReader::press_backspace(now_count + Self::KEY_MARGIN).await;
            sleep_milliseconds(150).await;
        } else {
            // What stood in the prompt before the turn stays: erase exactly
            // the turn's text, then check the screen and correct.
            SelectedTextReader::press_backspace(swift_compat::count(turn)).await;
            let mut restored = false;
            for _ in 0..3 {
                let Some(current) = settled_box(anchor).await else {
                    return TurnFieldReplacement::Failed("the prompt box is not on screen at delivery");
                };
                if swift_compat::strings_equal(&current, &kept) {
                    restored = true;
                    break;
                }
                let current_count = swift_compat::count(&current);
                if swift_compat::has_prefix(&current, &kept) {
                    SelectedTextReader::press_backspace(current_count - kept_count).await;
                } else if swift_compat::has_prefix(&kept, &current) {
                    let missing = swift_compat::drop_first(&kept, current_count);
                    LiveKeyboardPoster::new().apply_and_wait(LiveInputEdit::new(0, missing)).await;
                } else {
                    return TurnFieldReplacement::Failed(
                        "the prompt changed while the dictated text was being replaced",
                    );
                }
            }
            if !restored {
                return TurnFieldReplacement::Failed("the dictated text could not be erased from the prompt");
            }
        }
        let lead = if kept.is_empty() { "" } else { leading_whitespace(turn) };
        let insert = format!("{lead}{text}");
        if contains_newline(&insert) {
            return TurnFieldReplacement::Paste(insert);
        }
        LiveKeyboardPoster::new().apply_and_wait(LiveInputEdit::new(0, insert)).await;
        TurnFieldReplacement::Typed
    }
}

/// Whether `element` is still the focused control.
fn has_focus(element: &Element) -> bool {
    CaretLocator::focused_element().is_some_and(|focused| focused.is_same(element))
}

/// Swift `text.prefix(while: { $0.isWhitespace })`.
fn leading_whitespace(text: &str) -> &str {
    use unicode_segmentation::UnicodeSegmentation as _;
    let end = text
        .grapheme_indices(true)
        .find(|(_, character)| !swift_compat::is_whitespace_character(character))
        .map_or(text.len(), |(offset, _)| offset);
    &text[..end]
}

// MARK: A control that reports its text

async fn select(element: &Element, before: &str, after: &str) -> TurnFieldReplacement {
    use TurnFieldReplacement::{Failed, Selected};

    if !has_focus(element) {
        return Failed("another control has the focus at delivery");
    }
    let found = element
        .string(ax::VALUE)
        .and_then(|value| TurnFieldRegion::in_field(&value, before, after).map(|region| (utf16(&value), region)));
    let Some((text, region)) = found else {
        return Failed("the text around the dictation changed before delivery");
    };
    let wanted = CFRange { location: region.location as isize, length: region.length as isize };
    if element.set_selected_range(wanted) && is_selected(element, wanted) {
        return Selected("accessibility");
    }
    // The control does not take an Accessibility selection (web views):
    // arrow keys from wherever the caret stands inside the turn's text.
    let end = region.location + region.length;
    let caret = element
        .selected_range()
        .filter(|caret| caret.length == 0)
        .map(|caret| caret.location as i64)
        .filter(|caret| *caret >= region.location && *caret <= end);
    let Some(caret) = caret else {
        return Failed("the control did not take the selection and the cursor is not inside the dictated text");
    };
    let to_end = swift_compat::count(&substring(&text, caret, end - caret));
    SelectedTextReader::press_key(124, CGEventFlags::empty(), to_end).await;
    let all = swift_compat::count(&substring(&text, region.location, region.length));
    SelectedTextReader::press_key(123, CGEventFlags::MaskShift, all).await;
    for _ in 0..10 {
        if is_selected(element, wanted) {
            return Selected("keys");
        }
        sleep_milliseconds(30).await;
    }
    if element.selected_range().is_some_and(|now| now.length > 0) {
        // Something else got selected: collapse it, so nothing is replaced.
        SelectedTextReader::press_key(124, CGEventFlags::empty(), 1).await;
    }
    Failed("neither Accessibility nor the arrow keys selected the dictated text")
}

/// The prompt box once the screen stopped changing (at most 1.2 s).
async fn settled_box(anchor: &TerminalPromptAnchor) -> Option<String> {
    sleep_milliseconds(80).await;
    let mut last = anchor.current_box();
    for _ in 0..14 {
        sleep_milliseconds(80).await;
        let next = anchor.current_box();
        let same = match (&next, &last) {
            (Some(next), Some(last)) => swift_compat::strings_equal(next, last),
            (None, None) => true,
            _ => false,
        };
        if same {
            return next;
        }
        last = next;
    }
    last
}
