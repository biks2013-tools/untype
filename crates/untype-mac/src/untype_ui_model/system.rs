//! What `UntypeUIModel` asks of the Mac, of the network and of the clock.
//!
//! PORT-NOTE: Swift names these directly (`NSWorkspace.shared`,
//! `SelectedTextReader`, `UntypeRuntimeFactory`, `Date()`, `Task.sleep`, …).
//! They are the default methods of one trait, each the same call as in
//! Swift; the app uses [`UntypeUIMac`], which replaces none of them. A test
//! replaces them all, so that a whole dictation can be played against what
//! the Swift model did with the same script, without typing into the user's
//! apps or opening a microphone.

use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::Arc;
use std::time::Duration;

use block2::RcBlock;
use dispatch2::MainThreadBound;
use futures_util::FutureExt as _;
use futures_util::future::BoxFuture;
use jiff::Timestamp;
use objc2::{MainThreadMarker, msg_send};
use objc2::rc::{Retained, autoreleasepool};
use objc2_app_kit::{
    NSApplicationActivationOptions, NSModalResponseOK, NSRunningApplication, NSSavePanel, NSWorkspace,
    NSWorkspaceApplicationKey, NSWorkspaceDidActivateApplicationNotification,
};
use objc2_foundation::{NSArray, NSDate, NSDateFormatter, NSDateFormatterStyle, NSNotification, NSOperationQueue, NSString};
use objc2_uniform_type_identifiers::UTTypePlainText;
use untype_core::llm_failure_notice::LLMSlot;
use untype_core::llm_refiners::{LLMRefinerFactory, LLMTextRefining};
use untype_core::meeting_transcript::{MeetingSegment, MeetingSide};
use untype_core::prompt_file_store::{PromptFileStore, PromptFileWatcher};
use untype_core::resolved_config::{LLMConfig, ResolvedConfig};
use untype_core::soniox_balance::{SonioxBalance, SonioxBalanceClient};
use untype_core::untype_error::UntypeError;

use super::collaborators::{
    UntypeUIMeetingHandlers, UntypeUIMeetingNamer, UntypeUIMeetingRecorder, UntypeUIReturnEscapeKeys,
    UntypeUIRunningApplication,
};
use super::resolve_config;
use crate::apple_notes_writer::AppleNotesWriter;
use crate::av_foundation_audio_source::system_uptime;
use crate::focused_input_delivery::FocusedInputDeliveryResult;
use crate::hands_free_punctuation::UserKeystroke;
use crate::live_focused_input_typer::{
    CaretContextObserver, LiveFocusedInputTyper, LiveInputReconciliation, LiveKeyboardPoster,
};
use crate::llm_setup::{LLMConnectionCheck, LLMConnectionCheckOutcome};
use crate::mac_os_clipboard_writer::MacOSClipboardWriter;
use crate::main_queue::MainHop;
use crate::meeting_attachments::{MeetingAttachmentResult, MeetingClipboardContent};
use crate::meeting_calendar::{CalendarCommand, CalendarMeeting};
use crate::meeting_recorder::{
    MeetingEnvironment, MeetingNamer, MeetingRecorder, MeetingRecordingOptions, MeetingStopReason,
};
use crate::release_latency_logger::ProtocolSubmissionSummary;
use crate::selected_text_reader::{AccessibilityResult, SelectedTextReader, SelectionAnchor, WholeFieldSelection};
use crate::sentence_context::{SentenceAnchor, SentenceAnchorCapture, SentenceAnchorSelection, SentenceSpan};
use crate::system_output_volume::SystemOutputVolume;
use crate::terminal_prompt::TerminalPromptAnchor;
use crate::turn_field_text::{TurnFieldAnchor, TurnFieldReading, TurnFieldReplacement};
use crate::untype_overlay_layout::UntypeWaveformBuffer;
use crate::untype_return_escape_key_tap::{OnReturnEscapeKey, UntypeReturnEscapeKeyTap};
use crate::untype_runtime_factory::{SelectionHotkeyRun, UIRuntimeOptions, UntypeRuntimeFactory, UntypeRuntimeSession};
use crate::untype_turn_context::WindowScreenshot;
use crate::untype_ui_settings::UntypeUISettings;
use crate::untype_user_notifier::UntypeUserNotifier;
use crate::window_screenshot_capture::WindowScreenshotCapture;
use crate::window_text_capture::{WindowText, WindowTextCapture};

