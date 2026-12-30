//! Port of Sources/UntypeMac/NativeUntypeUILauncher.swift — UntypeUIModel (lines 380–3692)
//!
//! The object every window observes and that owns push-to-talk. The Swift
//! class is one file of 3300 lines; here its parts are the submodules, in
//! the order of the Swift code:
//!
//! | module | Swift lines |
//! |---|---|
//! | this file | 380–622, 1673–1705, 2257–2372, 3624–3633 |
//! | `focused_input` | 624–1060 |
//! | `preferences` | 1062–1141, 1609–1671 |
//! | `balance` | 1143–1209, 1284–1311 |
//! | `language_models` | 1211–1282 |
//! | `dictionary` | 1313–1475 |
//! | `voice` | 1477–1607 |
//! | `turns` | 1707–1859, 2148–2255 |
//! | `push_to_act` | 1861–2146 |
//! | `session` | 2374–2942, 3635–3691 |
//! | `meetings` | 2944–3461 |
//! | `calendar` | 3463–3622 |
//! | `collaborators`, `system`, `main_actor` | what Swift calls directly |

mod balance;
mod calendar;
pub mod collaborators;
mod dictionary;
mod focused_input;
mod language_models;
mod local_speech;
mod main_actor;
mod meetings;
mod preferences;
mod push_to_act;
mod session;
pub mod system;
mod turns;
mod voice;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use dispatch2::MainThreadBound;
use futures_util::future::{BoxFuture, Shared};
use jiff::Timestamp;
use objc2::MainThreadMarker;
use objc2_foundation::NSUserDefaults;
use tokio::runtime::Handle;
use untype_core::config_resolver::ConfigResolver;
use untype_core::dotenv_editor::DotenvEditor;
use untype_core::llm_failure_notice::{LLMSetupProblem, LLMSlot};
use untype_core::prompt_file_store::PromptFileStore;
use untype_core::provider_account_alert::{AlertThrottle, ProviderAccountAlert};
use untype_core::resolved_config::{LLMConfig, ResolvedConfig};
use untype_core::soniox_balance::BalanceWarningPolicy;
use untype_core::swift_compat;
use untype_core::untype_app_version::UntypeAppVersion;
use untype_core::untype_error::UntypeError;
use untype_core::untype_event_log_file::UntypeEventLogFile;
use untype_core::untype_home::untype_home_directory;
use untype_core::untype_ui_export::{
    UntypeUIExportActionError, UntypeUIExportActionRouter, UntypeUIExportDocument, UntypeUITranscriptSectionCopyKind,
    UntypeUITranscriptSectionCopyPayload,
};
use untype_core::untype_ui_timeline::UntypeUITimelineState;
use untype_core::user_dictionary::{UserDictionary, UserDictionaryStore};
use untype_core::voice_filter::{SonioxVoiceFilterMode, VoiceSample};
use untype_core::voice_judge::{VoiceJudge, VoiceSwitch};

use crate::hotkey_session_control::{HotkeySessionControl, UntypeUISessionOwner};
use crate::live_focused_input_typer::LiveTranscriptText;
use crate::main_queue::{MainHop, main_hop};
use crate::meeting_assistant::{MeetingAssistantInstallation, MeetingAssistantModel};
use crate::meeting_calendar::{CalendarMeeting, MeetingReminderQueue};
use crate::observable::{ObserverToken, Observers};
use crate::system_output_volume::OutputVolumeDuck;
use crate::transcription_window::MeetingTranscriptFeed;
use crate::ui_event_text_output::WeakUntypeUIModelBox;
use crate::untype_hotkey_event::UntypeHotkeyEvent;
use crate::untype_hotkey_monitor::{UntypeHotkeyMonitor, UntypeHotkeyMonitorNotice};
use crate::untype_runtime_factory::UntypeRuntimeSession;
use crate::untype_turn_context::{AskConversation, UntypeTurnContext};
use crate::untype_ui_settings::{UntypeUISettings, UntypeUISettingsStore};
use crate::untype_updater::UntypeUpdateModel;

use collaborators::{
    UntypeUIHotkeyMonitor, UntypeUIMeetingNamer, UntypeUIMeetingRecorder, UntypeUIOverlay, UntypeUIPushToActPanel,
    UntypeUIReturnEscapeKeys, UntypeUIRunningApplication,
};
pub use language_models::LanguageModelCheck;
pub use local_speech::LocalSpeechState;
pub use preferences::UntypeUILayoutPatch;
use main_actor::{Cancellation, MainActor};
use session::SessionTask;
use system::{UntypeUILiveTyper, UntypeUIMac, UntypeUISentenceAnchor, UntypeUISystem, UntypeUITurnField};

type RunningApplication = Arc<dyn UntypeUIRunningApplication>;

