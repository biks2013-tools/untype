//! The windows and controllers `UntypeUIModel` talks to, as traits: the
//! model keeps its logic here, the app (GPUI, AppKit) implements these and
//! hands them to the model at launch, as `UntypeAppDelegate` does in Swift
//! (lines 73–197).
//!
//! PORT-NOTE: all methods are called on the main thread with no lock of the
//! model held, so an implementation may call the model back at once (the
//! overlay does: `reset_position` → `set_overlay_position`). The traits are
//! `Send + Sync` because the model is shared as an `Arc`; an object that
//! must stay on the main thread goes in a `dispatch2::MainThreadBound`.

use std::path::PathBuf;
use std::sync::Arc;

use dispatch2::MainThreadBound;
use futures_util::future::BoxFuture;
use jiff::Timestamp;
use objc2::MainThreadMarker;
use objc2_app_kit::NSRunningApplication;
use untype_core::meeting_transcript::{MeetingSegment, MeetingSide};

use crate::hands_free_punctuation::UserKeystroke;
use crate::meeting_attachments::{MeetingAttachmentResult, MeetingClipboardContent};
use crate::meeting_recorder::{MeetingRecordingOptions, MeetingStopReason};
use crate::selection_hotkey::PushToActChoice;
use crate::untype_hotkey_monitor::UntypeHotkeyMonitor;
use crate::untype_overlay_layout::UntypeWaveformBuffer;
use crate::untype_return_escape_key_tap::{CaughtShortcut, UntypeReturnEscapeKeyTap};
use crate::untype_ui_settings::UntypeUISettings;

/// Swift `() -> Void` of a button.
pub type UntypeUIAction = Arc<dyn Fn() + Send + Sync>;

/// The arguments of `UntypeOverlayController.showNotice` (lines 4647–4664).
#[derive(Clone)]
pub struct UntypeUINotice {
    pub text: String,
    pub detail: Option<String>,
    /// How long it stays.
    pub seconds: f64,
    /// What a click on the notice does.
    pub action: Option<UntypeUIAction>,
    /// The Name / Rename button of the saved card.
    pub rename_action: Option<UntypeUIAction>,
    pub rename_label: String,
}

impl UntypeUINotice {
    /// The arguments with a default in Swift are at it.
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            detail: None,
            seconds: 2.5,
            action: None,
            rename_action: None,
            rename_label: "Name".to_string(),
        }
    }

    pub fn with_seconds(mut self, seconds: f64) -> Self {
        self.seconds = seconds;
        self
    }

    pub fn with_detail(mut self, detail: Option<String>) -> Self {
        self.detail = detail;
        self
    }
}

/// `UntypeOverlayController` (lines 4439–5141) as the model uses it.
pub trait UntypeUIOverlay: Send + Sync {
    /// `show(phase:)`, line 4567: "recording", "finalizing", ….
    fn show(&self, phase: &str);
    /// `applyAlwaysVisible()`, line 4614.
    fn apply_always_visible(&self);
    /// `refreshOperators()`, line 4625.
    fn refresh_operators(&self);
    /// `setHandsFreeHint(_:)`, line 4631.
    fn set_hands_free_hint(&self, hint: Option<&str>);
    /// `setMeeting(start:)`, line 4638.
    fn set_meeting(&self, start: Option<Timestamp>);
    /// `refreshTheme()`, line 4655.
    fn refresh_theme(&self);
    /// `showNotice(_:detail:seconds:action:renameAction:renameLabel:)`.
    fn show_notice(&self, notice: UntypeUINotice);
    /// `showReminder(id:caption:title:detail:)`, line 4680.
    fn show_reminder(&self, id: &str, caption: &str, title: &str, detail: &str);
    /// `updateReminderCaption(_:)`.
    fn update_reminder_caption(&self, caption: &str);
    /// `showNaming()`.
    fn show_naming(&self);
    /// `setNamingHeard(_:)`.
    fn set_naming_heard(&self, text: &str);
    /// `showNamingWorking(heard:)`.
    fn show_naming_working(&self, heard: &str);
    /// `hideAfterDelay()` with its default, 1.2 seconds.
    fn hide_after_delay(&self);
    /// `hideNow()`, line 4809.
    fn hide_now(&self);
    /// `resetPosition()`: calls `UntypeUIModel::set_overlay_position(None)`.
    fn reset_position(&self);
    /// `reminderMeetingID`, line 4493.
    fn reminder_meeting_id(&self) -> Option<String>;
    /// `overlayPhase`, line 5005.
    fn overlay_phase(&self) -> String;
}

/// `UntypeHotkeyMonitor.configure(settings:)` (line 6723). The app gets one
/// that is wired to the model with `UntypeUIModel::install_hotkey_monitor`.
pub trait UntypeUIHotkeyMonitor: Send + Sync {
    fn configure(&self, settings: &UntypeUISettings);
}

impl UntypeUIHotkeyMonitor for MainThreadBound<UntypeHotkeyMonitor> {
    fn configure(&self, settings: &UntypeUISettings) {
        self.get(main_thread()).configure(settings);
    }
}

/// `UntypeReturnEscapeKeyTap` as a hands-free turn uses it (line 496).
pub trait UntypeUIReturnEscapeKeys: Send + Sync {
    fn set_ignored_shortcut_key(&self, key: Option<i64>);
    fn set_on_user_keystroke(&self, handler: Option<Arc<dyn Fn(UserKeystroke) + Send + Sync>>);
    /// Not in the Swift app: shortcuts caught while the keys are.
    fn set_shortcuts(&self, shortcuts: Vec<CaughtShortcut>);
    /// False: macOS did not allow the key tap.
    fn start(&self) -> bool;
    fn stop(&self);
}