/// `LiveFocusedInputTyper`.
#[async_trait::async_trait]
pub trait UntypeUILiveTyper: Send + Sync {
    fn set_on_caret_context(&self, observer: Option<CaretContextObserver>);
    fn leave_punctuation_to_user(&self, pause_period_seconds: Option<f64>);
    fn user_keystroke(&self, keystroke: &UserKeystroke);
    fn typed_text(&self) -> String;
    fn user_touched_field(&self) -> bool;
    fn is_target_frontmost(&self) -> bool;
    fn reading_from_keys(&self) -> TurnFieldReading;
    fn field_confirmed_as_typed(&self);
    fn hold(&self);
    fn resume(&self);
    fn partial(&self, text: &str);
    fn final_text(&self, text: &str);
    async fn reconcile(&self, delivered: &str) -> LiveInputReconciliation;
    async fn flush(&self);
    fn discard(&self);
}

#[async_trait::async_trait]
impl UntypeUILiveTyper for LiveFocusedInputTyper {
    fn set_on_caret_context(&self, observer: Option<CaretContextObserver>) {
        self.set_on_caret_context(observer);
    }
    fn leave_punctuation_to_user(&self, pause_period_seconds: Option<f64>) {
        self.leave_punctuation_to_user(pause_period_seconds);
    }
    fn user_keystroke(&self, keystroke: &UserKeystroke) {
        self.user_keystroke(keystroke);
    }
    fn typed_text(&self) -> String {
        self.typed_text()
    }
    fn user_touched_field(&self) -> bool {
        self.user_touched_field()
    }
    fn is_target_frontmost(&self) -> bool {
        self.is_target_frontmost()
    }
    fn reading_from_keys(&self) -> TurnFieldReading {
        self.reading_from_keys()
    }
    fn field_confirmed_as_typed(&self) {
        self.field_confirmed_as_typed();
    }
    fn hold(&self) {
        self.hold();
    }
    fn resume(&self) {
        self.resume();
    }
    fn partial(&self, text: &str) {
        self.partial(text);
    }
    fn final_text(&self, text: &str) {
        self.final_text(text);
    }
    async fn reconcile(&self, delivered: &str) -> LiveInputReconciliation {
        self.reconcile(delivered).await
    }
    async fn flush(&self) {
        self.flush().await;
    }
    fn discard(&self) {
        self.discard();
    }
}

/// `SelectionAnchor`.
pub trait UntypeUISelectionAnchor: Send + Sync {
    fn replace(&self, replacement: &str) -> Option<FocusedInputDeliveryResult>;
}

impl UntypeUISelectionAnchor for SelectionAnchor {
    fn replace(&self, replacement: &str) -> Option<FocusedInputDeliveryResult> {
        self.replace(replacement)
    }
}

/// `WholeFieldSelection`.
pub trait UntypeUIWholeField: Send + Sync {
    fn text(&self) -> String;
    fn restore(&self);
}

impl UntypeUIWholeField for WholeFieldSelection {
    fn text(&self) -> String {
        self.text.clone()
    }
    fn restore(&self) {
        self.restore();
    }
}

/// `TerminalPromptAnchor`.
pub trait UntypeUITerminalPrompt: Send + Sync {
    fn text(&self) -> String;
    fn current_prompt(&self) -> Option<String>;
}

impl UntypeUITerminalPrompt for TerminalPromptAnchor {
    fn text(&self) -> String {
        self.text.clone()
    }
    fn current_prompt(&self) -> Option<String> {
        self.current_prompt()
    }
}

/// `SentenceAnchor`.
#[async_trait::async_trait]
pub trait UntypeUISentenceAnchor: Send + Sync {
    fn span(&self) -> SentenceSpan;
    fn value_length(&self) -> Option<i64>;
    async fn select_region(&self) -> SentenceAnchorSelection;
}

#[async_trait::async_trait]
impl UntypeUISentenceAnchor for SentenceAnchor {
    fn span(&self) -> SentenceSpan {
        self.span.clone()
    }
    fn value_length(&self) -> Option<i64> {
        self.value_length()
    }
    async fn select_region(&self) -> SentenceAnchorSelection {
        self.select_region().await
    }
}

/// `TurnFieldAnchor`.
#[async_trait::async_trait]
pub trait UntypeUITurnField: Send + Sync {
    fn name(&self) -> &'static str;
    fn read(&self, typed: &str, user_touched: bool) -> TurnFieldReading;
    async fn replace(&self, text: &str) -> TurnFieldReplacement;
}

