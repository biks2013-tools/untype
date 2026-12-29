//! Port of Sources/UntypeMac/UntypeMenuBarController.swift and of the rules
//! in Sources/UntypeMac/UntypeMenuBarPanel.swift
//!
//! Also the windows opened from the dropdown, without the windows
//! themselves, and the rules inside the views of UntypeDesignSystem.swift,
//! MeetingAssistant.swift, TranscriptionWindow.swift and UntypeUpdater.swift.
// PORT-NOTE: what the GPUI crate draws from this file.
//
// UntypeMenuBarPanel.swift:
// - `UntypeMenuBarPanel` (12-419): [`MenuBarPanelTab`], [`UntypeMenuBarPanel`]
//   (`state_label`, `state_tone`, `provider_line`, `hotkey_hint`,
//   `operator_entries`, `operators_tab_title`, `operators_on`,
//   `translation_targets`, `action_rows`, `overlay_note`, `WIDTH`),
//   [`preferred_color_scheme`];
// - `UntypeMenuBarActionRow` (422-452): [`MenuBarActionRow`];
// - `UntypeUpdateMenuRow` (455-472): [`UntypeUpdateView::menu_row`].
//
// UntypeDesignSystem.swift (colours and shapes are in the GPUI crate):
// - `UntypeStatusDot`, `UntypeStatusPill`, `UntypeOperatorChip`:
//   [`UntypeStatusTone`], [`UntypeStatusToneMap`], [`UntypeStatusTone::chip`];
// - `UntypeWaveformView` (259-294): [`waveform_bars`].
//
// MeetingAssistant.swift:
// - `MeetingAssistantModelPicker` (736-805): [`MeetingAssistantModelPicker`];
// - `UntypeAssistantView` (807-1000): [`UntypeAssistantView`], [`rendered`].
//
// TranscriptionWindow.swift:
// - `UntypeTranscriptionView` (344-735): [`UntypeTranscriptionView`],
//   [`TranscriptionCopyButton`];
// - `TranscriptionAttachmentRow` (739-849): [`TranscriptionAttachmentRow`];
// - `TranscriptionDeletableRow` (853-881): shows its button when
//   `hovered && feed.is_recording`; no other rule.
//
// UntypeUpdater.swift:
// - `UntypeUpdateView` (586-661), `UntypeUpdateSettingsRows` (664-694):
//   [`UntypeUpdateView`].

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use block2::RcBlock;
use objc2::AnyThread as _;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2_app_kit::NSLinkAttributeName;
use objc2_foundation::{
    NSAttributedString, NSAttributedStringEnumerationOptions, NSAttributedStringKey,
    NSAttributedStringMarkdownInterpretedSyntax, NSAttributedStringMarkdownParsingOptions, NSDictionary,
    NSInlinePresentationIntentAttributeName, NSNumber, NSRange, NSString, NSURL, NSUserDefaults,
};
use untype_core::meeting_transcript::MeetingSide;
use untype_core::protocol_state_machine::OperatorKey;
use untype_core::swift_compat;
use untype_core::untype_app_version::UntypeAppVersion;

use crate::main_queue::dispatch_main_after;
use crate::meeting_assistant::{
    MeetingAssistantCatalog, MeetingAssistantChoice, MeetingAssistantModel, MeetingAssistantState,
};
use crate::meeting_attachments::{MeetingAttachment, MeetingAttachmentKind};
use crate::observable::{ObserverToken, Observers};
use crate::transcription_window::{MeetingTranscriptFeedState, TranscriptionChannel, TranscriptionRow};
use crate::untype_ui_settings::UntypeUISettings;
use crate::untype_updater::{UntypeRelease, UntypeUpdatePhase};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One of untype's ordinary windows (an `NSWindow`).
pub trait AppWindow: Send + Sync {
    fn set_title(&self, title: &str);
    /// `collectionBehavior.insert(.moveToActiveSpace)`.
    fn move_to_active_space(&self);
    /// `makeKeyAndOrderFront(nil)`.
    fn make_key_and_order_front(&self);
    fn order_front_regardless(&self);
    /// `orderOut(nil)`.
    fn order_out(&self);
    fn close(&self);
    fn is_key_window(&self) -> bool;
    /// `setFrameUsingName(_:)`: false when no frame is kept under the name.
    fn set_frame_using_name(&self, name: &str) -> bool;
    /// `setFrameAutosaveName(_:)`.
    fn set_frame_autosave_name(&self, name: &str);
    fn center(&self);
}

/// The calls to `NSApp`.
pub trait AppActivation: Send + Sync {
    /// `NSApp.activate(ignoringOtherApps: true)`.
    fn activate_ignoring_other_apps(&self);
    /// `NSApp.isActive`.
    fn is_active(&self) -> bool;
    /// `NSApp.hide(nil)`.
    fn hide(&self);
    /// `NSApp.terminate(nil)`.
    fn terminate(&self);
    /// `NSApp.windows.contains { $0.isVisible && $0.styleMask.contains(.titled) }`.
    fn has_visible_titled_window(&self) -> bool;
}

/// Shows the window on the desktop (Space) the user is on now. A window
/// left on another desktop is brought here, instead of macOS switching
/// to that desktop or leaving the window where it was.
///
/// Swift `NSWindow.showOnActiveDesktop()` (151-163).
pub fn show_on_active_desktop(window: &dyn AppWindow, app: &dyn AppActivation) {
    // Before the app is activated: activating an app whose window is on
    // another desktop switches to that desktop.
    window.move_to_active_space();
    app.activate_ignoring_other_apps();
    window.make_key_and_order_front();
}

/// What a window is made with. Every one is titled and closable, and is kept
/// when it is closed (`isReleasedWhenClosed = false`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppWindowSpec {
    pub title: &'static str,
    pub width: f64,
    pub height: f64,
    /// `contentMinSize`.
    pub min_size: Option<(f64, f64)>,
    /// `.miniaturizable` and `.resizable`.
    pub resizable: bool,
    /// `.fullSizeContentView` with a hidden title and a transparent title bar.
    pub full_size_content: bool,
    /// `level = .floating`.
    pub floating: bool,
    pub frame_autosave_name: Option<&'static str>,
}

