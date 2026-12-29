//! Port of Sources/UntypeMac/LiveFocusedInputTyper.swift

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dispatch2::{DispatchQueue, DispatchQueueAttr, DispatchRetained};
use libc::pid_t;
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation, CGKeyCode,
};
use tokio::sync::oneshot;
use unicode_segmentation::UnicodeSegmentation;
use untype_core::swift_compat;

use crate::caret_indicator::{ax, is_newline};
use crate::hands_free_punctuation::{HandsFreeTextFlow, LiveCaretContext, LiveCaretContextReader, UserKeystroke};
use crate::turn_field_text::{TurnFieldReading, TypedTailModel};

/// `eventSourceUserData` value carried by every keyboard event untype posts
/// itself while live-typing. The push-to-talk hotkey monitors ignore events
/// with this marker, so a synthetic key-up (whose flags lack the held hotkey
/// modifier) is never mistaken for the push-to-talk release.
pub const UNTYPE_SYNTHETIC_KEYBOARD_EVENT_MARKER: i64 = 0x554E_5459; // "UNTY"

pub fn is_untype_synthetic_keyboard_event(event: &CGEvent) -> bool {
    CGEvent::integer_value_field(Some(event), CGEventField::EventSourceUserData)
        == UNTYPE_SYNTHETIC_KEYBOARD_EVENT_MARKER
}

/// The keystrokes that turn the text already typed into a field into a new
/// target text: delete the typed characters after the common prefix, then
/// insert the rest of the target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveInputEdit {
    pub delete_count: usize,
    pub insert: String,
}

impl LiveInputEdit {
    pub fn new(delete_count: usize, insert: impl Into<String>) -> Self {
        Self { delete_count, insert: insert.into() }
    }

    pub fn is_empty(&self) -> bool {
        self.delete_count == 0 && self.insert.is_empty()
    }

    /// Characters (grapheme clusters) are the unit, because one Backspace
    /// removes one character in text controls.
    pub fn between(typed: &str, target: &str) -> Self {
        let common = typed
            .graphemes(true)
            .zip(target.graphemes(true))
            .take_while(|(typed, target)| swift_compat::strings_equal(typed, target))
            .count();
        Self::new(swift_compat::count(typed) - common, swift_compat::drop_first(target, common))
    }
}

/// How the release-time delivery should treat a push-to-talk turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveInputReconciliation {
    /// Nothing was typed live: deliver the text the regular way.
    NotLive,
    /// The live text was edited into the delivered text with keystrokes.
    Completed,
    /// The live text was trimmed to the common prefix; the rest contains a
    /// line break, which must be pasted (a typed newline would press Return).
    Paste(String),
    /// The user moved the caret or used a shortcut during the turn in a
    /// field that cannot be read: where the live text stands is not known,
    /// so nothing was changed. Why (never text).
    Untouched(String),
}

/// The transcript of one push-to-talk turn as it should appear in the field:
/// every final utterance so far, then the utterance still being recognized.
/// Provider partials restart after each final, so finals are accumulated here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveTranscriptText {
    committed: String,
    partial: String,
}

impl LiveTranscriptText {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn committed(&self) -> &str {
        &self.committed
    }

    pub fn partial(&self) -> &str {
        &self.partial
    }

    pub fn text(&self) -> String {
        Self::join(&self.committed, &self.partial)
    }

    pub fn update_partial(&mut self, text: &str) {
        self.partial = Self::clean(text).to_string();
    }

    pub fn commit_final(&mut self, text: &str) {
        self.committed = Self::join(&self.committed, Self::clean(text));
        self.partial.clear();
    }

    fn clean(text: &str) -> &str {
        text.grapheme_indices(true)
            .find(|(_, character)| !swift_compat::is_whitespace_character(character))
            .map_or("", |(offset, _)| &text[offset..])
    }

    fn join(head: &str, tail: &str) -> String {
        if head.is_empty() {
            return tail.to_string();
        }
        if tail.is_empty() {
            return head.to_string();
        }
        format!("{head} {tail}")
    }
}

/// Posts live-typing keystrokes in order on a private serial queue, so the
/// main thread never blocks on long Backspace runs.
pub struct LiveKeyboardPoster {
    queue: DispatchRetained<DispatchQueue>,
}

impl Default for LiveKeyboardPoster {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveKeyboardPoster {
    const DELETE_KEY_CODE: CGKeyCode = 51;
    const RETURN_KEY_CODE: CGKeyCode = 36;
    const MAX_UNITS_PER_EVENT: usize = 20;

    pub fn new() -> Self {
        Self { queue: DispatchQueue::new("untype.live-input-typing", DispatchQueueAttr::SERIAL) }
    }

