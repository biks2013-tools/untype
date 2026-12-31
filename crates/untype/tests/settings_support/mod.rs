//! What the Settings window's tests and scenes stand on: a model whose Mac, network and overlay are
//! stand-ins, and the table of what every control of the panes must change
//! (UntypeSettingsWindow.swift, the `set` of each binding).
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use untype::settings_window::SettingsHost;
use untype_core::llm_failure_notice::{LLMIdentity, LLMSlot};
use untype_core::resolved_config::{LLMProvider, ResolvedConfig};
use untype_core::soniox_balance::SonioxBalance;
use untype_core::untype_error::UntypeError;
use untype_mac::llm_setup::LLMConnectionCheckOutcome;
use untype_mac::pane_scroll_memory::UntypeSettingsPane as Pane;
use untype_mac::untype_runtime_factory::{UIRuntimeOptions, UntypeRuntimeSession};
use untype_mac::untype_ui_model::UntypeUIModel;
use untype_mac::untype_ui_model::collaborators::{UntypeUINotice, UntypeUIOverlay};
use untype_mac::untype_ui_model::system::{UntypeUISentenceAnchor, UntypeUISystem};
use untype_mac::untype_ui_settings::{UntypeUISettings, UntypeUISettingsPatch};

type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// What the stand-ins were asked for, in order.
#[derive(Clone, Default)]
pub struct Log(Arc<Mutex<Vec<String>>>);

impl Log {
    pub fn add(&self, line: impl Into<String>) {
        self.0.lock().unwrap().push(line.into());
    }

    pub fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}

/// Stops the process unless it runs in a temporary home and without anything of the user's.
pub fn require_isolation() {
    let home = std::env::var("CFFIXED_USER_HOME").unwrap_or_default();
    let is_ours = home.contains("untype-settings");
    let has_key = std::env::vars().any(|(name, _)| name.ends_with("_API_KEY"));
    if !is_ours || has_key {
        eprintln!(
            "This runs only with CFFIXED_USER_HOME set to a temporary folder whose name contains \"untype-settings\" \
             and with no *_API_KEY in the environment (use test_scripts/window-compare/settings/run_scene.sh)."
        );
        std::process::exit(2);
    }
}

/// The preferences of this process (its own domain, named after the executable) are kept with the
/// account's, whatever `CFFIXED_USER_HOME` says: they start empty and nothing of them stays.
pub fn forget_preferences() {
    use objc2_foundation::{NSProcessInfo, NSUserDefaults};
    let defaults = NSUserDefaults::standardUserDefaults();
    defaults.removePersistentDomainForName(&NSProcessInfo::processInfo().processName());
    defaults.synchronize();
}

/// No microphone, no session, no network, no other app, no sound, no notification.
pub struct StandInSystem(pub Log);

impl UntypeUISystem for StandInSystem {
    fn open(&self, path: &Path) {
        self.0.add(format!("open {}", path.file_name().unwrap_or_default().to_string_lossy()));
    }
    fn reveal(&self, path: &Path) {
        self.0.add(format!("reveal {}", path.display()));
    }
    fn capture_sentence(
        &self,
        _: &dyn untype_mac::untype_ui_model::collaborators::UntypeUIRunningApplication,
    ) -> Result<Arc<dyn UntypeUISentenceAnchor>, String> {
        Err("a stand-in".into())
    }
    fn output_volume(&self) -> Option<f32> {
        None
    }
    fn set_output_volume(&self, _: f32) -> bool {
        false
    }
    fn write_to_clipboard(&self, _: &str) -> gpui_kit::Result<()> {
        Ok(())
    }
    fn notify(&self, title: &str, _: &str, _: &str) {
        self.0.add(format!("notify {title}"));
    }
    fn make_for_ui(&self, _: &ResolvedConfig, _: UIRuntimeOptions) -> gpui_kit::Result<Arc<dyn UntypeRuntimeSession>> {
        self.0.add("session asked for");
        Err(std::io::Error::other("no session in a test").into())
    }
    fn fetch_soniox_balance(&self, _: String) -> BoxFuture<Result<SonioxBalance, UntypeError>> {
        self.0.add("balance read");
        Box::pin(async { Ok(SonioxBalance::new(12.4, false)) })
    }
    fn calendar_meetings(
        &self,
        _: untype_mac::meeting_calendar::CalendarCommand,
        _: jiff::Timestamp,
    ) -> BoxFuture<Result<(String, Vec<untype_mac::meeting_calendar::CalendarMeeting>), UntypeError>> {
        self.0.add("calendar read");
        Box::pin(async { Ok((String::new(), Vec::new())) })
    }
    fn check_language_model(&self, settings: UntypeUISettings, slot: LLMSlot) -> BoxFuture<LLMConnectionCheckOutcome> {
        self.0.add(format!("check {}", slot.as_str()));
        Box::pin(async move {
            LLMConnectionCheckOutcome::Works {
                identity: LLMIdentity::new(slot, LLMProvider::AzureOpenAI, settings.llm_model),
                milliseconds: 840,
            }
        })
    }
}

