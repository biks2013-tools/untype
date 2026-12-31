//! Port of Sources/UntypeMac/PaneScrollMemory.swift
//!
//! Also the Settings window without its views: the controller, the panes and
//! the rules inside UntypeSettingsWindow.swift and UntypePromptSettingsView.swift.
// PORT-NOTE: what the GPUI crate draws from this file.
//
// PaneScrollMemory.swift:
// - `UntypePaneScrollMemory` (41-61), the invisible view that finds the
//   form's scroll view, with `locateScrollView` and `frontmostScrollView`
//   (115-139), which walk AppKit's view tree: GPUI has the scroll view at
//   hand, so it gives a [`PaneScrollView`] to [`UntypePaneScrollCoordinator`].
//
// UntypeSettingsWindow.swift:
// - `UntypeWindowAppearance` (71-105): `untype_menu_bar_controller::preferred_color_scheme`,
//   None being "clear the window's appearance";
// - `UntypeOpaqueHostingView` (121-132): AppKit only, nothing to port;
// - `UntypeSettingsView` (229-1418): [`UntypeSettingsPane`], [`UntypeSettingsView`],
//   `UntypeUIControlAvailability`, `LLMConnectionCheck::{summary, advice}`,
//   `LLMProvider::selectable`.
//
// UntypePromptSettingsView.swift:
// - `UntypePromptSettingsView` (11-259): [`UntypePromptEditor`], kept in the
//   view's state.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use objc2_core_foundation::CGFloat;
use untype_core::prompt_file_store::{PromptFileDescriptor, PromptFileGroup, PromptFileStore};
use untype_core::resolved_config::{LLMProvider, STTProvider};
use untype_core::soniox_balance::{BalanceAlertPreferences, SonioxPricing};
use untype_core::swift_compat;
use untype_core::untype_home::untype_home_directory;

use crate::llm_setup::LLMConnectionCheckOutcome;
use crate::main_queue::MainHop;
use crate::meeting_audio::{MeetingAudioLayout, MeetingAudioSources};
use crate::untype_menu_bar_controller::{AppActivation, AppWindowSpec, KeptWindow, MakeAppWindow, UntypeStatusTone};
use crate::untype_ui_settings::{MeetingPreferences, UntypeUISettings, UntypeUISettingsPatch};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Where each Settings pane was scrolled to.
///
/// A plain reference type, held by the view, so that remembering a
/// position never invalidates the view: nothing here drives the UI.
///
/// Main thread (`@MainActor`).
#[derive(Default)]
pub struct UntypePaneScrollStore {
    offsets: Mutex<HashMap<UntypeSettingsPane, CGFloat>>,
}

impl UntypePaneScrollStore {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Swift `offset(for:)`.
    pub fn offset(&self, pane: UntypeSettingsPane) -> Option<CGFloat> {
        lock(&self.offsets).get(&pane).copied()
    }

    /// Swift `set(_:for:)`.
    pub fn set(&self, offset: CGFloat, pane: UntypeSettingsPane) {
        lock(&self.offsets).insert(pane, offset);
    }

    /// Forgets every remembered position, so the window opens at the top of
    /// each pane next time rather than where it was left in an earlier visit.
    pub fn reset(&self) {
        lock(&self.offsets).clear();
    }
}

/// The scroll view that shows every pane but Prompts (an `NSScrollView`).
/// Offsets are measured down from the top.
pub trait PaneScrollView: Send + Sync {
    /// `contentView.bounds.origin.y`.
    fn offset(&self) -> CGFloat;
    /// `documentView?.bounds.height ?? 0`.
    fn document_height(&self) -> CGFloat;
    /// `contentView.bounds.height`.
    fn viewport_height(&self) -> CGFloat;
    /// `contentView.scroll(to:)` and `reflectScrolledClipView`.
    fn scroll_to(&self, offset: CGFloat);
}

struct CoordinatorState {
    scroll_view: Option<Weak<dyn PaneScrollView>>,
    shown_pane: Option<UntypeSettingsPane>,
}

/// Swift `UntypePaneScrollMemory.Coordinator` (64-140): keeps a scroll
/// position per Settings pane while one form — one scroll view — serves all
/// of them.
///
/// A form per pane would keep its position for free, but the extra rendering
/// makes scrolling visibly less smooth, so the panes share one scroll view and
/// the offset is saved and restored here.
///
/// No scroll observation is needed. When the pane changes, the shared scroll
/// view still sits at the offset the outgoing pane was left at — that carried-
/// over offset is the bug this fixes — so it is read then, filed under the pane
/// being left, and the incoming pane's own offset is put back.
pub struct UntypePaneScrollCoordinator {
    this: Weak<Self>,
    memory: Arc<UntypePaneScrollStore>,
    hop: MainHop,
    state: Mutex<CoordinatorState>,
}