    pub fn apply(&self, edit: LiveInputEdit) {
        self.queue.exec_async(move || Self::post(&edit));
    }

    pub async fn apply_and_wait(&self, edit: LiveInputEdit) {
        let (done, posted) = oneshot::channel();
        self.queue.exec_async(move || {
            Self::post(&edit);
            let _ = done.send(());
        });
        let _ = posted.await;
    }

    /// Presses Return once in the app in front (a hands-free turn finished
    /// with Enter: sends the message just typed). Marked like the live
    /// keystrokes, so untype's own key taps let it through.
    pub fn post_return() {
        let Some(source) = CGEventSource::new(CGEventSourceStateID::Private) else {
            return;
        };
        Self::post_key(&source, Self::RETURN_KEY_CODE, None);
    }

    fn post(edit: &LiveInputEdit) {
        // A private-state source keeps the held push-to-talk modifier out of
        // the posted events' flags.
        let Some(source) = CGEventSource::new(CGEventSourceStateID::Private) else {
            return;
        };
        for _ in 0..edit.delete_count {
            Self::post_key(&source, Self::DELETE_KEY_CODE, None);
        }
        for chunk in Self::unicode_chunks(&edit.insert) {
            Self::post_key(&source, 0, Some(&chunk));
        }
    }

    fn post_key(source: &CGEventSource, key_code: CGKeyCode, units: Option<&[u16]>) {
        let (Some(down), Some(up)) = (
            CGEvent::new_keyboard_event(Some(source), key_code, true),
            CGEvent::new_keyboard_event(Some(source), key_code, false),
        ) else {
            return;
        };
        for event in [&down, &up] {
            CGEvent::set_flags(Some(event), CGEventFlags::empty());
            CGEvent::set_integer_value_field(
                Some(event),
                CGEventField::EventSourceUserData,
                UNTYPE_SYNTHETIC_KEYBOARD_EVENT_MARKER,
            );
            if let Some(units) = units {
                // SAFETY: the pointer and the length are of the same slice.
                unsafe { CGEvent::keyboard_set_unicode_string(Some(event), units.len() as _, units.as_ptr()) };
            }
            CGEvent::post(CGEventTapLocation::HIDEventTap, Some(event));
        }
    }

    /// Splits text into UTF-16 runs of at most `MAX_UNITS_PER_EVENT` units
    /// without splitting a character.
    #[doc(hidden)]
    pub fn unicode_chunks(text: &str) -> Vec<Vec<u16>> {
        let mut chunks = Vec::new();
        let mut current: Vec<u16> = Vec::new();
        for character in text.graphemes(true) {
            let units: Vec<u16> = character.encode_utf16().collect();
            if !current.is_empty() && current.len() + units.len() > Self::MAX_UNITS_PER_EVENT {
                chunks.push(std::mem::take(&mut current));
            }
            current.extend(units);
        }
        if !current.is_empty() {
            chunks.push(current);
        }
        chunks
    }
}

/// Reads the text around the caret of the app with this process identifier.
pub type CaretContextReading = Arc<dyn Fn(pid_t) -> Option<LiveCaretContext> + Send + Sync>;
/// Seconds of a clock that only goes forward.
pub type UptimeClock = Arc<dyn Fn() -> f64 + Send + Sync>;
/// Told what the field answered about its caret.
pub type CaretContextObserver = Arc<dyn Fn(&str) + Send + Sync>;

#[derive(Default)]
struct State {
    transcript: LiveTranscriptText,
    typed: String,
    /// While held, the transcript accumulates but nothing is typed (the
    /// selection is being read; typing would replace it).
    is_held: bool,
    /// A hands-free turn in which the user ends the sentences: the text as
    /// it is written then (None: the transcript is typed as recognised).
    flow: Option<HandsFreeTextFlow>,
    /// The turn's text in the field as far as the keys tell (untype's own
    /// and the user's), for fields that cannot be read.
    tail: TypedTailModel,
}

/// Types the transcript of one push-to-talk turn straight into the focused
/// control of the target app while the user speaks, then turns that live text
/// into the delivered (refined/translated) text on release.
///
/// PORT-NOTE: `@MainActor` in Swift. Here a mutex orders the calls, and it is
/// held while the field is read: the readers and the observer given to this
/// type must not call back into it.
pub struct LiveFocusedInputTyper {
    pub target_pid: pid_t,
    poster: LiveKeyboardPoster,
    read_context: CaretContextReading,
    now: UptimeClock,
    on_caret_context: Mutex<Option<CaretContextObserver>>,
    state: Mutex<State>,
}

impl LiveFocusedInputTyper {
    pub fn new(target_pid: pid_t) -> Self {
        Self {
            target_pid,
            poster: LiveKeyboardPoster::new(),
            read_context: Arc::new(LiveCaretContextReader::read),
            now: Arc::new(|| swift_compat::dispatch_uptime_nanoseconds() as f64 / 1e9),
            on_caret_context: Mutex::new(None),
            state: Mutex::new(State::default()),
        }
    }

