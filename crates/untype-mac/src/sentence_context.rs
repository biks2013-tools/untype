//! Port of Sources/UntypeMac/SentenceContext.swift
//!
//! The value `untype_turn_context` holds is always here; what finds the
//! sentence around the caret and selects it is behind the feature `text`.

#[cfg(feature = "text")]
pub use text::*;

/// The sentence around the caret at push-to-talk press time: the part before
/// the caret and the part after it. With Refine on, the dictation is refined
/// together with both parts and the result replaces the whole sentence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SentenceSpan {
    /// UTF-16 offset of the sentence start in the field's text.
    pub location: i64,
    pub before: String,
    pub after: String,
}

impl SentenceSpan {
    /// Longest part (UTF-16 units) on either side of the caret; longer text
    /// without sentence punctuation is not treated as a sentence.
    pub const MAX_PART_LENGTH: i64 = 1500;

    pub fn new(location: i64, before: impl Into<String>, after: impl Into<String>) -> Self {
        Self { location, before: before.into(), after: after.into() }
    }

    /// UTF-16 length of the sentence as captured.
    pub fn length(&self) -> i64 {
        (self.before.encode_utf16().count() + self.after.encode_utf16().count()) as i64
    }
}

#[cfg(feature = "text")]
mod text {
    use std::time::Duration;

    use objc2_app_kit::NSRunningApplication;
    use objc2_core_foundation::CFRange;
    use objc2_core_graphics::CGEventFlags;
    use untype_core::swift_compat;

    use super::SentenceSpan;
    use crate::caret_indicator::CaretLocator;
    use crate::caret_indicator::ax::{self, Element};
    use crate::selected_text_reader::SelectedTextReader;

    impl SentenceSpan {
        /// The sentence around `caret` (a UTF-16 offset) in `text`. None when the
        /// caret is not inside a sentence (start of a line or right after a
        /// finished sentence, with nothing after it) or a part is too long.
        pub fn around(caret: i64, text: &str) -> Option<Self> {
            let units = utf16(text);
            let caret = usize::try_from(caret).ok().filter(|caret| *caret <= units.len())?;
            let mut start = 0;
            for index in (0..caret).rev() {
                let unit = units[index];
                if is_newline(unit) {
                    start = index + 1;
                    break;
                }
                if is_terminator(unit) {
                    let after_closers = skip_closers(&units, index + 1, caret);
                    if index + 1 == caret || after_closers == units.len() || is_whitespace(units[after_closers]) {
                        start = after_closers;
                        break;
                    }
                }
            }
            while start < caret && is_whitespace(units[start]) {
                start += 1;
            }
            let mut end = units.len();
            for index in caret..units.len() {
                let unit = units[index];
                if is_newline(unit) {
                    end = index;
                    break;
                }
                if is_terminator(unit) {
                    let after_closers = skip_closers(&units, index + 1, units.len());
                    if after_closers == units.len() || is_whitespace(units[after_closers]) {
                        end = after_closers;
                        break;
                    }
                }
            }
            while end > caret && is_whitespace(units[end - 1]) {
                end -= 1;
            }
            if (caret - start) as i64 > Self::MAX_PART_LENGTH || (end - caret) as i64 > Self::MAX_PART_LENGTH {
                return None;
            }
            let before = String::from_utf16_lossy(&units[start..caret]);
            let after = String::from_utf16_lossy(&units[caret..end]);
            if is_blank(&before) && is_blank(&after) {
                return None;
            }
            Some(Self::new(start as i64, before, after))
        }

        /// The whole sentence with `dictation` at the caret. A full stop the
        /// recognizer put at the end of the dictation is dropped when the
        /// sentence continues after the caret.
        pub fn compose(&self, dictation: &str) -> String {
            let mut spoken = swift_compat::trim_whitespaces_and_newlines(dictation);
            let continues = !is_blank(&self.after);
            if continues
                && matches!(swift_compat::last(spoken), Some("." | "…"))
                && !swift_compat::has_suffix(spoken, "..")
            {
                spoken = swift_compat::drop_last(spoken, 1);
            }
            let mut text = self.before.clone();
            if let Some(last) = swift_compat::last(&self.before)
                && !swift_compat::is_whitespace_character(last)
                && !matches!(last, "(" | "[" | "{" | "«" | "“" | "\"" | "'")
            {
                text.push(' ');
            }
            text.push_str(spoken);
            if let Some(first) = swift_compat::first(&self.after)
                && !swift_compat::is_whitespace_character(first)
                // U+037E is canonically equivalent to the semicolon.
                && !matches!(
                    first,
                    "." | "," | ";" | "\u{37E}" | ":" | "!" | "?" | "…" | ")" | "]" | "}" | "»" | "”"
                )
            {
                text.push(' ');
            }
            text + &self.after
        }