impl UntypePaneScrollCoordinator {
    pub fn new(memory: Arc<UntypePaneScrollStore>, hop: MainHop) -> Arc<Self> {
        Arc::new_cyclic(|this| Self {
            this: this.clone(),
            memory,
            hop,
            state: Mutex::new(CoordinatorState { scroll_view: None, shown_pane: None }),
        })
    }

    fn scroll_view(&self) -> Option<Arc<dyn PaneScrollView>> {
        lock(&self.state).scroll_view.as_ref()?.upgrade()
    }

    /// The view shows `pane` now (called at every update of the view, and
    /// once on the main queue after it was made). `locate` gives the scroll
    /// view, which is looked for only while none is known.
    pub fn pane_changed(
        &self,
        pane: UntypeSettingsPane,
        locate: impl FnOnce() -> Option<Arc<dyn PaneScrollView>>,
    ) {
        if self.scroll_view().is_none() {
            lock(&self.state).scroll_view = locate().as_ref().map(Arc::downgrade);
        }
        let leaving = lock(&self.state).shown_pane;
        if leaving == Some(pane) {
            return;
        }
        if let Some(leaving) = leaving
            && let Some(scroll_view) = self.scroll_view()
        {
            self.memory.set(scroll_view.offset(), leaving);
        }
        lock(&self.state).shown_pane = Some(pane);
        // The incoming pane's rows are laid out after this update, so the
        // restore has to wait for them; otherwise it clamps to the height
        // of the content being replaced.
        let me = self.this.clone();
        (self.hop)(Box::new(move || {
            if let Some(this) = me.upgrade() {
                this.restore(pane);
            }
        }));
    }

    fn restore(&self, pane: UntypeSettingsPane) {
        let Some(scroll_view) = self.scroll_view() else {
            return;
        };
        if lock(&self.state).shown_pane != Some(pane) {
            return;
        }
        let wanted = self.memory.offset(pane).unwrap_or(0.0);
        let highest = (scroll_view.document_height() - scroll_view.viewport_height()).max(0.0);
        scroll_view.scroll_to(wanted.max(0.0).min(highest));
    }

    /// Puts the shared scroll view back to the top. Resetting the stored
    /// offsets is not enough on its own: a pane that is still the selected
    /// one when the window reopens never changes, so nothing would restore
    /// it and the scroll view would keep the position it was closed at.
    ///
    /// Swift `scrollToTop(in:)`.
    pub fn scroll_to_top(scroll_view: Option<&dyn PaneScrollView>) {
        if let Some(scroll_view) = scroll_view {
            scroll_view.scroll_to(0.0);
        }
    }
}

// ---- view logic of UntypeSettingsWindow.swift ----

/// What the Settings window needs of `UntypeUIModel`.
///
/// PORT-NOTE: the model is ported in `untype_ui_model.rs`; the property is
/// `settingsTab` (NativeUntypeUILauncher.swift 409).
pub trait SettingsTabModel: Send + Sync {
    fn set_settings_tab(&self, tab: &str);
}

/// Swift `UntypeSettingsWindowController` (9-61, 1420-1432): the Settings
/// window, a sidebar of panes (like System Settings), each a grouped form.
/// Opened from the menu-bar dropdown, the main window's gear button or ⌘,.
pub struct UntypeSettingsWindowController {
    model: Arc<dyn SettingsTabModel>,
    window: KeptWindow,
    /// Owned here, not by the view, so it can be cleared when the window
    /// closes: the view survives a close (`isReleasedWhenClosed` is false).
    scroll_memory: Arc<UntypePaneScrollStore>,
}

impl UntypeSettingsWindowController {
    pub const SPEC: AppWindowSpec = AppWindowSpec {
        title: "untype Settings",
        width: 860.0,
        height: 640.0,
        min_size: Some((760.0, 520.0)),
        resizable: true,
        full_size_content: true,
        floating: false,
        frame_autosave_name: Some("untype.settingsWindow.v2"),
    };

    /// `scroll_memory` goes to the view too, in `make`.
    pub fn new(
        model: Arc<dyn SettingsTabModel>,
        scroll_memory: Arc<UntypePaneScrollStore>,
        make: MakeAppWindow,
        app: Arc<dyn AppActivation>,
    ) -> Self {
        Self { model, window: KeptWindow::new(Self::SPEC, make, app), scroll_memory }
    }

    pub fn show(&self, tab: Option<&str>) {
        if let Some(tab) = tab {
            self.model.set_settings_tab(tab);
        }
        self.window.show_on_active_desktop();
    }

    /// Closing the Settings window puts it back to how it opens fresh: the
    /// first pane, each pane at the top. This follows System Settings, which
    /// returns to its first pane rather than resuming the last one visited.
    ///
    /// Entry points that open a specific pane are unaffected — they pass that
    /// pane to `show(tab:)`, which sets it after this has run.
    pub fn window_will_close(&self, scroll_view: Option<&dyn PaneScrollView>) {
        self.scroll_memory.reset();
        UntypePaneScrollCoordinator::scroll_to_top(scroll_view);
        self.model.set_settings_tab(UntypeSettingsPane::General.as_str());
    }
}

