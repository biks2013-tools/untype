//! Port of Sources/UntypeMac/SelectedTextReader.swift
//!
//! PORT-NOTE: `@MainActor` in Swift. Nothing here needs the main thread, so
//! the functions can be called from any; the async ones need a tokio runtime
//! (they sleep).

use std::time::{Duration, Instant};

use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
use objc2_core_foundation::CFRange;
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation, CGKeyCode,
};
use untype_core::swift_compat;

use crate::caret_indicator::ax::{self, Element};
use crate::focused_input_delivery::FocusedInputDeliveryResult;
use crate::focused_input_helper::PasteboardSnapshot;
use crate::live_focused_input_typer::UNTYPE_SYNTHETIC_KEYBOARD_EVENT_MARKER;
use crate::sentence_context::{sleep_milliseconds, substring, utf16};
use crate::terminal_prompt::{TerminalPromptAnchor, TerminalPromptParser};

/// Reads the text selected in the frontmost app at push-to-talk press time
/// (Selection operator).
pub enum SelectedTextReader {}

/// Swift `SelectedTextReader.AccessibilityResult`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccessibilityResult {
    /// The focused element reports a non-empty selection.
    Selected(String),
    /// The focused element supports selections and nothing is selected.
    NothingSelected,
    /// No focused element, or it does not expose `AXSelectedText`
    /// (terminals, some Electron apps): only a copy can tell.
    Unsupported,
}

fn is_blank(text: &str) -> bool {
    swift_compat::trim_whitespaces_and_newlines(text).is_empty()
}

/// The system-wide focused element.
fn focused_element() -> Option<Element> {
    let system = Element::system_wide();
    // A hung app must not stall the press.
    system.set_timeout(0.25);
    system.focused()
}

fn has_text(element: &Element, attribute: &str, text: &str) -> bool {
    element.string(attribute).is_some_and(|found| swift_compat::strings_equal(&found, text))
}

impl SelectedTextReader {
    /// `AXSelectedText` of the system-wide focused element. No side effects.
    pub fn read_accessibility() -> AccessibilityResult {
        match focused_element().and_then(|element| element.string(ax::SELECTED_TEXT)) {
            None => AccessibilityResult::Unsupported,
            Some(text) if is_blank(&text) => AccessibilityResult::NothingSelected,
            Some(text) => AccessibilityResult::Selected(text),
        }
    }

    /// Push-to-Act with nothing selected: selects the whole text of the
    /// focused field through Accessibility, so it is processed and replaced
    /// like a selection. None (nothing changed) when there is no focused
    /// field, it is empty, or its selection cannot be set and read back.
    pub fn select_whole_focused_field() -> Option<WholeFieldSelection> {
        let element = focused_element()?;
        let text = element.string(ax::VALUE).filter(|text| !is_blank(text))?;
        let original = element.selected_range()?;
        let whole = CFRange { location: 0, length: utf16(&text).len() as isize };
        if !element.set_selected_range(whole) {
            return None;
        }
        let selected = has_text(&element, ax::SELECTED_TEXT, &text);
        let selection = WholeFieldSelection { element, original_range: original, text };
        if !selected {
            selection.restore();
            return None;
        }
        Some(selection)
    }

    /// Push-to-Act in a terminal with nothing selected: the prompt box of a
    /// terminal coding agent (Claude Code) read from the focused text area,
    /// which holds the screen. None when the focused element is not such a
    /// text area or shows no non-empty prompt.
    pub fn read_terminal_prompt() -> Option<TerminalPromptAnchor> {
        let element = focused_element()?;
        if element.string(ax::ROLE).as_deref() != Some(ax::TEXT_AREA_ROLE) {
            return None;
        }
        let prompt = TerminalPromptParser::prompt(&element.string(ax::VALUE)?)?;
        Some(TerminalPromptAnchor::new(element, prompt))
    }

    /// Presses Backspace `times` times in the app in front (marked as
    /// untype's own keys, so the hotkey monitors ignore them).
    pub async fn press_backspace(times: usize) {
        Self::press_key(51, CGEventFlags::empty(), times).await;
    }

    /// Presses a key `times` times in the app in front (marked as untype's
    /// own keys, so the hotkey monitors ignore them).
    pub async fn press_key(key_code: CGKeyCode, flags: CGEventFlags, times: usize) {
        for index in 0..times {
            post_key(key_code, flags);
            if index % 20 == 19 {
                sleep_milliseconds(5).await;
            }
        }
    }

    /// The element and range of the current Accessibility selection, so the
    /// selection can be replaced later even if focus has moved (Push-to-Act
    /// shows a pop-up in between). None when the focused element does not
    /// report both `AXSelectedText` (equal to `text`) and `AXSelectedTextRange`.
    pub fn capture_anchor(text: &str) -> Option<SelectionAnchor> {
        let element = focused_element()?;
        if !has_text(&element, ax::SELECTED_TEXT, text) {
            return None;
        }
        let range = element.selected_range().filter(|range| range.length > 0)?;
        Some(SelectionAnchor { element, range, text: text.to_string() })
    }