/// Makes the window with its view, not yet on screen.
pub type MakeAppWindow = Arc<dyn Fn(&AppWindowSpec) -> Arc<dyn AppWindow> + Send + Sync>;

/// A window made when it is first shown and kept from then on (Swift: `self.window
/// ?? makeWindow()` of every window controller).
pub struct KeptWindow {
    pub spec: AppWindowSpec,
    make: MakeAppWindow,
    app: Arc<dyn AppActivation>,
    window: Mutex<Option<Arc<dyn AppWindow>>>,
}

impl KeptWindow {
    pub fn new(spec: AppWindowSpec, make: MakeAppWindow, app: Arc<dyn AppActivation>) -> Self {
        Self { spec, make, app, window: Mutex::new(None) }
    }

    /// The window, when it was made.
    pub fn existing(&self) -> Option<Arc<dyn AppWindow>> {
        lock(&self.window).clone()
    }

    /// The window, made now if it was not: where it was left, else centred.
    pub fn window(&self) -> Arc<dyn AppWindow> {
        if let Some(window) = self.existing() {
            return window;
        }
        let window = (self.make)(&self.spec);
        match self.spec.frame_autosave_name {
            Some(name) => {
                if !window.set_frame_using_name(name) {
                    window.center();
                }
                window.set_frame_autosave_name(name);
            }
            None => window.center(),
        }
        *lock(&self.window) = Some(window.clone());
        window
    }

    pub fn show_on_active_desktop(&self) {
        show_on_active_desktop(&*self.window(), &*self.app);
    }

    /// The user types in this window now.
    pub fn is_key(&self) -> bool {
        self.app.is_active() && self.existing().is_some_and(|window| window.is_key_window())
    }
}

/// The picture of the menu-bar icon (74-80): an SF Symbol, drawn as a template.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuBarIcon {
    pub symbol: &'static str,
    pub description: &'static str,
}

impl MenuBarIcon {
    /// Shown when `symbol` does not exist on this macOS.
    pub const FALLBACK: Self = Self { symbol: "waveform", description: "untype" };

    pub const fn new(recording: bool) -> Self {
        if recording {
            Self { symbol: "waveform.badge.mic", description: "untype, recording" }
        } else {
            Self { symbol: "waveform", description: "untype" }
        }
    }
}

/// What an item of the icon's right-click menu does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuBarMenuAction {
    History,
    Settings,
    Quit,
}

/// An item of the right-click menu (125-134); `None` in the list: a separator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuBarMenuItem {
    pub title: &'static str,
    pub action: MenuBarMenuAction,
    /// `keyEquivalent`, with Command.
    pub key: &'static str,
}

/// The status item (`NSStatusItem`, square length, tool tip "untype", told of
/// left and right mouse-up) and its popover (transient, animated, as big as
/// its content).
pub trait MenuBarItem: Send + Sync {
    fn set_icon(&self, icon: MenuBarIcon);
    /// `popover.isShown`.
    fn is_popover_shown(&self) -> bool;
    /// `popover.show(relativeTo: button.bounds, of: button, preferredEdge: .minY)`.
    fn show_popover(&self);
    /// `popover.contentViewController?.view.window?.makeKey()`.
    fn make_popover_key(&self);
    /// `popover.performClose(nil)`; the owner calls
    /// [`UntypeMenuBarController::popover_did_close`] when it is closed, in whatever way.
    fn close_popover(&self);
    /// Shows the menu under the icon and waits for the choice, which goes to
    /// [`UntypeMenuBarController::menu_item_chosen`].
    fn show_menu(&self, items: &[Option<MenuBarMenuItem>]);
}

/// The menu-bar icon. A left click toggles the dropdown (`UntypeMenuBarPanel`,
/// in a transient popover): the everyday switches, the hotkeys, and the way
/// into the Transcript / History window and the Settings window. A right click
/// shows a short menu with the same destinations.
///
/// The main window is an ordinary window opened from the dropdown. Whether it
/// was open is remembered: an open window is reopened at the next launch.
///
/// Main thread (`@MainActor`).
pub struct UntypeMenuBarController {
    window: Arc<dyn AppWindow>,
    item: Arc<dyn MenuBarItem>,
    app: Arc<dyn AppActivation>,
    defaults: Retained<NSUserDefaults>,
    open_tab: Arc<dyn Fn(&str) + Send + Sync>,
    open_settings: Arc<dyn Fn() + Send + Sync>,
}

impl UntypeMenuBarController {
    /// Key kept from the earlier "popped out" window so the state carries over.
    pub const WINDOW_OPEN_DEFAULTS_KEY: &'static str = "untype.windowDetached";
    pub const WINDOW_FRAME_AUTOSAVE_NAME: &'static str = "untype.detachedWindow";

    /// - `open_tab`: shows the main window at a monitor tab.
    /// - `open_settings`: shows the Settings window.
    ///
    /// `defaults` is `UserDefaults.standard` in the app.
    pub fn new(
        window: Arc<dyn AppWindow>,
        item: Arc<dyn MenuBarItem>,
        app: Arc<dyn AppActivation>,
        defaults: Retained<NSUserDefaults>,
        open_tab: Arc<dyn Fn(&str) + Send + Sync>,
        open_settings: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let this = Self { window, item, app, defaults, open_tab, open_settings };
        this.set_recording(false);
        if !this.window.set_frame_using_name(Self::WINDOW_FRAME_AUTOSAVE_NAME) {
            this.window.center();
        }
        this.window.set_frame_autosave_name(Self::WINDOW_FRAME_AUTOSAVE_NAME);
        this
    }

    fn set_window_open(&self, open: bool) {
        self.defaults.setBool_forKey(open, &NSString::from_str(Self::WINDOW_OPEN_DEFAULTS_KEY));
    }

    /// Launch presentation: reopen the window when it was open at quit or
    /// setup is needed, else stay in the menu bar.
    pub fn present_at_launch(&self, needs_setup: bool) {
        if self.defaults.boolForKey(&NSString::from_str(Self::WINDOW_OPEN_DEFAULTS_KEY)) || needs_setup {
            self.show_window();
        }
    }