/// The panes of the Settings window, in sidebar order (136-226). The raw value
/// is the `UntypeUIModel.settingsTab` id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UntypeSettingsPane {
    General,
    PushToTalk,
    PushToAct,
    Meetings,
    Speech,
    Operators,
    Models,
    Prompts,
    Permissions,
}

/// The colour of a pane's icon: SwiftUI's system colour of that name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsPaneColor {
    Gray,
    Red,
    Purple,
    Pink,
    Blue,
    Orange,
    Indigo,
    Teal,
    Green,
}

impl UntypeSettingsPane {
    pub const ALL_CASES: [Self; 9] = [
        Self::General,
        Self::PushToTalk,
        Self::PushToAct,
        Self::Meetings,
        Self::Speech,
        Self::Operators,
        Self::Models,
        Self::Prompts,
        Self::Permissions,
    ];

    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::PushToTalk => "push-to-talk",
            Self::PushToAct => "push-to-act",
            Self::Meetings => "meetings",
            Self::Speech => "speech",
            Self::Operators => "operators",
            Self::Models => "models",
            Self::Prompts => "prompts",
            Self::Permissions => "permissions",
        }
    }

    /// Swift `UntypeSettingsPane(rawValue:)`.
    pub fn from_raw(raw_value: &str) -> Option<Self> {
        Self::ALL_CASES.into_iter().find(|case| case.as_str() == raw_value)
    }

    /// The pane of `UntypeUIModel.settingsTab` (250-252).
    pub fn shown(settings_tab: &str) -> Self {
        Self::from_raw(settings_tab).unwrap_or(Self::General)
    }

    /// The panes rendered by the shared form. Prompts has its own view.
    pub fn form_panes() -> Vec<Self> {
        Self::ALL_CASES.into_iter().filter(|pane| *pane != Self::Prompts).collect()
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::PushToTalk => "Push-to-Talk",
            Self::PushToAct => "Push-to-Act",
            Self::Meetings => "Meetings",
            Self::Speech => "Speech",
            Self::Operators => "Operators",
            Self::Models => "Language Models",
            Self::Prompts => "Prompts",
            Self::Permissions => "Permissions & Keys",
        }
    }

    pub const fn symbol(self) -> &'static str {
        match self {
            Self::General => "gearshape.fill",
            Self::PushToTalk => "mic.fill",
            Self::PushToAct => "wand.and.stars",
            Self::Meetings => "person.2.wave.2.fill",
            Self::Speech => "waveform",
            Self::Operators => "switch.2",
            Self::Models => "brain",
            Self::Prompts => "text.bubble.fill",
            Self::Permissions => "lock.shield.fill",
        }
    }

    pub const fn color(self) -> SettingsPaneColor {
        match self {
            Self::General => SettingsPaneColor::Gray,
            Self::PushToTalk => SettingsPaneColor::Red,
            Self::PushToAct => SettingsPaneColor::Purple,
            Self::Meetings => SettingsPaneColor::Pink,
            Self::Speech => SettingsPaneColor::Blue,
            Self::Operators => SettingsPaneColor::Orange,
            Self::Models => SettingsPaneColor::Indigo,
            Self::Prompts => SettingsPaneColor::Teal,
            Self::Permissions => SettingsPaneColor::Green,
        }
    }

    /// What the pane is for, shown under its title.
    pub const fn summary(self) -> &'static str {
        match self {
            Self::General => "Appearance, the dictation overlay and the state of the session",
            Self::PushToTalk => "The hotkey you hold or tap to dictate",
            Self::PushToAct => "The hotkey that works on the text you selected",
            Self::Meetings => "Recording both sides of a call: transcript, audio, files and calendar",
            Self::Speech => "The speech recogniser and how what you say is understood",
            Self::Operators => "What happens to the dictated text and where it goes",
            Self::Models => "The models behind Refine, Translate and Ask",
            Self::Prompts => "The instructions the language model gets",
            Self::Permissions => "What macOS lets untype do, and the provider keys",
        }
    }

    /// Panes with settings that cannot change while a session is active.
    pub const fn locks_while_session_active(self) -> bool {
        match self {
            Self::PushToTalk | Self::PushToAct | Self::Speech | Self::Operators | Self::Models => true,
            Self::General | Self::Meetings | Self::Prompts | Self::Permissions => false,
        }
    }

    /// Sidebar groups, System Settings style: the app, the ways of using
    /// it, how the text is made, access.
    pub const GROUPS: [&'static [Self]; 4] = [
        &[Self::General],
        &[Self::PushToTalk, Self::PushToAct, Self::Meetings],
        &[Self::Speech, Self::Operators, Self::Models, Self::Prompts],
        &[Self::Permissions],
    ];
}

