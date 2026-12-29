//! Port of Sources/UntypeCore/TextRefining.swift

/// A model call that turns text into text (Refine, Translate, Ask).
///
/// Swift `refine` throws any `Error` (callers look for `LLMRefinementError`
/// and `UntypeError` with `as?`), so the result carries `anyhow::Error`;
/// use `downcast_ref` where Swift casts.
#[async_trait::async_trait]
pub trait TextRefining: Send + Sync {
    async fn refine(&self, text: &str) -> anyhow::Result<String>;

    fn dispose(&self) {}
}
