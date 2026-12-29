//! Port of Sources/UntypeCore/UntypeUIExport.swift

use std::sync::Arc;

use crate::swift_compat;
use crate::untype_ui_timeline::UntypeUITimelineState;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UntypeUIExportKind {
    Transcript,
    Events,
}

impl UntypeUIExportKind {
    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Transcript => "transcript",
            Self::Events => "events",
        }
    }

    /// Swift `UntypeUIExportKind(rawValue:)`.
    pub fn from_raw(raw_value: &str) -> Option<Self> {
        [Self::Transcript, Self::Events].into_iter().find(|case| case.as_str() == raw_value)
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Transcript => "transcript",
            Self::Events => "events",
        }
    }

    const fn file_prefix(self) -> &'static str {
        match self {
            Self::Transcript => "untype-transcript",
            Self::Events => "untype-events",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UntypeUITranscriptSectionCopyKind {
    Raw,
    Processed,
}

impl UntypeUITranscriptSectionCopyKind {
    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Raw => "raw",
            Self::Processed => "processed",
        }
    }

    /// Swift `UntypeUITranscriptSectionCopyKind(rawValue:)`.
    pub fn from_raw(raw_value: &str) -> Option<Self> {
        [Self::Raw, Self::Processed].into_iter().find(|case| case.as_str() == raw_value)
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Raw => "raw",
            Self::Processed => "processed output",
        }
    }

    pub const fn event_name(self) -> &'static str {
        match self {
            Self::Raw => "raw",
            Self::Processed => "processed",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct UntypeUITranscriptSectionCopyPayload {
    pub kind: UntypeUITranscriptSectionCopyKind,
    pub text: String,
}

impl UntypeUITranscriptSectionCopyPayload {
    /// Swift `init?`: `None` for a text of nothing but white space.
    pub fn new(kind: UntypeUITranscriptSectionCopyKind, text: impl Into<String>) -> Option<Self> {
        let text = text.into();
        if swift_compat::trim_whitespaces_and_newlines(&text).is_empty() {
            return None;
        }
        Some(Self { kind, text })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct UntypeUIExportDocument {
    pub kind: UntypeUIExportKind,
    pub text: String,
    pub suggested_file_name: String,
}

impl UntypeUIExportDocument {
    /// The Swift default for `generated_at` is `jiff::Timestamp::now()`.
    pub fn new(kind: UntypeUIExportKind, text: impl Into<String>, generated_at: jiff::Timestamp) -> Self {
        Self {
            kind,
            text: text.into(),
            suggested_file_name: format!("{}-{}.txt", kind.file_prefix(), timestamp(generated_at)),
        }
    }

    pub fn has_content(&self) -> bool {
        !swift_compat::trim_whitespaces_and_newlines(&self.text).is_empty()
    }

    /// Swift `transcript(from:generatedAt:)`.
    pub fn transcript(timeline: &UntypeUITimelineState, generated_at: jiff::Timestamp) -> Option<Self> {
        let document = Self::new(UntypeUIExportKind::Transcript, timeline.export_plain_text(), generated_at);
        document.has_content().then_some(document)
    }

    /// Swift `events(from:generatedAt:)`.
    pub fn events<S: AsRef<str>>(events: &[S], generated_at: jiff::Timestamp) -> Option<Self> {
        let text = events.iter().map(AsRef::as_ref).collect::<Vec<&str>>().join("\n");
        let document = Self::new(UntypeUIExportKind::Events, text, generated_at);
        document.has_content().then_some(document)
    }
}

/// `yyyyMMdd-HHmmss` in the local time zone.
fn timestamp(date: jiff::Timestamp) -> String {
    date.to_zoned_datetime(jiff::tz::TimeZone::system()).strftime("%Y%m%d-%H%M%S").to_string()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum UntypeUIExportActionError {
    #[error("The operation couldn’t be completed. (UntypeCore.UntypeUIExportActionError error 0.)")]
    EmptyContent,
}

type CopyText = Arc<dyn Fn(&str) -> anyhow::Result<()> + Send + Sync>;
type SaveDocument = Arc<dyn Fn(&UntypeUIExportDocument) -> anyhow::Result<()> + Send + Sync>;

#[derive(Clone)]
pub struct UntypeUIExportActionRouter {
    copy_text: CopyText,
    save_document: SaveDocument,
}

impl UntypeUIExportActionRouter {
    pub fn new(
        copy_text: impl Fn(&str) -> anyhow::Result<()> + Send + Sync + 'static,
        save_document: impl Fn(&UntypeUIExportDocument) -> anyhow::Result<()> + Send + Sync + 'static,
    ) -> Self {
        Self { copy_text: Arc::new(copy_text), save_document: Arc::new(save_document) }
    }

    pub fn copy(&self, document: Option<&UntypeUIExportDocument>) -> anyhow::Result<UntypeUIExportDocument> {
        let document = Self::with_content(document)?;
        (self.copy_text)(&document.text)?;
        Ok(document.clone())
    }

    pub fn save(&self, document: Option<&UntypeUIExportDocument>) -> anyhow::Result<UntypeUIExportDocument> {
        let document = Self::with_content(document)?;
        (self.save_document)(document)?;
        Ok(document.clone())
    }

    fn with_content(
        document: Option<&UntypeUIExportDocument>,
    ) -> Result<&UntypeUIExportDocument, UntypeUIExportActionError> {
        document.filter(|document| document.has_content()).ok_or(UntypeUIExportActionError::EmptyContent)
    }
}