    pub fn with_poster(mut self, poster: LiveKeyboardPoster) -> Self {
        self.poster = poster;
        self
    }

    pub fn with_read_context(mut self, read_context: CaretContextReading) -> Self {
        self.read_context = read_context;
        self
    }

    pub fn with_now(mut self, now: UptimeClock) -> Self {
        self.now = now;
        self
    }

    /// Swift `onCaretContext`: what the field answered about its caret, for
    /// the event log (no text).
    pub fn set_on_caret_context(&self, observer: Option<CaretContextObserver>) {
        *self.on_caret_context.lock().unwrap_or_else(PoisonError::into_inner) = observer;
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// From now on, in this turn, the user ends the sentences (see
    /// `HandsFreeTextFlow`). What was typed so far is rewritten the same way.
    pub fn leave_punctuation_to_user(&self, pause_period_seconds: Option<f64>) {
        let mut state = self.lock();
        if state.flow.is_some() {
            return;
        }
        let mut flow = HandsFreeTextFlow::new(pause_period_seconds);
        // The field as it was before this turn typed into it.
        let mut context = self.caret_context();
        if !state.typed.is_empty() {
            context = context.and_then(|field| {
                let before = swift_compat::strip_suffix(&field.before, &state.typed)?;
                Some(LiveCaretContext::new(before, field.ends_line))
            });
        }
        let time = (self.now)();
        if !state.transcript.committed.is_empty() {
            flow.commit_final(&state.transcript.committed, time, || context);
            flow.update_partial(&state.transcript.partial, time, || None);
        } else {
            flow.update_partial(&state.transcript.partial, time, || context);
        }
        state.flow = Some(flow);
        self.sync(&mut state);
    }

    /// A key or click of the user during the turn (not untype's own keys).
    pub fn user_keystroke(&self, keystroke: &UserKeystroke) {
        let mut state = self.lock();
        if let Some(flow) = &mut state.flow {
            flow.note(keystroke);
        }
        state.tail.note(keystroke);
    }

    /// What untype has typed into the field in this turn.
    pub fn typed_text(&self) -> String {
        self.lock().typed.clone()
    }

    /// The user pressed a key or clicked during the turn.
    pub fn user_touched_field(&self) -> bool {
        self.lock().tail.touched()
    }

    pub fn is_target_frontmost(&self) -> bool {
        ax::frontmost_pid() == Some(self.target_pid)
    }

    /// The turn's text in the field as far as the keys tell.
    pub fn reading_from_keys(&self) -> TurnFieldReading {
        let state = self.lock();
        match state.tail.text() {
            None => TurnFieldReading::NotFollowed(CURSOR_MOVED.to_string()),
            Some(text) if swift_compat::strings_equal(text, &state.typed) => TurnFieldReading::AsTyped,
            Some(text) => TurnFieldReading::Edited(text.to_string()),
        }
    }

    /// The field was read: it holds what untype typed, with the caret
    /// right after it, whatever the keys suggested.
    pub fn field_confirmed_as_typed(&self) {
        let mut state = self.lock();
        state.tail = TypedTailModel::new(state.typed.clone());
    }

    fn caret_context(&self) -> Option<LiveCaretContext> {
        let context = if self.is_target_frontmost() { (self.read_context)(self.target_pid) } else { None };
        let observer = self.on_caret_context.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if let Some(observer) = observer {
            observer(&describe(context.as_ref()));
        }
        context
    }

    pub fn hold(&self) {
        self.lock().is_held = true;
    }

    pub fn resume(&self) {
        let mut state = self.lock();
        state.is_held = false;
        self.sync(&mut state);
    }

    pub fn partial(&self, text: &str) {
        let mut state = self.lock();
        state.transcript.update_partial(text);
        if let Some(flow) = &mut state.flow {
            flow.update_partial(text, (self.now)(), || self.caret_context());
        }
        self.sync(&mut state);
    }

    /// Swift `final(_:)`.
    pub fn final_text(&self, text: &str) {
        let mut state = self.lock();
        state.transcript.commit_final(text);
        if let Some(flow) = &mut state.flow {
            flow.commit_final(text, (self.now)(), || self.caret_context());
        }
        self.sync(&mut state);
    }

    /// Edits the live text into `delivered` with the same keystrokes that
    /// typed it, so the result never depends on another insertion method (an
    /// Accessibility insert that a terminal applies asynchronously looks like
    /// a no-op and made the paste fallback insert the text a second time).
    /// The turn's live state is cleared, so later speech in the same session
    /// starts a new live run.
    pub async fn reconcile(&self, delivered: &str) -> LiveInputReconciliation {
        let State { transcript, typed: already_typed, flow, tail, .. } = self.take_live_state();
        if already_typed.is_empty() || !self.is_target_frontmost() {
            return LiveInputReconciliation::NotLive;
        }
        // The user ended the sentences and nothing processed the text: what
        // is in the field (with the user's own edits) is the result.
        if flow.is_some() && Self::same_words(delivered, &transcript.text()) {
            self.flush().await;
            return LiveInputReconciliation::Completed;
        }
        // Nothing processed the text: the field stays as it is.
        if swift_compat::strings_equal(delivered, &already_typed) {
            self.flush().await;
            return LiveInputReconciliation::Completed;
        }
        // The caret was moved in a field that cannot be read: Backspaces
        // would erase the wrong characters.
        let Some(in_field) = tail.text() else {
            self.flush().await;
            return LiveInputReconciliation::Untouched(CURSOR_MOVED.to_string());
        };
        // What the user typed at the end of the live text is part of what
        // is replaced.
        let edit = LiveInputEdit::between(in_field, delivered);
        if contains_newline(&edit.insert) {
            self.poster.apply_and_wait(LiveInputEdit::new(edit.delete_count, "")).await;
            return LiveInputReconciliation::Paste(edit.insert);
        }
        self.poster.apply_and_wait(edit).await;
        LiveInputReconciliation::Completed
    }

    /// Returns when every keystroke posted so far has been sent.
    pub async fn flush(&self) {
        self.poster.apply_and_wait(LiveInputEdit::new(0, "")).await;
    }

    /// Forgets the live text without editing it (it is being replaced
    /// together with the sentence around it).
    pub fn discard(&self) {
        self.take_live_state();
    }

    /// The live state as it was; what is left is a new run (still held if it
    /// was).
    fn take_live_state(&self) -> State {
        let mut state = self.lock();
        let is_held = state.is_held;
        std::mem::replace(&mut *state, State { is_held, ..State::default() })
    }

    /// The same text, whatever the spacing.
    pub fn same_words(a: &str, b: &str) -> bool {
        let (a, b) = (words(a), words(b));
        a.len() == b.len() && a.iter().zip(&b).all(|(a, b)| swift_compat::strings_equal(a, b))
    }

    fn sync(&self, state: &mut State) {
        // Never type into another app; the text catches up if the target
        // becomes frontmost again.
        if state.is_held || !self.is_target_frontmost() {
            return;
        }
        let target = state.flow.as_ref().map_or_else(|| state.transcript.text(), HandsFreeTextFlow::text);
        let edit = LiveInputEdit::between(&state.typed, &target);
        if edit.is_empty() {
            return;
        }
        state.tail.typed(&edit);
        self.poster.apply(edit);
        state.typed = target;
    }
}

const CURSOR_MOVED: &str = "the cursor was moved during the dictation and this field cannot be read";

/// What the field answered about its caret, without its text.
#[doc(hidden)]
pub fn describe(context: Option<&LiveCaretContext>) -> String {
    let Some(context) = context else {
        return "the field does not report its cursor".to_string();
    };
    let kind = match swift_compat::last(&context.before) {
        None => "nothing",
        Some(last) if is_newline(last) => "a line break",
        Some(last) if swift_compat::is_whitespace_character(last) => "a space",
        Some(last) if swift_compat::contains_letter_or_number(last) => "a letter or digit",
        Some(_) => "punctuation",
    };
    let line = match context.ends_line {
        Some(true) => "line ends after it",
        Some(false) => "text follows",
        None => "what follows is not known",
    };
    format!("before the cursor: {kind} ({} characters read), {line}", swift_compat::count(&context.before))
}

/// Swift `text.contains(where: { $0.isNewline })`.
pub(crate) fn contains_newline(text: &str) -> bool {
    text.graphemes(true).any(is_newline)
}

/// Swift `text.split(whereSeparator: { $0.isWhitespace })`.
fn words(text: &str) -> Vec<&str> {
    let mut words = Vec::new();
    let mut start = None;
    for (offset, character) in text.grapheme_indices(true) {
        if swift_compat::is_whitespace_character(character) {
            if let Some(start) = start.take() {
                words.push(&text[start..offset]);
            }
        } else if start.is_none() {
            start = Some(offset);
        }
    }
    if let Some(start) = start {
        words.push(&text[start..]);
    }
    words
}