/// The overlay's part of the settings.
pub struct StandInOverlay(pub Log);

impl UntypeUIOverlay for StandInOverlay {
    fn show(&self, _: &str) {}
    fn apply_always_visible(&self) {
        self.0.add("overlay always visible");
    }
    fn refresh_operators(&self) {
        self.0.add("overlay operators");
    }
    fn set_hands_free_hint(&self, _: Option<&str>) {}
    fn set_meeting(&self, _: Option<jiff::Timestamp>) {}
    fn refresh_theme(&self) {
        self.0.add("overlay theme");
    }
    fn show_notice(&self, _: UntypeUINotice) {}
    fn show_reminder(&self, _: &str, _: &str, _: &str, _: &str) {}
    fn update_reminder_caption(&self, _: &str) {}
    fn show_naming(&self) {}
    fn set_naming_heard(&self, _: &str) {}
    fn show_naming_working(&self, _: &str) {}
    fn hide_after_delay(&self) {}
    fn hide_now(&self) {}
    fn reset_position(&self) {
        self.0.add("overlay reset position");
    }
    fn reminder_meeting_id(&self) -> Option<String> {
        None
    }
    fn overlay_phase(&self) -> String {
        "idle".into()
    }
}

/// The view's own calls to the Mac.
pub struct StandInHost {
    pub log: Log,
    pub granted: bool,
}

impl SettingsHost for StandInHost {
    fn screen_recording_granted(&self) -> Arc<dyn Fn() -> bool + Send + Sync> {
        let granted = self.granted;
        Arc::new(move || granted)
    }
    fn open_url(&self, url: &str) {
        self.log.add(format!("open url {url}"));
    }
    fn reveal(&self, path: &Path) {
        self.log.add(format!("reveal {}", path.file_name().unwrap_or_default().to_string_lossy()));
    }
}