/// The home folder written `~`, as the views show a path.
fn abbreviating_home(path: &str) -> String {
    swift_compat::replacing_occurrences(path, &swift_compat::path_string(&untype_home_directory()), "~")
}

/// The rules of Swift's `UntypeSettingsView` (229-1418).
pub enum UntypeSettingsView {}

impl UntypeSettingsView {
    /// The Screen Recording grant is asked for anew when this pane opens (266-270).
    pub fn refreshes_screen_recording(opened: UntypeSettingsPane) -> bool {
        matches!(opened, UntypeSettingsPane::Meetings | UntypeSettingsPane::Permissions | UntypeSettingsPane::PushToTalk)
    }

    // MARK: General

    /// 446.
    pub fn overlay_position(settings: &UntypeUISettings) -> &'static str {
        if settings.overlay_position.is_none() { "Bottom centre" } else { "Custom" }
    }

    // MARK: Meetings

    /// `MeetingAudioSources` raw value (501-503).
    pub fn meeting_audio_sources(meeting: &MeetingPreferences) -> String {
        meeting.audio_sources.clone().unwrap_or_else(|| MeetingAudioSources::Both.as_str().to_string())
    }

    /// The "Audio files" picker: shown only when both sides are saved (550-563).
    pub fn meeting_audio_layout(meeting: &MeetingPreferences) -> Option<String> {
        (Self::meeting_audio_sources(meeting) == MeetingAudioSources::Both.as_str()).then(|| {
            meeting.audio_layout.clone().unwrap_or_else(|| MeetingAudioLayout::Separate.as_str().to_string())
        })
    }

    /// "Only my voice in the microphone's transcript" is disabled (580).
    pub fn only_my_voice_disabled(has_voice_sample: bool, meeting: &MeetingPreferences) -> bool {
        !has_voice_sample && !meeting.keeps_only_my_voice()
    }

    /// 599-601.
    pub fn meeting_mute_caption(meeting: &MeetingPreferences) -> &'static str {
        if meeting.mutes_microphone_while_dictating() {
            "Push-to-talk and Push-to-Act work while a meeting is recorded. On: during a push-to-talk turn the meeting gets silence from your microphone, so what you dictate stays out of the transcript, the transcription window and the saved audio. The call's side is still recorded. This does not mute you in the call itself: do that in Teams or Zoom."
        } else {
            "Push-to-talk and Push-to-Act work while a meeting is recorded. Off: what you dictate is also recorded in the meeting, as your side of the conversation."
        }
    }

    /// 607.
    pub fn meeting_folder(meeting: &MeetingPreferences) -> String {
        abbreviating_home(&swift_compat::path_string(&meeting.folder_url()))
    }

    /// 636.
    pub fn silence_label(meeting: &MeetingPreferences) -> String {
        if meeting.silence_minutes == 0 { "Off".to_string() } else { format!("{} min", meeting.silence_minutes) }
    }

    /// The calendar command's Clear button is enabled (659).
    pub fn can_clear_calendar_command(meeting: &MeetingPreferences, draft: &str) -> bool {
        !(meeting.calendar_command_line().is_none() && draft.is_empty())
    }

    /// The calendar command's Use button is enabled (661-662).
    pub fn can_use_calendar_command(meeting: &MeetingPreferences, draft: &str) -> bool {
        !swift_compat::strings_equal(
            swift_compat::trim_whitespaces_and_newlines(draft),
            &meeting.calendar_command_line().unwrap_or_default(),
        )
    }

    /// The Screen & System Audio Recording row: value and tone in Meetings (681-682).
    pub fn screen_recording_in_meetings(granted: bool) -> (&'static str, UntypeStatusTone) {
        if granted { ("Granted", UntypeStatusTone::Ok) } else { ("Not granted", UntypeStatusTone::Warn) }
    }

    /// The same row in Permissions & Keys (1205-1206).
    pub fn screen_recording_in_permissions(granted: bool) -> (&'static str, UntypeStatusTone) {
        if granted {
            ("Granted", UntypeStatusTone::Ok)
        } else {
            ("Not granted (meetings, Screenshot)", UntypeStatusTone::Off)
        }
    }

    // MARK: Push-to-Talk, Push-to-Act

    /// 1292-1300.
    pub fn hotkey_status(settings: &UntypeUISettings, hotkey_monitor_status: &str) -> String {
        if !settings.hotkey_enabled {
            return "Disabled".to_string();
        }
        if hotkey_monitor_status != "disabled" {
            return hotkey_monitor_status.to_string();
        }
        "Accessibility/Input Monitoring may be required for release detection".to_string()
    }

    /// 1285-1290.
    pub fn selection_hotkey_caption(settings: &UntypeUISettings) -> &'static str {
        if !settings.hotkey_enabled {
            return "Needs the push-to-talk hotkey listener: enable Push to talk.";
        }
        "Select text in any app and press the hotkey: a pop-up shows the model (primary, Alternative, Alternative 2), the operators and the translation direction (L switches model, letters toggle, 1–3 translate to a language and turn Translate on). Enter runs and the result replaces the selection; Esc cancels. Push-to-Act remembers its own choices for next time, separately from the push-to-talk operators. No recording."
    }

    // MARK: Speech

    /// 774-776.
    pub fn speech_provider(settings: &UntypeUISettings) -> STTProvider {
        STTProvider::from_raw(&settings.provider).unwrap_or(STTProvider::Soniox)
    }

    /// 778-787.
    pub fn speech_provider_caption(settings: &UntypeUISettings) -> &'static str {
        match Self::speech_provider(settings) {
            STTProvider::Soniox => "Uses SONIOX_API_KEY. Meetings have a model of their own (Settings → Meetings).",
            STTProvider::Elevenlabs => {
                "Uses ELEVENLABS_API_KEY. One language or “auto”. Meetings are transcribed by Soniox (Settings → Meetings)."
            }
            STTProvider::Google => {
                "Uses GOOGLE_API_KEY (the same key as the Google LLM provider). Sample rate must be 16000 Hz. Meetings are transcribed by Soniox (Settings → Meetings)."
            }
            STTProvider::Local if settings.model == STTProvider::WHISPER => {
                "Whisper Large v3 Turbo runs on this Mac: no key, no network, and what you say stays here. It knows 100 languages; name yours in Languages, the main one first. For Greek choose Cohere Transcribe 2: it makes far fewer mistakes, and it is faster. The model takes 1.6 GB and is shared with untype studio. “Only my voice” does not work with it. Meetings are transcribed by Soniox (Settings → Meetings)."
            }
            STTProvider::Local => {
                "Cohere Transcribe 2 runs on this Mac: no key, no network, and what you say stays here. It knows 14 languages, also mixed; name yours in Languages, the main one first. The model takes 2.4 GB and is shared with untype studio. “Only my voice” does not work with it. Meetings are transcribed by Soniox (Settings → Meetings)."
            }
        }
    }

    /// The Languages field (1302-1309).
    pub fn languages_text(settings: &UntypeUISettings) -> String {
        settings.languages.join(", ")
    }

    /// What is typed in the Languages field, as a change of the settings.
    pub fn languages_patch(text: &str) -> UntypeUISettingsPatch {
        let languages = swift_compat::split_character(text, ",").into_iter().map(str::to_string).collect();
        UntypeUISettingsPatch { languages: Some(languages), ..Default::default() }
    }

    /// The change a choice of speech provider makes (1351-1360). The model
    /// follows the provider: another provider's model would be refused by
    /// this one. Every other setting's patch is just its own value.
    pub fn provider_patch(settings: &UntypeUISettings, value: &str) -> UntypeUISettingsPatch {
        if value == STTProvider::Local.as_str() {
            // It has one model, and hears at 16 kHz.
            return UntypeUISettingsPatch {
                provider: Some(value.to_string()),
                model: Some(STTProvider::Local.default_model().to_string()),
                sample_rate: Some(16_000),
                ..Default::default()
            };
        }
        UntypeUISettingsPatch {
            provider: Some(value.to_string()),
            model: STTProvider::from_raw(value).map(|provider| STTProvider::model_moving_to(&settings.model, provider)),
            ..Default::default()
        }
    }

    /// "Warn when the balance is low" (832-837): the threshold to set.
    pub fn balance_alert_threshold(on: bool) -> Option<f64> {
        on.then_some(BalanceAlertPreferences::SUGGESTED_THRESHOLD_USD)
    }

    /// The amount shown in "Warn below" (843).
    pub fn balance_amount(balance_alert: &BalanceAlertPreferences) -> f64 {
        balance_alert.threshold_usd.unwrap_or(BalanceAlertPreferences::SUGGESTED_THRESHOLD_USD)
    }

    /// The amount typed in "Warn below" (844-848); None: nothing is changed.
    pub fn balance_amount_typed(balance_alert: &BalanceAlertPreferences, value: f64) -> Option<f64> {
        (value > 0.0 && Some(value) != balance_alert.threshold_usd).then_some(value)
    }

    /// 869.
    pub fn balance_caption() -> String {
        let cost = SonioxPricing::REALTIME_USD_PER_HOUR;
        format!("When your Soniox credit drops below this amount, a warning appears in History (in the untype window) and above the meeting Transcription window: once in History, and again a day later if it is still low. A macOS notification is sent only when the balance is used up. untype reads the balance every 15 minutes and after each meeting. Soniox shows the balance only to an organization API key, not to the transcription key: an organization admin creates one at console.soniox.com (Settings → Organization API keys → Create API key), and you paste it as Soniox organization key in Permissions & Keys. Real-time transcription costs about ${cost:.2} per hour.")
    }

    /// 878: Add is enabled.
    pub fn can_add_dictionary_word(new_word: &str) -> bool {
        !swift_compat::trim_whitespaces(new_word).is_empty()
    }

    /// 935. `teach_seconds`: `UntypeUIModel.dictionaryTeachSeconds`.
    pub fn dictionary_caption(teach_seconds: i64) -> String {
        format!("Names, abbreviations and terms that are not heard right. Type the word exactly as it must be written and press Add: speech recognition is told to expect it (Soniox and ElevenLabs; ElevenLabs takes words of up to 20 characters). Then press Teach and say only that word, for {teach_seconds} seconds; nothing is typed. If it is still written differently, untype remembers that form (“Heard as”) and writes your word in its place in every dictation. Remove a heard form that is also an ordinary word you use. The dictionary is kept on this Mac (~/.tool-agents/untype/dictionary.json); the words are sent to the speech provider at the start of every dictation.")
    }

    /// 965. `learn_seconds`: `UntypeUIModel.voiceLearnSeconds`.
    pub fn voice_caption(learn_seconds: i64) -> String {
        format!("On: when other people talk around you, only your words are written. Press Learn in a quiet moment and read a sentence aloud for {learn_seconds} seconds; nothing is typed. untype saves a few seconds of your voice on this Mac (~/.tool-agents/untype/voice-sample.wav) and sends them to Soniox at the start of every dictation, so Soniox can tell which speaker is you. While two people talk at the same moment some words can still be mixed up, and the first words after a cold start can arrive a little later. Works with Soniox.")
    }

    /// The caption with the judge on the Mac (not in the Swift app).
    pub fn taught_voice_caption(teach_seconds: i64) -> String {
        format!("On: when other people talk around you, only your words are written. Press Add my voice when nobody else is speaking and read aloud for {teach_seconds} seconds; nothing is typed. Add it again as you speak at other times (quietly, late at night, with a headset), because a voice sounds different then. This Mac then compares every phrase with your voice, so the text is written about a second after you say it; until then it is only shown. Your voice is kept on this Mac as numbers (~/.tool-agents/untype/voice-profile.json) and is not sent anywhere. The hotkey switches it on and off, also in the middle of a dictation; it needs push-to-talk to be enabled, and an empty field means no hotkey. While two people talk at the same moment some words can still be mixed up. Works with Soniox.")
    }

    /// The taught voices: how many, and their seconds of speech.
    pub fn taught_voices_label((count, seconds): (usize, f64)) -> String {
        match count {
            0 => "Not learned".to_string(),
            1 => format!("Added once ({seconds:.0} s)"),
            count => format!("Added {count} times ({seconds:.0} s)"),
        }
    }

    /// 950. `seconds`: of the saved voice sample.
    pub fn voice_sample_label(seconds: Option<f64>) -> String {
        seconds.map_or_else(|| "Not learned".to_string(), |seconds| format!("Learned ({seconds:.1} s sample)"))
    }

    /// 978-980.
    pub fn voice_commands_caption(settings: &UntypeUISettings) -> &'static str {
        if settings.voice_commands {
            "Spoken commands such as “command translate on” or “command send” are recognised."
        } else {
            "Spoken commands are ignored: everything you say is dictated text. Use the hotkey letters or the menu to change operators."
        }
    }

    // MARK: Operators

    /// 1031-1033.
    pub fn experimental_caption(settings: &UntypeUISettings) -> &'static str {
        if settings.experimental_operators {
            "Follow-up, Selection, Screenshot and Window text are still being worked on and may change."
        } else {
            "Off: Follow-up (F), Selection (S), Screenshot (W) and Window text (X) are switched off and not shown in the overlay, the menu or the hotkey letters."
        }
    }

    // MARK: Language models

    /// The rows of a provider picker: title and raw value (1134-1142). The
    /// alternative slots have "None" ("") before them.
    pub fn provider_options(current: &str) -> Vec<(String, String)> {
        LLMProvider::selectable(current)
            .into_iter()
            .map(|provider| {
                let runs = LLMProvider::from_raw(&provider).is_some_and(LLMProvider::is_implemented);
                (if runs { provider.clone() } else { format!("{provider} (not available)") }, provider)
            })
            .collect()
    }

    /// 1172-1178.
    pub fn language_model_check_tone(outcome: &LLMConnectionCheckOutcome) -> UntypeStatusTone {
        match outcome {
            LLMConnectionCheckOutcome::Works { .. } => UntypeStatusTone::Ok,
            LLMConnectionCheckOutcome::NotConfigured => UntypeStatusTone::Off,
            LLMConnectionCheckOutcome::Failed { .. } | LLMConnectionCheckOutcome::NotSetUp { .. } => {
                UntypeStatusTone::Warn
            }
        }
    }

    /// 1311-1320.
    pub fn alternative_llm_caption(settings: &UntypeUISettings) -> String {
        if settings.alt_llm_provider.is_empty() {
            return "Not configured. With the Alternative operator (L) on, refine, translate and Ask then do not call any LLM.".to_string();
        }
        if settings.alt_llm_model.is_empty() {
            return "Set the model to use the alternative LLM (for azure-openai, the deployment name).".to_string();
        }
        format!(
            "With the Alternative operator (L) on, refine, translate and Ask use {} / {}, with the same prompts and the provider's keys from Permissions & Keys.",
            settings.alt_llm_provider, settings.alt_llm_model
        )
    }

    /// 1322-1331.
    pub fn alternative2_llm_caption(settings: &UntypeUISettings) -> String {
        if settings.alt2_llm_provider.is_empty() {
            return "Not configured. A second model the Push-to-Act pop-up can pick (L cycles the models).".to_string();
        }
        if settings.alt2_llm_model.is_empty() {
            return "Set the model to use the second alternative LLM (for azure-openai, the deployment name).".to_string();
        }
        format!(
            "The Push-to-Act pop-up can run refine, translate and Ask with {} / {}, with the same prompts and the provider's keys from Permissions & Keys.",
            settings.alt2_llm_provider, settings.alt2_llm_model
        )
    }
}