/// The `@Published` properties.
#[derive(Clone, Debug)]
pub struct UntypeUIState {
    pub settings: UntypeUISettings,
    pub session_state: String,
    pub capture_state: String,
    pub latest_transcript: String,
    pub timeline: UntypeUITimelineState,
    pub events: Vec<String>,
    pub is_running: bool,
    pub hotkey_pressed: bool,
    pub hotkey_monitor_status: String,
    pub audio_status: String,
    /// Bumped whenever a prompt file changes on disk, so open editors refresh.
    pub prompt_revision: i64,
    /// Selected tab of the Settings window.
    pub settings_tab: String,
    pub meeting_recording: bool,
    /// Starting, or saving the transcript after the stop.
    pub meeting_busy: bool,
    pub last_meeting_folder: Option<PathBuf>,
    /// What the calendar is doing, for Settings ("6 meetings today", an error).
    pub calendar_status: String,
    /// A tap started this turn: it records hands-free until Enter (type and
    /// send), the hotkey again (type only) or Esc (discard).
    pub hotkey_hands_free: bool,
    /// untype is listening to learn the user's voice.
    pub voice_learn_pending: bool,
    /// The saved sample of the user's voice (nil: not learned yet).
    pub voice_sample: Option<VoiceSample>,
    /// The voices taught for the judge on the Mac: how many, and their seconds
    /// of speech (not in the Swift app).
    pub taught_voices: (usize, f64),
    /// What the learning is doing, or how it ended, for Settings.
    pub voice_learn_status: String,
    /// The user's dictionary (plan-073): words speech recognition is told
    /// to expect, and what is written for what it wrote instead.
    pub dictionary: UserDictionary,
    pub dictionary_status: String,
    /// The word untype is listening to right now (Teach).
    pub dictionary_teaching: Option<String>,
    /// Low Soniox balance warning (Settings → Speech → Soniox balance).
    pub balance_status: String,
    pub balance_checking: bool,
    /// Settings → Language Models → Check (plan-085): the last result of
    /// each slot, with the settings it was for.
    pub language_model_checks: HashMap<LLMSlot, LanguageModelCheck>,
    /// Settings → Language Models: the deployment the primary model calls
    /// when it is not the model typed there (AZURE_OPENAI_DEPLOYMENT).
    pub primary_deployment_note: Option<String>,
    /// The speech model on this Mac, for Settings (not in the Swift app).
    pub local_speech: LocalSpeechState,
}

/// The other variables of the Swift class.
struct Inner {
    published: UntypeUIState,
    /// The Mac's sound, lowered while the user dictates to the assistant.
    output_volume_duck: OutputVolumeDuck,
    /// Set to stop the download of the speech model.
    local_speech_download: Option<Arc<std::sync::atomic::AtomicBool>>,
    runtime: Option<Arc<dyn UntypeRuntimeSession>>,
    session_task: Option<Arc<SessionTask>>,
    /// Which session start is the current one. A start that was given up or
    /// replaced finds another number and leaves the model alone.
    session_generation: u64,
    session_owner: Option<UntypeUISessionOwner>,
    hotkey_session_control: Option<Arc<HotkeySessionControl>>,
    naming_folder: Option<PathBuf>,
    naming_llm: Option<LLMConfig>,
    /// Today's meetings from the calendar command (Settings → Meetings →
    /// Calendar), refreshed every few minutes.
    calendar_meetings: Vec<CalendarMeeting>,
    calendar_me: Option<String>,
    calendar_timer: Option<Cancellation>,
    calendar_refreshed_at: Option<Timestamp>,
    calendar_refreshing: bool,
    reminder_queue: MeetingReminderQueue,
    /// The calendar meeting the current recording was started for (from
    /// the reminder's Record), and when the recording started.
    recording_calendar_meeting: Option<CalendarMeeting>,
    recording_started_at: Option<Timestamp>,
    warm_session_recycle_task: Option<Cancellation>,
    restart_warm_session_after_stop: bool,
    warm_session_recycle_in_flight: bool,
    /// The UI is stopping the runtime (release, warm recycle); a press now
    /// cannot use it.
    runtime_stop_in_flight: bool,
    /// A press that arrived while `runtime_stop_in_flight`: it starts its turn
    /// as soon as the previous one is delivered, instead of being lost.
    hotkey_press_queued: bool,
    /// The press that waits came from the push-to-ask hotkey.
    queued_press_asks: bool,
    /// The operators switched by their shortcuts in the turn that waits.
    queued_toggles: Vec<untype_core::protocol_state_machine::OperatorKey>,
    /// Ask was switched on by the push-to-ask hotkey, for the turn that runs.
    ask_for_this_turn: bool,
    /// When the hotkey went down (system uptime), to tell a tap from a hold.
    hotkey_pressed_at: Option<f64>,
    /// The turn was finished with Enter: Return is pressed in the field once
    /// its text is delivered.
    send_after_delivery: bool,
    /// Made at the first hands-free turn (Swift `lazy var`).
    hands_free_keys: Option<Arc<dyn UntypeUIReturnEscapeKeys>>,
    /// A Push-to-Act run is reading the selection, showing its pop-up or processing.
    selection_hotkey_in_flight: bool,
    last_audio_event_category: Option<&'static str>,
    /// None: `Date.distantPast`.
    last_audio_event_logged_at: Option<Timestamp>,
    last_external_focused_input_application: Option<RunningApplication>,
    session_focused_input_application: Option<RunningApplication>,
    /// The app the user was in when a turn's text was delivered to the app
    /// the dictation started in; it gets the focus back after delivery.
    focused_input_return_application: Option<RunningApplication>,
    /// Types the current push-to-talk turn into the focused control live.
    live_typer: Option<Arc<dyn UntypeUILiveTyper>>,
    /// The dictionary file cannot be read: it is not written over.
    dictionary_file_unreadable: bool,
    /// The dictionary the running session was built with.
    session_dictionary: UserDictionary,
    teach_transcript: LiveTranscriptText,
    /// The voice-filter mode the running session was built with.
    session_voice_filter: Option<SonioxVoiceFilterMode>,
    /// Only my voice, judged on the Mac; `None`: nothing taught, or not ready.
    voice_judge: Option<Arc<VoiceJudge>>,
    /// "Only my voice", for the stream that runs.
    voice_switch: VoiceSwitch,
    /// What was heard and is not judged to be a stranger's, for the overlay.
    voice_preview: String,
    /// Heard while learning, until the provider says whether it was speech.
    learn_audio: Option<Vec<f32>>,
    /// The sentence around the caret at press time (see `SentenceAnchor`).
    sentence_anchor: Option<Arc<dyn UntypeUISentenceAnchor>>,
    /// Where this turn's text goes, to read it back when the turn ends: the
    /// user may edit it in the field while dictating (plan-071).
    turn_field_anchor: Option<Arc<dyn UntypeUITurnField>>,
    /// The turn's text was edited in the field and is what the model
    /// processed: the delivery replaces it there.
    replaces_edited_field_text: bool,
    /// Refine, Translate or Ask processes this turn's text (the field was
    /// asked for it).
    turn_text_is_processed: bool,
    /// The ⌘C selection read of this turn; it restores the clipboard, so the
    /// screenshot is copied only after it.
    selection_copy_task: Option<Shared<BoxFuture<'static, ()>>>,
    /// Re-warm after the hotkey runtime ended on its own (the provider closed
    /// the socket, a network or microphone error); `WarmSessionRecovery` sets
    /// the backoff.
    warm_session_rewarm_task: Option<Cancellation>,
    warm_session_rewarm_attempts: i64,
    provider_alert_throttle: AlertThrottle,
    /// The overlay notice of the turn being delivered (plan-085).
    pending_turn_notice: Option<ProviderAccountAlert>,
    /// Language models the session runs without (plan-085).
    llm_setup_problems: Vec<LLMSetupProblem>,
    balance_warning_policy: BalanceWarningPolicy,
    last_balance_check: Option<Timestamp>,
    balance_timer: Option<Cancellation>,
    warm_session_listening_since: Option<Timestamp>,
}