        /// The part of `processed` (the processed whole sentence) that stands
        /// where the dictation was, when both captured parts survived unchanged.
        /// Used when the sentence cannot be replaced in the field.
        pub fn dictation_only(&self, processed: &str) -> Option<String> {
            let head = swift_compat::trim_whitespaces_and_newlines(&self.before);
            let tail = swift_compat::trim_whitespaces_and_newlines(&self.after);
            let text = swift_compat::trim_whitespaces_and_newlines(processed);
            let (head_count, tail_count) = (swift_compat::count(head), swift_compat::count(tail));
            if swift_compat::count(text) < head_count + tail_count
                || !swift_compat::has_prefix(text, head)
                || !swift_compat::has_suffix(text, tail)
            {
                return None;
            }
            let middle = swift_compat::drop_last(swift_compat::drop_first(text, head_count), tail_count);
            let middle = swift_compat::trim_whitespaces_and_newlines(middle);
            (!middle.is_empty()).then(|| middle.to_string())
        }
    }

    fn is_blank(text: &str) -> bool {
        swift_compat::trim_whitespaces_and_newlines(text).is_empty()
    }

    fn skip_closers(units: &[u16], start: usize, limit: usize) -> usize {
        let mut index = start;
        while index < limit && is_closer(units[index]) {
            index += 1;
        }
        index
    }

    fn is_newline(unit: u16) -> bool {
        matches!(unit, 0x0A | 0x0D | 0x2028 | 0x2029)
    }

    fn is_whitespace(unit: u16) -> bool {
        matches!(unit, 0x20 | 0x09 | 0xA0) || is_newline(unit)
    }

    /// . ! ? ; … and the Greek question mark.
    fn is_terminator(unit: u16) -> bool {
        matches!(unit, 0x2E | 0x21 | 0x3F | 0x3B | 0x2026 | 0x037E)
    }

    /// " ' ) ] } » ” ’
    fn is_closer(unit: u16) -> bool {
        matches!(unit, 0x22 | 0x27 | 0x29 | 0x5D | 0x7D | 0xBB | 0x201D | 0x2019)
    }

