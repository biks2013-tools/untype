//! The tool windows. See docs/design/ui-architecture.md.
//!
//! Port of the views and `makeWindow()` functions of `TranscriptionWindow.swift`,
//! `MeetingAssistant.swift` and
//! `UntypeUpdater.swift`. Every `open_…` function makes its window without showing it: frame memory
//! and the show rule belong to `app::windows`.

pub mod assistant;
pub mod markdown;
mod support;
pub mod transcription;
pub mod update;

pub use assistant::{AssistantProbe, AssistantViewModel, MeetingAssistantModelPicker, open_assistant, open_assistant_with};
pub use support::ToolWindow;
pub use transcription::{TranscriptionProbe, open_transcription, open_transcription_with};
pub use update::{UpdateViewModel, open_update};