#[async_trait::async_trait]
impl UntypeUITurnField for TurnFieldAnchor {
    fn name(&self) -> &'static str {
        self.name()
    }
    fn read(&self, typed: &str, user_touched: bool) -> TurnFieldReading {
        self.read(typed, user_touched)
    }
    async fn replace(&self, text: &str) -> TurnFieldReplacement {
        self.replace(text).await
    }
}

/// `NSRunningApplication`.
struct MacApplication(Retained<NSRunningApplication>);

impl UntypeUIRunningApplication for MacApplication {
    fn process_identifier(&self) -> libc::pid_t {
        self.0.processIdentifier()
    }
    fn localized_name(&self) -> Option<String> {
        self.0.localizedName().map(|name| name.to_string())
    }
    fn bundle_identifier(&self) -> Option<String> {
        self.0.bundleIdentifier().map(|identifier| identifier.to_string())
    }
    fn is_terminated(&self) -> bool {
        self.0.isTerminated()
    }
    fn activate(&self, all_windows: bool) -> bool {
        self.0.activateWithOptions(if all_windows {
            NSApplicationActivationOptions::ActivateAllWindows
        } else {
            NSApplicationActivationOptions::empty()
        })
    }
    fn ns_running_application(&self) -> Option<&NSRunningApplication> {
        Some(&self.0)
    }
}

impl UntypeUIMeetingRecorder for MeetingRecorder {
    fn is_recording(&self) -> bool {
        self.is_recording()
    }
    fn start_date(&self) -> Option<Timestamp> {
        self.start_date()
    }
    fn folder(&self) -> Option<PathBuf> {
        self.folder()
    }
    fn mic_waveform(&self) -> Arc<UntypeWaveformBuffer> {
        self.mic_waveform.clone()
    }
    fn call_waveform(&self) -> Arc<UntypeWaveformBuffer> {
        self.call_waveform.clone()
    }
    fn set_handlers(&self, handlers: UntypeUIMeetingHandlers) {
        let UntypeUIMeetingHandlers { on_event, on_finished, on_transcription_lost, on_segment, on_in_progress } = handlers;
        self.set_on_event(move |line| on_event(line));
        self.set_on_finished(move |reason, folder| on_finished(reason, folder));
        self.set_on_transcription_lost(move |side, lost| on_transcription_lost(side, lost));
        self.set_on_segment(move |segment| on_segment(segment));
        self.set_on_in_progress(move |side, text| on_in_progress(side, text));
    }
    fn start(self: Arc<Self>, options: MeetingRecordingOptions) -> BoxFuture<'static, anyhow::Result<()>> {
        async move { MeetingRecorder::start(&self, options).await }.boxed()
    }
    fn stop(self: Arc<Self>, reason: MeetingStopReason) -> BoxFuture<'static, ()> {
        async move { MeetingRecorder::stop(&self, reason).await }.boxed()
    }
    fn attach(self: Arc<Self>, content: MeetingClipboardContent) -> BoxFuture<'static, Option<MeetingAttachmentResult>> {
        async move { MeetingRecorder::attach(&self, content).await }.boxed()
    }
    fn cut_at_last_sentence_end(&self) -> i64 {
        self.cut_at_last_sentence_end()
    }
    fn remove(&self, segment: &MeetingSegment) -> bool {
        self.remove(segment)
    }
    fn remove_attachment(self: Arc<Self>, id: i64) -> BoxFuture<'static, anyhow::Result<bool>> {
        async move { MeetingRecorder::remove_attachment(&self, id).await }.boxed()
    }
    fn set_microphone_muted(&self, muted: bool) {
        self.set_microphone_muted(muted);
    }
    fn is_paused(&self, side: MeetingSide) -> bool {
        self.is_paused(side)
    }
    fn set_paused(&self, paused: bool, side: MeetingSide) -> bool {
        self.set_paused(paused, side)
    }
}