/// Swift `(String) -> Void` that opens the main window at a monitor tab.
pub type ShowMainWindow = Arc<dyn Fn(&str) + Send + Sync>;
/// Swift `(String?) -> Void` that opens the Settings window, optionally at a tab.
pub type ShowSettingsWindow = Arc<dyn Fn(Option<&str>) + Send + Sync>;
type ShowWindow = Arc<dyn Fn() + Send + Sync>;

/// What the app delegate puts into the model at launch.
#[derive(Clone, Default)]
struct Collaborators {
    overlay: Option<Arc<dyn UntypeUIOverlay>>,
    hotkey_monitor: Option<Arc<dyn UntypeUIHotkeyMonitor>>,
    push_to_act_panel: Option<Arc<dyn UntypeUIPushToActPanel>>,
    show_main_window: Option<ShowMainWindow>,
    show_settings_window: Option<ShowSettingsWindow>,
    show_transcription_window: Option<ShowWindow>,
    show_assistant_window: Option<ShowWindow>,
    assistant_window_is_key: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
}

/// The state of the native UI and everything it does (Swift `@MainActor`
/// class): push-to-talk, hands-free turns, Push-to-Act, meetings, settings.
///
/// PORT-NOTE: all public methods are for the main thread, as in Swift (the
/// compiler does not enforce it here). The mutexes only make the type
/// `Sync`; neither is held while a collaborator, an observer or the system
/// is called. Observers run after each change of a published property
/// (Swift tells them before it).
pub struct UntypeUIModel {
    this: Weak<Self>,
    system: Arc<dyn UntypeUISystem>,
    main: MainActor,
    observers: Observers,
    inner: Mutex<Inner>,
    collaborators: Mutex<Collaborators>,
    pub prompt_store: PromptFileStore,
    prompt_watcher: Mutex<Option<Box<dyn Send + Sync>>>,
    /// Meeting recording (both sides of a call, separate from push-to-talk).
    pub meeting_recorder: Arc<dyn UntypeUIMeetingRecorder>,
    /// The live transcript of the meeting, for the transcription window.
    pub transcript_feed: Arc<MeetingTranscriptFeed>,
    /// The meeting assistant: answers questions about the meeting being
    /// recorded, or the last one (plan-078).
    pub assistant: Arc<MeetingAssistantModel>,
    /// Looks for newer releases of untype and installs them (plan-079).
    pub updater: Arc<UntypeUpdateModel>,
    /// Listens to the spoken name of a saved meeting.
    pub meeting_namer: Arc<dyn UntypeUIMeetingNamer>,
    /// Per-turn inputs (the selected text) and the Ask conversation; both
    /// outlive the per-turn runtimes, which read them.
    turn_context: Arc<UntypeTurnContext>,
    ask_conversation: Arc<AskConversation>,
    /// Session and diagnostic events, persisted (see `UntypeEventLogFile`).
    event_log_file: UntypeEventLogFile,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `try ConfigResolver(requireProtocolOutputForHybrid: false).resolve(argv:)`.
fn resolve_config(arguments: &[String]) -> anyhow::Result<ResolvedConfig> {
    Ok(ConfigResolver::from_process().with_require_protocol_output_for_hybrid(false).resolve(arguments)?)
}

/// `date.timeIntervalSince(earlier)`.
fn seconds_since(date: Timestamp, earlier: Timestamp) -> f64 {
    date.duration_since(earlier).as_secs_f64()
}

/// `url.lastPathComponent`.
fn last_path_component(path: &Path) -> String {
    path.file_name().map_or_else(|| swift_compat::path_string(path), |name| name.to_string_lossy().into_owned())
}

impl UntypeUIModel {
    /// Swift `init()`. On the main thread, inside the app's tokio runtime
    /// (`Handle::enter`): the model's background work runs there.
    pub fn new() -> Arc<Self> {
        Self::new_with(Arc::new(UntypeUIMac), main_hop(), Handle::current())
    }