    pub fn set_recording(&self, recording: bool) {
        self.item.set_icon(MenuBarIcon::new(recording));
    }

    pub fn show_window(&self) {
        self.set_window_open(true);
        show_on_active_desktop(&*self.window, &*self.app);
    }

    /// The window's close button / Cmd+W: hide it; the app lives in the menu bar.
    pub fn handle_close_request(&self) {
        self.set_window_open(false);
        self.window.order_out();
    }

    /// A click on the icon. `right`: the event was a right mouse-up;
    /// `control`: Control was held.
    pub fn status_item_clicked(&self, right: bool, control: bool) {
        if right || control {
            self.item.show_menu(&Self::MENU);
            return;
        }
        if self.item.is_popover_shown() {
            self.item.close_popover();
        } else {
            self.app.activate_ignoring_other_apps();
            self.item.show_popover();
            self.item.make_popover_key();
        }
    }

    /// The dropdown's History row. The destination is opened first, then the
    /// dropdown is closed, so the close handler sees a visible window and
    /// keeps untype active.
    pub fn choose_history(&self) {
        (self.open_tab)("history");
        self.item.close_popover();
    }

    /// The dropdown's Settings row; see [`Self::choose_history`].
    pub fn choose_settings(&self) {
        (self.open_settings)();
        self.item.close_popover();
    }

    /// The dropdown's Quit row.
    pub fn quit(&self) {
        self.app.terminate();
    }

    /// Closed with Escape or by clicking the icon again: untype was activated
    /// to show the dropdown, so hand the focus back to the previous app unless
    /// an untype window is open.
    pub fn popover_did_close(&self) {
        let has_open_window = self.app.has_visible_titled_window();
        if self.app.is_active() && !has_open_window {
            self.app.hide();
        }
    }

    pub const MENU: [Option<MenuBarMenuItem>; 4] = [
        Some(MenuBarMenuItem { title: "History", action: MenuBarMenuAction::History, key: "2" }),
        Some(MenuBarMenuItem { title: "Settings…", action: MenuBarMenuAction::Settings, key: "," }),
        None,
        Some(MenuBarMenuItem { title: "Quit untype", action: MenuBarMenuAction::Quit, key: "q" }),
    ];

    pub fn menu_item_chosen(&self, action: MenuBarMenuAction) {
        match action {
            MenuBarMenuAction::History => (self.open_tab)("history"),
            MenuBarMenuAction::Settings => (self.open_settings)(),
            MenuBarMenuAction::Quit => self.app.terminate(),
        }
    }
}

// ---- view logic of UntypeMenuBarPanel.swift ----

/// The dropdown's two tabs (18-21).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MenuBarPanelTab {
    #[default]
    Controls,
    Operators,
}

/// Swift `ColorScheme`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorScheme {
    Light,
    Dark,
}

/// The theme setting as SwiftUI's `preferredColorScheme`; None: the system's.
/// The same rule is in the dropdown (412-418), the main window
/// (NativeUntypeUILauncher.swift 3758-3764) and `UntypeWindowAppearance`
/// (UntypeSettingsWindow.swift 98-104).
pub fn preferred_color_scheme(appearance: &str) -> Option<ColorScheme> {
    match appearance {
        "light" => Some(ColorScheme::Light),
        "dark" => Some(ColorScheme::Dark),
        _ => None,
    }
}

/// An operator in the dropdown (286-292).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OperatorEntry {
    pub key: OperatorKey,
    pub letter: &'static str,
    pub title: &'static str,
    pub detail: &'static str,
    pub is_on: bool,
}

impl OperatorEntry {
    /// The row's tool tip (394).
    pub fn help(&self) -> String {
        format!("{} (hotkey + {})", self.detail, self.letter)
    }
}

/// What a row of the dropdown's lower part opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuBarPanelAction {
    History,
    TranscriptionWindow,
    MeetingAssistant,
    NewConversation,
    Settings,
    Quit,
}

/// A row of the dropdown's lower part (57-75). The shortcut's key is its last
/// character, with Command; an empty one has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuBarActionRow {
    pub action: MenuBarPanelAction,
    pub title: &'static str,
    pub symbol: &'static str,
    pub shortcut: &'static str,
    pub help: Option<&'static str>,
}

/// The rules of Swift's `UntypeMenuBarPanel` (12-419).
pub enum UntypeMenuBarPanel {}

impl UntypeMenuBarPanel {
    pub const WIDTH: f64 = 320.0;
    pub const LABEL_WIDTH: f64 = 52.0;

    /// The operators tab exists only while the overlay is not kept on screen.
    pub fn shows_operators_tab(settings: &UntypeUISettings) -> bool {
        !settings.overlay_always_visible
    }

    /// The tab shown (27).
    pub fn tab(settings: &UntypeUISettings, selected: MenuBarPanelTab) -> MenuBarPanelTab {
        if Self::shows_operators_tab(settings) { selected } else { MenuBarPanelTab::Controls }
    }

    /// Under the app's name (99).
    pub fn provider_line(settings: &UntypeUISettings) -> String {
        let model = if settings.llm_enabled { &settings.llm_provider } else { "no LLM" };
        format!("{} · {model}", settings.provider)
    }