// ---- view logic of UntypePromptSettingsView.swift ----

/// What the line under the editor says (153-179).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PromptEditorStatus {
    /// In the error colour, with a filled warning sign.
    Error(String),
    /// Not valid yet: a warning, with an outlined sign.
    Problem(String),
    Unsaved(String),
    /// With a check mark.
    Saved(&'static str),
    Info(String),
}

impl PromptEditorStatus {
    pub fn text(&self) -> &str {
        match self {
            Self::Error(text) | Self::Problem(text) | Self::Unsaved(text) | Self::Info(text) => text,
            Self::Saved(text) => text,
        }
    }
}

/// Settings → Prompts: the prompt files in `~/.tool-agents/untype/prompts/`,
/// editable in place. A save is hot-reloaded: the model's `PromptFileWatcher`
/// sees the change and restarts an idle warm push-to-talk session, so the next
/// turn uses the new prompt. Files changed outside untype refresh the editor
/// unless it holds unsaved edits.
///
/// The state of Swift's `UntypePromptSettingsView`; the view calls
/// `load_all` when it appears and `reload_from_disk` when the model's
/// `promptRevision` changes.
pub struct UntypePromptEditor {
    store: PromptFileStore,
    selection: String,
    /// Contents on disk, as last read.
    saved: HashMap<String, String>,
    /// Editor contents; differs from `saved` while there are unsaved edits.
    drafts: HashMap<String, String>,
    load_error: Option<String>,
    save_error: Option<String>,
    last_saved_name: Option<String>,
}

