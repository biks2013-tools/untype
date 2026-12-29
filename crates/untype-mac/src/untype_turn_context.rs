//! Port of Sources/UntypeMac/UntypeTurnContext.swift

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use futures_util::FutureExt as _;
use futures_util::future::{BoxFuture, Shared};
use tokio::task::JoinHandle;
use untype_core::llm_refiners::LLMImageAttachment;
use untype_core::swift_compat;

use crate::sentence_context::SentenceSpan;
use crate::window_text_capture::WindowText;

/// How the Selection operator uses the selected text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SelectionRole {
    /// The selection is what refine/translate process (the dictation, if any,
    /// follows it); the result replaces the selection.
    Material,
    /// The selection is reference only; the dictation is processed and the
    /// result is inserted after the selection.
    Context,
}

impl SelectionRole {
    /// Swift `allCases`.
    pub const ALL_CASES: [Self; 2] = [Self::Material, Self::Context];

    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Material => "material",
            Self::Context => "context",
        }
    }

    /// Swift `SelectionRole(rawValue:)`.
    pub fn from_raw(raw_value: &str) -> Option<Self> {
        Self::ALL_CASES.into_iter().find(|case| case.as_str() == raw_value)
    }
}

/// A screenshot of the active app's window (the Screenshot operator).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowScreenshot {
    pub image: LLMImageAttachment,
    /// The app the window belongs to, named in the prompt.
    pub app_name: String,
}

impl WindowScreenshot {
    pub fn new(image: LLMImageAttachment, app_name: impl Into<String>) -> Self {
        Self { image, app_name: app_name.into() }
    }
}

/// A capture in progress that any number of readers can wait for: Swift's
/// `Task<T?, Never>`.
type PendingCapture<T> = Shared<BoxFuture<'static, Option<T>>>;

/// Reads the turn's text from the field, see
/// [`UntypeTurnContext::set_field_text_reader`].
pub type FieldTextReader = Arc<dyn Fn() -> BoxFuture<'static, Option<String>> + Send + Sync>;

struct State {
    selection: Option<String>,
    role: SelectionRole,
    screenshot: Option<WindowScreenshot>,
    pending_screenshot: Option<PendingCapture<WindowScreenshot>>,
    window_text: Option<WindowText>,
    pending_window_text: Option<PendingCapture<WindowText>>,
    sentence: Option<SentenceSpan>,
    sentence_dictation: Option<String>,
    field_text_reader: Option<FieldTextReader>,
}

/// Per-turn inputs that come from outside the transcript: the text selected
/// in the active app at press time and the screenshot of its window. Owned
/// by the UI model (runtimes are recreated every turn) and read by the
/// protocol controller. Shared as `Arc<UntypeTurnContext>`.
pub struct UntypeTurnContext {
    state: Mutex<State>,
}

impl Default for UntypeTurnContext {
    /// Swift `UntypeTurnContext()`.
    fn default() -> Self {
        Self::with(None, SelectionRole::Material, None, None)
    }
}