    /// `captureState` in the header's pill (118-126).
    pub fn state_label(capture_state: &str, is_running: bool) -> &'static str {
        match capture_state {
            "recording" => "RECORDING",
            "finalizing" => "FINALIZING",
            "warm" => "READY",
            "listening" => "LISTENING",
            _ if is_running => "STARTING",
            _ => "IDLE",
        }
    }

    /// 128-135.
    pub fn state_tone(capture_state: &str) -> UntypeStatusTone {
        match capture_state {
            "recording" | "listening" => UntypeStatusTone::Recording,
            "finalizing" => UntypeStatusTone::Warn,
            "warm" => UntypeStatusTone::Ok,
            _ => UntypeStatusTone::Off,
        }
    }

    /// 154.
    pub fn hotkey_help(can_reshape_session: bool) -> &'static str {
        if can_reshape_session {
            "Listen for the global hotkey"
        } else {
            "Locked while a turn or a manual session is running"
        }
    }

    /// 263-265.
    pub fn overlay_note(settings: &UntypeUISettings) -> &'static str {
        if Self::shows_operators_tab(settings) {
            "The overlay appears only while you dictate."
        } else {
            "Switch operators on the screen overlay."
        }
    }

    /// 271-276.
    pub fn hotkey_hint(settings: &UntypeUISettings) -> &'static str {
        if !settings.hotkey_enabled {
            return "The hotkey is off — switch it on to dictate.";
        }
        "Hold the hotkey and release to submit, or tap it and finish with Enter (send) or the hotkey (type only)."
    }

    /// The Record button's title and symbol (235-238).
    pub fn meeting_button(recording: bool) -> (&'static str, &'static str) {
        if recording { ("Stop recording", "stop.circle.fill") } else { ("Record meeting", "record.circle") }
    }

    /// The operators offered (294-297).
    pub fn operator_entries(settings: &UntypeUISettings) -> Vec<OperatorEntry> {
        Self::all_operator_entries(settings).into_iter().filter(|entry| settings.is_available(entry.key)).collect()
    }

    fn all_operator_entries(s: &UntypeUISettings) -> [OperatorEntry; 10] {
        let entry = |key, letter, title, detail, is_on| OperatorEntry { key, letter, title, detail, is_on };
        [
            entry(OperatorKey::Refine, "R", "Refine", "Clean up what was said", s.refine),
            entry(OperatorKey::Translate, "T", "Translate", "Translate the text", s.translate),
            entry(OperatorKey::Ask, "A", "Ask", "Send what was said to the model as a question", s.ask),
            entry(OperatorKey::Followup, "F", "Follow-up", "Continue the Ask conversation", s.followup),
            entry(OperatorKey::Selection, "S", "Selection", "Include the selected text", s.selection),
            entry(OperatorKey::Alternative, "L", "Alternative LLM", "Use the alternative language model", s.alternative),
            entry(OperatorKey::Screenshot, "W", "Screenshot", "Send a screenshot of the app's window", s.screenshot),
            entry(OperatorKey::WindowText, "X", "Window text", "Send the text of the app's window", s.window_text),
            entry(OperatorKey::Clipboard, "C", "Clipboard", "Copy the result to the clipboard", s.clipboard),
            entry(OperatorKey::Input, "I", "Input", "Type the result into the focused input", s.focused_input),
        ]
    }

    /// 315-318.
    pub fn operators_tab_title(settings: &UntypeUISettings) -> String {
        match Self::operator_entries(settings).iter().filter(|entry| entry.is_on).count() {
            0 => "Operators".to_string(),
            count => format!("Operators · {count}"),
        }
    }

    /// The operators that are on, named; None when there are none ("No
    /// operators", dimmed) (337-345).
    pub fn operators_on(settings: &UntypeUISettings) -> Option<String> {
        let titles: Vec<&str> =
            Self::operator_entries(settings).iter().filter(|entry| entry.is_on).map(|entry| entry.title).collect();
        (!titles.is_empty()).then(|| titles.join(", "))
    }

    /// The choices of "Translate to": title and `translationPolicy` (358-362).
    /// The direction "opposite" is not among them.
    pub const TRANSLATION_TARGETS: [(&'static str, &'static str); 2] = [("English", "to-en"), ("Greek", "to-el")];

    /// The choices of the protocol mode: title and `protocolMode` (158-162).
    pub const PROTOCOL_MODES: [(&'static str, &'static str); 3] =
        [("Dictation", "dictation"), ("Agent", "agent-protocol"), ("Hybrid", "hybrid")];

    /// 56-76; a divider goes before Quit.
    pub const ACTION_ROWS: [MenuBarActionRow; 6] = [
        MenuBarActionRow {
            action: MenuBarPanelAction::History,
            title: "History",
            symbol: "clock.arrow.circlepath",
            shortcut: "⌘2",
            help: None,
        },
        MenuBarActionRow {
            action: MenuBarPanelAction::TranscriptionWindow,
            title: "Transcription window",
            symbol: "captions.bubble",
            shortcut: "⌘3",
            help: Some("The transcript of the meeting being recorded, live"),
        },
        MenuBarActionRow {
            action: MenuBarPanelAction::MeetingAssistant,
            title: "Meeting assistant",
            symbol: "sparkles",
            shortcut: "⌘4",
            help: Some("Ask about the meeting being recorded: the assistant reads its transcript and attachments"),
        },
        MenuBarActionRow {
            action: MenuBarPanelAction::NewConversation,
            title: "New conversation",
            symbol: "bubble.left.and.bubble.right",
            shortcut: "",
            help: Some("Forget the Ask conversation that Follow-up sends along"),
        },
        MenuBarActionRow {
            action: MenuBarPanelAction::Settings,
            title: "Settings…",
            symbol: "gearshape",
            shortcut: "⌘,",
            help: None,
        },
        MenuBarActionRow {
            action: MenuBarPanelAction::Quit,
            title: "Quit untype",
            symbol: "power",
            shortcut: "⌘Q",
            help: None,
        },
    ];
}

// ---- view logic of UntypeDesignSystem.swift ----

/// Swift `UntypeStatusTone` (25-41); its colours are in the GPUI crate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UntypeStatusTone {
    Ok,
    Warn,
    Recording,
    Accent,
    Off,
}

impl UntypeStatusTone {
    /// The dot of an `UntypeOperatorChip` (163).
    pub const fn chip(is_on: bool, is_recording: bool) -> Self {
        match (is_on, is_recording) {
            (false, _) => Self::Off,
            (true, true) => Self::Recording,
            (true, false) => Self::Accent,
        }
    }
}

/// Status tone helpers — translate runtime status strings into a tone enum so
/// every status surface in the app uses identical color semantics. Inputs are
/// the string values produced by `UntypeUISettings::refreshing_credential_status`.
pub enum UntypeStatusToneMap {}