impl UntypePromptEditor {
    pub fn new(store: PromptFileStore) -> Self {
        Self {
            store,
            selection: PromptFileStore::DESCRIPTORS[0].name.to_string(),
            saved: HashMap::new(),
            drafts: HashMap::new(),
            load_error: None,
            save_error: None,
            last_saved_name: None,
        }
    }

    pub fn selection(&self) -> &str {
        &self.selection
    }

    pub fn select(&mut self, name: &str) {
        self.selection = name.to_string();
    }

    pub fn load_error(&self) -> Option<&str> {
        self.load_error.as_deref()
    }

    pub fn save_error(&self) -> Option<&str> {
        self.save_error.as_deref()
    }

    pub fn last_saved_name(&self) -> Option<&str> {
        self.last_saved_name.as_deref()
    }

    pub fn saved(&self, name: &str) -> &str {
        self.saved.get(name).map_or("", String::as_str)
    }

    /// The file being edited (38-40).
    pub fn descriptor(&self) -> PromptFileDescriptor {
        PromptFileStore::descriptor(&self.selection).unwrap_or(PromptFileStore::DESCRIPTORS[0])
    }

    /// The sidebar: its sections with their files (45-63).
    pub fn file_list() -> Vec<(PromptFileGroup, Vec<PromptFileDescriptor>)> {
        PromptFileGroup::ALL_CASES
            .into_iter()
            .map(|group| (group, PromptFileStore::DESCRIPTORS.into_iter().filter(|file| file.group == group).collect()))
            .collect()
    }