    /// `init()` with the system and the hop to the main thread given.
    pub fn new_with(system: Arc<dyn UntypeUISystem>, hop: MainHop, runtime: Handle) -> Arc<Self> {
        // The parts of the model may start tokio tasks of their own.
        let _runtime = runtime.enter();
        let home = untype_home_directory();
        let result = UntypeUISettingsStore::load_for_ui();
        let dictionary_problem = Self::dictionary_file_problem();
        let model = Arc::new_cyclic(|this| Self {
            this: this.clone(),
            main: MainActor::new(hop.clone(), runtime.clone()),
            observers: Observers::new(),
            inner: Mutex::new(Inner {
                published: UntypeUIState {
                    settings: result.settings,
                    session_state: "idle".to_string(),
                    capture_state: "idle".to_string(),
                    latest_transcript: String::new(),
                    timeline: UntypeUITimelineState::default(),
                    events: Vec::new(),
                    is_running: false,
                    hotkey_pressed: false,
                    hotkey_monitor_status: "disabled".to_string(),
                    audio_status: "idle".to_string(),
                    prompt_revision: 0,
                    settings_tab: "general".to_string(),
                    meeting_recording: false,
                    meeting_busy: false,
                    last_meeting_folder: None,
                    calendar_status: String::new(),
                    hotkey_hands_free: false,
                    voice_learn_pending: false,
                    voice_sample: Self::saved_voice_sample(),
                    taught_voices: (0, 0.0),
                    local_speech: LocalSpeechState::now(),
                    voice_learn_status: String::new(),
                    dictionary: UserDictionaryStore::load(&UserDictionaryStore::path()).unwrap_or(UserDictionary::EMPTY),
                    dictionary_status: dictionary_problem.clone().unwrap_or_default(),
                    dictionary_teaching: None,
                    balance_status: String::new(),
                    balance_checking: false,
                    language_model_checks: HashMap::new(),
                    primary_deployment_note: None,
                },
                output_volume_duck: OutputVolumeDuck::new(),
                local_speech_download: None,
                runtime: None,
                session_task: None,
                session_generation: 0,
                session_owner: None,
                hotkey_session_control: None,
                naming_folder: None,
                naming_llm: None,
                calendar_meetings: Vec::new(),
                calendar_me: None,
                calendar_timer: None,
                calendar_refreshed_at: None,
                calendar_refreshing: false,
                reminder_queue: MeetingReminderQueue::new(),
                recording_calendar_meeting: None,
                recording_started_at: None,
                warm_session_recycle_task: None,
                restart_warm_session_after_stop: false,
                warm_session_recycle_in_flight: false,
                runtime_stop_in_flight: false,
                hotkey_press_queued: false,
                queued_press_asks: false,
                queued_toggles: Vec::new(),
                ask_for_this_turn: false,
                hotkey_pressed_at: None,
                send_after_delivery: false,
                hands_free_keys: None,
                selection_hotkey_in_flight: false,
                last_audio_event_category: None,
                last_audio_event_logged_at: None,
                last_external_focused_input_application: None,
                session_focused_input_application: None,
                focused_input_return_application: None,
                live_typer: None,
                dictionary_file_unreadable: dictionary_problem.is_some(),
                session_dictionary: UserDictionary::EMPTY,
                teach_transcript: LiveTranscriptText::new(),
                session_voice_filter: None,
                voice_judge: None,
                voice_switch: VoiceSwitch::default(),
                voice_preview: String::new(),
                learn_audio: None,
                sentence_anchor: None,
                turn_field_anchor: None,
                replaces_edited_field_text: false,
                turn_text_is_processed: false,
                selection_copy_task: None,
                warm_session_rewarm_task: None,
                warm_session_rewarm_attempts: 0,
                provider_alert_throttle: AlertThrottle::default(),
                pending_turn_notice: None,
                llm_setup_problems: Vec::new(),
                balance_warning_policy: BalanceWarningPolicy::default(),
                last_balance_check: None,
                balance_timer: None,
                warm_session_listening_since: None,
            }),
            collaborators: Mutex::default(),
            prompt_store: PromptFileStore::new(PromptFileStore::user_directory(&home)),
            prompt_watcher: Mutex::new(None),
            meeting_recorder: system.make_meeting_recorder(hop.clone()),
            transcript_feed: MeetingTranscriptFeed::new(),
            assistant: MeetingAssistantModel::new_with(MeetingAssistantInstallation::bundled(), hop.clone()),
            updater: UntypeUpdateModel::new_with(
                NSUserDefaults::standardUserDefaults(),
                UntypeAppVersion::current(),
                hop.clone(),
            ),
            meeting_namer: system.make_meeting_namer(hop),
            turn_context: Arc::new(UntypeTurnContext::default()),
            ask_conversation: Arc::new(AskConversation::new()),
            event_log_file: UntypeEventLogFile::new(UntypeEventLogFile::user_file(&home)),
            system,
        });
        if let Some(error_message) = result.error_message {
            model.append_event(&format!("diagnostic.warning: {error_message}"));
        }
        model.install_focused_input_application_tracker();
        model.install_prompt_watcher();
        model.prepare_voice_judge();
        model
    }