impl UntypeUIMeetingNamer for MeetingNamer {
    fn is_listening(&self) -> bool {
        self.is_listening()
    }
    fn waveform(&self) -> Arc<UntypeWaveformBuffer> {
        self.waveform.clone()
    }
    fn set_handlers(
        &self,
        on_done: Arc<dyn Fn(Option<String>) + Send + Sync>,
        on_heard: Arc<dyn Fn(String) + Send + Sync>,
    ) {
        self.set_on_done(move |spoken| on_done(spoken));
        self.set_on_heard(move |text| on_heard(text));
    }
    fn start(self: Arc<Self>, options: MeetingRecordingOptions) -> BoxFuture<'static, anyhow::Result<()>> {
        async move { MeetingNamer::start(&self, options).await }.boxed()
    }
    fn finish(self: Arc<Self>) -> BoxFuture<'static, ()> {
        async move { MeetingNamer::finish(&self).await }.boxed()
    }
    fn cancel(self: Arc<Self>) -> BoxFuture<'static, ()> {
        async move { MeetingNamer::cancel(&self).await }.boxed()
    }
}

fn ns_date(date: Timestamp) -> Retained<NSDate> {
    NSDate::dateWithTimeIntervalSince1970(date.as_nanosecond() as f64 / 1e9)
}

