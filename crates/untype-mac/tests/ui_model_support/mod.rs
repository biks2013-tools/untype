//! The logging stand-ins of `UntypeUIModel`'s surroundings: the same ones,
//! with the same words, as in the Swift recorder
//! (`test_scripts/swift-recorders/uimodel`: `Rec.swift`, `Driver.swift`).
//! Nothing here touches the user's apps, the microphone, the screen, the
//! clipboard, the sound or a permission.
#![allow(dead_code)]

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use futures_util::FutureExt as _;
use futures_util::future::BoxFuture;
use jiff::Timestamp;
use regex::Regex;
use serde_json::{Map, Value, json};
use tokio::sync::oneshot;
use untype_core::llm_failure_notice::{LLMFailureCause, LLMIdentity, LLMOperatorFailure, LLMOperatorSteps, LLMSlot};
use untype_core::llm_refiners::{LLMImageAttachment, LLMTextRefining};
use untype_core::meeting_transcript::{MeetingSegment, MeetingSide};
use untype_core::prompt_file_store::PromptFileStore;
use untype_core::protocol_state_machine::OperatorKey;
use untype_core::resolved_config::{LLMConfig, LLMProvider, OperatorState, ResolvedConfig};
use untype_core::soniox_balance::{BalanceAlertPreferences, SonioxBalance};
use untype_core::swift_compat;
use untype_core::swift_json;
use untype_core::text_refining::TextRefining;
use untype_core::transcription_session_types::{
    AudioActivitySnapshot, RuntimeAudioGate as _, TranscriptionSessionEvent, TranscriptionSessionState,
    UITranscriptEvent,
};
use untype_core::untype_error::UntypeError;
use untype_core::untype_ui_export::UntypeUITranscriptSectionCopyKind;
use untype_core::voice_filter::{
    SonioxVoiceFilterMode, VoiceFilterEvent, VoiceFilterPreferences, VoiceSample, VoiceSampleStore,
};
use untype_mac::focused_input_delivery::FocusedInputDeliveryResult;
use untype_mac::hands_free_punctuation::{HandsFreePreferences, UserKeystroke};
use untype_mac::live_focused_input_typer::{CaretContextObserver, LiveInputReconciliation, LiveTranscriptText};
use untype_mac::llm_setup::{LLMConnectionCheck, LLMConnectionCheckOutcome};
use untype_mac::main_queue::MainHop;
use untype_mac::meeting_attachments::{
    MeetingAttachment, MeetingAttachmentKind, MeetingAttachmentResult, MeetingClipboardContent,
};
use untype_mac::meeting_calendar::{CalendarAttendee, CalendarCommand, CalendarMeeting};
use untype_mac::meeting_recorder::{MeetingError, MeetingRecordingOptions, MeetingStopReason};
use untype_mac::observable::ObserverToken;
use untype_mac::release_latency_logger::ProtocolSubmissionSummary;
use untype_mac::selected_text_reader::AccessibilityResult;
use untype_mac::selection_hotkey::{PushToActChoice, PushToActModel};
use untype_mac::sentence_context::{SentenceAnchorSelection, SentenceDeliveryPlan, SentenceSpan};
use untype_mac::transcription_window::TranscriptionChannel;
use untype_mac::turn_field_text::{TurnFieldReading, TurnFieldReplacement};
use untype_mac::untype_overlay_layout::UntypeWaveformBuffer;
use untype_mac::untype_hotkey_descriptor::UntypeHotkeyDescriptor;
use untype_mac::untype_return_escape_key_tap::{CaughtShortcut, OnReturnEscapeKey};
use untype_mac::untype_runtime_factory::{SelectionHotkeyRun, UIRuntimeOptions, UntypeRuntimeSession};
use untype_mac::untype_turn_context::WindowScreenshot;
use untype_mac::untype_ui_model::UntypeUIModel;
use untype_mac::untype_ui_model::collaborators::*;
use untype_mac::untype_ui_model::system::*;
use untype_mac::untype_ui_model::{UntypeUILayoutPatch, UntypeUIState};
use untype_mac::untype_ui_settings::{
    MeetingPreferences, UntypeOverlayPosition, UntypeUISettings, UntypeUISettingsPatch, UntypeUISettingsStore,
};
use untype_mac::window_text_capture::WindowText;

type Block = Box<dyn FnOnce() + Send>;

const BASE: i64 = 1_773_133_200; // 2026-03-10T09:00:00Z

thread_local! {
    static ON_MAIN: Cell<bool> = const { Cell::new(false) };
}

/// Runs `work` as the main thread.
fn on_main<T>(work: impl FnOnce() -> T) -> T {
    let before = ON_MAIN.replace(true);
    let result = work();
    ON_MAIN.set(before);
    result
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap()
}

fn leaked(text: &str) -> &'static str {
    text.to_string().leak()
}

// MARK: The script's settings and the one ordered log

#[derive(Default)]
struct World {
    lines: Vec<String>,
    cfg: Map<String, Value>,
    queue: VecDeque<Block>,
    epoch: u64,
    waiting: Vec<(String, oneshot::Sender<Value>)>,
    time: f64,
    sequence: u64,
    sleepers: Vec<(f64, u64, oneshot::Sender<()>)>,
    front: Option<Arc<App>>,
    apps: HashMap<&'static str, Arc<App>>,
    activated: Option<Arc<dyn Fn(Arc<dyn UntypeUIRunningApplication>) + Send + Sync>>,
    made: Vec<Made>,
    keys: Option<Arc<Keys>>,
    recorder: Option<Arc<Recorder>>,
    namer: Option<Arc<Namer>>,
    prompts: Option<Arc<dyn Fn(Vec<String>) + Send + Sync>>,
    make: Option<MakeRuntime>,
}

/// Makes a session in place of the stand-in.
pub type MakeRuntime = Arc<dyn Fn(UIRuntimeOptions) -> Arc<dyn UntypeRuntimeSession> + Send + Sync>;

#[derive(Clone)]
pub struct Rec {
    world: Arc<Mutex<World>>,
    home: Arc<str>,
}

impl Rec {
    fn log(&self, line: impl Into<String>) {
        static CLOCK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d\d:\d\d:\d\d").unwrap());
        let line = line.into().replace(&*self.home, "<home>");
        let line = CLOCK.replace_all(&line, "<time>").into_owned();
        if ON_MAIN.get() {
            let mut world = lock(&self.world);
            world.lines.push(line);
            world.epoch += 1;
        } else {
            // What a detached task does goes through the main queue too, so
            // that its place against what the same task sends to the UI is
            // always the same.
            let world = self.world.clone();
            self.hop(Box::new(move || lock(&world).lines.push(line)));
        }
    }

    fn hop(&self, block: Block) {
        let mut world = lock(&self.world);
        world.queue.push_back(block);
        world.epoch += 1;
    }

    fn value(&self, key: &str) -> Option<Value> {
        lock(&self.world).cfg.get(key).filter(|value| !value.is_null()).cloned()
    }

    fn flag(&self, key: &str, default: bool) -> bool {
        self.value(key).and_then(|value| value.as_bool()).unwrap_or(default)
    }

    fn string(&self, key: &str) -> Option<String> {
        self.value(key).and_then(|value| value.as_str().map(str::to_string))
    }

    /// Takes the first of a list; the last one stays.
    fn next(&self, key: &str) -> Option<Value> {
        let mut world = lock(&self.world);
        let list = world.cfg.get_mut(key)?.as_array_mut()?;
        let first = if list.len() > 1 { list.remove(0) } else { list.first()?.clone() };
        (!first.is_null()).then_some(first)
    }

    fn gate(&self, name: &str) -> BoxFuture<'static, Option<Value>> {
        let answer = {
            let mut world = lock(&self.world);
            match world.cfg.get(&format!("auto.{name}")).cloned() {
                Some(auto) => Err(auto),
                None => {
                    let (sender, receiver) = oneshot::channel();
                    world.waiting.push((name.to_string(), sender));
                    world.epoch += 1;
                    Ok(receiver)
                }
            }
        };
        async move {
            let value = match answer {
                Err(auto) => auto,
                Ok(receiver) => receiver.await.unwrap_or(Value::Null),
            };
            (!value.is_null()).then_some(value)
        }
        .boxed()
    }

    fn open(&self, name: &str, value: Value) {
        let waiting = {
            let mut world = lock(&self.world);
            world.epoch += 1;
            world.waiting.iter().position(|(waits, _)| waits == name).map(|at| world.waiting.remove(at).1)
        };
        match waiting {
            Some(sender) => {
                let _ = sender.send(value);
            }
            None => self.log(format!("no {name} waits")),
        }
    }

    fn front(&self) -> Option<Arc<App>> {
        lock(&self.world).front.clone()
    }

    fn timestamp(&self) -> Timestamp {
        at(lock(&self.world).time)
    }
}

fn at(seconds: f64) -> Timestamp {
    Timestamp::from_nanosecond(i128::from(BASE) * 1_000_000_000 + (seconds * 1e6).round() as i128 * 1000).unwrap()
}

fn error(value: &Option<Value>) -> Option<anyhow::Error> {
    let value = value.as_ref()?;
    let kind = value.get("fail")?.as_str()?;
    let message = value.get("message").and_then(Value::as_str).unwrap_or("it failed");
    Some(match kind {
        "config" => UntypeError::missing_configuration(message).into(),
        "auth" => UntypeError::soniox_auth(message).into(),
        "billing" => UntypeError::soniox_billing(message).into(),
        "network" => UntypeError::soniox_network(message).into(),
        "microphone" => UntypeError::microphone_capture(message).into(),
        "permission" => MeetingError::ScreenRecordingPermission.into(),
        _ => anyhow::anyhow!("{message}"),
    })
}

fn failed(value: &Option<Value>) -> anyhow::Result<()> {
    error(value).map_or(Ok(()), Err)
}

fn opt<T: std::fmt::Display>(value: Option<T>) -> String {
    value.map_or_else(|| "nil".to_string(), |value| value.to_string())
}

// MARK: Apps

struct App {
    rec: Rec,
    pid: libc::pid_t,
    name: Option<&'static str>,
    bundle: Option<&'static str>,
    terminated: Mutex<bool>,
}

#[derive(Clone)]
struct AppHandle(Arc<App>);