    // MARK: The state

    /// A copy of the published properties.
    pub fn state(&self) -> UntypeUIState {
        lock(&self.inner).published.clone()
    }

    /// Reads the published properties without copying them. `read` must not
    /// call the model.
    pub fn read<T>(&self, read: impl FnOnce(&UntypeUIState) -> T) -> T {
        read(&lock(&self.inner).published)
    }

    pub fn settings(&self) -> UntypeUISettings {
        self.read(|state| state.settings.clone())
    }

    pub fn observe(&self, callback: Arc<dyn Fn() + Send + Sync>) -> ObserverToken {
        self.observers.observe(callback)
    }

    /// Changes published properties, then tells the observers once.
    fn publish<T>(&self, change: impl FnOnce(&mut UntypeUIState) -> T) -> T {
        let result = change(&mut lock(&self.inner).published);
        self.observers.changed();
        result
    }

    /// The other variables. The guard must not live across a call out.
    fn inner(&self) -> MutexGuard<'_, Inner> {
        lock(&self.inner)
    }

    fn model_box(&self) -> WeakUntypeUIModelBox {
        WeakUntypeUIModelBox::new(self.this.clone())
    }

    /// `self`, shared (a method of a value in an `Arc` always finds it).
    fn strong(&self) -> Arc<Self> {
        self.this.upgrade().expect("the model is alive while its method runs")
    }

    fn is_hotkey_pressed(&self) -> bool {
        self.read(|state| state.hotkey_pressed)
    }

    fn session_owner(&self) -> Option<UntypeUISessionOwner> {
        self.inner().session_owner
    }

    fn has_runtime(&self) -> bool {
        self.inner().runtime.is_some()
    }

    fn capture_state_is(&self, capture_state: &str) -> bool {
        self.read(|state| state.capture_state == capture_state)
    }

    fn set_capture_state(&self, capture_state: &str) {
        self.publish(|state| state.capture_state = capture_state.to_string());
    }

    fn set_session_state(&self, session_state: &str) {
        self.publish(|state| state.session_state = session_state.to_string());
    }

    /// Swift `hotkeyPressed` with its `didSet`.
    fn set_hotkey_pressed(&self, pressed: bool) {
        let old = self.publish(|state| std::mem::replace(&mut state.hotkey_pressed, pressed));
        self.update_meeting_microphone_mute();
        if pressed != old {
            self.update_output_volume_duck();
        }
    }

    pub fn set_settings_tab(&self, tab: &str) {
        self.publish(|state| state.settings_tab = tab.to_string());
    }

    /// Why an update cannot be offered or installed right now (nil: it can).
    pub fn update_busy_reason(&self) -> Option<String> {
        if self.meeting_recorder.is_recording() || self.read(|state| state.meeting_busy) {
            return Some("A meeting is being recorded.".to_string());
        }
        if self.is_hotkey_pressed() {
            return Some("A dictation is in progress.".to_string());
        }
        None
    }

    /// Microphone samples of the current push-to-talk turn, for the overlay
    /// trace: the control whose `waveform` holds them.
    pub fn microphone_waveform(&self) -> Option<Arc<HotkeySessionControl>> {
        self.inner().hotkey_session_control.clone()
    }

    /// Language models the session runs without (plan-085).
    pub fn llm_setup_problems(&self) -> Vec<LLMSetupProblem> {
        self.inner().llm_setup_problems.clone()
    }

    /// Today's meetings from the calendar command.
    pub fn calendar_meetings(&self) -> Vec<CalendarMeeting> {
        self.inner().calendar_meetings.clone()
    }

    // MARK: The collaborators

    pub fn set_overlay(&self, overlay: Option<Arc<dyn UntypeUIOverlay>>) {
        lock(&self.collaborators).overlay = overlay;
    }