impl UntypeStatusToneMap {
    fn has(status: &str, words: &[&str]) -> bool {
        let lower = swift_compat::lowercased(status);
        words.iter().any(|word| swift_compat::contains(&lower, word))
    }

    pub fn microphone(status: &str) -> UntypeStatusTone {
        if Self::has(status, &["grant", "ok", "authorized"]) {
            return UntypeStatusTone::Ok;
        }
        if Self::has(status, &["denied", "missing"]) {
            return UntypeStatusTone::Warn;
        }
        UntypeStatusTone::Off
    }

    pub fn accessibility(status: &str) -> UntypeStatusTone {
        // Before "trust": the status without the permission is "not trusted".
        if Self::has(status, &["not trusted"]) {
            return UntypeStatusTone::Warn;
        }
        if Self::has(status, &["trust", "granted", "ok"]) {
            return UntypeStatusTone::Ok;
        }
        if Self::has(status, &["denied", "missing"]) {
            return UntypeStatusTone::Warn;
        }
        UntypeStatusTone::Off
    }

    pub fn credential(status: &str) -> UntypeStatusTone {
        if Self::has(status, &["configured", "ok"]) {
            return UntypeStatusTone::Ok;
        }
        if Self::has(status, &["missing"]) {
            return UntypeStatusTone::Warn;
        }
        UntypeStatusTone::Off
    }

    pub const fn session(is_running: bool, is_hotkey_pressed: bool) -> UntypeStatusTone {
        if is_hotkey_pressed {
            return UntypeStatusTone::Recording;
        }
        if is_running {
            return UntypeStatusTone::Accent;
        }
        UntypeStatusTone::Off
    }

    pub fn audio(status: &str) -> UntypeStatusTone {
        if Self::has(status, &["active"]) {
            return UntypeStatusTone::Recording;
        }
        if Self::has(status, &["muted"]) {
            return UntypeStatusTone::Warn;
        }
        UntypeStatusTone::Off
    }
}

/// The bars of `UntypeWaveformView` (272-279), 0.1 to 1.
pub fn waveform_bars(bar_count: i64, seed: i64) -> Vec<f64> {
    (0..bar_count)
        .map(|i| {
            let x = (i + seed * 7) as f64 * 0.31;
            let v = x.sin() * 0.4 + (x * 2.3).sin() * 0.3 + (x * 0.5).sin() * 0.3;
            (v * 0.5 + 0.5).clamp(0.10, 1.0)
        })
        .collect()
}

// ---- view logic of MeetingAssistant.swift ----

/// Swift `UntypeAssistantWindowController` (694-732): the assistant window.
/// Opened from the menu-bar dropdown ("Meeting assistant", ⌘4) and from the
/// transcription window.
pub struct UntypeAssistantWindowController {
    model: Arc<MeetingAssistantModel>,
    window: KeptWindow,
}

impl UntypeAssistantWindowController {
    pub const SPEC: AppWindowSpec = AppWindowSpec {
        title: "Meeting assistant",
        width: 460.0,
        height: 620.0,
        min_size: Some((380.0, 300.0)),
        resizable: true,
        full_size_content: false,
        floating: false,
        frame_autosave_name: Some("untype.assistantWindow.v1"),
    };

    pub fn new(model: Arc<MeetingAssistantModel>, make: MakeAppWindow, app: Arc<dyn AppActivation>) -> Self {
        Self { model, window: KeptWindow::new(Self::SPEC, make, app) }
    }

    /// The user types in this window now.
    pub fn is_key(&self) -> bool {
        self.window.is_key()
    }

    pub fn show(&self) {
        self.window.window();
        self.model.start();
        self.window.show_on_active_desktop();
    }
}

/// The choice of the assistant's model: provider and model, from the
/// helper's catalog. In the assistant window and in Settings → Meetings
/// (736-805). The view's own state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MeetingAssistantModelPicker {
    pub provider: String,
    pub model_id: String,
}

impl MeetingAssistantModelPicker {
    /// The provider picker's rows after "Choose…" (""): title and id (744-749).
    pub fn providers(catalog: &MeetingAssistantCatalog) -> Vec<(String, String)> {
        catalog
            .providers
            .iter()
            .map(|provider| {
                let title =
                    if provider.configured { provider.name.clone() } else { format!("{} (no API key)", provider.name) };
                (title, provider.id.clone())
            })
            .collect()
    }

    /// The model picker's rows after "Choose…" (""): title and id (750-755).
    /// The picker is disabled while no provider is chosen.
    pub fn models(&self, catalog: &MeetingAssistantCatalog) -> Vec<(String, String)> {
        let provider = catalog.providers.iter().find(|provider| provider.id == self.provider);
        let models = provider.map(|provider| provider.models.as_slice()).unwrap_or_default();
        models
            .iter()
            .map(|item| {
                let title = if item.name == item.id { item.id.clone() } else { format!("{} ({})", item.name, item.id) };
                (title, item.id.clone())
            })
            .collect()
    }

    /// 795-797.
    pub fn is_current(&self, choice: Option<&MeetingAssistantChoice>) -> bool {
        choice.is_some_and(|choice| choice.provider == self.provider && choice.model == self.model_id)
    }

    /// "Use this model" (758-761).
    pub fn can_use(&self, choice: Option<&MeetingAssistantChoice>) -> bool {
        !(self.provider.is_empty() || self.model_id.is_empty() || self.is_current(choice))
    }

    /// The user (or `sync_from_choice`) picked a provider: a model that is
    /// not one of its models is forgotten (788-792).
    pub fn set_provider(&mut self, provider: &str, catalog: Option<&MeetingAssistantCatalog>) {
        if self.provider == provider {
            return;
        }
        self.provider = provider.to_string();
        let offered = catalog
            .and_then(|catalog| catalog.providers.iter().find(|offered| offered.id == provider))
            .is_some_and(|offered| offered.models.iter().any(|model| model.id == self.model_id));
        if !offered {
            self.model_id.clear();
        }
    }