/// See the head of the file. Functions that return a future are Swift's
/// `async` ones.
pub trait UntypeUISystem: Send + Sync + 'static {
    // MARK: The clock

    /// `Date()`.
    fn now(&self) -> Timestamp {
        Timestamp::now()
    }

    /// `ProcessInfo.processInfo.systemUptime`.
    fn uptime(&self) -> f64 {
        system_uptime()
    }

    /// `Task.sleep`, in seconds.
    fn sleep(&self, seconds: f64) -> BoxFuture<'static, ()> {
        async move { tokio::time::sleep(Duration::from_secs_f64(seconds)).await }.boxed()
    }

    /// `DateFormatter.localizedString(from:dateStyle: .none, timeStyle: .short)`.
    fn short_time(&self, date: Timestamp) -> String {
        autoreleasepool(|_| {
            NSDateFormatter::localizedStringFromDate_dateStyle_timeStyle(
                &ns_date(date),
                NSDateFormatterStyle::NoStyle,
                NSDateFormatterStyle::ShortStyle,
            )
            .to_string()
        })
    }

    /// A `DateFormatter` with the `dateFormat` "HH:mm".
    fn hours_and_minutes(&self, date: Timestamp) -> String {
        autoreleasepool(|_| {
            let format = NSDateFormatter::new();
            format.setDateFormat(Some(&NSString::from_str("HH:mm")));
            format.stringFromDate(&ns_date(date)).to_string()
        })
    }

    // MARK: Apps

    /// `NSWorkspace.shared.frontmostApplication`.
    fn frontmost_application(&self) -> Option<Arc<dyn UntypeUIRunningApplication>> {
        autoreleasepool(|_| {
            NSWorkspace::sharedWorkspace()
                .frontmostApplication()
                .map(|application| Arc::new(MacApplication(application)) as Arc<dyn UntypeUIRunningApplication>)
        })
    }

    /// `ProcessInfo.processInfo.processIdentifier`.
    fn own_process_identifier(&self) -> libc::pid_t {
        std::process::id() as libc::pid_t
    }

    /// `didActivateApplicationNotification` on the main queue, for as long
    /// as the app runs (Swift never removes its observer either).
    fn observe_activated_applications(&self, handler: Arc<dyn Fn(Arc<dyn UntypeUIRunningApplication>) + Send + Sync>) {
        let block = RcBlock::new(move |notification: NonNull<NSNotification>| {
            // SAFETY: Foundation passes a valid notification; the key is a
            // constant of AppKit.
            let application = unsafe {
                notification
                    .as_ref()
                    .userInfo()
                    .and_then(|info| info.objectForKey(NSWorkspaceApplicationKey))
                    .and_then(|application| application.downcast::<NSRunningApplication>().ok())
            };
            if let Some(application) = application {
                handler(Arc::new(MacApplication(application)));
            }
        });
        // SAFETY: the block takes the notification and runs on the main queue.
        let observer = unsafe {
            NSWorkspace::sharedWorkspace().notificationCenter().addObserverForName_object_queue_usingBlock(
                Some(NSWorkspaceDidActivateApplicationNotification),
                None,
                Some(&NSOperationQueue::mainQueue()),
                &block,
            )
        };
        std::mem::forget(observer);
    }

    /// `NSWorkspace.shared.open(folder)`.
    fn open(&self, path: &Path) {
        crate::workspace::open_file(path);
    }

    /// `NSWorkspace.shared.activateFileViewerSelecting([file])`.
    fn reveal(&self, path: &Path) {
        crate::workspace::reveal(path);
    }

    // MARK: The text in the app in front

    fn read_accessibility(&self) -> AccessibilityResult {
        SelectedTextReader::read_accessibility()
    }

    fn read_by_copying(&self) -> BoxFuture<'static, Option<String>> {
        SelectedTextReader::read_by_copying().boxed()
    }

    fn collapse_selection_to_end(&self) {
        SelectedTextReader::collapse_selection_to_end();
    }

    fn capture_selection_anchor(&self, expected_text: &str) -> Option<Arc<dyn UntypeUISelectionAnchor>> {
        SelectedTextReader::capture_anchor(expected_text).map(|anchor| Arc::new(anchor) as _)
    }

    fn select_whole_focused_field(&self) -> Option<Arc<dyn UntypeUIWholeField>> {
        SelectedTextReader::select_whole_focused_field().map(|field| Arc::new(field) as _)
    }

    fn read_terminal_prompt(&self) -> Option<Arc<dyn UntypeUITerminalPrompt>> {
        SelectedTextReader::read_terminal_prompt().map(|prompt| Arc::new(prompt) as _)
    }

    fn press_backspace(&self, times: usize) -> BoxFuture<'static, ()> {
        SelectedTextReader::press_backspace(times).boxed()
    }

    /// `SentenceAnchor.capture(in:)`; the error is why not.
    fn capture_sentence(
        &self,
        app: &dyn UntypeUIRunningApplication,
    ) -> Result<Arc<dyn UntypeUISentenceAnchor>, String> {
        let app = app.ns_running_application().expect("an app of this system");
        match SentenceAnchor::capture(app) {
            SentenceAnchorCapture::Captured(anchor) => Ok(Arc::new(anchor)),
            SentenceAnchorCapture::NotCaptured(reason) => Err(reason),
        }
    }

    /// `TurnFieldAnchor.capture(in:)`.
    fn capture_turn_field(&self, app: &dyn UntypeUIRunningApplication) -> Option<Arc<dyn UntypeUITurnField>> {
        let app = app.ns_running_application().expect("an app of this system");
        TurnFieldAnchor::capture(app).map(|anchor| Arc::new(anchor) as _)
    }

    fn make_live_typer(&self, target_pid: libc::pid_t) -> Arc<dyn UntypeUILiveTyper> {
        Arc::new(LiveFocusedInputTyper::new(target_pid))
    }

    /// `LiveKeyboardPoster.postReturn()`.
    fn post_return(&self) {
        LiveKeyboardPoster::post_return();
    }

    fn make_hands_free_keys(&self, on_key: OnReturnEscapeKey) -> Arc<dyn UntypeUIReturnEscapeKeys> {
        let mtm = MainThreadMarker::new().expect("the UI model is used on the main thread");
        Arc::new(MainThreadBound::new(UntypeReturnEscapeKeyTap::new(on_key), mtm))
    }

    /// Off the main thread.
    fn capture_window_text(&self, pid: libc::pid_t, app_name: &str) -> anyhow::Result<WindowText> {
        Ok(WindowTextCapture::capture(pid, app_name)?)
    }

    fn capture_window_screenshot(&self, pid: libc::pid_t, app_name: String) -> BoxFuture<'static, anyhow::Result<WindowScreenshot>> {
        async move { Ok(WindowScreenshotCapture::capture(pid, &app_name).await?) }.boxed()
    }

    // MARK: The clipboard, the sound, notifications

    fn copy_screenshot_to_clipboard(&self, screenshot: &WindowScreenshot) -> anyhow::Result<()> {
        Ok(WindowScreenshotCapture::copy_to_clipboard(screenshot)?)
    }

    fn write_to_clipboard(&self, text: &str) -> anyhow::Result<()> {
        Ok(MacOSClipboardWriter::write_to_system_pasteboard(text)?)
    }

    fn read_clipboard(&self) -> MeetingClipboardContent {
        MeetingClipboardContent::read()
    }

    fn output_volume(&self) -> Option<f32> {
        SystemOutputVolume::get()
    }

    fn set_output_volume(&self, volume: f32) -> bool {
        SystemOutputVolume::set(volume)
    }

    /// `UntypeUserNotifier.shared.post(title:body:identifier:)`.
    fn notify(&self, title: &str, body: &str, identifier: &str) {
        UntypeUserNotifier::shared().post(title, body, identifier);
    }

    // MARK: Sessions and models

    fn make_for_ui(
        &self,
        config: &ResolvedConfig,
        options: UIRuntimeOptions,
    ) -> anyhow::Result<Arc<dyn UntypeRuntimeSession>> {
        UntypeRuntimeFactory::make_for_ui(config, options)
    }

    fn run_selection_hotkey(
        &self,
        config: ResolvedConfig,
        run: SelectionHotkeyRun,
    ) -> BoxFuture<'static, anyhow::Result<Option<ProtocolSubmissionSummary>>> {
        async move { UntypeRuntimeFactory::run_selection_hotkey(&config, run).await }.boxed()
    }

    fn fetch_soniox_balance(&self, api_key: String) -> BoxFuture<'static, Result<SonioxBalance, UntypeError>> {
        async move { SonioxBalanceClient::fetch(&api_key).await }.boxed()
    }

    fn check_language_model(
        &self,
        settings: UntypeUISettings,
        slot: LLMSlot,
    ) -> BoxFuture<'static, LLMConnectionCheckOutcome> {
        async move { LLMConnectionCheck::run(&settings, slot, &resolve_config).await }.boxed()
    }

    /// `LLMRefinerFactory.makeTranslator(config:systemPrompt:)`.
    fn make_translator(
        &self,
        config: &LLMConfig,
        system_prompt: &str,
    ) -> Result<Option<Arc<dyn LLMTextRefining>>, UntypeError> {
        LLMRefinerFactory::make_translator_with(config, system_prompt)
    }

    // MARK: Meetings

    fn make_meeting_recorder(&self, hop: MainHop) -> Arc<dyn UntypeUIMeetingRecorder> {
        MeetingRecorder::with_environment(MeetingEnvironment { hop, ..MeetingEnvironment::default() })
    }

    fn make_meeting_namer(&self, hop: MainHop) -> Arc<dyn UntypeUIMeetingNamer> {
        MeetingNamer::with_environment(MeetingEnvironment { hop, ..MeetingEnvironment::default() })
    }

    /// `MeetingNamer.title(from:llm:)`.
    fn meeting_title(&self, spoken: String, llm: LLMConfig) -> BoxFuture<'static, String> {
        async move { MeetingNamer::title(&spoken, &llm).await }.boxed()
    }

    /// `CalendarCommand.meetings(on:)`: the user's address and the meetings.
    fn calendar_meetings(
        &self,
        command: CalendarCommand,
        day: Timestamp,
    ) -> BoxFuture<'static, Result<(String, Vec<CalendarMeeting>), UntypeError>> {
        async move { command.meetings(day).await }.boxed()
    }

    fn create_apple_note(&self, html: String) -> BoxFuture<'static, anyhow::Result<()>> {
        async move { Ok(AppleNotesWriter::create_note(&html).await?) }.boxed()
    }

    // MARK: The rest

    /// A started `PromptFileWatcher`; dropping what is returned stops it.
    /// `on_change` is called off the main thread. Called in the tokio runtime.
    fn watch_prompts(
        &self,
        store: PromptFileStore,
        on_change: Arc<dyn Fn(Vec<String>) + Send + Sync>,
    ) -> Box<dyn Send + Sync> {
        let watcher = PromptFileWatcher::new(store, on_change);
        watcher.start(1.0);
        Box::new(watcher)
    }

    /// The `NSSavePanel` of an export (lines 2361–2369); None: cancelled.
    fn run_save_panel(&self, title: &str, file_name: &str) -> Option<PathBuf> {
        let panel = NSSavePanel::savePanel(MainThreadMarker::new()?);
        panel.setTitle(Some(&NSString::from_str(title)));
        panel.setNameFieldStringValue(&NSString::from_str(file_name));
        panel.setCanCreateDirectories(true);
        // SAFETY: a constant of UniformTypeIdentifiers, and the message of
        // `allowedContentTypes`, which takes an array of types.
        unsafe {
            let types = NSArray::from_slice(&[UTTypePlainText]);
            let _: () = msg_send![&panel, setAllowedContentTypes: &*types];
        }
        if panel.runModal() != NSModalResponseOK {
            return None;
        }
        panel.URL()?.path().map(|path| PathBuf::from(path.to_string()))
    }
}

/// The Mac untype runs on.
pub struct UntypeUIMac;

impl UntypeUISystem for UntypeUIMac {}