    pub fn set_hotkey_monitor(&self, hotkey_monitor: Option<Arc<dyn UntypeUIHotkeyMonitor>>) {
        lock(&self.collaborators).hotkey_monitor = hotkey_monitor;
    }

    /// PORT-NOTE: Swift makes `PushToActPanelController()` at the first use;
    /// here the app gives it. Without one a Push-to-Act ends at once.
    pub fn set_push_to_act_panel(&self, panel: Option<Arc<dyn UntypeUIPushToActPanel>>) {
        lock(&self.collaborators).push_to_act_panel = panel;
    }

    pub fn set_show_main_window(&self, show: Option<ShowMainWindow>) {
        lock(&self.collaborators).show_main_window = show;
    }

    pub fn set_show_settings_window(&self, show: Option<ShowSettingsWindow>) {
        lock(&self.collaborators).show_settings_window = show;
    }

    pub fn set_show_transcription_window(&self, show: Option<Arc<dyn Fn() + Send + Sync>>) {
        lock(&self.collaborators).show_transcription_window = show;
    }

    pub fn set_show_assistant_window(&self, show: Option<Arc<dyn Fn() + Send + Sync>>) {
        lock(&self.collaborators).show_assistant_window = show;
    }

    /// Whether the assistant window is the one the user types in now.
    pub fn set_assistant_window_is_key(&self, is_key: Option<Arc<dyn Fn() -> bool + Send + Sync>>) {
        lock(&self.collaborators).assistant_window_is_key = is_key;
    }

    /// Opens the main window at a monitor tab ("history", "events").
    pub fn show_main_window(&self, tab: &str) {
        let show = lock(&self.collaborators).show_main_window.clone();
        if let Some(show) = show {
            show(tab);
        }
    }

    /// Opens the Settings window, optionally at a tab ("general", "prompts").
    pub fn show_settings_window(&self, tab: Option<&str>) {
        let show = lock(&self.collaborators).show_settings_window.clone();
        if let Some(show) = show {
            show(tab);
        }
    }

    pub fn show_transcription_window(&self) {
        let show = lock(&self.collaborators).show_transcription_window.clone();
        if let Some(show) = show {
            show();
        }
    }

    pub fn show_assistant_window(&self) {
        let show = lock(&self.collaborators).show_assistant_window.clone();
        if let Some(show) = show {
            show();
        }
    }

    /// `assistantWindowIsKey?() ?? false`.
    fn assistant_window_is_key(&self) -> bool {
        let is_key = lock(&self.collaborators).assistant_window_is_key.clone();
        is_key.is_some_and(|is_key| is_key())
    }

    fn overlay(&self) -> Option<Arc<dyn UntypeUIOverlay>> {
        lock(&self.collaborators).overlay.clone()
    }

    /// `overlay?.…`.
    fn with_overlay(&self, call: impl FnOnce(&dyn UntypeUIOverlay)) {
        if let Some(overlay) = self.overlay() {
            call(&*overlay);
        }
    }

    // MARK: The hotkey monitor

    /// Makes the hotkey monitor and wires it to this model, as the app
    /// delegate does (`UntypeHotkeyMonitor(model:)`, line 77). Follow it
    /// with `configure_hotkey_services`.
    pub fn install_hotkey_monitor(&self, mtm: MainThreadMarker) {
        let (events, notices) = (self.model_box(), self.model_box());
        let monitor = UntypeHotkeyMonitor::new(
            mtm,
            Arc::new(move |event| {
                if let Some(model) = events.model() {
                    model.handle_hotkey_event(event);
                }
            }),
            Arc::new(move |notice| {
                if let Some(model) = notices.model() {
                    model.handle_hotkey_notice(notice);
                }
            }),
        );
        self.set_hotkey_monitor(Some(Arc::new(MainThreadBound::new(monitor, mtm))));
    }

    /// The model's side of `UntypeHotkeyMonitor.dispatch(_:)` (lines
    /// 6899–6925); what the monitor turns into notices does not arrive here.
    pub fn handle_hotkey_event(&self, event: UntypeHotkeyEvent) {
        match event {
            UntypeHotkeyEvent::Press { source } => self.handle_hotkey_press(&source),
            UntypeHotkeyEvent::AskPress { source } => self.handle_ask_hotkey_press(&source),
            UntypeHotkeyEvent::Release { source } => self.handle_hotkey_release(&source),
            UntypeHotkeyEvent::ToggleOperator { key, .. } => self.toggle_operator(key),
            UntypeHotkeyEvent::SelectionHotkey { source } => self.handle_selection_hotkey(&source),
            UntypeHotkeyEvent::VoiceHotkey { source } => self.toggle_only_my_voice(&source),
            UntypeHotkeyEvent::Warning(_) | UntypeHotkeyEvent::Trace(_) => {}
        }
    }

    pub fn handle_hotkey_notice(&self, notice: UntypeHotkeyMonitorNotice) {
        match notice {
            UntypeHotkeyMonitorNotice::Status(status) => {
                self.publish(|state| state.hotkey_monitor_status = status);
            }
            // `model.events.append(…)`: neither the log file nor the check
            // for a repeated line.
            UntypeHotkeyMonitorNotice::Event(line) => self.publish(|state| state.events.push(line)),
            UntypeHotkeyMonitorNotice::AppendEvent(line) => self.append_event(&line),
        }
    }