    /// When the picker appears and when the model's choice changes (799-804).
    ///
    /// PORT-NOTE: SwiftUI tells `onChange(of: provider)` of this change too,
    /// so that a choice made before the catalog is there shows its provider
    /// and no model.
    pub fn sync_from_choice(
        &mut self,
        choice: Option<&MeetingAssistantChoice>,
        catalog: Option<&MeetingAssistantCatalog>,
    ) {
        if let Some(choice) = choice {
            self.model_id = choice.model.clone();
            self.set_provider(&choice.provider, catalog);
        }
    }

    /// "Now: …" (762-764).
    pub fn now_line(choice: Option<&MeetingAssistantChoice>) -> Option<String> {
        choice.map(|choice| format!("Now: {} / {}", choice.provider, choice.model))
    }
}

/// The rules of Swift's `UntypeAssistantView` (807-1000).
pub enum UntypeAssistantView {}

impl UntypeAssistantView {
    /// 857-862.
    pub fn header_text(state: &MeetingAssistantState) -> String {
        if !state.has_meeting {
            return "No meeting".to_string();
        }
        format!("{}{}", if state.is_recording { "Recording · " } else { "Ended · " }, state.meeting_name)
    }

    /// The button that opens the model picker (844).
    pub fn model_button(state: &MeetingAssistantState) -> &str {
        state.choice.as_ref().map_or("Choose a model", |choice| &choice.model)
    }

    /// Shown while there is no problem, no message and no answer (875-882, 912-919).
    pub fn empty_text(state: &MeetingAssistantState) -> &'static str {
        if !state.has_meeting {
            return "Start a meeting recording, then ask about it here.";
        }
        if state.is_recording {
            "Ask about the meeting while it goes on: what was said, what was decided, what an attachment shows."
        } else {
            "Ask about this meeting: what was said, what was decided, what an attachment shows."
        }
    }

    /// The question that Return sends (992-999): None, nothing is sent and
    /// the draft stays; else the draft is emptied and the text goes to `ask`.
    pub fn send(draft: &str, state: &MeetingAssistantState) -> Option<String> {
        if !Self::can_send(draft, state) || state.is_busy {
            return None;
        }
        Some(draft.to_string())
    }

    /// The send button (986).
    pub fn can_send(draft: &str, state: &MeetingAssistantState) -> bool {
        !swift_compat::trim_whitespaces_and_newlines(draft).is_empty() && state.has_meeting
    }
}

/// A piece of an answer with one look.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RenderedRun {
    pub text: String,
    /// `inlinePresentationIntent`: emphasized (1), strongly emphasized (2),
    /// code (4), strikethrough (32), soft break (64), line break (128),
    /// inline HTML (256), block HTML (512).
    pub intent: u64,
    pub link: Option<String>,
}

/// The answer with its inline Markdown (bold, italics, code, links);
/// lines and lists stay as written.
///
/// Swift `UntypeAssistantView.rendered(_:)` (956-959), also used for the
/// changes of a release (UntypeUpdater.swift 599).
pub fn rendered(text: &str) -> Vec<RenderedRun> {
    if text.is_empty() {
        return Vec::new();
    }
    autoreleasepool(|_| {
        let options = NSAttributedStringMarkdownParsingOptions::new();
        options.setInterpretedSyntax(NSAttributedStringMarkdownInterpretedSyntax::InlineOnlyPreservingWhitespace);
        let parsed = NSAttributedString::initWithMarkdownString_options_baseURL_error(
            NSAttributedString::alloc(),
            &NSString::from_str(text),
            Some(&options),
            None,
        );
        let Ok(parsed) = parsed else {
            return vec![RenderedRun { text: text.to_string(), ..Default::default() }];
        };
        let whole = parsed.string();
        let runs = std::cell::RefCell::new(Vec::<RenderedRun>::new());
        let block = RcBlock::new(
            |attributes: std::ptr::NonNull<NSDictionary<NSAttributedStringKey, AnyObject>>,
             range: NSRange,
             _stop: std::ptr::NonNull<objc2::runtime::Bool>| {
                // SAFETY: the dictionary is valid during the call; the names
                // are constants of Foundation and AppKit.
                let (intent, link) = unsafe {
                    let attributes = attributes.as_ref();
                    (
                        attributes.objectForKey(NSInlinePresentationIntentAttributeName),
                        attributes.objectForKey(NSLinkAttributeName),
                    )
                };
                let run = RenderedRun {
                    text: whole.substringWithRange(range).to_string(),
                    intent: intent
                        .and_then(|value| value.downcast::<NSNumber>().ok())
                        .map_or(0, |value| value.unsignedLongLongValue()),
                    link: link.and_then(|value| {
                        let url = value.downcast::<NSURL>().ok()?;
                        url.absoluteString().map(|text| text.to_string())
                    }),
                };
                let mut runs = runs.borrow_mut();
                match runs.last_mut() {
                    // Pieces that differ only in what is not shown.
                    Some(last) if last.intent == run.intent && last.link == run.link => last.text.push_str(&run.text),
                    _ => runs.push(run),
                }
            },
        );
        parsed.enumerateAttributesInRange_options_usingBlock(
            NSRange::new(0, parsed.length()),
            NSAttributedStringEnumerationOptions::empty(),
            &block,
        );
        drop(block);
        runs.into_inner()
    })
}

// ---- view logic of TranscriptionWindow.swift ----

/// Swift `UntypeTranscriptionWindowController` (308-342): the transcription
/// window, the transcript of the meeting being recorded, live. Opened from
/// the menu-bar dropdown ("Transcription window", ⌘3).
pub struct UntypeTranscriptionWindowController {
    window: KeptWindow,
}

impl UntypeTranscriptionWindowController {
    pub const SPEC: AppWindowSpec = AppWindowSpec {
        title: "Transcription",
        width: 540.0,
        height: 620.0,
        min_size: Some((500.0, 260.0)),
        resizable: true,
        full_size_content: false,
        floating: false,
        frame_autosave_name: Some("untype.transcriptionWindow.v1"),
    };

    /// The feed and "Ask" (`openAssistant`) go to the view, in `make`.
    pub fn new(make: MakeAppWindow, app: Arc<dyn AppActivation>) -> Self {
        Self { window: KeptWindow::new(Self::SPEC, make, app) }
    }