impl UntypeTurnContext {
    /// Swift `init(selectedText:selectionRole:screenshot:windowText:)`.
    pub fn with(
        selected_text: Option<String>,
        selection_role: SelectionRole,
        screenshot: Option<WindowScreenshot>,
        window_text: Option<WindowText>,
    ) -> Self {
        Self {
            state: Mutex::new(State {
                selection: selected_text,
                role: selection_role,
                screenshot,
                pending_screenshot: None,
                window_text,
                pending_window_text: None,
                sentence: None,
                sentence_dictation: None,
                field_text_reader: None,
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The screenshot, waiting for a capture still in progress.
    pub async fn screenshot(&self) -> Option<WindowScreenshot> {
        let (stored, pending) = {
            let state = self.lock();
            (state.screenshot.clone(), state.pending_screenshot.clone())
        };
        if stored.is_some() {
            return stored;
        }
        pending?.await
    }

    /// Whether a screenshot was captured or is being captured.
    pub fn has_screenshot(&self) -> bool {
        let state = self.lock();
        state.screenshot.is_some() || state.pending_screenshot.is_some()
    }

    /// A capture in progress (a task already spawned); its result becomes
    /// the screenshot. A capture that panics gives none.
    pub fn set_screenshot_capture(&self, capture: JoinHandle<Option<WindowScreenshot>>) {
        let mut state = self.lock();
        state.screenshot = None;
        state.pending_screenshot = Some(pending(capture));
    }

    /// The window's text, waiting for a capture still in progress.
    pub async fn window_text(&self) -> Option<WindowText> {
        let (stored, pending) = {
            let state = self.lock();
            (state.window_text.clone(), state.pending_window_text.clone())
        };
        if stored.is_some() {
            return stored;
        }
        pending?.await
    }

    /// Whether the window's text was captured or is being captured.
    pub fn has_window_text(&self) -> bool {
        let state = self.lock();
        state.window_text.is_some() || state.pending_window_text.is_some()
    }

    /// A capture in progress; its result becomes the window's text.
    pub fn set_window_text_capture(&self, capture: JoinHandle<Option<WindowText>>) {
        let mut state = self.lock();
        state.window_text = None;
        state.pending_window_text = Some(pending(capture));
    }

    pub fn selected_text(&self) -> Option<String> {
        self.lock().selection.clone()
    }

    pub fn selection_role(&self) -> SelectionRole {
        self.lock().role
    }

    pub fn begin(&self, selection_role: SelectionRole) {
        let mut state = self.lock();
        state.selection = None;
        state.role = selection_role;
        state.screenshot = None;
        state.pending_screenshot = None;
        state.window_text = None;
        state.pending_window_text = None;
        state.sentence = None;
        state.sentence_dictation = None;
    }

    /// The sentence around the caret at press time (nil: none).
    pub fn set_sentence(&self, span: Option<SentenceSpan>) {
        let mut state = self.lock();
        state.sentence = span;
        state.sentence_dictation = None;
    }

    /// The sentence around the caret, handed out once: the section that
    /// takes it processes the whole sentence with `dictation` at the caret,
    /// and its output replaces the sentence in the field.
    pub fn take_sentence(&self, dictation: &str) -> Option<SentenceSpan> {
        let mut state = self.lock();
        let span = state.sentence.take()?;
        state.sentence_dictation = Some(dictation.to_string());
        Some(span)
    }

    /// The dictation of the section that took the sentence, handed out once
    /// to the delivery of that section's output. nil: the text being
    /// delivered is not a whole sentence.
    pub fn take_sentence_delivery(&self) -> Option<String> {
        self.lock().sentence_dictation.take()
    }

    /// Reads the turn's text as it stands in the field when the user changed
    /// it during the turn (plan-071); nil: it is what was dictated. Set once
    /// by the owner of the field (the UI model); kept across turns.
    pub fn set_field_text_reader(&self, reader: Option<FieldTextReader>) {
        self.lock().field_text_reader = reader;
    }

    /// The turn's text as the user left it in the field, when it is not the
    /// dictation as spoken: that text is what the section processes, and
    /// its output replaces it in the field.
    pub async fn edited_field_text(&self) -> Option<String> {
        let reader = self.lock().field_text_reader.clone();
        reader?().await
    }

    pub fn set_selection(&self, text: Option<&str>) {
        self.lock().selection = text
            .filter(|text| !swift_compat::trim_whitespaces_and_newlines(text).is_empty())
            .map(str::to_string);
    }
}

fn pending<T: Clone + Send + Sync + 'static>(capture: JoinHandle<Option<T>>) -> PendingCapture<T> {
    async move { capture.await.ok().flatten() }.boxed().shared()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskExchange {
    pub request: String,
    pub answer: String,
}

impl AskExchange {
    pub fn new(request: impl Into<String>, answer: impl Into<String>) -> Self {
        Self { request: request.into(), answer: answer.into() }
    }
}

/// The Ask conversation the Follow-up operator sends along. Owned by the UI
/// model so it outlives the per-turn runtimes; kept in memory only.
#[derive(Default)]
pub struct AskConversation {
    stored: Mutex<Vec<AskExchange>>,
}

impl AskConversation {
    pub const MAX_EXCHANGES: usize = 20;

    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, Vec<AskExchange>> {
        self.stored.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn exchanges(&self) -> Vec<AskExchange> {
        self.lock().clone()
    }

    pub fn append(&self, exchange: AskExchange) {
        let mut stored = self.lock();
        stored.push(exchange);
        if stored.len() > Self::MAX_EXCHANGES {
            let excess = stored.len() - Self::MAX_EXCHANGES;
            stored.drain(..excess);
        }
    }

    pub fn clear(&self) {
        self.lock().clear();
    }

    /// `User:` / `Assistant:` lines, oldest first.
    pub fn rendered(&self) -> String {
        self.exchanges()
            .iter()
            .map(|exchange| format!("User: {}\nAssistant: {}", exchange.request, exchange.answer))
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}