    // MARK: Start

    /// Session-shaping settings (provider, protocol mode, LLM, hotkey) can be
    /// changed while idle or while the hotkey session is only warm; `update`
    /// restarts the warm session. They stay locked during a push-to-talk turn
    /// and during a manual session.
    pub fn can_reshape_session(&self) -> bool {
        let inner = self.inner();
        let state = &inner.published;
        !state.is_running
            || (inner.session_owner == Some(UntypeUISessionOwner::Hotkey)
                && state.capture_state == "warm"
                && !state.hotkey_pressed)
    }

    fn install_prompt_watcher(&self) {
        let (main, model_box) = (self.main.clone(), self.model_box());
        let watcher = self.system.watch_prompts(
            self.prompt_store.clone(),
            Arc::new(move |names| dispatch_to(&main, &model_box, move |model| model.prompt_files_changed(&names))),
        );
        *lock(&self.prompt_watcher) = Some(watcher);
    }

    /// Hot reload: sessions read the prompts when they start, so an idle warm
    /// push-to-talk session is recycled at once and the next turn uses the new
    /// prompts. A turn in progress is never interrupted — the warm session is
    /// restarted after release anyway and re-reads the prompts then.
    fn prompt_files_changed(&self, names: &[String]) {
        self.publish(|state| state.prompt_revision += 1);
        self.append_event(&format!("prompts.reloaded: {}", names.join(", ")));
        let owner = self.session_owner();
        if owner == Some(UntypeUISessionOwner::Hotkey)
            && self.has_runtime()
            && self.capture_state_is("warm")
            && !self.is_hotkey_pressed()
        {
            self.append_event("diagnostic.info: [untype] restarting warm push-to-talk session to apply the prompts");
            self.stop_hotkey_warm_session(true);
        } else if owner == Some(UntypeUISessionOwner::Manual) {
            self.append_event(
                "diagnostic.info: [untype] the running session keeps its prompts; they apply from the next session",
            );
        }
    }

    pub fn configure_hotkey_services(&self) {
        self.configure_hotkey_monitor();
        self.reconcile_hotkey_warm_session(false);
    }

    /// `hotkeyMonitor?.configure(settings: settings)`.
    fn configure_hotkey_monitor(&self) {
        let monitor = lock(&self.collaborators).hotkey_monitor.clone();
        if let Some(monitor) = monitor {
            monitor.configure(&self.settings());
        }
    }

    // MARK: Credentials

    pub fn refresh_credentials(&self) {
        let settings = self.settings().refreshing_credential_status();
        self.publish(|state| state.settings = settings);
    }

    /// Current values of the editable credentials in ~/.tool-agents/untype/.env
    /// (user-level file only; cwd `.env` and shell values are not shown).
    pub fn load_credential_values(&self) -> HashMap<String, String> {
        let mut values = DotenvEditor::read(&DotenvEditor::user_env_url(&untype_home_directory())).unwrap_or_default();
        values.retain(|key, _| DotenvEditor::EDITABLE_KEYS.contains(&key.as_str()));
        values
    }

    /// Writes the given credentials into ~/.tool-agents/untype/.env (empty
    /// values unset the key) and refreshes the credential status. Values are
    /// never logged; only the affected key names reach the event log.
    pub fn save_credentials(&self, values: &HashMap<String, String>) -> Result<(), UntypeError> {
        let mut allowed = values.clone();
        allowed.retain(|key, _| DotenvEditor::EDITABLE_KEYS.contains(&key.as_str()));
        DotenvEditor::upsert(&allowed, &DotenvEditor::user_env_url(&untype_home_directory()))?;
        self.refresh_credentials();
        // A Check result was for the old keys (plan-085).
        self.publish(|state| state.language_model_checks.clear());
        // The warm session holds the keys it was made with: a new one, so
        // the next turn uses the new keys. Not while a turn is recorded or
        // delivered; a new session follows that turn anyway.
        if self.session_owner() == Some(UntypeUISessionOwner::Hotkey)
            && self.capture_state_is("warm")
            && !self.is_hotkey_pressed()
            && !self.inner().runtime_stop_in_flight
        {
            self.reconcile_hotkey_warm_session(true);
        }
        let names = |blank: bool| {
            let mut names: Vec<&str> = allowed
                .iter()
                .filter(|(_, value)| swift_compat::trim_whitespaces_and_newlines(value).is_empty() == blank)
                .map(|(key, _)| key.as_str())
                .collect();
            names.sort_unstable();
            names.join(", ")
        };
        let (set, cleared) = (names(false), names(true));
        let mut parts = Vec::new();
        if !set.is_empty() {
            parts.push(format!("set {set}"));
        }
        if !cleared.is_empty() {
            parts.push(format!("cleared {cleared}"));
        }
        self.append_event(&format!("credentials.saved: {} -> ~/.tool-agents/untype/.env", parts.join("; ")));
        Ok(())
    }

    // MARK: Ask, the timeline and the exports