    pub fn show(&self) {
        self.window.show_on_active_desktop();
    }
}

/// The rules of Swift's `UntypeTranscriptionView` (344-735).
pub enum UntypeTranscriptionView {}

impl UntypeTranscriptionView {
    /// `@AppStorage`: the chosen `TranscriptionChannel`; `both` when none is stored (351).
    pub const CHANNEL_DEFAULTS_KEY: &'static str = "untype.transcriptionWindow.channel";
    /// `@AppStorage`: whether the window follows the recording; true when none is stored (355).
    pub const FOLLOW_DEFAULTS_KEY: &'static str = "untype.transcriptionWindow.follow";

    /// 363-365.
    pub fn channel(stored: Option<&str>) -> TranscriptionChannel {
        stored.and_then(TranscriptionChannel::from_raw).unwrap_or(TranscriptionChannel::Both)
    }

    /// 426-431.
    pub fn delete_title(pending: Option<&TranscriptionRow>) -> &'static str {
        if let Some(TranscriptionRow::Attachment(_)) = pending {
            return "Delete this attachment from the meeting?";
        }
        "Delete this line from the meeting?"
    }

    /// 433-438.
    pub fn delete_message(pending: Option<&TranscriptionRow>) -> &'static str {
        if let Some(TranscriptionRow::Attachment(_)) = pending {
            return "Its copy in the meeting folder is deleted and it leaves the list of attachments. The original is not touched.";
        }
        "It leaves the transcript and its files. The audio recording is not changed."
    }

    /// The Pause button's title, symbol and tool tip (451-464).
    pub fn pause_button(side: MeetingSide, is_paused: bool) -> (&'static str, &'static str, String) {
        let name = Self::name(side);
        if is_paused {
            ("Resume", "play.fill", format!("Resume capturing the {name}"))
        } else {
            (
                "Pause",
                "pause.fill",
                format!(
                    "Pause capturing the {name}: nothing of it is transcribed or saved until you resume. The other side goes on."
                ),
            )
        }
    }

    /// 507.
    pub fn copy_help(channel: TranscriptionChannel) -> String {
        format!("Copy what the window shows of the chosen side ({})", channel.title())
    }

    /// Copy is enabled (506).
    pub fn can_copy(feed: &MeetingTranscriptFeedState, channel: TranscriptionChannel) -> bool {
        !feed.lines_for(channel).is_empty()
    }

    /// Clear is enabled (515).
    pub fn can_clear(feed: &MeetingTranscriptFeedState) -> bool {
        !feed.rows(TranscriptionChannel::Both).is_empty()
    }

    /// The transcript has nothing to show, so `empty_text` is shown (531).
    pub fn is_empty(feed: &MeetingTranscriptFeedState, channel: TranscriptionChannel) -> bool {
        feed.rows(channel).is_empty() && feed.in_progress_sides(channel).is_empty()
    }

    /// The speaker of the words being spoken (556); their time is "…".
    pub fn in_progress_speaker(side: MeetingSide) -> &'static str {
        if side == MeetingSide::You { "You" } else { "Call" }
    }

    /// 676-689.
    pub fn empty_text(feed: &MeetingTranscriptFeedState, channel: TranscriptionChannel) -> String {
        if feed.is_recording {
            if feed.cleared_before > 0 {
                return "Cleared. New text will appear here; the meeting's files keep everything.".to_string();
            }
            if let Some(side) = Self::pausable_side(channel).filter(|side| feed.paused.contains(side)) {
                return format!("The {} is paused. Press Resume to capture it again.", Self::name(side));
            }
            let text =
                if channel == TranscriptionChannel::Both { "Listening…" } else { "Nothing from this side yet." };
            return text.to_string();
        }
        if feed.meeting_name.is_empty() {
            "Start a meeting recording to see its transcript here."
        } else {
            "Nothing from this side in the last recording."
        }
        .to_string()
    }

    /// 702.
    pub fn follow_label(follow: bool) -> &'static str {
        if follow { "In sync" } else { "Out of sync" }
    }

    /// The side the Pause button of the chosen tab acts on; none on Both.
    pub fn pausable_side(channel: TranscriptionChannel) -> Option<MeetingSide> {
        match channel {
            TranscriptionChannel::Both => None,
            TranscriptionChannel::Microphone => Some(MeetingSide::You),
            TranscriptionChannel::System => Some(MeetingSide::Call),
        }
    }

    /// Swift `name(of:)`.
    pub fn name(side: MeetingSide) -> &'static str {
        if side == MeetingSide::You { "microphone" } else { "system audio" }
    }

    /// 721-734.
    pub fn status_text(feed: &MeetingTranscriptFeedState) -> String {
        if let Some(note) = &feed.attach_note {
            return note.clone();
        }
        let attached = match feed.attachment_count() {
            0 => String::new(),
            count => format!(" · {count} attached"),
        };
        if feed.is_recording {
            let paused: Vec<&str> = [MeetingSide::You, MeetingSide::Call]
                .into_iter()
                .filter(|side| feed.paused.contains(side))
                .map(Self::name)
                .collect();
            if !paused.is_empty() {
                return format!("Recording · {} paused{attached} · {}", paused.join(" and "), feed.meeting_name);
            }
            return format!("Recording{attached} · {}", feed.meeting_name);
        }
        if feed.meeting_name.is_empty() {
            "Not recording".to_string()
        } else {
            format!("Ended{attached} · {}", feed.meeting_name)
        }
    }
}

/// The Copy button of the transcription window, which says so for a moment
/// after it copied (357, 500-507, 636-648).
pub struct TranscriptionCopyButton {
    this: Weak<Self>,
    /// Puts the text on the clipboard (`clearContents`, `setString`).
    copy: Arc<dyn Fn(&str) + Send + Sync>,
    after: After,
    copied: Mutex<bool>,
    observers: Observers,
}

/// Runs a block on the main thread after some seconds.
pub type After = Arc<dyn Fn(f64, Box<dyn FnOnce() + Send>) + Send + Sync>;