impl UntypeUIRunningApplication for AppHandle {
    fn process_identifier(&self) -> libc::pid_t {
        self.0.pid
    }
    fn localized_name(&self) -> Option<String> {
        self.0.name.map(str::to_string)
    }
    fn bundle_identifier(&self) -> Option<String> {
        self.0.bundle.map(str::to_string)
    }
    fn is_terminated(&self) -> bool {
        *lock(&self.0.terminated)
    }
    fn activate(&self, all_windows: bool) -> bool {
        let rec = &self.0.rec;
        let name = self.0.name.unwrap_or("nameless");
        rec.log(format!("activate {name}{}", if all_windows { " all windows" } else { "" }));
        if !rec.flag(&format!("activate.{name}"), true) {
            return false;
        }
        if rec.flag("activate.moves", true) {
            lock(&rec.world).front = Some(self.0.clone());
        }
        true
    }
}

fn handle(app: Arc<App>) -> Arc<dyn UntypeUIRunningApplication> {
    Arc::new(AppHandle(app))
}

// MARK: Text

struct SelectionAnchorStand(Rec);
impl UntypeUISelectionAnchor for SelectionAnchorStand {
    fn replace(&self, replacement: &str) -> Option<FocusedInputDeliveryResult> {
        self.0.log(format!("anchor replace {replacement}"));
        self.0.flag("anchor.replaces", true).then(|| FocusedInputDeliveryResult::success("ax-selection"))
    }
}

struct WholeField(Rec, String);
impl UntypeUIWholeField for WholeField {
    fn text(&self) -> String {
        self.1.clone()
    }
    fn restore(&self) {
        self.0.log("whole field restore");
    }
}

struct TerminalPrompt(Rec, String);
impl UntypeUITerminalPrompt for TerminalPrompt {
    fn text(&self) -> String {
        self.1.clone()
    }
    fn current_prompt(&self) -> Option<String> {
        self.0.log("prompt now?");
        self.0.next("prompt.now")?.as_str().map(str::to_string)
    }
}

struct SentenceStand(Rec, SentenceSpan);
#[async_trait::async_trait]
impl UntypeUISentenceAnchor for SentenceStand {
    fn span(&self) -> SentenceSpan {
        self.1.clone()
    }
    fn value_length(&self) -> Option<i64> {
        self.0.log("sentence length?");
        self.0.next("sentence.lengths")?.as_i64()
    }
    async fn select_region(&self) -> SentenceAnchorSelection {
        self.0.log("sentence select");
        let how = self.0.string("sentence.select").unwrap_or_else(|| "accessibility".to_string());
        if how == "accessibility" || how == "keys" {
            SentenceAnchorSelection::Selected(leaked(&how))
        } else {
            SentenceAnchorSelection::Failed(leaked(&how))
        }
    }
}

fn reading(value: Option<Value>) -> TurnFieldReading {
    let text = |key: &str| value.as_ref()?.get(key)?.as_str().map(str::to_string);
    if let Some(text) = text("edited") {
        TurnFieldReading::Edited(text)
    } else if let Some(text) = text("not") {
        TurnFieldReading::NotFollowed(text)
    } else {
        TurnFieldReading::AsTyped
    }
}

struct TurnField(Rec, &'static str);
#[async_trait::async_trait]
impl UntypeUITurnField for TurnField {
    fn name(&self) -> &'static str {
        self.1
    }
    fn read(&self, typed: &str, user_touched: bool) -> TurnFieldReading {
        self.0.log(format!("field read {typed} {user_touched}"));
        reading(self.0.next("field.readings"))
    }
    async fn replace(&self, text: &str) -> TurnFieldReplacement {
        self.0.log(format!("field replace {text}"));
        let how = self.0.string("field.replace").unwrap_or_else(|| "accessibility".to_string());
        match how.as_str() {
            "typed" => TurnFieldReplacement::Typed,
            "accessibility" | "keys" => TurnFieldReplacement::Selected(leaked(&how)),
            _ => match how.strip_prefix("paste:") {
                Some(rest) => TurnFieldReplacement::Paste(rest.to_string()),
                None => TurnFieldReplacement::Failed(leaked(&how)),
            },
        }
    }
}

struct Typer {
    rec: Rec,
    pid: libc::pid_t,
    words: Mutex<LiveTranscriptText>,
    held: Mutex<bool>,
    observer: Mutex<Option<CaretContextObserver>>,
}

#[async_trait::async_trait]
impl UntypeUILiveTyper for Typer {
    fn set_on_caret_context(&self, observer: Option<CaretContextObserver>) {
        *lock(&self.observer) = observer;
        self.rec.log("typer caret observer");
    }
    fn leave_punctuation_to_user(&self, pause_period_seconds: Option<f64>) {
        self.rec.log(format!(
            "typer punctuation {}",
            opt(pause_period_seconds.map(swift_compat::double_description))
        ));
        let observer = lock(&self.observer).clone();
        if let Some(observer) = observer {
            observer("the field reports its cursor");
        }
    }
    fn user_keystroke(&self, keystroke: &UserKeystroke) {
        self.rec.log(match keystroke {
            UserKeystroke::Text(text) => format!("typer key text {text}"),
            UserKeystroke::Erase => "typer key erase".to_string(),
            UserKeystroke::EraseWord => "typer key erase word".to_string(),
            UserKeystroke::Move => "typer key move".to_string(),
        });
    }
    fn typed_text(&self) -> String {
        self.rec
            .string("typed")
            .unwrap_or_else(|| if *lock(&self.held) { String::new() } else { lock(&self.words).text() })
    }
    fn user_touched_field(&self) -> bool {
        self.rec.flag("touched", false)
    }
    fn is_target_frontmost(&self) -> bool {
        self.rec.front().is_some_and(|front| front.pid == self.pid)
    }
    fn reading_from_keys(&self) -> TurnFieldReading {
        self.rec.log("typer keys?");
        reading(self.rec.value("keys.reading"))
    }
    fn field_confirmed_as_typed(&self) {
        self.rec.log("typer confirmed");
    }
    fn hold(&self) {
        *lock(&self.held) = true;
        self.rec.log("typer hold");
    }
    fn resume(&self) {
        *lock(&self.held) = false;
        self.rec.log("typer resume");
    }
    fn partial(&self, text: &str) {
        lock(&self.words).update_partial(text);
        self.rec.log(format!("typer partial {text}"));
    }
    fn final_text(&self, text: &str) {
        lock(&self.words).commit_final(text);
        self.rec.log(format!("typer final {text}"));
    }
    async fn reconcile(&self, delivered: &str) -> LiveInputReconciliation {
        self.rec.log(format!("typer reconcile {delivered}"));
        *lock(&self.words) = LiveTranscriptText::new();
        let how = self.rec.string("reconcile").unwrap_or_else(|| "completed".to_string());
        match how.as_str() {
            "completed" => LiveInputReconciliation::Completed,
            "notLive" => LiveInputReconciliation::NotLive,
            _ => match how.strip_prefix("paste:") {
                Some(rest) => LiveInputReconciliation::Paste(rest.to_string()),
                None => LiveInputReconciliation::Untouched(how),
            },
        }
    }
    async fn flush(&self) {
        self.rec.log("typer flush");
    }
    fn discard(&self) {
        self.rec.log("typer discard");
    }
}

struct Keys {
    rec: Rec,
    fire: OnReturnEscapeKey,
    watcher: Mutex<Option<Arc<dyn Fn(UserKeystroke) + Send + Sync>>>,
    /// Not in Swift, so its changes are not in the log.
    shortcuts: Mutex<Vec<CaughtShortcut>>,
}

impl UntypeUIReturnEscapeKeys for Keys {
    fn set_ignored_shortcut_key(&self, key: Option<i64>) {
        self.rec.log(format!("keys ignore {}", opt(key)));
    }
    fn set_on_user_keystroke(&self, handler: Option<Arc<dyn Fn(UserKeystroke) + Send + Sync>>) {
        self.rec.log(format!("keys watch {}", handler.is_some()));
        *lock(&self.watcher) = handler;
    }
    fn set_shortcuts(&self, shortcuts: Vec<CaughtShortcut>) {
        *lock(&self.shortcuts) = shortcuts;
    }
    fn start(&self) -> bool {
        self.rec.log("keys start");
        self.rec.flag("keys.allowed", true)
    }
    fn stop(&self) {
        self.rec.log("keys stop");
    }
}

// MARK: Collaborators

#[derive(Default)]
struct OverlayState {
    phase: String,
    reminder: Option<String>,
    action: Option<UntypeUIAction>,
    rename: Option<UntypeUIAction>,
}

struct Overlay {
    rec: Rec,
    model: Arc<UntypeUIModel>,
    state: Mutex<OverlayState>,
}

impl Overlay {
    fn note(&self, line: String) {
        let around = self.model.read(|state| {
            format!(
                "[{} {} {}{}{}]",
                state.session_state,
                state.capture_state,
                if state.hotkey_pressed { "down" } else { "up" },
                if state.hotkey_hands_free { " hands-free" } else { "" },
                if state.is_running { " running" } else { "" }
            )
        });
        self.rec.log(format!("overlay {line} {around}"));
    }
    fn enter(&self, phase: &str) {
        *lock(&self.state) = OverlayState { phase: phase.to_string(), ..Default::default() };
    }
}

impl UntypeUIOverlay for Overlay {
    fn show(&self, phase: &str) {
        self.enter(phase);
        self.note(format!("show {phase}"));
    }
    fn apply_always_visible(&self) {
        self.note("always visible".into());
    }
    fn refresh_operators(&self) {
        self.note("operators".into());
    }
    fn set_hands_free_hint(&self, hint: Option<&str>) {
        self.note(format!("hint {}", opt(hint)));
    }
    fn set_meeting(&self, start: Option<Timestamp>) {
        self.note(format!("meeting {}", opt(start.map(|start| start.as_second() - BASE))));
    }
    fn refresh_theme(&self) {
        self.note("theme".into());
    }
    fn show_notice(&self, notice: UntypeUINotice) {
        self.enter("notice");
        self.note(format!(
            "notice {} | {} | {} | {} {} {}",
            notice.text,
            opt(notice.detail),
            swift_compat::double_description(notice.seconds),
            notice.action.is_some(),
            notice.rename_action.is_some(),
            notice.rename_label
        ));
        let mut state = lock(&self.state);
        state.action = notice.action;
        state.rename = notice.rename_action;
    }
    fn show_reminder(&self, id: &str, caption: &str, title: &str, detail: &str) {
        self.enter("reminder");
        lock(&self.state).reminder = Some(id.to_string());
        self.note(format!("reminder {id} | {caption} | {title} | {detail}"));
    }
    fn update_reminder_caption(&self, caption: &str) {
        self.note(format!("caption {caption}"));
    }
    fn show_naming(&self) {
        self.enter("naming");
        self.note("naming".into());
    }
    fn set_naming_heard(&self, text: &str) {
        self.note(format!("naming heard {text}"));
    }
    fn show_naming_working(&self, heard: &str) {
        lock(&self.state).phase = "naming".to_string();
        self.note(format!("naming working {heard}"));
    }
    fn hide_after_delay(&self) {
        self.note("hide after delay".into());
    }
    fn hide_now(&self) {
        self.enter("idle");
        self.note("hide now".into());
    }
    fn reset_position(&self) {
        self.note("reset position".into());
        self.model.set_overlay_position(None);
    }
    fn reminder_meeting_id(&self) -> Option<String> {
        lock(&self.state).reminder.clone()
    }
    fn overlay_phase(&self) -> String {
        lock(&self.state).phase.clone()
    }
}

