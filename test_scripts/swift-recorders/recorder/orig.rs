//! Port of Sources/UntypeMac/MeetingRecorder.swift
//!
//! PORT-NOTE: partial, rest of the file is ported later. Here is only the
//! error type `meeting_audio` throws.

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum MeetingError {
    #[error(
        "untype needs Screen & System Audio Recording permission to hear the call. Allow it in System Settings → Privacy & Security → Screen & System Audio Recording, then start the meeting again."
    )]
    ScreenRecordingPermission,
    #[error(
        "Meeting recording uses Soniox, but the speech provider is {0}. Set the speech provider to Soniox (with SONIOX_API_KEY) in Settings."
    )]
    RequiresSoniox(String),
    #[error("Meeting audio capture failed: {0}")]
    Capture(String),
    #[error("Meeting transcription failed: {0}")]
    Soniox(String),
}