/// A new folder for `CFFIXED_USER_HOME`.
pub fn temporary_home() -> PathBuf {
    let folder = std::env::temp_dir().join(format!("untype-settings-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// How a control is operated.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Click,
    /// An item of a pop-up or a segment, by its place.
    Choose(usize),
    Step(i64),
    /// Replaces the text of a field.
    Type(&'static str),
}

/// One control, and all it may change.
pub struct Case {
    pub pane: Pane,
    pub key: &'static str,
    pub op: Op,
    /// The settings the control needs first (not checked).
    pub prepare: fn(&UntypeUIModel),
    /// What the Swift binding does to the settings; every other field must stay.
    pub expect: fn(&mut UntypeUISettings),
    /// What the stand-ins must have been asked for.
    pub asks: &'static [&'static str],
}

fn nothing(_: &UntypeUIModel) {}
fn same(_: &mut UntypeUISettings) {}

pub fn set(model: &UntypeUIModel, change: impl FnOnce(&mut UntypeUISettingsPatch)) {
    let mut patch = UntypeUISettingsPatch::default();
    change(&mut patch);
    model.update(patch);
}

fn chosen(shortcuts: &[(&str, &str)]) -> untype_mac::turn_shortcuts::TurnShortcutChoices {
    let owned = |(name, keys): &(&str, &str)| (name.to_string(), keys.to_string());
    untype_mac::turn_shortcuts::TurnShortcutChoices(shortcuts.iter().map(owned).collect())
}

macro_rules! case {
    ($pane:ident $key:literal $op:expr, $expect:expr $(, needs $prepare:expr)? $(, asks $asks:expr)?) => {{
        #[allow(unused_mut, unused_assignments)]
        let mut case = Case { pane: Pane::$pane, key: $key, op: $op, prepare: nothing, expect: $expect, asks: &[] };
        $(case.prepare = $prepare;)?
        $(case.asks = $asks;)?
        case
    }};
}

fn per_turn(settings: &mut UntypeUISettings, key: &str, on: bool) {
    // `settingPerTurn` keeps the order of `OperatorKey.allCases`.
    let key = untype_core::protocol_state_machine::OperatorKey::from_raw(key).unwrap();
    settings.per_turn_operators = settings.setting_per_turn(key, on);
}

/// Every control of every pane that changes something, in the order of the panes.
pub fn cases() -> Vec<Case> {
    use Op::*;
    vec![
        // General
        case!(General "general.theme" Choose(2), |s| s.appearance = "dark".into(), asks &["overlay theme"]),
        case!(General "general.theme" Choose(0), |s| s.appearance = "system".into()),
        case!(General "general.theme" Choose(1), |s| s.appearance = "light".into()),
        case!(General "general.overlay" Click, |s| s.overlay_always_visible = true, asks &["overlay theme", "overlay always visible"]),
        case!(General "general.reset" Click, same,
            needs |m| m.set_overlay_position(Some(untype_mac::untype_ui_settings::UntypeOverlayPosition::new(5.0, 6.0))),
            asks &["overlay reset position"]),
        // Push-to-Talk
        case!(PushToTalk "ptt.enabled" Click, |s| s.hotkey_enabled = true),
        case!(PushToTalk "ptt.enabled" Click, |s| s.hotkey_enabled = false),
        case!(PushToTalk "ptt.hotkey" Type("Option+Space"), |s| s.hotkey = "Option+Space".into()),
        case!(PushToTalk "ptt.hotkey" Type("Option+"), same),
        case!(PushToTalk "ptt.askEnabled" Click, |s| s.ask_hotkey = Some("Control+LeftShift+`".into())),
        case!(PushToTalk "ptt.askHotkey" Type("Option+Shift+J"), |s| s.ask_hotkey = Some("Option+Shift+J".into())),
        case!(PushToTalk "ptt.askHotkey" Type(""), same),
        case!(PushToTalk "ptt.askEnabled" Click, |s| s.ask_hotkey = None),
        // The shown text comes back when editing begins: no choice.
        case!(PushToTalk "ptt.after.refine" Type("Control+R"), same, needs |model| set(model, |p| p.hotkey = Some("Control+`".into()))),
        case!(PushToTalk "ptt.macSound" Choose(1), |s| s.mac_sound = Some("silence".into())),
        case!(PushToTalk "ptt.macSound" Choose(2), |s| s.mac_sound = Some("remove".into())),
        case!(PushToTalk "ptt.macSound" Choose(0), |s| s.mac_sound = None),
        case!(PushToTalk "ptt.after.refine" Type("Option+E"), |s| s.turn_shortcuts = Some(chosen(&[("refine", "Option+E")]))),
        case!(PushToTalk "ptt.after.refine" Type("Option+"), same),
        case!(PushToTalk "ptt.after.clipboard" Type(""), |s| s.turn_shortcuts = Some(chosen(&[("refine", "Option+E"), ("clipboard", "")]))),
        case!(PushToTalk "ptt.after.settings" Type("Command+J"), |s| {
            s.turn_shortcuts = Some(chosen(&[("refine", "Option+E"), ("clipboard", ""), ("settings", "Command+J")]));
        }),
        case!(PushToTalk "ptt.afterUsual" Click, |s| s.turn_shortcuts = None),
        case!(PushToTalk "ptt.punctuates" Click, |s| s.hands_free.user_punctuates = Some(true)),
        case!(PushToTalk "ptt.pause" Click, |s| s.hands_free.period_after_pause = Some(true)),
        case!(PushToTalk "ptt.pause" Click, |s| s.hands_free.period_after_pause = Some(false)),
        case!(PushToTalk "ptt.quickClose" Click, |s| s.quick_close = !s.quick_close),
        // Push-to-Act
        case!(PushToAct "pta.hotkey" Type("Option+Shift+K"), |s| s.selection_hotkey = "Option+Shift+K".into()),
        case!(PushToAct "pta.enabled" Click, |s| s.selection_hotkey_enabled = false),
        case!(PushToAct "pta.enabled" Click, |s| s.selection_hotkey_enabled = true),
        // Meetings
        case!(Meetings "meetings.model" Choose(1), same),
        case!(Meetings "meetings.model.name" Type("stt-rt-preview"), |s| s.meeting.speech_model = Some("stt-rt-preview".into())),
        case!(Meetings "meetings.model" Choose(0), |s| s.meeting.speech_model = Some("stt-rt-v6".into())),
        case!(Meetings "meetings.language" Choose(1), |s| s.meeting.language = "original".into()),
        case!(Meetings "meetings.layout" Choose(1), |s| s.meeting.audio_layout = Some("mixed".into())),
        case!(Meetings "meetings.sources" Choose(3), |s| s.meeting.audio_sources = Some("system".into())),
        case!(Meetings "meetings.sources" Choose(0), |s| s.meeting.audio_sources = Some("none".into())),
        case!(Meetings "meetings.sources" Choose(1), |s| s.meeting.audio_sources = Some("both".into())),
        case!(Meetings "meetings.echo" Click, |s| s.meeting.echo_cancellation = Some(true)),
        case!(Meetings "meetings.onlyMyVoice" Click, |s| s.meeting.only_my_voice = Some(false),
            needs |m| { let mut meeting = m.settings().meeting; meeting.only_my_voice = Some(true); m.set_meeting_preferences(meeting) }),
        case!(Meetings "meetings.mute" Click, |s| s.meeting.mute_while_dictating = Some(false)),
        case!(Meetings "meetings.notes" Click, |s| s.meeting.apple_notes = Some(true)),
        case!(Meetings "meetings.silence" Step(1), |s| s.meeting.silence_minutes = 4),
        case!(Meetings "meetings.silence" Step(-1), |s| s.meeting.silence_minutes = 3),
        case!(Meetings "meetings.open" Click, same, asks &["open untype Meetings"]),
        case!(Meetings "meetings.calendar" Type("/usr/bin/false {from} {to}"), same),
        case!(Meetings "meetings.calendar.use" Click, |s| s.meeting.calendar_command = Some("/usr/bin/false {from} {to}".into()),
            asks &["calendar read"]),
        case!(Meetings "meetings.calendar.clear" Click, |s| s.meeting.calendar_command = None),
        // Speech
        case!(Speech "speech.provider" Choose(1), |s| { s.provider = "elevenlabs".into(); s.model = "scribe_v3_live".into(); s.api_key_name = "ELEVENLABS_API_KEY".into(); }),
        case!(Speech "speech.provider" Choose(0), |s| { s.provider = "soniox".into(); s.model = "stt-rt-v6".into(); s.api_key_name = "SONIOX_API_KEY".into(); }),
        case!(Speech "speech.provider" Choose(3), |s| { s.provider = "local".into(); s.model = "cohere-transcribe-2".into(); s.api_key_name = "Speech model".into(); }),
        case!(Speech "speech.model" Choose(1), |s| s.model = "whisper-large-v3-turbo".into()),
        case!(Speech "speech.provider" Choose(0), |s| { s.provider = "soniox".into(); s.model = "stt-rt-v6".into(); s.api_key_name = "SONIOX_API_KEY".into(); }),
        // "Other…" changes nothing until a name is typed.
        case!(Speech "speech.model" Choose(1), same),
        case!(Speech "speech.model.name" Type("stt-rt-preview"), |s| s.model = "stt-rt-preview".into()),
        case!(Speech "speech.model" Choose(0), |s| s.model = "stt-rt-v6".into()),
        case!(Speech "speech.languages" Type("el,en, fr,"), |s| s.languages = ["el", "en", "fr"].map(String::from).to_vec()),
        case!(Speech "speech.sampleRate" Step(1), |s| s.sample_rate = 17_000),
        case!(Speech "speech.sampleRate" Step(-1), |s| s.sample_rate = 16_000),
        case!(Speech "speech.endpoint" Click, |s| s.endpoint_detection = !s.endpoint_detection),
        case!(Speech "speech.warn" Click, |s| s.balance_alert.threshold_usd = Some(5.0)),
        case!(Speech "speech.amount" Type("7"), |s| s.balance_alert.threshold_usd = Some(7.0)),
        case!(Speech "speech.amount" Type("0"), same),
        case!(Speech "speech.amount" Type("seven"), same),
        case!(Speech "speech.warn" Click, |s| s.balance_alert.threshold_usd = None),
        case!(Speech "speech.onlyMyVoice" Click, |s| s.voice_filter.enabled = Some(true)),
        case!(Speech "speech.onlyMyVoice" Click, |s| s.voice_filter.enabled = Some(false)),
        case!(Speech "speech.voiceHotkey" Type("Control+."), same),
        case!(Speech "speech.voiceHotkey" Type("control+shift+m"), |s| s.voice_hotkey = Some("Control+Shift+M".into())),
        case!(Speech "speech.voiceHotkey" Type(""), |s| s.voice_hotkey = Some(String::new())),
        case!(Speech "speech.mode" Choose(1), |s| s.protocol_mode = "agent-protocol".into()),
        case!(Speech "speech.mode" Choose(2), |s| s.protocol_mode = "hybrid".into()),
        case!(Speech "speech.mode" Choose(0), |s| s.protocol_mode = "dictation".into()),
        case!(Speech "speech.voiceCommands" Click, |s| s.voice_commands = !s.voice_commands),
        // Operators
        case!(Operators "operators.on.R" Click, |s| s.refine = true, asks &["overlay operators"]),
        case!(Operators "operators.on.T" Click, |s| s.translate = true),
        case!(Operators "operators.on.A" Click, |s| s.ask = true),
        case!(Operators "operators.on.L" Click, |s| s.alternative = true),
        case!(Operators "operators.on.C" Click, |s| s.clipboard = true),
        case!(Operators "operators.on.I" Click, |s| { s.focused_input = true; s.input_status = "Ready".into(); }),
        case!(Operators "operators.lasts.R" Choose(1), |s| per_turn(s, "refine", true)),
        case!(Operators "operators.lasts.A" Choose(0), |s| per_turn(s, "ask", false)),
        case!(Operators "operators.direction" Choose(1), |s| s.translation_policy = "to-en".into()),
        case!(Operators "operators.direction" Choose(2), |s| s.translation_policy = "to-el".into()),
        case!(Operators "operators.experimental" Click, |s| s.experimental_operators = true),
        case!(Operators "operators.on.F" Click, |s| s.followup = true),
        case!(Operators "operators.on.S" Click, |s| s.selection = true),
        case!(Operators "operators.on.W" Click, |s| s.screenshot = true),
        case!(Operators "operators.on.X" Click, |s| s.window_text = true),
        case!(Operators "operators.selectionRole" Choose(1), |s| s.selection_role = "context".into()),
        case!(Operators "operators.experimental" Click, |s| {
            s.experimental_operators = false;
            (s.followup, s.selection, s.screenshot, s.window_text) = (false, false, false, false);
        }),
        // Language Models
        case!(Models "models.enabled" Click, |s| s.llm_enabled = false),
        case!(Models "models.enabled" Click, |s| s.llm_enabled = true),
        case!(Models "models.provider" Choose(1), |s| s.llm_provider = "anthropic".into()),
        case!(Models "models.model" Type("claude-sonnet-4-6"), |s| s.llm_model = "claude-sonnet-4-6".into()),
        case!(Models "models.alt.provider" Choose(4), |s| s.alt_llm_provider = "google".into()),
        case!(Models "models.alt.model" Type("gemini-3-pro"), |s| s.alt_llm_model = "gemini-3-pro".into()),
        case!(Models "models.alt.provider" Choose(0), |s| s.alt_llm_provider = String::new()),
        case!(Models "models.alt2.provider" Choose(5), |s| s.alt2_llm_provider = "deepseek".into()),
        case!(Models "models.alt2.model" Type("deepseek-chat"), |s| s.alt2_llm_model = "deepseek-chat".into()),
        case!(Models "models.check.primary" Click, same, asks &["check primary"]),
        case!(Models "models.check.alternative2" Click, same, asks &["check alternative2"]),
    ]
}