struct HotkeyMonitor(Rec);
impl UntypeUIHotkeyMonitor for HotkeyMonitor {
    fn configure(&self, settings: &UntypeUISettings) {
        self.0.log(format!(
            "hotkey monitor configure {} {} {} {}",
            settings.hotkey_enabled, settings.hotkey, settings.selection_hotkey_enabled, settings.selection_hotkey
        ));
    }
}

struct Panel {
    rec: Rec,
    shown: Mutex<Option<PushToActPresentation>>,
    used: Mutex<bool>,
}

impl UntypeUIPushToActPanel for Panel {
    fn is_visible(&self) -> bool {
        lock(&self.shown).is_some()
    }
    fn cancel(&self) {
        let shown = lock(&self.shown).take();
        if let Some(shown) = shown {
            (shown.on_cancel)();
        }
    }
    fn show(&self, shown: PushToActPresentation) {
        let choice = &shown.choice;
        self.rec.log(format!(
            "panel {} {} {} {} {} {} {} {} | {} | {} | {} | {} | {}",
            choice.refine,
            choice.translate,
            choice.ask,
            choice.followup,
            choice.clipboard,
            choice.screenshot,
            choice.model().as_str(),
            choice.translation_policy.as_str(),
            shown.selected_text,
            opt(shown.whole_field_name),
            shown.primary_model,
            opt(shown.alternative_model.as_deref()),
            opt(shown.alternative2_model.as_deref()),
        ));
        *lock(&self.used) = true;
        *lock(&self.shown) = Some(shown);
    }
}

impl Panel {
    fn run(&self, keys: &[String], model: Option<&str>) {
        let Some(mut shown) = lock(&self.shown).clone() else {
            self.rec.log("no panel");
            return;
        };
        for key in keys {
            shown.choice.toggle(key);
        }
        if let Some(model) = model.and_then(PushToActModel::from_raw) {
            shown.choice.select(model);
        }
        if !shown.choice.can_run() && !self.rec.flag("panel.force", false) {
            self.rec.log("beep");
            *lock(&self.shown) = Some(shown);
            return;
        }
        *lock(&self.shown) = None;
        let choice: PushToActChoice = shown.choice;
        (shown.on_run)(choice);
    }
}

// MARK: Meetings

#[derive(Default)]
struct RecorderState {
    is_recording: bool,
    start_date: Option<Timestamp>,
    folder: Option<PathBuf>,
    handlers: Option<UntypeUIMeetingHandlers>,
}

struct Recorder {
    rec: Rec,
    state: Mutex<RecorderState>,
}

impl Recorder {
    fn handlers(&self) -> Option<UntypeUIMeetingHandlers> {
        lock(&self.state).handlers.clone()
    }
    fn finish(&self, reason: MeetingStopReason) {
        let folder = {
            let mut state = lock(&self.state);
            state.is_recording = false;
            state.start_date = None;
            state.folder.clone()
        };
        let folder = folder.filter(|_| self.rec.flag("meeting.saved", true));
        if let Some(handlers) = self.handlers() {
            (handlers.on_finished)(reason, folder);
        }
    }
}

fn options_text(options: &MeetingRecordingOptions) -> String {
    format!(
        "{} {} {} {} {} {} {}/{} {}/{} echo {} sample {} room {}",
        options.api_key,
        options.model,
        options.endpoint,
        options.folder_root.display(),
        options.silence_minutes,
        options.language.as_str(),
        options.llm.provider.as_str(),
        options.llm.model,
        options.audio.sources.as_str(),
        options.audio.layout.as_str(),
        options.echo_cancellation,
        options.voice_sample.as_ref().map_or(-1, |sample| sample.pcm.len() as i64),
        options.room_speakers
    )
}

impl UntypeUIMeetingRecorder for Recorder {
    fn is_recording(&self) -> bool {
        lock(&self.state).is_recording
    }
    fn start_date(&self) -> Option<Timestamp> {
        lock(&self.state).start_date
    }
    fn folder(&self) -> Option<PathBuf> {
        lock(&self.state).folder.clone()
    }
    fn mic_waveform(&self) -> Arc<UntypeWaveformBuffer> {
        Arc::default()
    }
    fn call_waveform(&self) -> Arc<UntypeWaveformBuffer> {
        Arc::default()
    }
    fn set_handlers(&self, handlers: UntypeUIMeetingHandlers) {
        lock(&self.state).handlers = Some(handlers);
    }
    fn start(self: Arc<Self>, options: MeetingRecordingOptions) -> BoxFuture<'static, anyhow::Result<()>> {
        async move {
            self.rec.log(format!("recorder start {}", options_text(&options)));
            failed(&self.rec.gate("recorder.start").await)?;
            let folder = self.rec.string("meeting.folder").unwrap_or_else(|| "2026-03-10 11.00".to_string());
            let mut state = lock(&self.state);
            state.is_recording = true;
            state.start_date = Some(self.rec.timestamp());
            state.folder = Some(Path::new(&*self.rec.home).join("meetings").join(folder));
            Ok(())
        }
        .boxed()
    }
    fn stop(self: Arc<Self>, reason: MeetingStopReason) -> BoxFuture<'static, ()> {
        async move {
            self.rec.log("recorder stop");
            self.rec.gate("recorder.stop").await;
            self.finish(reason);
        }
        .boxed()
    }
    fn attach(self: Arc<Self>, content: MeetingClipboardContent) -> BoxFuture<'static, Option<MeetingAttachmentResult>> {
        async move {
            self.rec.log(format!("recorder attach {} {:?}", opt(content.text), content.files));
            let value = self.rec.gate("attach").await?;
            let added = strings(&value, "added")
                .iter()
                .enumerate()
                .map(|(index, kind)| MeetingAttachment {
                    id: index as i64 + 1,
                    clip: 1,
                    offset_ms: 61_000,
                    time: "00:01:01".to_string(),
                    attached_at: self.rec.timestamp(),
                    kind: MeetingAttachmentKind::from_raw(kind).unwrap(),
                    file: format!("attachments/{}", index + 1),
                    bytes: Some(100 * (index as i64 + 1)),
                    original_name: None,
                    characters: (kind == "text").then_some(12),
                    width: (kind == "image").then_some(10),
                    height: (kind == "image").then_some(20),
                })
                .collect();
            Some(MeetingAttachmentResult { added, failures: strings(&value, "failures") })
        }
        .boxed()
    }
    fn cut_at_last_sentence_end(&self) -> i64 {
        self.rec.log("recorder cut");
        self.rec.value("cut").and_then(|cut| cut.as_i64()).unwrap_or(0)
    }
    fn remove(&self, segment: &MeetingSegment) -> bool {
        self.rec.log(format!("recorder remove {}", segment.text));
        self.rec.flag("removes", true)
    }
    fn remove_attachment(self: Arc<Self>, id: i64) -> BoxFuture<'static, anyhow::Result<bool>> {
        async move {
            self.rec.log(format!("recorder remove attachment {id}"));
            let value = self.rec.gate("attachment.remove").await;
            failed(&value)?;
            Ok(value.and_then(|value| value.as_bool()).unwrap_or(true))
        }
        .boxed()
    }
    fn set_microphone_muted(&self, muted: bool) {
        self.rec.log(format!("recorder muted {muted}"));
    }
    fn is_paused(&self, _side: MeetingSide) -> bool {
        false
    }
    fn set_paused(&self, paused: bool, side: MeetingSide) -> bool {
        self.rec.log(format!("recorder paused {paused} {}", side.as_str()));
        self.is_recording() && paused
    }
}

type NamerHandlers = (Arc<dyn Fn(Option<String>) + Send + Sync>, Arc<dyn Fn(String) + Send + Sync>);

struct Namer {
    rec: Rec,
    listening: Mutex<bool>,
    handlers: Mutex<Option<NamerHandlers>>,
}

impl UntypeUIMeetingNamer for Namer {
    fn is_listening(&self) -> bool {
        *lock(&self.listening)
    }
    fn waveform(&self) -> Arc<UntypeWaveformBuffer> {
        Arc::default()
    }
    fn set_handlers(
        &self,
        on_done: Arc<dyn Fn(Option<String>) + Send + Sync>,
        on_heard: Arc<dyn Fn(String) + Send + Sync>,
    ) {
        *lock(&self.handlers) = Some((on_done, on_heard));
    }
    fn start(self: Arc<Self>, options: MeetingRecordingOptions) -> BoxFuture<'static, anyhow::Result<()>> {
        async move {
            self.rec.log(format!("namer start {}", options.model));
            failed(&self.rec.gate("namer.start").await)?;
            *lock(&self.listening) = true;
            Ok(())
        }
        .boxed()
    }
    fn finish(self: Arc<Self>) -> BoxFuture<'static, ()> {
        async move { self.rec.log("namer finish") }.boxed()
    }
    fn cancel(self: Arc<Self>) -> BoxFuture<'static, ()> {
        async move { self.rec.log("namer cancel") }.boxed()
    }
}

// MARK: Sessions

struct Runtime {
    rec: Rec,
    id: usize,
    failure: Mutex<Option<Arc<anyhow::Error>>>,
}