    /// `text as NSString`: its UTF-16 units.
    pub(crate) fn utf16(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    /// `NSString.substring(with:)`.
    ///
    /// PORT-NOTE: a range outside the text, which only a control that
    /// answers nonsense can cause, is cut to the text; Swift ends the
    /// process there.
    pub(crate) fn substring(units: &[u16], location: i64, length: i64) -> String {
        let size = units.len() as i64;
        let start = location.clamp(0, size);
        let end = location.saturating_add(length).clamp(start, size);
        String::from_utf16_lossy(&units[start as usize..end as usize])
    }

    /// `Task.sleep(for: .milliseconds(…))`.
    pub(crate) async fn sleep_milliseconds(milliseconds: u64) {
        tokio::time::sleep(Duration::from_millis(milliseconds)).await;
    }

    /// What focused-input delivery does with a turn whose text is a whole
    /// sentence (the dictation refined together with the sentence around it).
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum SentenceDeliveryPlan {
        /// The turn's text is the dictation only: deliver it the regular way.
        NotUsed,
        /// The sentence is selected in the field: inserting the text replaces it.
        RegionSelected,
        /// The sentence could not be selected: deliver this text (the dictation
        /// part only) the regular way.
        DictationOnly(String),
        /// The turn's text was edited in the field (plan-071) and has already
        /// been replaced there with the processed text, by keystrokes.
        Typed,
        /// As `Typed`, but this text (it has a line break) is still to be pasted.
        Paste(String),
        /// The turn's text was edited in the field and could not be replaced:
        /// the field is left as it is. Why (never text).
        Untouched(String),
    }

    /// The focused control and the sentence around its caret, captured at
    /// push-to-talk press time. `select_region()` selects that sentence again at
    /// delivery time, including whatever was typed live at the caret meanwhile.
    #[derive(Clone, Debug)]
    pub struct SentenceAnchor {
        pub span: SentenceSpan,
        element: Element,
        /// The field's text before and after the sentence, to recognize the
        /// sentence again at delivery time.
        head: String,
        tail: String,
    }

    /// Swift `SentenceAnchor.Capture`.
    #[derive(Clone, Debug)]
    pub enum SentenceAnchorCapture {
        Captured(SentenceAnchor),
        /// Why not, for the event log (no text content).
        NotCaptured(String),
    }

    /// Swift `SentenceAnchor.Selection`.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum SentenceAnchorSelection {
        /// The sentence is selected; how ("accessibility" or "keys").
        Selected(&'static str),
        /// Nothing is selected; why, for the event log (no text content).
        Failed(&'static str),
    }

    impl SentenceAnchor {
        /// Terminals: their text area holds the screen, not an editable sentence.
        pub const TERMINAL_BUNDLE_IDENTIFIERS: [&'static str; 9] = [
            "com.apple.Terminal",
            "com.googlecode.iterm2",
            "com.mitchellh.ghostty",
            "com.cmuxterm.app",
            "dev.warp.Warp-Stable",
            "net.kovidgoyal.kitty",
            "org.alacritty",
            "com.github.wez.wezterm",
            "co.zeit.hyper",
        ];

        /// The sentence around the caret of the focused control of `app`. Not
        /// captured when there is no such control, it is a terminal or a
        /// password field, it has a selection, its selection cannot be set, or
        /// the caret is not inside a sentence. No side effects.
        pub fn capture(app: &NSRunningApplication) -> SentenceAnchorCapture {
            match Self::try_capture(app) {
                Ok(anchor) => SentenceAnchorCapture::Captured(anchor),
                Err(reason) => SentenceAnchorCapture::NotCaptured(reason),
            }
        }

        fn try_capture(app: &NSRunningApplication) -> Result<Self, String> {
            if is_terminal(app) {
                return Err("terminal".to_string());
            }
            let element = CaretLocator::focused_element().ok_or("the app reports no focused control")?;
            element.set_timeout(0.25);
            let role = element.string(ax::ROLE).unwrap_or_else(|| "unknown role".to_string());
            if element.process_identifier() != Some(app.processIdentifier()) {
                return Err("the focused control belongs to another app".to_string());
            }
            if element.string(ax::SUBROLE).as_deref() == Some(ax::SECURE_TEXT_FIELD_SUBROLE) {
                return Err("password field".to_string());
            }
            let value =
                element.string(ax::VALUE).ok_or_else(|| format!("the focused control ({role}) reports no text"))?;
            let range = element
                .selected_range()
                .ok_or_else(|| format!("the focused control ({role}) reports no cursor position"))?;
            if range.length != 0 {
                return Err("text is selected".to_string());
            }
            if !element.is_settable(ax::SELECTED_TEXT_RANGE) {
                return Err(format!("the selection of the focused control ({role}) cannot be set"));
            }
            let text = utf16(&value);
            let caret = range.location as i64;
            let span = SentenceSpan::around(caret, &value).ok_or_else(|| {
                format!("the cursor is not inside a sentence ({role}, cursor at {caret} of {})", text.len())
            })?;
            let end = span.location + span.length();
            let head = substring(&text, 0, span.location);
            let tail = substring(&text, end, text.len() as i64 - end);
            Ok(Self { element, span, head, tail })
        }

        /// Selects the sentence as it stands now (with the text typed live at
        /// the caret): through Accessibility, or with arrow keys where the
        /// control does not take an Accessibility selection (web views). Fails,
        /// with nothing selected, when the control is no longer the focused one
        /// or the text around the sentence or the sentence's own parts changed.
        pub async fn select_region(&self) -> SentenceAnchorSelection {
            use SentenceAnchorSelection::{Failed, Selected};

            let Some(focused) = CaretLocator::focused_element() else {
                return Failed("no focused control at delivery");
            };
            if !focused.is_same(&self.element) {
                return Failed("another control has the focus at delivery");
            }
            let Some(value) = self.element.string(ax::VALUE) else {
                return Failed("the control's text cannot be read at delivery");
            };
            let text = utf16(&value);
            let size = text.len() as i64;
            let region_length = size - utf16(&self.head).len() as i64 - utf16(&self.tail).len() as i64;
            if region_length < self.span.length() {
                return Failed("the text got shorter during the dictation");
            }
            let location = self.span.location;
            let region_end = location + region_length;
            if !swift_compat::strings_equal(&substring(&text, 0, location), &self.head)
                || !swift_compat::strings_equal(&substring(&text, region_end, size - region_end), &self.tail)
            {
                return Failed("the text around the sentence changed during the dictation");
            }
            let region = substring(&text, location, region_length);
            if !swift_compat::has_prefix(&region, &self.span.before)
                || !swift_compat::has_suffix(&region, &self.span.after)
            {
                return Failed("the sentence itself changed during the dictation");
            }
            let original = self.element.selected_range();
            let wanted = CFRange { location: location as isize, length: region_length as isize };
            if self.element.set_selected_range(wanted) && is_selected(&self.element, wanted) {
                return Selected("accessibility");
            }
            // Not taken through Accessibility: the caret must be where it was
            // (right after the live text) for the arrow keys to select the
            // sentence.
            let caret_location = region_end - utf16(&self.span.after).len() as i64;
            if let Some(now) = self.element.selected_range()
                && (now.location as i64 != caret_location || now.length != 0)
                && let Some(original) = original
            {
                self.element.set_selected_range(original);
            }
            if !self
                .element
                .selected_range()
                .is_some_and(|caret| caret.length == 0 && caret.location as i64 == caret_location)
            {
                return Failed(
                    "the control did not take the selection and the cursor is not right after the dictated text",
                );
            }
            SelectedTextReader::press_key(124, CGEventFlags::empty(), swift_compat::count(&self.span.after)).await;
            SelectedTextReader::press_key(123, CGEventFlags::MaskShift, swift_compat::count(&region)).await;
            for _ in 0..10 {
                if is_selected(&self.element, wanted) {
                    return Selected("keys");
                }
                sleep_milliseconds(30).await;
            }
            // The keys selected something else: back to the caret after the
            // live text (end of the selection, then left over the last part).
            if self.element.selected_range().is_some_and(|now| now.length > 0) {
                SelectedTextReader::press_key(124, CGEventFlags::empty(), 1).await;
            }
            sleep_milliseconds(60).await;
            if let Some(now) = self.element.selected_range()
                && now.length == 0
                && now.location as i64 > caret_location
            {
                let over = (now.location as i64).min(size) - caret_location;
                let back = swift_compat::count(&substring(&text, caret_location, over));
                SelectedTextReader::press_key(123, CGEventFlags::empty(), back).await;
                sleep_milliseconds(60).await;
            }
            Failed("neither Accessibility nor the arrow keys selected the sentence")
        }

        /// UTF-16 length of the field's text now (to wait for live keystrokes).
        pub fn value_length(&self) -> Option<i64> {
            self.element.string(ax::VALUE).map(|value| utf16(&value).len() as i64)
        }
    }

    /// Whether `app` is one of the terminals.
    pub(crate) fn is_terminal(app: &NSRunningApplication) -> bool {
        app.bundleIdentifier().is_some_and(|identifier| is_terminal_identifier(&identifier.to_string()))
    }

    pub(crate) fn is_terminal_identifier(bundle_identifier: &str) -> bool {
        SentenceAnchor::TERMINAL_BUNDLE_IDENTIFIERS.contains(&bundle_identifier)
    }

    /// Whether exactly the range `wanted` is selected in `element`.
    pub(crate) fn is_selected(element: &Element, wanted: CFRange) -> bool {
        element
            .selected_range()
            .is_some_and(|selected| selected.location == wanted.location && selected.length == wanted.length)
    }
}