    /// Starts a new Ask conversation (the Follow-up history is dropped).
    pub fn start_new_ask_conversation(&self) {
        self.ask_conversation.clear();
        self.append_event("diagnostic.info: [untype] new Ask conversation");
    }

    pub fn ask_conversation_length(&self) -> usize {
        self.ask_conversation.exchanges().len()
    }

    pub fn clear_transcript_timeline(&self) {
        self.publish(|state| state.timeline.clear());
        self.publish(|state| state.latest_transcript.clear());
        self.append_event("transcript.cleared");
        self.with_overlay(|overlay| overlay.hide_after_delay());
    }

    pub fn can_export_transcript(&self) -> bool {
        self.transcript_export_document().is_some()
    }

    pub fn can_export_events(&self) -> bool {
        self.events_export_document().is_some()
    }

    pub fn copy_transcript_export(&self) {
        self.copy_export(self.transcript_export_document());
    }

    pub fn copy_transcript_section(&self, text: &str, kind: UntypeUITranscriptSectionCopyKind) {
        let Some(payload) = UntypeUITranscriptSectionCopyPayload::new(kind, text) else {
            return;
        };
        match self.system.write_to_clipboard(&payload.text) {
            Ok(()) => self.append_event(&format!("transcript.{}.copied", payload.kind.event_name())),
            Err(error) => self.append_event(&format!("diagnostic.warning: {error}")),
        }
    }

    pub fn save_transcript_export(&self) {
        self.save_export(self.transcript_export_document());
    }

    pub fn copy_events_export(&self) {
        self.copy_export(self.events_export_document());
    }

    pub fn save_events_export(&self) {
        self.save_export(self.events_export_document());
    }

    pub fn stop_from_application_quit(&self) {
        self.clear_warm_session_recycle_timer();
        self.clear_warm_session_rewarm_timer();
        self.append_event("session.state: quitting");
        self.event_log_file.flush();
        let runtime = self.inner().runtime.clone();
        if let Some(runtime) = runtime {
            self.main.detached(async move { runtime.stop("ui-quit", false).await });
        }
    }

    fn transcript_export_document(&self) -> Option<UntypeUIExportDocument> {
        let now = self.system.now();
        self.read(|state| UntypeUIExportDocument::transcript(&state.timeline, now))
    }

    fn events_export_document(&self) -> Option<UntypeUIExportDocument> {
        let now = self.system.now();
        self.read(|state| UntypeUIExportDocument::events(&state.events, now))
    }

    fn copy_export(&self, document: Option<UntypeUIExportDocument>) {
        let system = self.system.clone();
        let router = UntypeUIExportActionRouter::new(move |text| system.write_to_clipboard(text), |_| Ok(()));
        match router.copy(document.as_ref()) {
            Ok(copied) => self.append_event(&format!("export.copied: {}", copied.kind.display_name())),
            Err(error) if error.is::<UntypeUIExportActionError>() => {}
            Err(error) => self.append_event(&format!("diagnostic.warning: {error}")),
        }
    }

    fn save_export(&self, document: Option<UntypeUIExportDocument>) {
        let Some(document) = document.filter(|document| document.has_content()) else {
            return;
        };
        match self.write_export_document_with_save_panel(&document) {
            Ok(true) => self.append_event(&format!("export.saved: {}", document.kind.display_name())),
            Ok(false) => {}
            Err(error) => self.append_event(&format!(
                "diagnostic.warning: Could not save {}: {error}",
                document.kind.display_name()
            )),
        }
    }

    fn write_export_document_with_save_panel(&self, document: &UntypeUIExportDocument) -> anyhow::Result<bool> {
        let title = format!("Save {}", capitalized(document.kind.display_name()));
        let Some(url) = self.system.run_save_panel(&title, &document.suggested_file_name) else {
            return Ok(false);
        };
        swift_compat::write_string_atomically(&url, &document.text)?;
        Ok(true)
    }

    // MARK: Events

    /// Adds a line to the event list and to `events.log`, unless it repeats
    /// the last one.
    pub fn append_event(&self, line: &str) {
        if self.read(|state| state.events.last().is_some_and(|last| swift_compat::strings_equal(last, line))) {
            return;
        }
        self.event_log_file.append_at(line, self.system.now());
        self.publish(|state| state.events.push(line.to_string()));
        if self.read(|state| state.events.len() > 300) {
            self.publish(|state| {
                let excess = state.events.len() - 300;
                state.events.drain(..excess);
            });
        }
    }
}

/// `dispatchToUI { [weak model] in … }` from anywhere.
fn dispatch_to(main: &MainActor, model_box: &WeakUntypeUIModelBox, work: impl FnOnce(&UntypeUIModel) + Send + 'static) {
    let model_box = model_box.clone();
    main.dispatch(move || {
        if let Some(model) = model_box.model() {
            work(&model);
        }
    });
}

/// Swift `capitalized` of the display names, which are plain words.
fn capitalized(text: &str) -> String {
    text.split(' ')
        .map(|word| {
            let (first, rest) = word.split_at(word.len().min(1));
            first.to_uppercase() + rest
        })
        .collect::<Vec<_>>()
        .join(" ")
}