#[async_trait::async_trait]
impl UntypeRuntimeSession for Runtime {
    async fn start(&self) -> Result<(), Arc<anyhow::Error>> {
        self.rec.log(format!("rt{} start", self.id));
        if let Some(error) = error(&self.rec.gate("start").await) {
            let error = Arc::new(error);
            *lock(&self.failure) = Some(error.clone());
            return Err(error);
        }
        Ok(())
    }
    async fn submit_pending(&self) -> anyhow::Result<()> {
        Ok(())
    }
    async fn stop(&self, reason: &str, submit_pending: bool) {
        self.rec.log(format!("rt{} stop {reason} {submit_pending}", self.id));
        if let Some(error) = error(&self.rec.gate("stop").await) {
            *lock(&self.failure) = Some(Arc::new(error));
        }
    }
    fn recorded_failure(&self) -> Option<Arc<anyhow::Error>> {
        lock(&self.failure).clone()
    }
    async fn toggle_operator(&self, key: OperatorKey) -> anyhow::Result<()> {
        self.rec.log(format!("rt{} toggle {}", self.id, key.as_str()));
        if self.rec.flag("toggle.fails", false) {
            return Err(UntypeError::soniox_network("the operator could not change").into());
        }
        Ok(())
    }
}

#[derive(Clone)]
struct Made {
    runtime: Arc<Runtime>,
    options: UIRuntimeOptions,
}

fn operators_text(operators: &OperatorState) -> String {
    [
        ("refine", operators.refine),
        ("translate", operators.translate),
        ("clipboard", operators.clipboard),
        ("input", operators.input),
        ("ask", operators.ask),
        ("followup", operators.followup),
        ("selection", operators.selection),
        ("alternative", operators.alternative),
        ("screenshot", operators.screenshot),
        ("windowText", operators.window_text),
    ]
    .into_iter()
    .filter_map(|(name, on)| on.then_some(name))
    .collect::<Vec<_>>()
    .join("+")
}

fn config_text(config: &ResolvedConfig) -> String {
    format!(
        "{} {} {} {} {} {} {}/{} alt {} alt2 {} {} {}",
        config.stt_provider.as_str(),
        config.model,
        config.api_key,
        config.languages.join(","),
        config.sample_rate,
        config.quick_close,
        config.llm.provider.as_str(),
        config.llm.model,
        opt(config.alternative_llm.as_ref().map(|llm| &llm.model)),
        opt(config.alternative_llm2.as_ref().map(|llm| &llm.model)),
        operators_text(&config.protocol_config.initial_operators),
        config.protocol_config.translation_policy.as_str()
    )
}

fn failure(cause: &str) -> LLMOperatorFailure {
    let slot = if cause == "notConfigured2" { LLMSlot::Alternative } else { LLMSlot::Primary };
    let llm = LLMIdentity::new(slot, LLMProvider::Anthropic, "claude-x");
    let steps =
        if cause == "key" { LLMOperatorSteps::REFINE.union(LLMOperatorSteps::TRANSLATE) } else { LLMOperatorSteps::REFINE };
    LLMOperatorFailure::new(
        steps,
        (cause != "none").then_some(llm),
        match cause {
            "key" => LLMFailureCause::KeyRejected { status: Some(401) },
            "model" => LLMFailureCause::ModelNotFound,
            "timeout" => LLMFailureCause::Timeout,
            "notConfigured" | "notConfigured2" => LLMFailureCause::NotConfigured,
            _ => LLMFailureCause::Unknown,
        },
        "the detail",
    )
}

struct TitleModel(Rec);
#[async_trait::async_trait]
impl TextRefining for TitleModel {
    async fn refine(&self, text: &str) -> anyhow::Result<String> {
        self.0.log(format!("model asked {text}"));
        let value = self.0.gate("translator").await;
        failed(&value)?;
        Ok(value.and_then(|value| value.as_str().map(str::to_string)).unwrap_or_default())
    }
    fn dispose(&self) {
        self.0.log("model disposed");
    }
}
impl LLMTextRefining for TitleModel {}

// MARK: The system