/// The delays used by the app.
pub fn main_after() -> After {
    Arc::new(|seconds, block| {
        dispatch_main_after(seconds, block);
    })
}

impl TranscriptionCopyButton {
    pub fn new(copy: Arc<dyn Fn(&str) + Send + Sync>, after: After) -> Arc<Self> {
        Arc::new_cyclic(|this| Self {
            this: this.clone(),
            copy,
            after,
            copied: Mutex::new(false),
            observers: Observers::new(),
        })
    }

    pub fn copied(&self) -> bool {
        *lock(&self.copied)
    }

    /// Title and symbol (502).
    pub fn label(&self) -> (&'static str, &'static str) {
        if self.copied() { ("Copied", "checkmark") } else { ("Copy", "doc.on.doc") }
    }

    pub fn observe(&self, callback: Arc<dyn Fn() + Send + Sync>) -> ObserverToken {
        self.observers.observe(callback)
    }

    fn set_copied(&self, copied: bool) {
        *lock(&self.copied) = copied;
        self.observers.changed();
    }

    /// Copies the finished sentences of the chosen side to the clipboard.
    ///
    /// PORT-NOTE: as in Swift, the first of two quick copies takes the word
    /// "Copied" of the second away too.
    pub fn copy(&self, feed: &MeetingTranscriptFeedState, channel: TranscriptionChannel) {
        let text = feed.text(channel);
        if text.is_empty() {
            return;
        }
        (self.copy)(&text);
        self.set_copied(true);
        let me = self.this.clone();
        (self.after)(
            1.5,
            Box::new(move || {
                if let Some(this) = me.upgrade() {
                    this.set_copied(false);
                }
            }),
        );
    }
}

/// The rules of Swift's `TranscriptionAttachmentRow` (739-849).
pub enum TranscriptionAttachmentRow {}

impl TranscriptionAttachmentRow {
    /// 822-829.
    pub fn title(attachment: &MeetingAttachment) -> String {
        match attachment.kind {
            MeetingAttachmentKind::Image => {
                format!("Picture · {}×{}", attachment.width.unwrap_or(0), attachment.height.unwrap_or(0))
            }
            MeetingAttachmentKind::Text => format!("Text · {} characters", attachment.characters.unwrap_or(0)),
            MeetingAttachmentKind::File => "File".to_string(),
            MeetingAttachmentKind::Folder => "Folder".to_string(),
        }
    }

    /// The start of an attached text (844-845); None when it cannot be read.
    pub fn text_preview(file: &Path) -> Option<String> {
        swift_compat::read_string(file).ok().map(|text| swift_compat::prefix(&text, 400).to_string())
    }
}

// ---- view logic of UntypeUpdater.swift ----

/// Swift `UntypeUpdateWindowController` (550-584). The offer: a small window,
/// never in the way of a dictation.
pub struct UntypeUpdateWindowController {
    window: KeptWindow,
}

impl UntypeUpdateWindowController {
    pub const SPEC: AppWindowSpec = AppWindowSpec {
        title: "untype update",
        width: 460.0,
        height: 420.0,
        min_size: None,
        resizable: false,
        full_size_content: false,
        floating: true,
        frame_autosave_name: None,
    };

    pub fn new(make: MakeAppWindow, app: Arc<dyn AppActivation>) -> Self {
        Self { window: KeptWindow::new(Self::SPEC, make, app) }
    }

    pub fn show(&self) {
        let window = self.window.window();
        // In front, without taking the keyboard from the app in use.
        window.move_to_active_space();
        window.order_front_regardless();
    }

    pub fn close(&self) {
        if let Some(window) = self.window.existing() {
            window.close();
        }
    }
}

/// The rules of Swift's `UntypeUpdateView` (586-661),
/// `UntypeUpdateSettingsRows` (664-694) and `UntypeUpdateMenuRow`
/// (UntypeMenuBarPanel.swift 455-472).
pub enum UntypeUpdateView {}

impl UntypeUpdateView {
    /// 593; without a release the window says "untype is up to date.".
    pub fn headline(release: &UntypeRelease) -> String {
        format!("untype {} · build {} is available", release.version, release.build)
    }

    /// 595.
    pub fn current_line() -> String {
        format!("You have {}.", UntypeAppVersion::current().label())
    }

    /// Skip, Later and Install are disabled (635-640).
    pub fn is_installing(phase: &UntypeUpdatePhase) -> bool {
        matches!(phase, UntypeUpdatePhase::Installing(_))
    }

    /// The line above the buttons (642-659): installing (with a spinner) and
    /// failed (with a warning sign) say their message.
    pub fn status(phase: &UntypeUpdatePhase) -> &str {
        match phase {
            UntypeUpdatePhase::Installing(message) | UntypeUpdatePhase::Failed(message) => message,
            _ => {
                "The download is checked against the release's checksum and this app's own signature before anything is replaced. untype restarts; your settings and permissions stay."
            }
        }
    }

    /// The row in Settings → General → Updates (681-693).
    pub fn settings_status(can_update: bool, phase: &UntypeUpdatePhase, release: Option<&UntypeRelease>) -> String {
        if !can_update {
            return "This copy of untype is not an installed app".to_string();
        }
        match phase {
            UntypeUpdatePhase::Checking => "Looking…".to_string(),
            UntypeUpdatePhase::Available => release.map_or_else(
                || "A new version is available".to_string(),
                |release| format!("Build {} is available", release.build),
            ),
            UntypeUpdatePhase::Installing(message) | UntypeUpdatePhase::Failed(message) => message.clone(),
            UntypeUpdatePhase::UpToDate => {
                format!("untype is up to date ({})", UntypeAppVersion::current().label())
            }
            UntypeUpdatePhase::Idle => format!("untype {}", UntypeAppVersion::current().label()),
        }
    }

    /// The row in the dropdown while a newer build waits to be installed.
    pub fn menu_row(is_update_available: bool, release: Option<&UntypeRelease>) -> Option<String> {
        release
            .filter(|_| is_update_available)
            .map(|release| format!("Build {} is available — update…", release.build))
    }
}