    /// [`Self::read_by_copying_within`] the default 300 milliseconds.
    pub async fn read_by_copying() -> Option<String> {
        Self::read_by_copying_within(Duration::from_millis(300)).await
    }

    /// Copies the selection with a synthetic ⌘C, reads it, and puts the
    /// previous pasteboard contents back. None when the app copied nothing.
    pub async fn read_by_copying_within(timeout: Duration) -> Option<String> {
        let change_count = || autoreleasepool(|_| NSPasteboard::generalPasteboard().changeCount());

        let saved = autoreleasepool(|_| PasteboardSnapshot::new(&NSPasteboard::generalPasteboard()));
        let before = change_count();
        post_key(8, CGEventFlags::MaskCommand); // C
        let deadline = Instant::now() + timeout;
        while change_count() == before && Instant::now() < deadline {
            sleep_milliseconds(10).await;
        }
        if change_count() == before {
            return None;
        }
        let text = autoreleasepool(|_| {
            let pasteboard = NSPasteboard::generalPasteboard();
            // SAFETY: a constant of AppKit.
            let text = pasteboard
                .stringForType(unsafe { NSPasteboardTypeString })
                .map(|text| ax::string_from_ns(&text));
            saved.restore(&pasteboard);
            text
        });
        text.filter(|text| !is_blank(text))
    }

    /// Moves the caret to the end of the selection (Right arrow), so text
    /// typed next is inserted after it instead of replacing it.
    pub fn collapse_selection_to_end() {
        post_key(124, CGEventFlags::empty());
    }
}

/// Marked like live typing, so the hotkey monitors ignore it; a
/// private-state source keeps the held push-to-talk modifier out.
fn post_key(key_code: CGKeyCode, flags: CGEventFlags) {
    let Some(source) = CGEventSource::new(CGEventSourceStateID::Private) else {
        return;
    };
    let (Some(down), Some(up)) = (
        CGEvent::new_keyboard_event(Some(&source), key_code, true),
        CGEvent::new_keyboard_event(Some(&source), key_code, false),
    ) else {
        return;
    };
    for event in [&down, &up] {
        CGEvent::set_flags(Some(event), flags);
        CGEvent::set_integer_value_field(
            Some(event),
            CGEventField::EventSourceUserData,
            UNTYPE_SYNTHETIC_KEYBOARD_EVENT_MARKER,
        );
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(event));
    }
}

/// The whole text of a field, selected by Push-to-Act because nothing was
/// selected; `restore()` puts the caret/selection back (on cancel).
#[derive(Clone, Debug)]
pub struct WholeFieldSelection {
    element: Element,
    original_range: CFRange,
    pub text: String,
}

impl WholeFieldSelection {
    pub fn restore(&self) {
        self.element.set_selected_range(self.original_range);
    }
}

/// A selection captured through Accessibility: its element, range and text.
/// `replace(…)` writes into that element directly, independent of which
/// window has the keyboard focus at delivery time.
#[derive(Clone, Debug)]
pub struct SelectionAnchor {
    element: Element,
    range: CFRange,
    text: String,
}

impl SelectionAnchor {
    /// Re-selects the captured range and replaces it with `replacement`.
    /// Returns None (nothing written) when the element is gone, the range no
    /// longer holds the captured text, or the control ignored the write;
    /// the caller then falls back to ordinary focused-input delivery.
    pub fn replace(&self, replacement: &str) -> Option<FocusedInputDeliveryResult> {
        self.element.set_timeout(1.0);
        if !self.element.set_selected_range(self.range) {
            return None;
        }
        if !has_text(&self.element, ax::SELECTED_TEXT, &self.text) || !self.element.is_settable(ax::SELECTED_TEXT) {
            return None;
        }
        if !self.element.set_string(ax::SELECTED_TEXT, replacement) {
            return None;
        }
        // A control that accepts the write but changes nothing still holds
        // the captured text at the range: report failure so the caller falls
        // back. Any other state means the replacement landed (never write twice).
        if let Some(value) = self.element.string(ax::VALUE)
            && let Some(original) = checked_substring(&value, self.range.location as i64, utf16(&self.text).len() as i64)
            && swift_compat::strings_equal(&original, &self.text)
            && !swift_compat::strings_equal(replacement, &self.text)
        {
            return None;
        }
        Some(FocusedInputDeliveryResult {
            target_role: self.element.string(ax::ROLE),
            target_subrole: self.element.string(ax::SUBROLE),
            ..FocusedInputDeliveryResult::success("ax-selection")
        })
    }
}

fn checked_substring(value: &str, location: i64, length: i64) -> Option<String> {
    let units = utf16(value);
    (location >= 0 && location.saturating_add(length) <= units.len() as i64)
        .then(|| substring(&units, location, length))
}