impl UntypeUISystem for Rec {
    fn now(&self) -> Timestamp {
        self.timestamp()
    }
    fn uptime(&self) -> f64 {
        1000.0 + lock(&self.world).time
    }
    fn sleep(&self, seconds: f64) -> BoxFuture<'static, ()> {
        let (sender, receiver) = oneshot::channel();
        let mut world = lock(&self.world);
        world.sequence += 1;
        world.epoch += 1;
        let (due, sequence) = (world.time + seconds, world.sequence);
        world.sleepers.push((due, sequence, sender));
        async move {
            let _ = receiver.await;
        }
        .boxed()
    }
    fn frontmost_application(&self) -> Option<Arc<dyn UntypeUIRunningApplication>> {
        self.front().map(handle)
    }
    fn own_process_identifier(&self) -> libc::pid_t {
        1
    }
    fn observe_activated_applications(&self, handler: Arc<dyn Fn(Arc<dyn UntypeUIRunningApplication>) + Send + Sync>) {
        lock(&self.world).activated = Some(handler);
    }
    fn open(&self, path: &Path) {
        self.log(format!("open {}", path.display()));
    }
    fn reveal(&self, path: &Path) {
        self.log(format!("reveal {}", path.display()));
    }
    fn read_accessibility(&self) -> AccessibilityResult {
        let answer = self.string("ax").unwrap_or_else(|| "unsupported".to_string());
        self.log("ax read");
        match answer.as_str() {
            "unsupported" => AccessibilityResult::Unsupported,
            "nothing" => AccessibilityResult::NothingSelected,
            selected => AccessibilityResult::Selected(selected["selected:".len()..].to_string()),
        }
    }
    fn read_by_copying(&self) -> BoxFuture<'static, Option<String>> {
        self.log("copy");
        let copied = self.gate("copy");
        async move { copied.await?.as_str().map(str::to_string) }.boxed()
    }
    fn collapse_selection_to_end(&self) {
        self.log("collapse");
    }
    fn capture_selection_anchor(&self, expected_text: &str) -> Option<Arc<dyn UntypeUISelectionAnchor>> {
        self.log(format!("anchor? {expected_text}"));
        self.flag("anchor", false).then(|| Arc::new(SelectionAnchorStand(self.clone())) as _)
    }
    fn select_whole_focused_field(&self) -> Option<Arc<dyn UntypeUIWholeField>> {
        self.log("whole field?");
        self.string("whole").map(|text| Arc::new(WholeField(self.clone(), text)) as _)
    }
    fn read_terminal_prompt(&self) -> Option<Arc<dyn UntypeUITerminalPrompt>> {
        self.log("prompt?");
        self.string("prompt").map(|text| Arc::new(TerminalPrompt(self.clone(), text)) as _)
    }
    fn press_backspace(&self, times: usize) -> BoxFuture<'static, ()> {
        self.log(format!("backspace x{times}"));
        async {}.boxed()
    }
    fn capture_sentence(&self, app: &dyn UntypeUIRunningApplication) -> Result<Arc<dyn UntypeUISentenceAnchor>, String> {
        self.log(format!("sentence? {}", app.process_identifier()));
        let sentence = self.value("sentence").ok_or("the cursor is not inside a sentence")?;
        let span = SentenceSpan::new(
            sentence["location"].as_i64().unwrap_or(0),
            sentence["before"].as_str().unwrap(),
            sentence["after"].as_str().unwrap(),
        );
        Ok(Arc::new(SentenceStand(self.clone(), span)))
    }
    fn capture_turn_field(&self, app: &dyn UntypeUIRunningApplication) -> Option<Arc<dyn UntypeUITurnField>> {
        self.log(format!("field? {}", app.process_identifier()));
        self.string("field").map(|name| Arc::new(TurnField(self.clone(), leaked(&name))) as _)
    }
    fn make_live_typer(&self, target_pid: libc::pid_t) -> Arc<dyn UntypeUILiveTyper> {
        self.log(format!("typer for {target_pid}"));
        Arc::new(Typer {
            rec: self.clone(),
            pid: target_pid,
            words: Mutex::new(LiveTranscriptText::new()),
            held: Mutex::new(false),
            observer: Mutex::new(None),
        })
    }
    fn post_return(&self) {
        self.log("post return");
    }
    fn make_hands_free_keys(&self, on_key: OnReturnEscapeKey) -> Arc<dyn UntypeUIReturnEscapeKeys> {
        self.log("keys made");
        let keys = Arc::new(Keys { rec: self.clone(), fire: on_key, watcher: Mutex::new(None), shortcuts: Mutex::default() });
        lock(&self.world).keys = Some(keys.clone());
        keys
    }
    fn capture_window_text(&self, pid: libc::pid_t, app_name: &str) -> anyhow::Result<WindowText> {
        self.log(format!("window text {pid} {app_name}"));
        let text = self.string("windowText").unwrap_or_else(|| "words of the window".to_string());
        if let Some(message) = text.strip_prefix("fail:") {
            anyhow::bail!("{message}");
        }
        Ok(WindowText::new(text, app_name).with_truncated(self.flag("windowText.cut", false)))
    }
    fn capture_window_screenshot(&self, pid: libc::pid_t, app_name: String) -> BoxFuture<'static, anyhow::Result<WindowScreenshot>> {
        let rec = self.clone();
        async move {
            rec.log(format!("screenshot {pid} {app_name}"));
            failed(&rec.gate("screenshot").await)?;
            Ok(WindowScreenshot::new(LLMImageAttachment::new(vec![0; 5000], "image/png", 800, 600), app_name))
        }
        .boxed()
    }
    fn copy_screenshot_to_clipboard(&self, _screenshot: &WindowScreenshot) -> anyhow::Result<()> {
        self.log("screenshot to clipboard");
        anyhow::ensure!(self.flag("clipboard", true), "Could not write the screenshot to the clipboard.");
        Ok(())
    }
    fn write_to_clipboard(&self, text: &str) -> anyhow::Result<()> {
        self.log(format!("clipboard write {} {}", swift_compat::count(text), swift_compat::prefix(text, 60)));
        anyhow::ensure!(self.flag("clipboard", true), "Could not write text to the macOS pasteboard.");
        Ok(())
    }
    fn read_clipboard(&self) -> MeetingClipboardContent {
        self.log("clipboard read");
        MeetingClipboardContent { text: self.string("clipboard.text"), ..Default::default() }
    }
    fn output_volume(&self) -> Option<f32> {
        let volume = self.value("volume").and_then(|volume| volume.as_f64());
        self.log("volume?");
        volume.map(|volume| volume as f32)
    }
    fn set_output_volume(&self, volume: f32) -> bool {
        self.log(format!("volume set {}", (volume * 100.0).round() as i64));
        if !self.flag("volume.settable", true) {
            return false;
        }
        lock(&self.world).cfg.insert("volume".to_string(), json!(f64::from(volume)));
        true
    }
    fn notify(&self, title: &str, body: &str, identifier: &str) {
        self.log(format!("notify {identifier}: {title} / {body}"));
    }
    fn make_for_ui(
        &self,
        config: &ResolvedConfig,
        options: UIRuntimeOptions,
    ) -> anyhow::Result<Arc<dyn UntypeRuntimeSession>> {
        let id = lock(&self.world).made.len() + 1;
        let voice = match &options.voice_filter {
            None => "nil".to_string(),
            Some(SonioxVoiceFilterMode::Learn) => "learn".to_string(),
            Some(SonioxVoiceFilterMode::Filter { sample }) => format!("filter {}", sample.pcm.len()),
            Some(SonioxVoiceFilterMode::Judge { .. }) => "judge".to_string(),
        };
        self.log(format!(
            "make rt{id} {} gate {} voice {voice} words {}",
            config_text(config),
            opt(options.audio_gate.as_ref().map(|gate| gate.is_open())),
            options.dictionary.terms().join(",")
        ));
        failed(&self.value("make"))?;
        if let Some(make) = lock(&self.world).make.clone() {
            return Ok(make(options));
        }
        let runtime = Arc::new(Runtime { rec: self.clone(), id, failure: Mutex::new(None) });
        lock(&self.world).made.push(Made { runtime: runtime.clone(), options });
        Ok(runtime)
    }
    fn run_selection_hotkey(
        &self,
        config: ResolvedConfig,
        run: SelectionHotkeyRun,
    ) -> BoxFuture<'static, anyhow::Result<Option<ProtocolSubmissionSummary>>> {
        let rec = self.clone();
        async move {
            rec.log(format!(
                "selection run {} | {} {} {} | {} | {} | {}",
                config_text(&config),
                operators_text(&run.operators),
                opt(run.translation_policy.map(|policy| policy.as_str())),
                run.second_alternative,
                run.selected_text,
                opt(run.screenshot.as_ref().map(|screenshot| &screenshot.app_name)),
                run.selection_replacer.is_some()
            ));
            let value = rec.gate("selection.run").await;
            failed(&value)?;
            let value = value.unwrap_or(Value::Null);
            let text = |key: &str| value.get(key).and_then(Value::as_str);
            if let Some(line) = text("protocol") {
                run.protocol_output.write(&format!("{line}\n"));
            }
            if let Some(line) = text("diagnostic") {
                (run.diagnostics)(&format!("{line}\n"), value["warning"].as_bool().unwrap_or(false));
            }
            if let Some(cause) = text("llm") {
                (run.llm_failure)(failure(cause));
            }
            if let Some(text) = text("text") {
                let replaced = match &run.selection_replacer {
                    Some(replacer) => replacer(text.to_string()).await,
                    None => None,
                };
                if let Some(result) = replaced {
                    rec.log(format!(
                        "selection replaced {} {} {} {}",
                        result.ok,
                        opt(result.method),
                        opt(result.code),
                        opt(result.message)
                    ));
                } else {
                    (run.focused_input_preparation)().await;
                    rec.log(format!("selection delivered {text}"));
                }
            }
            Ok(None)
        }
        .boxed()
    }
    fn fetch_soniox_balance(&self, api_key: String) -> BoxFuture<'static, Result<SonioxBalance, UntypeError>> {
        let rec = self.clone();
        async move {
            rec.log(format!("balance {api_key}"));
            let value = rec.gate("balance").await;
            if let Some(error) = error(&value) {
                return Err(error.downcast().unwrap());
            }
            let left = value.and_then(|value| value.as_f64()).unwrap_or(0.0);
            Ok(SonioxBalance::new(left, left <= 0.0))
        }
        .boxed()
    }
    fn check_language_model(&self, settings: UntypeUISettings, slot: LLMSlot) -> BoxFuture<'static, LLMConnectionCheckOutcome> {
        let rec = self.clone();
        async move {
            rec.log(format!("check {} {}", slot.as_str(), settings.llm_model));
            let value = rec.gate("check").await;
            let identity = LLMIdentity::new(slot, LLMProvider::Anthropic, settings.llm_model);
            match value.as_ref().and_then(Value::as_str).unwrap_or("works") {
                "works" => LLMConnectionCheckOutcome::Works { identity, milliseconds: 1234 },
                "failed" => LLMConnectionCheckOutcome::Failed {
                    identity,
                    cause: LLMFailureCause::KeyRejected { status: Some(401) },
                    detail: "HTTP 401 no".to_string(),
                },
                "notSetUp" => LLMConnectionCheckOutcome::NotSetUp {
                    provider: "anthropic".to_string(),
                    reason: "no key".to_string(),
                },
                _ => LLMConnectionCheckOutcome::NotConfigured,
            }
        }
        .boxed()
    }
    fn make_translator(&self, config: &LLMConfig, system_prompt: &str) -> Result<Option<Arc<dyn LLMTextRefining>>, UntypeError> {
        self.log(format!("translator {} {}", config.model, swift_compat::count(system_prompt)));
        Ok(self.flag("translator", true).then(|| Arc::new(TitleModel(self.clone())) as _))
    }
    fn make_meeting_recorder(&self, _hop: MainHop) -> Arc<dyn UntypeUIMeetingRecorder> {
        let recorder = Arc::new(Recorder { rec: self.clone(), state: Mutex::default() });
        lock(&self.world).recorder = Some(recorder.clone());
        recorder
    }
    fn make_meeting_namer(&self, _hop: MainHop) -> Arc<dyn UntypeUIMeetingNamer> {
        let namer = Arc::new(Namer { rec: self.clone(), listening: Mutex::new(false), handlers: Mutex::new(None) });
        lock(&self.world).namer = Some(namer.clone());
        namer
    }
    fn meeting_title(&self, spoken: String, llm: LLMConfig) -> BoxFuture<'static, String> {
        let rec = self.clone();
        async move {
            rec.log(format!("title of {spoken} {}", llm.model));
            rec.gate("title").await.and_then(|title| title.as_str().map(str::to_string)).unwrap_or_default()
        }
        .boxed()
    }
    fn calendar_meetings(
        &self,
        command: CalendarCommand,
        day: Timestamp,
    ) -> BoxFuture<'static, Result<(String, Vec<CalendarMeeting>), UntypeError>> {
        let rec = self.clone();
        async move {
            rec.log(format!("calendar {}", command.command_line(day, day)));
            let value = rec.gate("calendar").await;
            if let Some(error) = error(&value) {
                return Err(error.downcast().unwrap());
            }
            let meetings = value.as_ref().and_then(|value| value["meetings"].as_array()).cloned().unwrap_or_default();
            let meetings = meetings
                .iter()
                .map(|meeting| CalendarMeeting {
                    id: meeting["id"].as_str().unwrap().to_string(),
                    subject: meeting["subject"].as_str().unwrap().to_string(),
                    start: at(meeting["start"].as_f64().unwrap()),
                    end: at(meeting["end"].as_f64().unwrap()),
                    online: meeting["online"].as_bool().unwrap_or(true),
                    organizer_name: "Maria Papadaki".to_string(),
                    organizer_address: "maria@bank.gr".to_string(),
                    attendees: vec![CalendarAttendee::new("Nikos Ioannou", "nikos@bank.gr", true, "accepted")],
                    my_response: Some(meeting["response"].as_str().unwrap_or("accepted").to_string()),
                })
                .collect();
            Ok(("me@bank.gr".to_string(), meetings))
        }
        .boxed()
    }
    fn create_apple_note(&self, html: String) -> BoxFuture<'static, anyhow::Result<()>> {
        let rec = self.clone();
        async move {
            rec.log(format!("note {html}"));
            failed(&rec.gate("note").await)
        }
        .boxed()
    }
    fn watch_prompts(
        &self,
        _store: PromptFileStore,
        on_change: Arc<dyn Fn(Vec<String>) + Send + Sync>,
    ) -> Box<dyn Send + Sync> {
        lock(&self.world).prompts = Some(on_change);
        Box::new(())
    }
    fn run_save_panel(&self, title: &str, file_name: &str) -> Option<PathBuf> {
        self.log(format!("save panel {title} {file_name}"));
        self.string("save").map(|name| Path::new(&*self.home).join(name))
    }
}

// MARK: Settings