    /// 69-71.
    pub fn short_title(file: &PromptFileDescriptor) -> &'static str {
        file.title.rsplit(" — ").next().unwrap_or(file.title)
    }

    /// Where the file is, with the home folder written `~` (87).
    pub fn path_label(&self) -> String {
        abbreviating_home(&swift_compat::path_string(&self.store.url(&self.descriptor())))
    }

    /// The row of placeholders and limits is shown (103).
    pub fn shows_constraints(file: &PromptFileDescriptor) -> bool {
        !file.placeholders.is_empty() || !file.required || file.max_characters.is_some() || file.max_lines.is_some()
    }

    /// A placeholder is in the text; one that is not is dimmed (107).
    pub fn has_placeholder(&self, placeholder: &str) -> bool {
        swift_compat::contains(self.draft(self.descriptor().name), placeholder)
    }

    /// 181-196.
    pub fn constraint_note(file: &PromptFileDescriptor) -> String {
        let mut parts: Vec<String> = Vec::new();
        if !file.placeholders.is_empty() {
            parts.push("required placeholders".to_string());
        }
        if !file.required {
            parts.push("optional — leave empty to send nothing".to_string());
        }
        if let Some(max_characters) = file.max_characters {
            parts.push(format!("max {max_characters} characters"));
        }
        if let (Some(max_lines), Some(max_line_characters)) = (file.max_lines, file.max_line_characters) {
            parts.push(format!("max {max_lines} lines of {max_line_characters} characters"));
        }
        parts.join(" · ")
    }

    /// Why the text cannot be saved (78).
    pub fn problem(&self) -> Option<String> {
        let file = self.descriptor();
        PromptFileStore::validation_error(self.draft(file.name), &file)
    }

    /// 153-179.
    pub fn status(&self) -> PromptEditorStatus {
        let file = self.descriptor();
        // PORT-NOTE: Swift counts the draft of a file that was not loaded as 0.
        let count = swift_compat::count(self.draft(file.name));
        if let Some(error) = self.load_error.as_ref().or(self.save_error.as_ref()) {
            PromptEditorStatus::Error(error.clone())
        } else if let Some(problem) = self.problem() {
            PromptEditorStatus::Problem(problem)
        } else if self.is_dirty(file.name) {
            PromptEditorStatus::Unsaved(format!("Unsaved changes · {count} characters"))
        } else if self.last_saved_name.as_deref() == Some(file.name) {
            PromptEditorStatus::Saved("Saved — the next push-to-talk turn uses it")
        } else {
            PromptEditorStatus::Info(format!("{count} characters · hot-reloaded on save"))
        }
    }

    /// "Reset to Default" is enabled (132).
    pub fn can_reset(&self) -> bool {
        let file = self.descriptor();
        !swift_compat::strings_equal(self.draft(file.name), file.default_content)
    }

    pub fn reset_to_default(&mut self) {
        let file = self.descriptor();
        self.drafts.insert(file.name.to_string(), file.default_content.to_string());
        self.save_error = None;
    }

    /// "Revert" is enabled while the file has unsaved edits (138).
    pub fn revert(&mut self) {
        let name = self.descriptor().name;
        self.drafts.insert(name.to_string(), self.saved(name).to_string());
        self.save_error = None;
    }

    /// "Save" is enabled (145).
    pub fn can_save(&self) -> bool {
        self.is_dirty(self.descriptor().name) && self.problem().is_none()
    }

    // MARK: State

    pub fn draft(&self, name: &str) -> &str {
        self.drafts.get(name).map_or("", String::as_str)
    }

    /// The user edits the text (`draftBinding`, 200-211).
    pub fn set_draft(&mut self, name: &str, value: &str) {
        self.drafts.insert(name.to_string(), value.to_string());
        self.save_error = None;
        if self.last_saved_name.as_deref() == Some(name) {
            self.last_saved_name = None;
        }
    }

    pub fn is_dirty(&self, name: &str) -> bool {
        !swift_compat::strings_equal(self.draft(name), self.saved(name))
    }

    fn read_all(&self) -> HashMap<String, String> {
        PromptFileStore::DESCRIPTORS
            .iter()
            .map(|file| (file.name.to_string(), self.store.read(file).unwrap_or_default()))
            .collect()
    }

    pub fn load_all(&mut self) {
        self.load_error =
            self.store.provision_missing().err().map(|error| swift_compat::localized_description(&error));
        let next_saved = self.read_all();
        // Keep unsaved edits from an earlier visit to the tab.
        for file in &PromptFileStore::DESCRIPTORS {
            let keeps = match (self.drafts.get(file.name), self.saved.get(file.name)) {
                (None, _) => false,
                (Some(draft), Some(saved)) => !swift_compat::strings_equal(draft, saved),
                (Some(_), None) => true,
            };
            if !keeps {
                self.drafts.insert(file.name.to_string(), next_saved[file.name].clone());
            }
        }
        self.saved = next_saved;
    }

    /// A file changed on disk: take the new contents, except where the editor
    /// holds unsaved edits.
    pub fn reload_from_disk(&mut self) {
        let next_saved = self.read_all();
        for file in &PromptFileStore::DESCRIPTORS {
            if !self.is_dirty(file.name) {
                self.drafts.insert(file.name.to_string(), next_saved[file.name].clone());
            }
        }
        self.saved = next_saved;
    }

    /// Saves the file being edited.
    pub fn save(&mut self) {
        let file = self.descriptor();
        let content = self.draft(file.name).to_string();
        match self.store.write(&content, &file) {
            Ok(()) => {
                self.saved.insert(file.name.to_string(), content);
                self.save_error = None;
                self.last_saved_name = Some(file.name.to_string());
            }
            Err(error) => self.save_error = Some(swift_compat::localized_description(&error)),
        }
    }
}