impl UntypeUIReturnEscapeKeys for MainThreadBound<UntypeReturnEscapeKeyTap> {
    fn set_ignored_shortcut_key(&self, key: Option<i64>) {
        self.get(main_thread()).set_ignored_shortcut_key(key);
    }

    fn set_on_user_keystroke(&self, handler: Option<Arc<dyn Fn(UserKeystroke) + Send + Sync>>) {
        self.get(main_thread()).set_on_user_keystroke(handler);
    }

    fn set_shortcuts(&self, shortcuts: Vec<CaughtShortcut>) {
        self.get(main_thread()).set_shortcuts(shortcuts);
    }

    fn start(&self) -> bool {
        let mtm = main_thread();
        self.get(mtm).start(mtm)
    }

    fn stop(&self) {
        self.get(main_thread()).stop();
    }
}

fn main_thread() -> MainThreadMarker {
    MainThreadMarker::new().expect("the UI model is used on the main thread")
}

/// The arguments of `PushToActPanelController.show` (lines 1953–1972).
#[derive(Clone)]
pub struct PushToActPresentation {
    pub choice: PushToActChoice,
    pub selected_text: String,
    /// "whole field", "terminal prompt", or None for a selection.
    pub whole_field_name: Option<&'static str>,
    pub primary_model: String,
    pub alternative_model: Option<String>,
    pub alternative2_model: Option<String>,
    /// Run, with the choice as edited; the pop-up is closed already.
    pub on_run: Arc<dyn Fn(PushToActChoice) + Send + Sync>,
    /// Esc, a click elsewhere or `cancel()`; the pop-up is closed already.
    pub on_cancel: UntypeUIAction,
}

/// `PushToActPanelController` (PushToActPanel.swift).
pub trait UntypeUIPushToActPanel: Send + Sync {
    fn is_visible(&self) -> bool;
    /// Closes the pop-up without running: calls `on_cancel` before it returns.
    fn cancel(&self);
    /// Replaces an open pop-up without calling its handlers.
    fn show(&self, presentation: PushToActPresentation);
}

/// An app that runs: `NSRunningApplication`.
pub trait UntypeUIRunningApplication: Send + Sync {
    fn process_identifier(&self) -> libc::pid_t;
    fn localized_name(&self) -> Option<String>;
    fn bundle_identifier(&self) -> Option<String>;
    fn is_terminated(&self) -> bool;
    /// `activate(options:)` with `[]` or, `all_windows`, `[.activateAllWindows]`.
    fn activate(&self, all_windows: bool) -> bool;
    /// The `NSRunningApplication` itself; None in tests.
    fn ns_running_application(&self) -> Option<&NSRunningApplication> {
        None
    }
}

/// `MeetingRecorder` as the UI model and the views use it.
pub trait UntypeUIMeetingRecorder: Send + Sync {
    fn is_recording(&self) -> bool;
    fn start_date(&self) -> Option<Timestamp>;
    fn folder(&self) -> Option<PathBuf>;
    fn mic_waveform(&self) -> Arc<UntypeWaveformBuffer>;
    fn call_waveform(&self) -> Arc<UntypeWaveformBuffer>;
    /// The five handlers, set together at the start of a recording.
    fn set_handlers(&self, handlers: UntypeUIMeetingHandlers);
    fn start(self: Arc<Self>, options: MeetingRecordingOptions)
    -> BoxFuture<'static, anyhow::Result<()>>;
    fn stop(self: Arc<Self>, reason: MeetingStopReason) -> BoxFuture<'static, ()>;
    fn attach(
        self: Arc<Self>,
        content: MeetingClipboardContent,
    ) -> BoxFuture<'static, Option<MeetingAttachmentResult>>;
    fn cut_at_last_sentence_end(&self) -> i64;
    fn remove(&self, segment: &MeetingSegment) -> bool;
    fn remove_attachment(self: Arc<Self>, id: i64) -> BoxFuture<'static, anyhow::Result<bool>>;
    fn set_microphone_muted(&self, muted: bool);
    fn is_paused(&self, side: MeetingSide) -> bool;
    fn set_paused(&self, paused: bool, side: MeetingSide) -> bool;
}

/// `onEvent`, `onFinished`, `onTranscriptionLost`, `onSegment` and
/// `onInProgress` of the recorder, all called on the main thread.
#[derive(Clone)]
pub struct UntypeUIMeetingHandlers {
    pub on_event: Arc<dyn Fn(String) + Send + Sync>,
    pub on_finished:
        Arc<dyn Fn(MeetingStopReason, Option<PathBuf>) + Send + Sync>,
    pub on_transcription_lost: Arc<dyn Fn(MeetingSide, bool) + Send + Sync>,
    pub on_segment: Arc<dyn Fn(MeetingSegment) + Send + Sync>,
    pub on_in_progress: Arc<dyn Fn(MeetingSide, String) + Send + Sync>,
}

/// `MeetingNamer` as the UI model and the views use it.
pub trait UntypeUIMeetingNamer: Send + Sync {
    fn is_listening(&self) -> bool;
    fn waveform(&self) -> Arc<UntypeWaveformBuffer>;
    /// `onDone` and `onHeard`, called on the main thread.
    fn set_handlers(
        &self,
        on_done: Arc<dyn Fn(Option<String>) + Send + Sync>,
        on_heard: Arc<dyn Fn(String) + Send + Sync>,
    );
    fn start(self: Arc<Self>, options: MeetingRecordingOptions)
    -> BoxFuture<'static, anyhow::Result<()>>;
    fn finish(self: Arc<Self>) -> BoxFuture<'static, ()>;
    fn cancel(self: Arc<Self>) -> BoxFuture<'static, ()>;
}