fn strings(object: &Value, key: &str) -> Vec<String> {
    object
        .get(key)
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(|item| item.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

fn patch(rec: &Rec, object: &Value) -> UntypeUISettingsPatch {
    let text = |key: &str| object.get(key).and_then(Value::as_str).map(str::to_string);
    let flag = |key: &str| object.get(key).and_then(Value::as_bool);
    let list = |key: &str| object.get(key).map(|_| strings(object, key));
    UntypeUISettingsPatch {
        provider: text("provider"),
        model: text("model"),
        languages: list("languages"),
        sample_rate: object.get("sampleRate").and_then(Value::as_i64),
        quick_close: flag("quickClose"),
        refine: flag("refine"),
        translate: flag("translate"),
        clipboard: flag("clipboard"),
        focused_input: flag("focusedInput"),
        ask: flag("ask"),
        followup: flag("followup"),
        selection: flag("selection"),
        alternative: flag("alternative"),
        screenshot: flag("screenshot"),
        window_text: flag("windowText"),
        selection_role: text("selectionRole"),
        per_turn_operators: list("perTurnOperators"),
        translation_policy: text("translationPolicy"),
        llm_enabled: flag("llmEnabled"),
        llm_provider: text("llmProvider"),
        llm_model: text("llmModel"),
        alt_llm_provider: text("altLlmProvider"),
        alt_llm_model: text("altLlmModel"),
        alt2_llm_provider: text("alt2LlmProvider"),
        alt2_llm_model: text("alt2LlmModel"),
        hotkey_enabled: flag("hotkeyEnabled"),
        hotkey: text("hotkey"),
        selection_hotkey_enabled: flag("selectionHotkeyEnabled"),
        overlay_always_visible: flag("overlayAlwaysVisible"),
        experimental_operators: flag("experimentalOperators"),
        appearance: text("appearance"),
        compact_window: flag("compactWindow"),
        selected_monitor_tab: text("selectedMonitorTab"),
        window_width: object.get("windowWidth").and_then(Value::as_f64),
        hands_free: object
            .get("handsFree")
            .map(|value| HandsFreePreferences::new(value["user"].as_bool(), value["pause"].as_bool())),
        voice_filter: flag("voiceFilter").map(|on| VoiceFilterPreferences::new(Some(on))),
        balance_alert: object
            .get("balance")
            .and_then(Value::as_f64)
            .map(|threshold| BalanceAlertPreferences::new(Some(threshold))),
        meeting: object.get("meeting").map(|value| meeting_preferences(rec, value, MeetingPreferences::default())),
        ..Default::default()
    }
}

fn meeting_preferences(rec: &Rec, object: &Value, from: MeetingPreferences) -> MeetingPreferences {
    let text = |key: &str| object.get(key).and_then(Value::as_str).map(str::to_string);
    let flag = |key: &str| object.get(key).and_then(Value::as_bool);
    let mut meeting = from;
    meeting.folder = Some(format!("{}/meetings", rec.home));
    meeting.calendar_command = text("calendar").or(meeting.calendar_command);
    meeting.mute_while_dictating = flag("mute").or(meeting.mute_while_dictating);
    meeting.only_my_voice = flag("onlyMe").or(meeting.only_my_voice);
    meeting.apple_notes = flag("notes").or(meeting.apple_notes);
    meeting.language = text("language").unwrap_or(meeting.language);
    meeting.silence_minutes = object.get("silence").and_then(Value::as_i64).unwrap_or(meeting.silence_minutes);
    meeting
}

// MARK: Playing a case

/// What one step did: the log lines and the published values that changed.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct StepRecord {
    pub log: Vec<String>,
    pub state: BTreeMap<String, String>,
}

pub struct Player {
    rec: Rec,
    runtime: tokio::runtime::Runtime,
    model: Arc<UntypeUIModel>,
    overlay: Arc<Overlay>,
    panel: Arc<Panel>,
    _events: ObserverToken,
    state: BTreeMap<String, String>,
}

/// Empties `home` and writes the files of the case. The process must have
/// `home` as its `CFFIXED_USER_HOME` and working folder.
fn prepare_home(rec: &Rec, case: &Value) {
    let home = Path::new(&*rec.home);
    let empty = || -> std::io::Result<()> {
        for entry in std::fs::read_dir(home)? {
            let path = entry?.path();
            if path.is_dir() { std::fs::remove_dir_all(path)? } else { std::fs::remove_file(path)? }
        }
        Ok(())
    };
    // The previous case's log may still be on its way to the disk.
    let deadline = Instant::now() + Duration::from_secs(5);
    while let Err(error) = empty() {
        assert!(Instant::now() < deadline, "{error}");
        std::thread::sleep(Duration::from_millis(2));
    }
    let folder = home.join(".tool-agents/untype");
    swift_compat::create_directory(&folder, true, Some(0o700)).unwrap();
    let env = case.get("env").and_then(Value::as_str).unwrap_or("SONIOX_API_KEY=sk-soniox\nANTHROPIC_API_KEY=sk-ant\n");
    std::fs::write(folder.join(".env"), env).unwrap();
    for (path, text) in case.get("files").and_then(Value::as_object).into_iter().flatten() {
        write_file(rec, path, text.as_str().unwrap());
    }
    if let Some(rate) = case.get("voice").and_then(Value::as_i64) {
        VoiceSampleStore::save(&VoiceSample::new(vec![0; rate as usize * 6], rate)).unwrap();
    }
    if case.get("raw") != Some(&Value::Bool(true)) {
        let mut settings =
            json!({"llmProvider": "anthropic", "llmModel": "claude-x", "hotkeyEnabled": true, "focusedInput": true});
        for (key, value) in case.get("settings").and_then(Value::as_object).into_iter().flatten() {
            settings[key] = value.clone();
        }
        let settings = UntypeUISettings::default().merged(&patch(rec, &settings)).unwrap();
        UntypeUISettingsStore::save(&settings).unwrap();
    }
}

/// The overlay stands for a window that holds the model, which holds it.
/// Let go of each other, the model ends, and with it the thread that writes
/// `events.log` in the home folder the next case empties.
impl Drop for Player {
    fn drop(&mut self) {
        self.model.set_overlay(None);
        self.model.set_push_to_act_panel(None);
        let world = std::mem::take(&mut *lock(&self.rec.world));
        drop(world);
    }
}

fn write_file(rec: &Rec, path: &str, text: &str) {
    let path = Path::new(&*rec.home).join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

impl Player {
    /// The model under test, for tests that give it other collaborators.
    #[allow(dead_code)]
    pub fn model(&self) -> &Arc<UntypeUIModel> {
        &self.model
    }

    pub fn new(home: &str, case: &Value) -> Self {
        let rec = Rec { world: Arc::default(), home: home.into() };
        prepare_home(&rec, case);
        {
            let mut world = lock(&rec.world);
            world.cfg.insert("auto.start".to_string(), Value::Null);
            world.cfg.insert("auto.stop".to_string(), Value::Null);
            let set = case.get("cfg").and_then(Value::as_object).cloned().unwrap_or_default();
            for gate in strings(&Value::Object(set.clone()), "gated") {
                world.cfg.remove(&format!("auto.{gate}"));
            }
            world.cfg.extend(set);
            let app = |pid, name, bundle| {
                Arc::new(App { rec: rec.clone(), pid, name, bundle, terminated: Mutex::new(false) })
            };
            world.apps = HashMap::from([
                ("Notes", app(100, Some("Notes"), Some("com.apple.Notes"))),
                ("Mail", app(200, Some("Mail"), Some("com.apple.mail"))),
                ("UTM", app(300, Some("UTM"), Some("com.utmapp.UTM"))),
                ("untype", app(1, Some("untype"), Some("com.local.untype"))),
                ("nameless", app(400, None, None)),
            ]);
            let front = case.get("front").and_then(Value::as_str).unwrap_or("Notes");
            world.front = Some(world.apps[front].clone());
        }
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let queue = rec.clone();
        let hop: MainHop = Arc::new(move |block| queue.hop(block));
        let model = on_main(|| UntypeUIModel::new_with(Arc::new(rec.clone()), hop, runtime.handle().clone()));
        // `model.$events.sink`: the lines that were there at the start too.
        let seen = Mutex::new(0);
        let (watched, log) = (Arc::downgrade(&model), rec.clone());
        let report = move || {
            let Some(model) = watched.upgrade() else { return };
            let line = model.read(|state: &UntypeUIState| {
                let mut seen = lock(&seen);
                let line = (state.events.len() > *seen).then(|| state.events.last().cloned()).flatten();
                *seen = state.events.len();
                line
            });
            if let Some(line) = line {
                log.log(format!("> {line}"));
            }
        };
        on_main(&report);
        let events = model.observe(Arc::new(report));
        let overlay = Arc::new(Overlay {
            rec: rec.clone(),
            model: model.clone(),
            state: Mutex::new(OverlayState { phase: "idle".to_string(), ..Default::default() }),
        });
        if case.get("overlay") != Some(&Value::Bool(false)) {
            model.set_overlay(Some(overlay.clone()));
        }
        model.set_hotkey_monitor(Some(Arc::new(HotkeyMonitor(rec.clone()))));
        let panel = Arc::new(Panel { rec: rec.clone(), shown: Mutex::new(None), used: Mutex::new(false) });
        model.set_push_to_act_panel(Some(panel.clone()));
        let key = rec.clone();
        model.set_assistant_window_is_key(Some(Arc::new(move || key.flag("assistant.key", false))));
        Self { rec, runtime, model, overlay, panel, _events: events, state: BTreeMap::new() }
    }

    /// Runs the main queue and the tokio tasks until nothing moves.
    fn settle(&self) {
        let mut quiet = 0;
        let mut last = u64::MAX;
        while quiet < 3 {
            on_main(|| {
                loop {
                    let block = lock(&self.rec.world).queue.pop_front();
                    let Some(block) = block else { break };
                    block();
                }
            });
            self.runtime.block_on(async {
                for _ in 0..12 {
                    tokio::task::yield_now().await;
                }
            });
            let (epoch, empty) = {
                let world = lock(&self.rec.world);
                (world.epoch, world.queue.is_empty())
            };
            quiet = if epoch == last && empty { quiet + 1 } else { 0 };
            last = epoch;
        }
    }

    fn advance(&self, seconds: f64) {
        let target = lock(&self.rec.world).time + seconds;
        loop {
            self.settle();
            let next = {
                let mut world = lock(&self.rec.world);
                let next = world
                    .sleepers
                    .iter()
                    .enumerate()
                    .filter(|(_, (due, ..))| *due <= target + 1e-9)
                    .min_by(|(_, a), (_, b)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
                    .map(|(index, _)| index);
                next.map(|index| {
                    let (due, _, wake) = world.sleepers.remove(index);
                    world.time = world.time.max(due);
                    wake
                })
            };
            let Some(wake) = next else { break };
            let _ = wake.send(());
        }
        lock(&self.rec.world).time = target;
    }

    /// `play` for a test without a fixture.
    pub fn step(&mut self, step: Value) -> StepRecord {
        self.play(Some(&step), &StepRecord::default())
    }

    /// Plays one step (None: the launch) and says what it did. `expected`
    /// is only waited for: work on a thread of its own (the text of a
    /// window) has no other sign that it is over.
    pub fn play(&mut self, step: Option<&Value>, expected: &StepRecord) -> StepRecord {
        if let Some(step) = step {
            if step["op"] == "advance" {
                self.advance(step["s"].as_f64().unwrap());
            } else {
                on_main(|| self.perform(step));
            }
        }
        self.settle();
        let deadline = Instant::now() + Duration::from_secs(5);
        while expected.log.iter().any(|line| line.contains("window text "))
            && lock(&self.rec.world).lines.len() < expected.log.len()
            && Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(1));
            self.settle();
        }
        let mut log = std::mem::take(&mut lock(&self.rec.world).lines);
        if step.is_some_and(|step| step["op"] == "burst") {
            // Two sessions start beside each other; the fixture has these
            // lines sorted, too.
            log.sort_unstable();
        }
        // A toggled operator reaches the runtime in a task of its own,
        // beside the window's capture.
        static TOGGLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^rt\d+ toggle").unwrap());
        let (toggles, mut log): (Vec<_>, Vec<_>) = log.into_iter().partition(|line| TOGGLE.is_match(line));
        log.extend(toggles);
        let now = self.snapshot();
        let state = now.iter().filter(|(key, value)| self.state.get(*key) != Some(value));
        let record = StepRecord { log, state: state.map(|(key, value)| (key.clone(), value.clone())).collect() };
        self.state = now;
        record
    }

    fn snapshot(&self) -> BTreeMap<String, String> {
        let model = &self.model;
        let state = model.state();
        let encoded = swift_json::encode(&state.settings, swift_json::Options::SORTED_KEYS_WITHOUT_ESCAPING_SLASHES).unwrap();
        let mut settings: Value = serde_json::from_str(&encoded).unwrap();
        settings.as_object_mut().unwrap().retain(|key, _| key != "microphoneStatus" && key != "accessibilityStatus");
        let mut timeline: Vec<String> = state
            .timeline
            .turns()
            .iter()
            .map(|turn| {
                let bubbles: Vec<String> = turn
                    .bubbles
                    .iter()
                    .map(|b| format!("{} {} {} {} {}", b.id, b.kind.as_str(), b.label, b.status, b.text))
                    .collect();
                format!("{} {} {}", turn.id, turn.sealed, bubbles.join(" / "))
            })
            .collect();
        timeline.push(
            state.timeline.partial().map_or("-".to_string(), |p| format!("{} {} {}", p.id, p.status, p.text)),
        );
        let checks: Vec<String> = LLMSlot::ALL_CASES
            .into_iter()
            .filter_map(|slot| {
                let check = state.language_model_checks.get(&slot)?;
                let outcome = opt(check.outcome.as_ref().map(LLMConnectionCheck::summary));
                Some(format!("{}={}:{outcome}", slot.as_str(), check.settings_key))
            })
            .collect();
        let dictionary: Vec<String> = state
            .dictionary
            .entries()
            .iter()
            .map(|entry| format!("{}={}", entry.term, entry.heard_as.join(",")))
            .collect();
        let problems: Vec<String> = model
            .llm_setup_problems()
            .iter()
            .map(|problem| format!("{} {} {}", problem.slot.as_str(), problem.provider, problem.reason))
            .collect();
        let feed = model.transcript_feed.state();
        let mut paused: Vec<&str> = feed.paused.iter().map(|side| side.as_str()).collect();
        paused.sort_unstable();
        let mut in_progress: Vec<String> =
            feed.in_progress.iter().map(|(side, text)| format!("{}={text}", side.as_str())).collect();
        in_progress.sort_unstable();
        let path = |path: &Option<PathBuf>| opt(path.as_ref().map(|path| path.display()));
        let assistant = model.assistant.state();
        let values = [
            ("settings", swift_json::serialize(&settings, swift_json::Options::SORTED_KEYS_WITHOUT_ESCAPING_SLASHES)),
            ("session", state.session_state),
            ("capture", state.capture_state),
            ("latest", state.latest_transcript),
            ("timeline", timeline.join("\n")),
            ("events", state.events.len().to_string()),
            ("running", state.is_running.to_string()),
            ("pressed", state.hotkey_pressed.to_string()),
            ("monitor", state.hotkey_monitor_status),
            ("audio", state.audio_status),
            ("prompts", state.prompt_revision.to_string()),
            ("tab", state.settings_tab),
            ("recording", state.meeting_recording.to_string()),
            ("busy", state.meeting_busy.to_string()),
            ("folder", path(&state.last_meeting_folder)),
            ("calendar", state.calendar_status),
            ("handsFree", state.hotkey_hands_free.to_string()),
            ("learning", state.voice_learn_pending.to_string()),
            ("voice", opt(state.voice_sample.map(|s| format!("{}@{}", s.pcm.len(), s.sample_rate)))),
            ("voiceStatus", state.voice_learn_status),
            ("dictionary", dictionary.join(";")),
            ("dictionaryStatus", state.dictionary_status),
            ("teaching", opt(state.dictionary_teaching)),
            ("balance", state.balance_status),
            ("checking", state.balance_checking.to_string()),
            ("checks", checks.join(";")),
            ("deployment", opt(state.primary_deployment_note)),
            ("reshape", model.can_reshape_session().to_string()),
            ("button", model.primary_session_button_title().to_string()),
            ("updateBusy", opt(model.update_busy_reason())),
            ("problems", problems.join(";")),
            ("gate", opt(model.microphone_waveform().map(|control| control.is_open()))),
            (
                "feed",
                format!(
                    "{:?} {} {} {} {} {paused:?} {in_progress:?} {} {}",
                    feed.lines.iter().map(|line| line.segment.text.as_str()).collect::<Vec<_>>(),
                    feed.is_recording,
                    feed.attachments.len(),
                    opt(feed.attach_note.as_deref()),
                    opt(feed.account_warning.as_deref()),
                    path(&feed.meeting_folder),
                    feed.meeting_name
                ),
            ),
            ("assistant", format!("{} {} {}", assistant.has_meeting, assistant.is_recording, assistant.meeting_name)),
        ];
        values.into_iter().map(|(key, value)| (key.to_string(), value.replace(&*self.rec.home, "<home>"))).collect()
    }

    pub fn set_make(&self, make: MakeRuntime) {
        lock(&self.rec.world).make = Some(make);
    }

    pub fn runtime(&self) -> &tokio::runtime::Runtime {
        &self.runtime
    }

    fn made(&self) -> Option<Made> {
        let made = lock(&self.rec.world).made.last().cloned();
        if made.is_none() {
            self.rec.log("no runtime");
        }
        made
    }

    fn event(&self, event: TranscriptionSessionEvent) {
        if let Some(made) = self.made() {
            (made.options.event_sink)(event);
        }
    }

    fn transcript(&self, event: UITranscriptEvent) {
        if let Some(made) = self.made() {
            (made.options.transcript)(event);
        }
    }

    fn perform(&self, step: &Value) {
        let (model, rec) = (&self.model, &self.rec);
        let text = step["text"].as_str().unwrap_or("");
        let source = step["source"].as_str().unwrap_or("tap");
        let key = || OperatorKey::from_raw(step["key"].as_str().unwrap()).unwrap();
        let side = || MeetingSide::from_raw(step["side"].as_str().unwrap()).unwrap();
        let app = || lock(&rec.world).apps[step["app"].as_str().unwrap()].clone();
        let path = || Path::new(&*rec.home).join(step["path"].as_str().unwrap());
        let recorder = || lock(&rec.world).recorder.clone().unwrap();
        let namer = || lock(&rec.world).namer.clone().unwrap();
        let keys = || lock(&rec.world).keys.clone();
        match step["op"].as_str().unwrap() {
            "cfg" => lock(&rec.world).cfg.extend(step["set"].as_object().unwrap().clone()),
            "front" => {
                let front = step["app"].as_str().map(|_| app());
                lock(&rec.world).front = front;
            }
            "activated" => {
                let app = app();
                let activated = {
                    let mut world = lock(&rec.world);
                    world.front = Some(app.clone());
                    world.activated.clone().unwrap()
                };
                activated(handle(app));
            }
            "terminate" => *lock(&app().terminated) = true,
            "open" => rec.open(step["gate"].as_str().unwrap(), step["value"].clone()),
            "configure" => model.configure_hotkey_services(),
            "calendarWatch" => model.start_calendar_watch(),
            "balanceWatch" => model.start_balance_watch(),
            "press" => model.handle_hotkey_press(source),
            "askPress" => model.handle_ask_hotkey_press(source),
            "release" => model.handle_hotkey_release(source),
            "selection" => model.handle_selection_hotkey(source),
            "toggle" => model.toggle_operator(key()),
            "perTurn" => model.set_operator_per_turn(key(), step["value"].as_bool().unwrap()),
            "update" => model.update(patch(rec, &step["patch"])),
            "enter" | "esc" => match keys() {
                Some(keys) => (keys.fire)(step["op"] == "enter"),
                None => rec.log("no keys"),
            },
            "shortcut" => {
                let wanted = UntypeHotkeyDescriptor::new(text).unwrap();
                let caught = keys().and_then(|keys| lock(&keys.shortcuts).iter().find(|(keys, _)| *keys == wanted).cloned());
                match caught {
                    Some((_, pressed)) => pressed(),
                    None => rec.log("no shortcut"),
                }
            }
            "keystroke" => {
                let keystroke = match text {
                    "" => UserKeystroke::Erase,
                    "move" => UserKeystroke::Move,
                    text => UserKeystroke::Text(text.to_string()),
                };
                match keys().and_then(|keys| lock(&keys.watcher).clone()) {
                    Some(watcher) => watcher(keystroke),
                    None => rec.log("no watcher"),
                }
            }
            "state" => self.event(TranscriptionSessionEvent::StateChanged(
                TranscriptionSessionState::from_raw(step["state"].as_str().unwrap()).unwrap(),
                step["reason"].as_str().map(str::to_string),
            )),
            "fails" => {
                let failure = error(&Some(step.clone())).map(Arc::new);
                if let Some(made) = self.made() {
                    *lock(&made.runtime.failure) = failure;
                }
            }
            "ready" => self.event(TranscriptionSessionEvent::Ready { message: text.to_string() }),
            "diag" => self.event(TranscriptionSessionEvent::Diagnostic {
                message: text.to_string(),
                warning: step["warning"].as_bool().unwrap_or(false),
            }),
            "audio" => self.event(TranscriptionSessionEvent::AudioActivity(AudioActivitySnapshot::new(
                step["peak"].as_f64().unwrap(),
                3200,
                step["muted"].as_bool().unwrap_or(false),
            ))),
            "llm" => self.event(TranscriptionSessionEvent::LlmFailure(failure(step["cause"].as_str().unwrap()))),
            "partial" => self.transcript(UITranscriptEvent::Partial(text.to_string())),
            "final" => self.transcript(UITranscriptEvent::Final(text.to_string())),
            "boundary" => self.transcript(UITranscriptEvent::TurnBoundary),
            "processed" => self.transcript(UITranscriptEvent::Processed(text.to_string())),
            "protocol" => {
                if let Some(made) = self.made() {
                    made.options.protocol_output.write(&format!("{text}\n"));
                }
            }
            "progress" => {
                if let Some(progress) = self.made().and_then(|made| made.options.streaming_progress) {
                    progress(text.to_string());
                }
            }
            "voice" => {
                let event = if let Some(words) = step["learned"].as_i64() {
                    VoiceFilterEvent::Learned { sample: VoiceSample::new(vec![0; 96_000], 16_000), words }
                } else if let Some(words) = step["notLearned"].as_i64() {
                    VoiceFilterEvent::NotLearned { words }
                } else {
                    VoiceFilterEvent::Summary(text.to_string())
                };
                if let Some(events) = self.made().and_then(|made| made.options.voice_filter_events) {
                    events(event);
                }
            }
            "process" => {
                let Some(context) = self.made().and_then(|made| made.options.turn_context) else { return };
                let (rec, text) = (rec.clone(), text.to_string());
                self.runtime.spawn(async move {
                    let edited = context.edited_field_text().await;
                    rec.log(format!("edited text {}", opt(edited)));
                    let span = context.take_sentence(&text);
                    rec.log(format!("sentence {}", opt(span.map(|span| format!("{}|{}", span.before, span.after)))));
                });
            }
            "captured" => {
                let Some(context) = self.made().and_then(|made| made.options.turn_context) else { return };
                let rec = rec.clone();
                self.runtime.spawn(async move {
                    let screenshot = context.screenshot().await;
                    let window = context.window_text().await;
                    rec.log(format!(
                        "captured {} {} {} {}",
                        opt(screenshot.map(|screenshot| screenshot.app_name)),
                        opt(window.map(|window| window.text)),
                        opt(context.selected_text()),
                        context.selection_role().as_str()
                    ));
                });
            }
            "deliver" => {
                let Some(made) = self.made() else { return };
                let (rec, text, ok) = (rec.clone(), text.to_string(), step["ok"].as_bool().unwrap_or(true));
                self.runtime.spawn(async move { deliver(rec, made.options, text, ok).await });
            }
            "panel" => {
                if !*lock(&self.panel.used) {
                    rec.log("no panel");
                } else if step["cancel"] == true {
                    self.panel.cancel();
                } else {
                    self.panel.run(&strings(step, "keys"), step["model"].as_str());
                }
            }
            "clock" => lock(&rec.world).time += step["s"].as_f64().unwrap(),
            "burst" => step["ops"].as_array().unwrap().iter().for_each(|step| self.perform(step)),
            "getters" => rec.log(format!(
                "getters {} {} {} {}",
                model.ask_conversation_length(),
                model.can_export_transcript(),
                model.can_export_events(),
                opt(model.language_model_check(LLMSlot::Primary).map(|check| check.settings_key))
            )),
            "manual" => model.start_manual_session(),
            "manualStop" => model.stop_manual_session(),
            "primaryStop" => model.stop_primary_session(),
            "click" | "rename" => {
                let action = {
                    let state = lock(&self.overlay.state);
                    if step["op"] == "click" { state.action.clone() } else { state.rename.clone() }
                };
                match action {
                    Some(action) => action(),
                    None => rec.log("no action"),
                }
            }
            "meeting" => model.toggle_meeting_recording(),
            "meetingEnds" => recorder().finish(if let Some(minutes) = step["silence"].as_i64() {
                MeetingStopReason::Silence { minutes }
            } else if let Some(message) = step["failure"].as_str() {
                MeetingStopReason::Failure(message.to_string())
            } else {
                MeetingStopReason::User
            }),
            "meetingEvent" => (recorder().handlers().unwrap().on_event)(text.to_string()),
            "segment" => (recorder().handlers().unwrap().on_segment)(MeetingSegment {
                start_ms: 61_000,
                end_ms: 62_000,
                side: side(),
                speaker: None,
                language: Some("en".to_string()),
                text: text.to_string(),
                english: None,
            }),
            "inProgress" => (recorder().handlers().unwrap().on_in_progress)(side(), text.to_string()),
            "lost" => (recorder().handlers().unwrap().on_transcription_lost)(side(), step["value"].as_bool().unwrap()),
            "pause" => model.transcript_feed.toggle_pause(side()),
            "attach" => model.attach_clipboard_to_meeting(),
            "feedAttach" => model.transcript_feed.attach_clipboard(),
            "attachFiles" => {
                let files: Vec<url::Url> = strings(step, "files")
                    .iter()
                    .map(|name| url::Url::from_file_path(Path::new(&*rec.home).join(name)).unwrap())
                    .collect();
                model.transcript_feed.attach_files(&files);
            }
            "cut" => model.transcript_feed.cut_at_last_sentence_end(),
            "delete" => match model.transcript_feed.rows(TranscriptionChannel::Both).first() {
                Some(row) => model.transcript_feed.delete(row),
                None => rec.log("no row"),
            },
            // The handler is the assistant's own; a question calls it. No helper
            // process is bundled with a test, so nothing else happens.
            "beforeAsk" => model.assistant.ask("a question"),
            "assistantMeeting" => model.prepare_assistant_meeting(),
            "openMeetings" => model.open_meetings_folder(),
            "named" => {
                let namer = namer();
                *lock(&namer.listening) = false;
                let handlers = lock(&namer.handlers).clone();
                (handlers.unwrap().0)(step["text"].as_str().map(str::to_string));
            }
            "heard" => {
                let handlers = lock(&namer().handlers).clone();
                (handlers.unwrap().1)(text.to_string());
            }
            "namingFinish" => model.finish_meeting_naming(),
            "namingCancel" => model.cancel_meeting_naming(),
            "remindRecord" => model.record_reminded_meeting(),
            "remindDismiss" => model.dismiss_reminder(),
            "calendarCommand" => model.set_calendar_command(text),
            "threshold" => model.set_balance_alert_threshold(step["value"].as_f64()),
            "balance" => model.check_soniox_balance(step["force"].as_bool().unwrap_or(false)),
            "check" => model.check_language_model(LLMSlot::from_raw(step["slot"].as_str().unwrap()).unwrap()),
            "deployment" => model.refresh_primary_deployment_note(),
            "dictAdd" => {
                let added = model.add_dictionary_word(text);
                rec.log(format!("added {added}"));
            }
            "dictRemove" => model.remove_dictionary_word(text),
            "dictForget" => model.remove_dictionary_heard_form(text, step["of"].as_str().unwrap()),
            "teach" => model.teach_dictionary_word(text),
            "learn" => model.learn_voice_level(),
            "handsFree" => model
                .set_hands_free_preferences(HandsFreePreferences::new(step["user"].as_bool(), step["pause"].as_bool())),
            "meetingPrefs" => model.set_meeting_preferences(meeting_preferences(rec, step, model.settings().meeting)),
            "voiceFilter" => model.set_voice_filter_preferences(VoiceFilterPreferences::new(step["value"].as_bool())),
            "position" => model.set_overlay_position(
                step["x"].as_f64().map(|x| UntypeOverlayPosition::new(x, step["y"].as_f64().unwrap())),
            ),
            "resetPosition" => model.reset_overlay_position(),
            "pin" => model.toggle_pinned_operator(text),
            "layout" => {
                let patch = patch(rec, &step["patch"]);
                model.update_layout(UntypeUILayoutPatch {
                    window_width: patch.window_width,
                    selected_monitor_tab: patch.selected_monitor_tab,
                    compact_window: patch.compact_window,
                    appearance: patch.appearance,
                    overlay_always_visible: patch.overlay_always_visible,
                    ..Default::default()
                });
            }
            "credentials" => {
                let values: HashMap<String, String> = step["values"]
                    .as_object()
                    .unwrap()
                    .iter()
                    .map(|(key, value)| (key.clone(), value.as_str().unwrap().to_string()))
                    .collect();
                if let Err(error) = model.save_credentials(&values) {
                    rec.log(format!("threw {error}"));
                }
                let values: BTreeMap<String, String> = model.load_credential_values().into_iter().collect();
                let values: Vec<String> = values.iter().map(|(key, value)| format!("{key}={value}")).collect();
                rec.log(format!("values {values:?}"));
            }
            "copyTranscript" => model.copy_transcript_export(),
            "copyEvents" => model.copy_events_export(),
            "saveTranscript" => {
                model.save_transcript_export();
                if let Some(name) = rec.string("save") {
                    let saved = std::fs::read_to_string(Path::new(&*rec.home).join(name));
                    rec.log(format!("saved {}", !saved.unwrap_or("nil".to_string()).is_empty()));
                }
            }
            "saveEvents" => model.save_events_export(),
            "copySection" => model.copy_transcript_section(
                text,
                if step["raw"].as_bool().unwrap_or(true) {
                    UntypeUITranscriptSectionCopyKind::Raw
                } else {
                    UntypeUITranscriptSectionCopyKind::Processed
                },
            ),
            "clear" => model.clear_transcript_timeline(),
            "newAsk" => model.start_new_ask_conversation(),
            "quit" => model.stop_from_application_quit(),
            "restoreVolume" => model.restore_output_volume(),
            "prompts" => {
                let on_change = lock(&rec.world).prompts.clone().unwrap();
                on_change(strings(step, "names"));
            }
            "mkfile" => write_file(rec, step["path"].as_str().unwrap(), text),
            "cat" => rec.log(format!("file {}", opt(std::fs::read_to_string(path()).ok()))),
            "gone" => {
                let path = path();
                let _ = if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
            }
            other => panic!("{other}"),
        }
    }
}

/// The order of `UntypeRuntimeFactory`'s focused-input writer.
async fn deliver(rec: Rec, options: UIRuntimeOptions, text: String, ok: bool) {
    (options.focused_input_preparation)().await;
    rec.log("prepared");
    let plan = (options.focused_input_sentence_delivery)(text.clone()).await;
    rec.log(match &plan {
        SentenceDeliveryPlan::NotUsed => "plan notUsed".to_string(),
        SentenceDeliveryPlan::RegionSelected => "plan regionSelected".to_string(),
        SentenceDeliveryPlan::DictationOnly(part) => format!("plan dictationOnly({part:?})"),
        SentenceDeliveryPlan::Typed => "plan typed".to_string(),
        SentenceDeliveryPlan::Paste(rest) => format!("plan paste({rest:?})"),
        SentenceDeliveryPlan::Untouched(reason) => format!("plan untouched({reason:?})"),
    });
    let part = match plan {
        SentenceDeliveryPlan::NotUsed => Some(text),
        SentenceDeliveryPlan::DictationOnly(part) => Some(part),
        _ => None,
    };
    if let Some(part) = part {
        let reconciled = (options.focused_input_reconciliation)(part).await;
        rec.log(match reconciled {
            LiveInputReconciliation::NotLive => "reconciled notLive".to_string(),
            LiveInputReconciliation::Completed => "reconciled completed".to_string(),
            LiveInputReconciliation::Paste(rest) => format!("reconciled paste({rest:?})"),
            LiveInputReconciliation::Untouched(reason) => format!("reconciled untouched({reason:?})"),
        });
    }
    (options.focused_input_completion)(ok).await;
    rec.log("completed");
}
