//! Port of Sources/UntypeMac/NativeUntypeUILauncher.swift — UntypeOverlayController,
//! UntypeOverlayHostingView, UntypeOverlayChipFrames (lines 4438–5207), the
//! rules inside the views of the file (3714–4436, 5209–6701) and those of
//! UntypeAppDelegate (54–339)
//!
//! Also `CaretIndicatorController` of Sources/UntypeMac/CaretIndicator.swift (193–295).
// PORT-NOTE: what the GPUI crate draws from this file.
//
// NativeUntypeUILauncher.swift:
// - `UntypeOverlayView` (5210-6025): [`UntypeOverlayController::view`] gives an
//   [`OverlayView`] with every rule of the view (`content`, `shown_operators`,
//   `chip_opacity`, `tooltip`, `tray_status`, `offered_translation_choices`,
//   …); every frame the traces of the controller, [`level_bars`],
//   [`trace_points`], [`pulsing_dot_opacity`]; the frames of the chips go to
//   [`UntypeOverlayController::set_chip_frames`], the mouse events of the
//   panel to [`UntypeOverlayMouse`];
// - `UntypeRootView` (3715-4436): [`UntypeRootView`];
// - `UntypeCredentialsEditorView` (6030-6197): [`UntypeCredentialsEditor`];
// - `UntypeOnboardingView` (6200-6596): [`UntypeOnboardingView`];
// - `UntypeMiniView` (6601-6701): [`UntypeMiniView`].
// - `UntypeAppDelegate` (54-339): [`UntypeAppWindowRules`], [`main_menu`].
//   PORT-NOTE: `NativeUntypeUILauncher` and `NativeUntypeUIApplication`
//   (10-43) only start AppKit, and the wiring of the delegate (73-197,
//   200-207, 273-279) needs `UntypeUIModel`: both are for the app crate.
//
// CaretIndicator.swift:
// - `CaretIndicatorView` (299-334): [`caret_indicator_line`].

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use dispatch2::MainThreadBound;
use jiff::Timestamp;
use objc2::MainThreadMarker;
use objc2_core_foundation::{CGFloat, CGPoint, CGRect, CGSize};
use objc2_foundation::{NSString, NSUserDefaults};
use untype_core::protocol_state_machine::OperatorKey;
use untype_core::resolved_config::TranslationPolicy;
use untype_core::settings_deep_links::{UntypeSettingsDeepLink, UntypeSettingsDeepLinkPane};
use untype_core::swift_compat;
use untype_core::untype_ui_timeline::UntypeUILivePartial;

use crate::caret_indicator::{CaretIndicatorLayout, CaretLocator};
use crate::main_queue::{dispatch_main, dispatch_main_after};
use crate::observable::{ObserverToken, Observers};
use crate::untype_hotkey_descriptor::operator_key_for_hotkey_key;
use crate::untype_menu_bar_controller::{UntypeStatusTone, UntypeStatusToneMap};
use crate::untype_overlay_layout::{
    UntypeOverlayLayout, UntypeOverlayOperators, UntypeOverlaySummary, UntypeWaveform, UntypeWaveformBuffer,
};
use crate::untype_return_escape_key_tap::UntypeReturnEscapeKeyTap;
use crate::untype_ui_settings::{UntypeOverlayPosition, UntypeUISettings, UntypeUISettingsPatch};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Swift `Float.pi`: rounded towards zero, unlike Rust's.
const FLOAT_PI: f32 = f32::from_bits(0x4049_0fda);

/// An `NSScreen`, in AppKit's coordinates (origin bottom-left of the first).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenInfo {
    /// The same for the same screen (its `NSScreenNumber`).
    pub id: u32,
    pub frame: CGRect,
    pub visible_frame: CGRect,
}

/// `rect.contains(point)`: the far edges are outside. The size is not negative.
pub(crate) fn contains(rect: CGRect, point: CGPoint) -> bool {
    let (min, size) = (rect.origin, rect.size);
    point.x >= min.x && point.x < min.x + size.width && point.y >= min.y && point.y < min.y + size.height
}

/// `rect.insetBy(dx: -by, dy: -by)`.
fn grown(rect: CGRect, by: CGFloat) -> CGRect {
    CGRect::new(
        CGPoint::new(rect.origin.x - by, rect.origin.y - by),
        CGSize::new(rect.size.width + 2.0 * by, rect.size.height + 2.0 * by),
    )
}

/// `NSScreen.screens.first { $0.frame.contains(mouse) } ?? NSScreen.main`.
pub fn screen_under_mouse(
    mouse: CGPoint,
    screens: &[ScreenInfo],
    main: impl FnOnce() -> Option<ScreenInfo>,
) -> Option<ScreenInfo> {
    screens.iter().find(|screen| contains(screen.frame, mouse)).copied().or_else(main)
}

/// Ends a timer; nothing happens when it has ended.
pub type Cancel = Arc<dyn Fn() + Send + Sync>;

/// Calls `tick` on the main thread every `seconds` until it is cancelled
/// (`Timer(timeInterval:repeats: true)` in the common modes).
///
/// PORT-NOTE: each wait starts when the call before it is over, where a
/// `Timer` keeps to a fixed grid.
pub fn main_every(seconds: f64, tick: Arc<dyn Fn() + Send + Sync>) -> Cancel {
    fn next(seconds: f64, tick: Arc<dyn Fn() + Send + Sync>, stopped: Arc<AtomicBool>) {
        dispatch_main_after(seconds, move || {
            if !stopped.load(Ordering::SeqCst) {
                tick();
                next(seconds, tick, stopped);
            }
        });
    }
    let stopped = Arc::new(AtomicBool::new(false));
    next(seconds, tick, stopped.clone());
    Arc::new(move || stopped.store(true, Ordering::SeqCst))
}

/// What the overlay uses of `UntypeUIModel`.
///
/// PORT-NOTE: the model is ported in `untype_ui_model.rs`; the lines are
/// those of NativeUntypeUILauncher.swift where the overlay uses it.
pub trait UntypeOverlayModel: Send + Sync {
    fn settings(&self) -> UntypeUISettings;
    /// `canReshapeSession` (592, used at 5138).
    fn can_reshape_session(&self) -> bool;
    /// `update(_:)` (5141).
    fn update(&self, patch: UntypeUISettingsPatch);
    /// `toggleOperator(_:)` (5127).
    fn toggle_operator(&self, key: OperatorKey);
    /// `togglePinnedOperator(_:)` (5118).
    fn toggle_pinned_operator(&self, letter: &str);
    /// `setOverlayPosition(_:)` (4931, 4939).
    fn set_overlay_position(&self, position: Option<UntypeOverlayPosition>);
    /// `microphoneWaveform` (476, used at 5021): None without a session.
    fn microphone_waveform(&self) -> Option<Arc<UntypeWaveformBuffer>>;
    /// `meetingRecorder.micWaveform` and `.callWaveform` (5047-5048).
    fn meeting_waveforms(&self) -> (Arc<UntypeWaveformBuffer>, Arc<UntypeWaveformBuffer>);
    /// `meetingNamer.waveform` (4763).
    fn naming_waveform(&self) -> Arc<UntypeWaveformBuffer>;
    /// `finishMeetingNaming()` (4748).
    fn finish_meeting_naming(&self);
    /// `cancelMeetingNaming()` (4757).
    fn cancel_meeting_naming(&self);
    /// `recordRemindedMeeting()` (4696).
    fn record_reminded_meeting(&self);
    /// `dismissReminder()` (4700).
    fn dismiss_reminder(&self);
    /// `toggleMeetingRecording()` (5066).
    fn toggle_meeting_recording(&self);
    /// `attachClipboardToMeeting()` (5153).
    fn attach_clipboard_to_meeting(&self);
    /// `showSettingsWindow?(nil)` (5145).
    fn show_settings_window(&self);
    /// `showTranscriptionWindow?()` (5149).
    fn show_transcription_window(&self);
}

/// The overlay's window (an `NSPanel`, 4970-4998): borderless, not
/// activating, transparent, without a shadow, at the level of the status bar
/// on every Space; it never becomes key.
pub trait OverlayPanel: Send + Sync {
    fn is_visible(&self) -> bool;
    fn alpha_value(&self) -> CGFloat;
    fn set_alpha_value(&self, alpha: CGFloat);
    fn frame(&self) -> CGRect;
    /// `setFrame(_:display: true)`.
    fn set_frame(&self, frame: CGRect);
    fn set_frame_origin(&self, origin: CGPoint);
    /// The id of `panel.screen`: the one it is mostly on.
    fn screen(&self) -> Option<u32>;
    fn order_front_regardless(&self);
    /// `orderOut(nil)`.
    fn order_out(&self);
    fn close(&self);
    fn ignores_mouse_events(&self) -> bool;
    fn set_ignores_mouse_events(&self, ignores: bool);
}

/// Return and Esc caught while a meeting is named.
pub trait NamingKeys: Send + Sync {
    /// False when macOS does not allow it: the buttons still work.
    fn start(&self) -> bool;
    fn stop(&self);
}

/// The key tap, on the main thread.
struct NamingKeyTap(MainThreadBound<UntypeReturnEscapeKeyTap>);

impl NamingKeys for NamingKeyTap {
    fn start(&self) -> bool {
        MainThreadMarker::new().is_some_and(|main_thread| self.0.get(main_thread).start(main_thread))
    }

    fn stop(&self) {
        if let Some(main_thread) = MainThreadMarker::new() {
            self.0.get(main_thread).stop();
        }
    }
}

/// The AppKit calls of the overlay.
pub trait OverlaySystem: Send + Sync {
    /// A new panel with the overlay's view, not yet on screen: `size` big,
    /// ignoring the mouse.
    fn make_panel(&self, controller: &Arc<UntypeOverlayController>, size: CGSize) -> Arc<dyn OverlayPanel>;
    /// `NSEvent.mouseLocation`.
    fn mouse_location(&self) -> CGPoint;
    /// `NSScreen.screens`.
    fn screens(&self) -> Vec<ScreenInfo>;
    /// `NSScreen.main`.
    fn main_screen(&self) -> Option<ScreenInfo>;

    /// `UntypeReturnEscapeKeyTap(onKey)`; None off the main thread.
    fn make_naming_keys(&self, on_key: Arc<dyn Fn(bool) + Send + Sync>) -> Option<Arc<dyn NamingKeys>> {
        let main_thread = MainThreadMarker::new()?;
        Some(Arc::new(NamingKeyTap(MainThreadBound::new(UntypeReturnEscapeKeyTap::new(on_key), main_thread))))
    }

    /// `dispatchToUI`.
    fn dispatch(&self, block: Box<dyn FnOnce() + Send>) {
        dispatch_main(block);
    }

    /// Runs `block` on the main thread after `seconds`.
    fn after(&self, seconds: f64, block: Box<dyn FnOnce() + Send>) -> Cancel {
        let timer = dispatch_main_after(seconds, block);
        Arc::new(move || timer.cancel())
    }

    /// See [`main_every`].
    fn every(&self, seconds: f64, tick: Arc<dyn Fn() + Send + Sync>) -> Cancel {
        main_every(seconds, tick)
    }
}

/// The processing line next to the text caret, [`CaretIndicatorController`].
pub trait ProcessingLine: Send + Sync {
    fn start(&self);
    fn stop(&self);
    /// Told when the line appears or disappears.
    fn set_on_visibility_change(&self, handler: Option<Arc<dyn Fn(bool) + Send + Sync>>);
}

type Action = Arc<dyn Fn() + Send + Sync>;

/// The published properties of [`UntypeOverlayController`].
#[derive(Clone)]
pub struct UntypeOverlayState {
    /// "idle", "recording", "finalizing", "notice", "naming" or "reminder".
    pub phase: String,
    /// The processing line is at the caret, so the overlay does not draw it.
    pub processing_shown_at_caret: bool,
    /// A short message shown in place of the waveform (selection hotkey
    /// refusals); nil during push-to-talk.
    pub notice: Option<String>,
    /// Counts the changes of the operators and of the theme.
    pub operator_version: i64,
    /// The chip under the mouse (its letter), for its tooltip; nil when the
    /// mouse is elsewhere.
    pub hovered_chip: Option<String>,
    /// The mouse is over the overlay (anywhere in its frame): the idle
    /// overlay brightens its chips and shows the drag handle.
    pub pointer_inside: bool,
    /// Start of the meeting being recorded (nil: none): the idle overlay
    /// then draws the meeting audio in red and stays on screen.
    pub meeting_start: Option<Timestamp>,
    /// The hover tray is open: it opens when the mouse is on an operator
    /// chip of the idle overlay and closes when the mouse leaves the overlay
    /// (or ⏺ starts a meeting, so the red trace shows at once). The empty
    /// area above the chips never opens it, so it stays click-through.
    pub tray_open: bool,
    /// What a click on the notice does (nil: the notice is not clickable).
    pub notice_action: Option<Action>,
    /// The second line of a link notice (the meeting's name).
    pub notice_detail: Option<String>,
    /// Name / Rename on the saved card (nil: no such button).
    pub notice_rename_action: Option<Action>,
    /// That button's word: "Name" until the meeting has a name, then "Rename".
    pub notice_rename_label: String,
    /// The words heard so far while naming a meeting.
    pub naming_heard: String,
    /// The calendar meeting the "starting now" card is about (nil: no card).
    pub reminder_meeting_id: Option<String>,
    pub reminder_caption: String,
    pub reminder_title: String,
    pub reminder_detail: String,
    /// Listening has ended; the name is being made from the words.
    pub naming_working: bool,
    /// Cancel was chosen; the listening is being closed.
    pub naming_cancelling: bool,
    /// Return confirms and Esc cancels while naming (the keys are caught).
    pub naming_keys_active: bool,
    /// A hands-free dictation turn: how to finish it, over the trace.
    pub hands_free_hint: Option<String>,
}

impl Default for UntypeOverlayState {
    fn default() -> Self {
        Self {
            phase: "idle".to_string(),
            processing_shown_at_caret: false,
            notice: None,
            operator_version: 0,
            hovered_chip: None,
            pointer_inside: false,
            meeting_start: None,
            tray_open: false,
            notice_action: None,
            notice_detail: None,
            notice_rename_action: None,
            notice_rename_label: "Name".to_string(),
            naming_heard: String::new(),
            reminder_meeting_id: None,
            reminder_caption: "Starting now".to_string(),
            reminder_title: String::new(),
            reminder_detail: String::new(),
            naming_working: false,
            naming_cancelling: false,
            naming_keys_active: false,
            hands_free_hint: None,
        }
    }
}

/// The automatic gain of one trace.
#[derive(Clone, Copy)]
struct TraceGain {
    displayed: f32,
    last_update: Option<f64>,
}

impl TraceGain {
    const START: Self = Self { displayed: 1.0, last_update: None };

    fn elapsed(&mut self, time: f64) -> f64 {
        self.last_update.replace(time).map_or(0.0, |last| time - last)
    }

    fn apply(&mut self, mut samples: Vec<f32>, elapsed: f64) -> Vec<f32> {
        let peak = samples.iter().fold(0.0f32, |peak, sample| peak.max(sample.abs()));
        self.displayed = UntypeWaveform::smoothed(self.displayed, UntypeWaveform::gain(peak), elapsed);
        for sample in &mut samples {
            *sample = (*sample * self.displayed).clamp(-1.0, 1.0);
        }
        samples
    }
}

struct Inner {
    published: UntypeOverlayState,
    panel: Option<Arc<dyn OverlayPanel>>,
    hide_timer: Option<Cancel>,
    trace: TraceGain,
    naming_trace: TraceGain,
    meeting_trace: TraceGain,
    /// Frames of the chips in the overlay (top-left origin), reported by
    /// the view.
    chip_frames: BTreeMap<String, CGRect>,
    /// Follows the mouse while the panel is on screen.
    mouse_timer: Option<Cancel>,
    /// A drag of the handle in progress: where the mouse and the panel
    /// started.
    drag_start: Option<(CGPoint, CGPoint)>,
}

/// The push-to-talk overlay: when it is shown and hidden, where it is, what
/// is under the mouse, and the cards it shows.
///
/// Main thread (`@MainActor`). The model, the panel and the observers are
/// called with no lock held.
pub struct UntypeOverlayController {
    this: Weak<Self>,
    model: Weak<dyn UntypeOverlayModel>,
    system: Arc<dyn OverlaySystem>,
    layout: UntypeOverlayLayout,
    /// Shown while finalizing, where the focused control reports its caret.
    caret_indicator: Arc<dyn ProcessingLine>,
    naming_keys: Option<Arc<dyn NamingKeys>>,
    inner: Mutex<Inner>,
    observers: Observers,
}

impl UntypeOverlayController {
    /// The key of the hover tray (the idle overlay's draggable background)
    /// in `hovered_chip`: the whole idle panel outside its chips and controls.
    pub const HANDLE_KEY: &'static str = "tray";
    /// Keys of the tray's controls in `chip_frames`/`hovered_chip`.
    pub const SETTINGS_KEY: &'static str = "settings";
    pub const TRANSCRIPTION_KEY: &'static str = "transcription";
    pub const ATTACH_KEY: &'static str = "attach";
    pub const MEETING_KEY: &'static str = "meeting";
    pub const NOTICE_KEY: &'static str = "notice";
    pub const RENAME_KEY: &'static str = "rename";
    pub const NAMING_DONE_KEY: &'static str = "naming.done";
    pub const NAMING_CANCEL_KEY: &'static str = "naming.cancel";
    pub const REMINDER_RECORD_KEY: &'static str = "reminder.record";
    pub const REMINDER_DISMISS_KEY: &'static str = "reminder.dismiss";
    pub const TRANSLATION_KEY_PREFIX: &'static str = "translate:";
    /// The pin shown on a hovered chip: `pin:R`.
    pub const PIN_KEY_PREFIX: &'static str = "pin:";

    pub fn new(
        model: Weak<dyn UntypeOverlayModel>,
        system: Arc<dyn OverlaySystem>,
        caret_indicator: Arc<dyn ProcessingLine>,
    ) -> Arc<Self> {
        let controller = Arc::new_cyclic(|this: &Weak<Self>| {
            let (me, keys_system) = (this.clone(), system.clone());
            // Called inside the tap, which waits for the answer: the work
            // comes after it.
            let naming_keys = system.make_naming_keys(Arc::new(move |confirm| {
                let me = me.clone();
                keys_system.dispatch(Box::new(move || {
                    let Some(this) = me.upgrade() else {
                        return;
                    };
                    if confirm {
                        this.finish_naming();
                    } else {
                        this.cancel_naming();
                    }
                }));
            }));
            Self {
                this: this.clone(),
                model,
                system,
                layout: UntypeOverlayLayout::default(),
                caret_indicator,
                naming_keys,
                inner: Mutex::new(Inner {
                    published: UntypeOverlayState::default(),
                    panel: None,
                    hide_timer: None,
                    trace: TraceGain::START,
                    naming_trace: TraceGain::START,
                    meeting_trace: TraceGain::START,
                    chip_frames: BTreeMap::new(),
                    mouse_timer: None,
                    drag_start: None,
                }),
                observers: Observers::new(),
            }
        });
        let me = Arc::downgrade(&controller);
        controller.caret_indicator.set_on_visibility_change(Some(Arc::new(move |visible| {
            if let Some(this) = me.upgrade() {
                this.publish(|state| state.processing_shown_at_caret = visible);
                this.apply_panel_visibility();
            }
        })));
        controller
    }

    /// A copy of the published properties.
    pub fn state(&self) -> UntypeOverlayState {
        lock(&self.inner).published.clone()
    }

    pub fn observe(&self, callback: Arc<dyn Fn() + Send + Sync>) -> ObserverToken {
        self.observers.observe(callback)
    }

    fn publish<T>(&self, change: impl FnOnce(&mut UntypeOverlayState) -> T) -> T {
        let result = change(&mut lock(&self.inner).published);
        self.observers.changed();
        result
    }

    fn panel(&self) -> Option<Arc<dyn OverlayPanel>> {
        lock(&self.inner).panel.clone()
    }

    fn is_panel_visible(&self) -> bool {
        self.panel().is_some_and(|panel| panel.is_visible())
    }

    fn is_phase(&self, phase: &str) -> bool {
        lock(&self.inner).published.phase == phase
    }

    fn settings(&self) -> Option<UntypeUISettings> {
        self.model.upgrade().map(|model| model.settings())
    }

    fn is_always_visible(&self) -> bool {
        self.settings().is_some_and(|settings| settings.overlay_always_visible)
    }

    /// Kept on screen while idle: by the setting, or during a meeting.
    fn stays_on_screen(&self) -> bool {
        self.is_always_visible() || lock(&self.inner).published.meeting_start.is_some()
    }

    fn set_phase(&self, phase: &str) {
        self.publish(|state| state.phase = phase.to_string());
        // Return and Esc belong to the app in front again as soon as
        // the overlay stops listening to a meeting's name.
        if phase != "naming" {
            self.stop_naming_keys();
        }
    }

    fn stop_naming_keys(&self) {
        if let Some(keys) = &self.naming_keys {
            keys.stop();
        }
        self.publish(|state| state.naming_keys_active = false);
    }

    /// While the processing line is at the caret, the overlay steps back:
    /// invisible, or (kept on screen) its idle look.
    fn apply_panel_visibility(&self) {
        let at_caret = {
            let inner = lock(&self.inner);
            inner.published.phase == "finalizing" && inner.published.processing_shown_at_caret
        };
        let alpha: CGFloat = if at_caret && !self.is_always_visible() { 0.0 } else { 1.0 };
        if let Some(panel) = self.panel()
            && panel.alpha_value() != alpha
        {
            panel.set_alpha_value(alpha);
        }
    }

    fn update_caret_indicator(&self) {
        if self.is_phase("finalizing") {
            self.caret_indicator.start();
        } else {
            self.caret_indicator.stop();
        }
        self.apply_panel_visibility();
    }

    fn cancel_hide_timer(&self) {
        let timer = lock(&self.inner).hide_timer.take();
        if let Some(cancel) = timer {
            cancel();
        }
    }

    fn clear_cards(state: &mut UntypeOverlayState) {
        state.notice = None;
        state.notice_action = None;
        state.notice_rename_action = None;
        state.notice_detail = None;
        state.reminder_meeting_id = None;
    }

    /// Shows the push-to-talk pill. The text itself goes to the focused
    /// control; the pill only shows the phase and the microphone waveform.
    pub fn show(&self, phase: &str) {
        self.cancel_hide_timer();
        self.set_phase(phase);
        self.publish(Self::clear_cards);
        // The handle exists only while idle: a drag cut short by a turn
        // ends where the panel is.
        let dragging = lock(&self.inner).drag_start.is_some();
        if phase != "idle" && dragging {
            self.end_drag();
        }
        self.show_panel();
        self.update_caret_indicator();
    }

    fn show_panel(&self) {
        let panel = self.panel();
        if let Some(panel) = panel.as_ref().filter(|panel| panel.is_visible()) {
            // Kept on screen while idle: follow the screen under the mouse,
            // unless the user placed it.
            if self.saved_frame().is_none()
                && let Some(screen) = self.overlay_screen()
                && panel.screen() != Some(screen.id)
            {
                panel.set_frame(self.layout.panel_frame(screen.visible_frame));
            }
            return;
        }
        // A fresh panel on every appearance: a long-lived hidden panel can
        // be left pinned to a single Space by the window server (seen with
        // the HyprMac window manager), and `orderFrontRegardless` then
        // shows it only on that Space despite `.canJoinAllSpaces`. A newly
        // created panel always joins every Space.
        if let Some(panel) = panel {
            panel.close();
        }
        {
            let mut inner = lock(&self.inner);
            inner.panel = None;
            inner.trace = TraceGain::START;
        }
        let Some(this) = self.this.upgrade() else {
            return;
        };
        let panel = self.system.make_panel(&this, self.overlay_size());
        lock(&self.inner).panel = Some(panel.clone());
        let frame = self
            .saved_frame()
            .or_else(|| self.overlay_screen().map(|screen| self.layout.panel_frame(screen.visible_frame)));
        if let Some(frame) = frame {
            panel.set_frame(frame);
        }
        panel.order_front_regardless();
        self.start_following_mouse();
    }

    /// Settings → General → "Keep overlay visible": shows the idle
    /// overlay, or hides it when it is idle.
    pub fn apply_always_visible(&self) {
        if !self.is_phase("idle") {
            return;
        }
        if self.stays_on_screen() {
            self.show("idle");
        } else {
            self.hide_now();
        }
    }

    pub fn refresh_operators(&self) {
        self.publish(|state| state.operator_version += 1);
    }

    /// Shown over the recording trace while a tapped turn records
    /// hands-free; nil removes it.
    pub fn set_hands_free_hint(&self, hint: Option<&str>) {
        let changed = lock(&self.inner).published.hands_free_hint.as_deref() != hint;
        if changed {
            self.publish(|state| state.hands_free_hint = hint.map(str::to_string));
        }
    }

    /// A meeting recording started (its start) or ended (nil).
    ///
    /// Swift `setMeeting(start:)`.
    pub fn set_meeting(&self, start: Option<Timestamp>) {
        self.publish(|state| {
            state.meeting_start = start;
            if start.is_some() {
                state.tray_open = false;
            }
        });
        lock(&self.inner).meeting_trace = TraceGain::START;
        if start.is_some() {
            if !self.is_panel_visible() {
                self.show("idle");
            }
        } else if self.is_phase("idle") && !self.is_always_visible() {
            self.hide_now();
        }
    }

    pub fn refresh_theme(&self) {
        self.publish(|state| state.operator_version += 1);
    }

    /// Shows the pill with `text` (and the operator chips) for a moment;
    /// with an `action`, the pill is a link that runs it.
    pub fn show_notice(&self, notice: OverlayNotice) {
        self.show("notice");
        self.publish(|state| {
            state.notice = Some(notice.text);
            state.notice_detail = notice.detail;
            state.notice_action = notice.action;
            state.notice_rename_action = notice.rename_action;
            state.notice_rename_label = notice.rename_label;
        });
        self.hide_after(notice.seconds);
    }

    /// The Name / Rename button.
    pub fn perform_rename_action(&self) {
        let action = lock(&self.inner).published.notice_rename_action.clone();
        if let Some(action) = action {
            action();
        }
    }

    /// A meeting of the calendar starts: its name, Record and Dismiss. The
    /// model takes the card away (recorded, dismissed, or no longer due).
    pub fn show_reminder(&self, id: &str, caption: &str, title: &str, detail: &str) {
        self.publish(|state| state.tray_open = false);
        self.show("reminder");
        self.publish(|state| {
            state.reminder_caption = caption.to_string();
            state.reminder_title = title.to_string();
            state.reminder_detail = detail.to_string();
            state.reminder_meeting_id = Some(id.to_string());
        });
    }

    /// Swift `reminderMeetingID`.
    pub fn reminder_meeting_id(&self) -> Option<String> {
        lock(&self.inner).published.reminder_meeting_id.clone()
    }

    pub fn update_reminder_caption(&self, caption: &str) {
        let changed = lock(&self.inner).published.reminder_caption != caption;
        if changed {
            self.publish(|state| state.reminder_caption = caption.to_string());
        }
    }

    pub fn record_reminder(&self) {
        if let Some(model) = self.model.upgrade() {
            model.record_reminded_meeting();
        }
    }

    pub fn dismiss_reminder(&self) {
        if let Some(model) = self.model.upgrade() {
            model.dismiss_reminder();
        }
    }

    /// Listening to the spoken name of a meeting: stays until it ends.
    /// Return confirms and Esc cancels, like the card's two buttons.
    pub fn show_naming(&self) {
        self.show("naming");
        self.publish(|state| {
            state.naming_heard.clear();
            state.naming_working = false;
            state.naming_cancelling = false;
        });
        lock(&self.inner).naming_trace = TraceGain::START;
        let active = self.naming_keys.as_ref().is_some_and(|keys| keys.start());
        self.publish(|state| state.naming_keys_active = active);
    }

    /// The words recognized so far, shown on the naming card as they come.
    pub fn set_naming_heard(&self, text: &str) {
        let changed = {
            let state = &lock(&self.inner).published;
            state.phase == "naming" && !state.naming_working && state.naming_heard != text
        };
        if changed {
            self.publish(|state| state.naming_heard = text.to_string());
        }
    }

    /// Listening is over: the card keeps the words and says the name is
    /// being made (until the saved card replaces it).
    pub fn show_naming_working(&self, heard: &str) {
        if !self.is_phase("naming") {
            self.show("naming");
        }
        self.publish(|state| {
            state.naming_heard = heard.to_string();
            state.naming_cancelling = false;
        });
        self.begin_naming_work();
        self.hide_after(30.0);
    }

    fn begin_naming_work(&self) {
        self.publish(|state| state.naming_working = true);
        self.stop_naming_keys();
    }

    fn is_listening_to_name(&self) -> bool {
        let state = &lock(&self.inner).published;
        state.phase == "naming" && !state.naming_working
    }

    /// Done (or Return): the card answers at once, before the last words
    /// come back from the recognizer.
    pub fn finish_naming(&self) {
        if !self.is_listening_to_name() {
            return;
        }
        self.begin_naming_work();
        if let Some(model) = self.model.upgrade() {
            model.finish_meeting_naming();
        }
    }

    pub fn cancel_naming(&self) {
        if !self.is_listening_to_name() {
            return;
        }
        self.publish(|state| state.naming_cancelling = true);
        self.begin_naming_work();
        if let Some(model) = self.model.upgrade() {
            model.cancel_meeting_naming();
        }
    }

    /// Swift `namingTrace(count:at:)`; `time` is the uptime.
    pub fn naming_trace(&self, count: i64, time: f64) -> Vec<f32> {
        let elapsed = lock(&self.inner).naming_trace.elapsed(time);
        let Some(model) = self.model.upgrade() else {
            return Vec::new();
        };
        let samples = model.naming_waveform().window(count, time);
        lock(&self.inner).naming_trace.apply(samples, elapsed)
    }

    /// The Open button of the saved card.
    pub fn perform_notice_action(&self) {
        let action = lock(&self.inner).published.notice_action.clone();
        self.hide_now();
        if let Some(action) = action {
            action();
        }
    }

    /// Swift `hideAfterDelay()`: 1.2 s.
    pub fn hide_after_delay(&self) {
        self.hide_after(1.2);
    }

    /// Swift `hideAfterDelay(nanoseconds:)`.
    ///
    /// PORT-NOTE: in Swift a timer that ran out in the same moment as a new
    /// one is set can still hide the overlay once; here it cannot.
    pub fn hide_after(&self, seconds: f64) {
        self.cancel_hide_timer();
        let me = self.this.clone();
        let cancel = self.system.after(
            seconds,
            Box::new(move || {
                let Some(this) = me.upgrade() else {
                    return;
                };
                // A card with buttons stays while the mouse is on it.
                let stays = {
                    let state = &lock(&this.inner).published;
                    state.notice_action.is_some() && state.pointer_inside
                };
                if stays {
                    this.hide_after(2.0);
                } else {
                    this.hide_now();
                }
            }),
        );
        lock(&self.inner).hide_timer = Some(cancel);
    }

    pub fn hide_now(&self) {
        self.cancel_hide_timer();
        self.set_phase("idle");
        self.publish(Self::clear_cards);
        self.update_caret_indicator();
        if self.stays_on_screen() {
            if !self.is_panel_visible() {
                self.show("idle");
            }
            return;
        }
        self.stop_following_mouse();
        if let Some(panel) = self.panel() {
            panel.order_out();
        }
    }

    pub fn destroy(&self) {
        self.cancel_hide_timer();
        if let Some(keys) = &self.naming_keys {
            keys.stop();
        }
        self.caret_indicator.stop();
        self.stop_following_mouse();
        let panel = lock(&self.inner).panel.take();
        if let Some(panel) = panel {
            panel.close();
        }
    }

    /// The panel ignores the mouse except over a chip, so the rest of it
    /// (transparent around the trace) never blocks clicks to the window
    /// behind. The window server does not let clicks through transparent
    /// pixels, and a panel that ignores the mouse gets no mouse events, so
    /// the position is polled.
    fn start_following_mouse(&self) {
        self.stop_following_mouse();
        let me = self.this.clone();
        let timer = self.system.every(
            1.0 / 30.0,
            Arc::new(move || {
                if let Some(this) = me.upgrade() {
                    this.follow_mouse();
                }
            }),
        );
        lock(&self.inner).mouse_timer = Some(timer);
        self.follow_mouse();
    }

    fn stop_following_mouse(&self) {
        let timer = lock(&self.inner).mouse_timer.take();
        if let Some(cancel) = timer {
            cancel();
        }
        self.set_hovered_chip(None);
        self.set_pointer_inside(false);
    }

    #[doc(hidden)]
    pub fn follow_mouse(&self) {
        let panel = self.panel().filter(|panel| panel.is_visible() && panel.alpha_value() > 0.0);
        let Some(panel) = panel else {
            self.set_hovered_chip(None);
            self.set_pointer_inside(false);
            return;
        };
        let mouse = self.system.mouse_location();
        let frame = panel.frame();
        let inside = contains(frame, mouse);
        self.set_pointer_inside(inside);
        if !inside {
            self.set_hovered_chip(None);
            return;
        }
        let location =
            CGPoint::new(mouse.x - frame.origin.x, frame.origin.y + frame.size.height - mouse.y);
        // A chip or tray control wins; elsewhere on the idle overlay the
        // mouse is on the tray (drawn there while the pointer is inside).
        // With the tray closed only the chips and the (invisible) Record spot
        // react; the tray's other controls wait until it is open.
        let (control, opens_tray) = {
            let inner = lock(&self.inner);
            let state = &inner.published;
            // PORT-NOTE: in Swift the first of several pins under the mouse
            // is any of them; only one pin is ever drawn.
            let touched: Vec<&String> = inner
                .chip_frames
                .iter()
                .filter(|(key, frame)| {
                    (state.tray_open || !Self::waits_for_tray(key)) && contains(grown(**frame, 3.0), location)
                })
                .map(|(key, _)| key)
                .collect();
            // A pin sits on its chip's corner and wins over it.
            let control = touched
                .iter()
                .find(|key| key.starts_with(Self::PIN_KEY_PREFIX))
                .or_else(|| touched.first())
                .map(|key| key.to_string());
            let opens_tray = state.phase == "idle"
                && !state.tray_open
                && control.as_ref().is_some_and(|control| {
                    swift_compat::count(control) == 1
                        || (control == Self::MEETING_KEY && state.meeting_start.is_none())
                });
            (control, opens_tray)
        };
        if opens_tray {
            self.publish(|state| state.tray_open = true);
        }
        let on_tray = {
            let state = &lock(&self.inner).published;
            state.phase == "idle" && state.tray_open
        };
        self.set_hovered_chip(control.or_else(|| on_tray.then(|| Self::HANDLE_KEY.to_string())));
    }

    fn waits_for_tray(key: &str) -> bool {
        key.starts_with(Self::TRANSLATION_KEY_PREFIX)
            || key == Self::SETTINGS_KEY
            || key == Self::TRANSCRIPTION_KEY
            || key == Self::ATTACH_KEY
            || key.starts_with(Self::PIN_KEY_PREFIX)
    }

    /// The frames of the chips and controls as the view laid them out, in the
    /// overlay's own coordinates (origin top-left). Of two frames with one
    /// key the last counts (`UntypeOverlayChipFrames`, 5201-5207).
    pub fn set_chip_frames(&self, frames: impl IntoIterator<Item = (String, CGRect)>) {
        let frames = frames.into_iter().collect();
        lock(&self.inner).chip_frames = frames;
    }

    /// The frame of a chip, for its tooltip.
    pub fn chip_frame(&self, key: &str) -> Option<CGRect> {
        lock(&self.inner).chip_frames.get(key).copied()
    }

    /// The place the user dragged the overlay to, while it is still on a
    /// screen (a disconnected display falls back to the default place).
    fn saved_frame(&self) -> Option<CGRect> {
        let position = self.settings()?.overlay_position?;
        let frame = CGRect::new(CGPoint::new(position.x, position.y), self.overlay_size());
        let center =
            CGPoint::new(position.x + self.layout.width / 2.0, position.y + self.layout.height / 2.0);
        self.system.screens().iter().any(|screen| contains(screen.frame, center)).then_some(frame)
    }

    pub fn begin_drag(&self) {
        let Some(panel) = self.panel() else {
            return;
        };
        let start = (self.system.mouse_location(), panel.frame().origin);
        lock(&self.inner).drag_start = Some(start);
    }

    pub fn continue_drag(&self) {
        let drag_start = lock(&self.inner).drag_start;
        let (Some(panel), Some((start, origin))) = (self.panel(), drag_start) else {
            return;
        };
        let mouse = self.system.mouse_location();
        panel.set_frame_origin(CGPoint::new(origin.x + mouse.x - start.x, origin.y + mouse.y - start.y));
    }

    pub fn end_drag(&self) {
        let Some(panel) = self.panel() else {
            return;
        };
        let start = lock(&self.inner).drag_start.take();
        let Some((_, start)) = start else {
            return;
        };
        let origin = panel.frame().origin;
        if origin != start
            && let Some(model) = self.model.upgrade()
        {
            model.set_overlay_position(Some(UntypeOverlayPosition::new(origin.x, origin.y)));
        }
        self.follow_mouse();
    }

    /// Double-click on the handle: back to the bottom centre.
    pub fn reset_position(&self) {
        lock(&self.inner).drag_start = None;
        if let Some(model) = self.model.upgrade() {
            model.set_overlay_position(None);
        }
        if let Some(panel) = self.panel()
            && let Some(screen) = self.overlay_screen()
        {
            panel.set_frame(self.layout.panel_frame(screen.visible_frame));
        }
    }

    fn set_pointer_inside(&self, inside: bool) {
        // A drag keeps the handle on screen even when it outruns the panel.
        {
            let inner = lock(&self.inner);
            if inner.drag_start.is_some() || inner.published.pointer_inside == inside {
                return;
            }
        }
        self.publish(|state| {
            state.pointer_inside = inside;
            if !inside {
                state.tray_open = false;
            }
        });
    }

    fn set_hovered_chip(&self, chip: Option<String>) {
        let ignores = chip.is_none();
        let changed = {
            let inner = lock(&self.inner);
            // A drag keeps the mouse even when it outruns the handle.
            if inner.drag_start.is_some() {
                return;
            }
            inner.published.hovered_chip != chip
        };
        if changed {
            self.publish(|state| state.hovered_chip = chip);
        }
        if let Some(panel) = self.panel()
            && panel.ignores_mouse_events() != ignores
        {
            panel.set_ignores_mouse_events(ignores);
        }
    }

    fn overlay_screen(&self) -> Option<ScreenInfo> {
        screen_under_mouse(self.system.mouse_location(), &self.system.screens(), || self.system.main_screen())
    }

    /// Swift `overlayPhase`.
    pub fn phase(&self) -> String {
        lock(&self.inner).published.phase.clone()
    }

    pub fn overlay_size(&self) -> CGSize {
        CGSize::new(self.layout.width, self.layout.height)
    }

    /// One frame of the trace, `count` points in -1...1. Recording draws the
    /// real microphone signal with automatic gain, so quiet speech still swings
    /// to full height; processing (the models refining, translating or
    /// answering) draws a clearly visible travelling, breathing wave that
    /// stays until the turn is delivered.
    ///
    /// Swift `oscilloscopeTrace(count:at:)`; `time` is the uptime.
    pub fn oscilloscope_trace(&self, count: i64, time: f64) -> Vec<f32> {
        let elapsed = lock(&self.inner).trace.elapsed(time);
        let buffer = self
            .is_phase("recording")
            .then(|| self.model.upgrade().and_then(|model| model.microphone_waveform()))
            .flatten();
        let Some(buffer) = buffer else {
            return Self::processing_trace(count, time);
        };
        let samples = buffer.window(count, time);
        lock(&self.inner).trace.apply(samples, elapsed)
    }

    fn processing_trace(count: i64, time: f64) -> Vec<f32> {
        let time = time as f32;
        let amplitude = 0.28 + 0.10 * (time * 2.4).sin();
        (0..count)
            .map(|index| {
                let x = index as f32 / (count - 1).max(1) as f32;
                let envelope = (x * FLOAT_PI).sin();
                amplitude * envelope * (x * 2.0 * FLOAT_PI * 4.0 - time * 6.0).sin()
            })
            .collect()
    }

    /// One frame of the meeting trace: the microphone and the call's sound
    /// together, with the same automatic gain as the dictation trace.
    ///
    /// Swift `meetingTrace(count:at:)`; `time` is the uptime.
    pub fn meeting_trace(&self, count: i64, time: f64) -> Vec<f32> {
        let elapsed = lock(&self.inner).meeting_trace.elapsed(time);
        let Some(model) = self.model.upgrade() else {
            return Vec::new();
        };
        let (mic, call) = model.meeting_waveforms();
        let (mic, call) = (mic.window(count, time), call.window(count, time));
        let sample = |side: &[f32], index: usize| side.get(index).copied().unwrap_or(0.0);
        let samples = (0..mic.len().max(call.len())).map(|index| sample(&mic, index) + sample(&call, index)).collect();
        lock(&self.inner).meeting_trace.apply(samples, elapsed)
    }

    pub fn toggle_meeting(&self) {
        if let Some(model) = self.model.upgrade() {
            model.toggle_meeting_recording();
        }
    }

    pub fn toggle_pin(&self, letter: &str) {
        if let Some(model) = self.model.upgrade() {
            model.toggle_pinned_operator(letter);
        }
    }

    /// A click on an operator chip: the same as its key while holding
    /// push-to-talk.
    pub fn toggle_operator(&self, letter: &str) {
        if let Some(key) = operator_key_for_hotkey_key(letter)
            && let Some(model) = self.model.upgrade()
        {
            model.toggle_operator(key);
        }
    }

    /// The tray's translation-direction buttons: the same setting as the
    /// menu-bar dropdown's "Translate to".
    pub fn set_translation_policy(&self, policy: TranslationPolicy) {
        if let Some(model) = self.model.upgrade()
            && model.can_reshape_session()
            && model.settings().translation_policy != policy.as_str()
        {
            model.update(UntypeUISettingsPatch {
                translation_policy: Some(policy.as_str().to_string()),
                ..Default::default()
            });
        }
    }

    pub fn open_settings(&self) {
        if let Some(model) = self.model.upgrade() {
            model.show_settings_window();
        }
    }

    pub fn open_transcription_window(&self) {
        if let Some(model) = self.model.upgrade() {
            model.show_transcription_window();
        }
    }

    pub fn attach_clipboard(&self) {
        if let Some(model) = self.model.upgrade() {
            model.attach_clipboard_to_meeting();
        }
    }

    /// What the view shows now.
    pub fn view(&self) -> OverlayView {
        OverlayView { state: self.state(), settings: self.settings() }
    }
}

/// The arguments of Swift's `showNotice(…)`.
#[derive(Clone)]
pub struct OverlayNotice {
    pub text: String,
    pub detail: Option<String>,
    pub seconds: f64,
    pub action: Option<Action>,
    pub rename_action: Option<Action>,
    pub rename_label: String,
}

impl OverlayNotice {
    /// With the defaults of Swift: 2.5 s, no detail and no actions.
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
}

/// Swift `UntypeOverlayHostingView` (5160-5197): the mouse on the panel.
/// Clicks act at once although the overlay panel is never the key window
/// (`acceptsFirstMouse` is true). A press on the hover tray outside its
/// controls moves the panel; a double-click there puts it back in its
/// default place.
///
/// Every method: false, the event is not for the tray and goes to the view.
#[derive(Default)]
pub struct UntypeOverlayMouse {
    dragging: AtomicBool,
}

impl UntypeOverlayMouse {
    pub fn mouse_down(&self, controller: Option<&UntypeOverlayController>, click_count: i64) -> bool {
        let on_handle = |controller: &&UntypeOverlayController| {
            lock(&controller.inner).published.hovered_chip.as_deref() == Some(UntypeOverlayController::HANDLE_KEY)
        };
        let Some(controller) = controller.filter(on_handle) else {
            return false;
        };
        if click_count == 2 {
            controller.reset_position();
        } else {
            self.dragging.store(true, Ordering::SeqCst);
            controller.begin_drag();
        }
        true
    }

    pub fn mouse_dragged(&self, controller: Option<&UntypeOverlayController>) -> bool {
        if !self.dragging.load(Ordering::SeqCst) {
            return false;
        }
        if let Some(controller) = controller {
            controller.continue_drag();
        }
        true
    }

    pub fn mouse_up(&self, controller: Option<&UntypeOverlayController>) -> bool {
        if !self.dragging.swap(false, Ordering::SeqCst) {
            return false;
        }
        if let Some(controller) = controller {
            controller.end_drag();
        }
        true
    }
}

// ---- view logic of NativeUntypeUILauncher.swift: UntypeOverlayView (5210-6025) ----

/// An operator chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OverlayOperator {
    pub label: &'static str,
    pub name: &'static str,
    pub enabled: bool,
}

/// One of the tray's translation-direction buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TranslationChoice {
    pub policy: TranslationPolicy,
    pub language: &'static str,
    pub label: &'static str,
    pub title: &'static str,
    pub detail: &'static str,
}

/// A title and what is under it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverlayText {
    pub title: String,
    pub detail: Option<String>,
}

impl OverlayText {
    fn new(title: impl Into<String>, detail: Option<&str>) -> Self {
        Self { title: title.into(), detail: detail.map(str::to_string) }
    }
}

/// What is above the chips (5839-5905).
#[derive(Clone, Debug, PartialEq)]
pub enum OverlayContent {
    /// `namingView`.
    Naming,
    /// `reminderCard`.
    Reminder,
    /// `savedCard`, with its headline.
    Saved(String),
    /// A notice, with its detail in `notice_detail`.
    Notice(String),
    /// The open tray, on its background.
    Tray,
    /// `meetingCard`.
    Meeting,
    /// The tray's row laid out but not drawn, so that the Record spot opens
    /// the tray.
    InvisibleTray,
    /// The trace of `oscilloscope_trace` at this opacity, with the
    /// hands-free hint over it.
    Trace { opacity: f64, hint: Option<String> },
}

/// Everything the overlay's view reads, at one moment. With no settings the
/// model is gone.
#[derive(Clone)]
pub struct OverlayView {
    pub state: UntypeOverlayState,
    pub settings: Option<UntypeUISettings>,
}

impl OverlayView {
    /// Seconds of signal across the width: dense enough to look like a
    /// recorded voice waveform, short enough to react instantly.
    pub const VISIBLE_SECONDS: f64 = 0.35;
    /// Opacity of the chips while idle and not hovered.
    pub const RESTING_CHIP_OPACITY: f64 = 0.9;

    /// The points of a trace: `Int(visibleSeconds * pointsPerSecond)`.
    pub fn trace_count() -> i64 {
        (Self::VISIBLE_SECONDS * UntypeWaveformBuffer::POINTS_PER_SECOND) as i64
    }

    fn phase(&self) -> &str {
        &self.state.phase
    }

    fn hovered(&self) -> Option<&str> {
        self.state.hovered_chip.as_deref()
    }

    /// The translation targets offered in the tray: the dictation languages
    /// chosen in Settings.
    pub fn translation_languages(&self) -> &[String] {
        self.settings.as_ref().map(|settings| settings.languages.as_slice()).unwrap_or_default()
    }

    pub fn meeting_silence_minutes(&self) -> i64 {
        self.settings.as_ref().map_or(
            crate::untype_ui_settings::MeetingPreferences::DEFAULT_SILENCE_MINUTES,
            |settings| settings.meeting.silence_minutes,
        )
    }

    /// The operators the user can toggle while holding push-to-talk (R/T/A/F/S/L/W/X/C/I
    /// keys, or a click on the chip), shown under the trace.
    pub fn operator_snapshot(&self) -> Vec<OverlayOperator> {
        let Some(settings) = &self.settings else {
            return Vec::new();
        };
        let all = [
            ("R", "Refine", settings.refine),
            ("T", "Translate", settings.translate),
            ("A", "Ask", settings.ask),
            ("F", "Follow-up", settings.followup),
            ("S", "Selection", settings.selection),
            ("L", "Alt LLM", settings.alternative),
            ("W", "Screenshot", settings.screenshot),
            ("X", "Window text", settings.window_text),
            ("C", "Clipboard", settings.clipboard),
            ("I", "Focused input", settings.focused_input),
        ];
        // The experimental operators only while they are switched on.
        all.into_iter()
            .filter(|(label, _, _)| operator_key_for_hotkey_key(label).is_none_or(|key| settings.is_available(key)))
            .map(|(label, name, enabled)| OverlayOperator { label, name, enabled })
            .collect()
    }

    /// What a dictation does with the operators as they are now.
    pub fn summary(&self) -> Option<UntypeOverlaySummary> {
        self.settings.as_ref().map(|settings| {
            UntypeOverlaySummary::new(&UntypeOverlayOperators {
                refine: settings.refine,
                translate: settings.translate,
                ask: settings.ask,
                followup: settings.followup,
                selection: settings.selection,
                alternative: settings.alternative,
                screenshot: settings.screenshot,
                clipboard: settings.clipboard,
                focused_input: settings.focused_input,
                translation_policy: &settings.translation_policy,
            })
        })
    }

    /// The chips the idle overlay shows at rest (empty: all).
    pub fn pinned_operators(&self) -> &[String] {
        self.settings.as_ref().map(|settings| settings.pinned_operators.as_slice()).unwrap_or_default()
    }

    pub fn is_pinned(&self, letter: &str) -> bool {
        self.pinned_operators().iter().any(|pinned| pinned == letter)
    }

    /// The language Translate turns the text into (`TranslationPolicy` raw value).
    pub fn translation_policy(&self) -> &str {
        self.settings
            .as_ref()
            .map_or(TranslationPolicy::Opposite.as_str(), |settings| &settings.translation_policy)
    }

    pub fn is_recording(&self) -> bool {
        self.phase() == "recording"
    }

    /// Not dictating; on screen only with "Keep overlay visible".
    pub fn is_idle(&self) -> bool {
        self.phase() == "idle" || (self.phase() == "finalizing" && self.state.processing_shown_at_caret)
    }

    /// The chip under the mouse, for its tooltip.
    pub fn hovered_operator(&self) -> Option<OverlayOperator> {
        let letter = self.hovered()?;
        self.operator_snapshot().into_iter().find(|item| item.label == letter)
    }

    /// What each operator does, one short line under its name.
    pub fn operator_hint(letter: &str) -> Option<&'static str> {
        Some(match letter {
            "R" => "Cleans up grammar, punctuation, wording",
            "T" => "Translates into the target language",
            "A" => "Inserts the answer to your question",
            "F" => "Ask continues the last conversation",
            "S" => "Uses the text selected in the app",
            "L" => "Uses your alternative model",
            "W" => "Adds a screenshot of the front window",
            "X" => "Adds the whole text of the front window",
            "C" => "Also copies the result to the clipboard",
            "I" => "Types the result where your cursor is",
            _ => return None,
        })
    }

    /// The tray's translation-direction buttons: short label, tooltip.
    pub const TRANSLATION_CHOICES: [TranslationChoice; 3] = [
        TranslationChoice {
            policy: TranslationPolicy::Opposite,
            language: "",
            label: "⇄",
            title: "Opposite language",
            detail: "Greek becomes English, English becomes Greek",
        },
        TranslationChoice {
            policy: TranslationPolicy::ToEnglish,
            language: "en",
            label: "EN",
            title: "To English",
            detail: "Translate turns the text into English",
        },
        TranslationChoice {
            policy: TranslationPolicy::ToGreek,
            language: "el",
            label: "EL",
            title: "To Greek",
            detail: "Translate turns the text into Greek",
        },
    ];

    /// The targets for the languages chosen in Settings (both with "auto").
    pub fn offered_translation_choices(&self) -> Vec<TranslationChoice> {
        let has = |language: &str| self.translation_languages().iter().any(|chosen| chosen == language);
        let auto = has("auto");
        Self::TRANSLATION_CHOICES
            .into_iter()
            .filter(|choice| {
                // Opposite needs both languages; a fixed target needs its own.
                if choice.policy == TranslationPolicy::Opposite {
                    auto || (has("el") && has("en"))
                } else {
                    auto || has(choice.language)
                }
            })
            .collect()
    }

    pub fn is_meeting(&self) -> bool {
        self.state.meeting_start.is_some()
    }

    /// The tooltip: the operator's name and what it does (or the
    /// tray control under the mouse).
    pub fn tooltip(&self) -> Option<OverlayText> {
        let key = self.hovered()?;
        match key {
            UntypeOverlayController::SETTINGS_KEY => return Some(OverlayText::new("Settings", None)),
            UntypeOverlayController::TRANSCRIPTION_KEY => {
                return Some(OverlayText::new("Transcription window", Some("The meeting's transcript, live")));
            }
            UntypeOverlayController::ATTACH_KEY => {
                return Some(OverlayText::new(
                    "Attach clipboard",
                    Some("Text, a screenshot or copied files, at this moment of the meeting"),
                ));
            }
            // The cards' buttons are labelled (and show their key): a tooltip
            // would only cover the card.
            UntypeOverlayController::MEETING_KEY if self.is_meeting() => {
                return Some(OverlayText::new("Stop meeting recording", Some("Saves the transcript")));
            }
            UntypeOverlayController::MEETING_KEY => {
                let detail =
                    format!("Both sides of the call · stops after {} min of silence", self.meeting_silence_minutes());
                return Some(OverlayText { title: "Record meeting".to_string(), detail: Some(detail) });
            }
            _ => {}
        }
        if let Some(policy) = key.strip_prefix(UntypeOverlayController::TRANSLATION_KEY_PREFIX)
            && let Some(choice) = Self::TRANSLATION_CHOICES.iter().find(|choice| choice.policy.as_str() == policy)
        {
            return Some(OverlayText::new(choice.title, Some(choice.detail)));
        }
        if let Some(letter) = key.strip_prefix(UntypeOverlayController::PIN_KEY_PREFIX) {
            let snapshot = self.operator_snapshot();
            let name = snapshot.iter().find(|item| item.label == letter).map_or(letter, |item| item.name);
            return Some(if self.is_pinned(letter) {
                OverlayText::new(format!("Unpin {name}"), Some("Shown only when the mouse is on the overlay"))
            } else {
                OverlayText::new(format!("Pin {name}"), Some("Always shown, also at rest"))
            });
        }
        let item = self.hovered_operator()?;
        Some(OverlayText::new(item.name, Self::operator_hint(item.label)))
    }

    /// The hover tray appears only on an idle overlay under the mouse:
    /// while dictating or processing, the overlay is not moved or set up.
    pub fn shows_tray(&self) -> bool {
        self.phase() == "idle" && self.state.tray_open
    }

    /// A card (saved, naming) or a notice has the attention.
    pub fn shows_card(&self) -> bool {
        self.phase() == "naming" || self.phase() == "reminder" || self.state.notice.is_some()
    }

    /// The chips rest (a touch dimmer, still readable on any window behind)
    /// on the idle overlay until the mouse opens the tray, and under a card.
    pub fn chips_rest(&self) -> bool {
        (self.is_idle() && !self.state.tray_open) || self.shows_card()
    }

    pub fn chip_opacity(&self) -> f64 {
        if self.chips_rest() { Self::RESTING_CHIP_OPACITY } else { 1.0 }
    }

    /// At rest (idle or under a card, the mouse away from the overlay) only
    /// the pinned chips show, and any chip that is on; while dictating, or
    /// as soon as the mouse enters the overlay, all of them.
    pub fn chips_collapsed(&self) -> bool {
        (self.is_idle() || self.shows_card()) && !self.state.tray_open && !self.state.pointer_inside
    }

    pub fn shown_operators(&self) -> Vec<OverlayOperator> {
        let mut all = self.operator_snapshot();
        if self.chips_collapsed() && !self.pinned_operators().is_empty() {
            all.retain(|item| self.is_pinned(item.label) || item.enabled);
        }
        all
    }

    /// The pin is on this chip's corner: only in the open tray, while the
    /// mouse is on the chip or on the pin (5916-5921).
    pub fn shows_pin(&self, letter: &str) -> bool {
        self.shows_tray()
            && self.hovered().is_some_and(|hovered| {
                hovered == letter || hovered.strip_prefix(UntypeOverlayController::PIN_KEY_PREFIX) == Some(letter)
            })
    }

    /// The tray's two lines: the control under the mouse (what it is, what
    /// it does), otherwise what a dictation does now.
    pub fn tray_status(&self) -> Option<OverlayText> {
        if let Some(item) = self.hovered_operator() {
            let pinned = if self.is_pinned(item.label) { " · pinned" } else { "" };
            return Some(OverlayText::new(format!("{}{pinned}", item.name), Self::operator_hint(item.label)));
        }
        self.tooltip().or_else(|| {
            self.summary().map(|summary| OverlayText { title: summary.action, detail: Some(summary.detail) })
        })
    }

    /// The tooltip floats over its chip (5940): not in the open tray, which
    /// explains the control in its own two lines. It goes at `tooltip_origin`.
    pub fn floating_tooltip(&self) -> Option<OverlayText> {
        if self.shows_tray() { None } else { self.tooltip() }
    }

    /// The tooltip's top-left corner: centred over the hovered chip (under
    /// it when there is no room above, as for the tray's top row), kept
    /// inside the overlay.
    ///
    /// Swift `tooltipX` and `tooltipY` (5392-5399).
    pub fn tooltip_origin(size: CGSize, anchor: CGRect, overlay_size: CGSize) -> CGPoint {
        let mid_x = anchor.origin.x + anchor.size.width / 2.0;
        let above = anchor.origin.y - 3.0 - size.height;
        CGPoint::new(
            (mid_x - size.width / 2.0).max(2.0).min(overlay_size.width - 2.0 - size.width),
            if above >= 0.0 { above } else { anchor.origin.y + anchor.size.height + 3.0 },
        )
    }

    /// Swift `elapsed(_:)` (5489-5493).
    pub fn elapsed(seconds: i64) -> String {
        if seconds >= 3600 {
            format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60)
        } else {
            format!("{}:{:02}", seconds / 60, seconds % 60)
        }
    }

    /// The headline of the meeting card; "Recording" is under it (5501-5504).
    pub fn meeting_elapsed(&self, now: Timestamp) -> String {
        let seconds = self
            .state
            .meeting_start
            .map_or(0, |start| ((now.as_nanosecond() - start.as_nanosecond()) as f64 / 1e9) as i64);
        Self::elapsed(seconds.max(0))
    }

    /// The caption of the reminder card (5635).
    pub fn reminder_line(&self) -> String {
        format!("{} · {}", self.state.reminder_caption, self.state.reminder_detail)
    }

    /// The caption of the naming card (5667-5670); level bars are next to
    /// "Listening".
    pub fn naming_caption(&self) -> &'static str {
        match (self.state.naming_working, self.state.naming_cancelling) {
            (true, true) => "Cancelling…",
            (true, false) => "Making the name…",
            (false, _) => "Listening",
        }
    }

    /// The text of the naming card, and whether it is a dimmed placeholder
    /// (5676-5681). The words are cut at their beginning: the newest stay in view.
    pub fn naming_text(&self) -> (&str, bool) {
        match (self.state.naming_heard.as_str(), self.state.naming_working) {
            ("", true) => ("…", true),
            ("", false) => ("Say the topic and who was there", true),
            (heard, _) => (heard, false),
        }
    }

    /// The Record button of the tray: symbol and title (5783-5785); the
    /// Attach button is next to it during a meeting.
    pub fn record_button(&self) -> (&'static str, &'static str) {
        if self.is_meeting() { ("stop.fill", "Stop") } else { ("circle.fill", "Record") }
    }

    /// What is above the chips (5841-5904).
    pub fn content(&self) -> OverlayContent {
        if self.phase() == "naming" {
            OverlayContent::Naming
        } else if self.phase() == "reminder" {
            OverlayContent::Reminder
        } else if let Some(notice) = &self.state.notice {
            if self.state.notice_action.is_some() {
                OverlayContent::Saved(notice.clone())
            } else {
                OverlayContent::Notice(notice.clone())
            }
        } else if self.shows_tray() {
            OverlayContent::Tray
        } else if self.is_idle() && self.is_meeting() {
            OverlayContent::Meeting
        } else if self.is_idle() {
            OverlayContent::InvisibleTray
        } else {
            let recording = self.is_recording();
            OverlayContent::Trace {
                opacity: if recording { 1.0 } else { 0.7 },
                hint: self.state.hands_free_hint.clone().filter(|_| recording),
            }
        }
    }
}

/// The opacity of a softly pulsing status dot (5434); `time` is the uptime.
pub fn pulsing_dot_opacity(time: f64) -> f64 {
    0.55 + 0.45 * (0.5 + 0.5 * (time * 4.0).sin())
}

/// The trace as a few rounded level bars, centred on the middle line
/// (5439-5454): capsules 2.5 wide. Swift's default is 16 bars.
pub fn level_bars(trace: &[f32], size: CGSize, bars: usize) -> Vec<CGRect> {
    if trace.len() < bars {
        return Vec::new();
    }
    let width: CGFloat = 2.5;
    let gap = (size.width - bars as CGFloat * width) / (bars as CGFloat - 1.0);
    let bucket = trace.len() / bars;
    (0..bars)
        .map(|index| {
            let slice = &trace[index * bucket..(index + 1) * bucket];
            let level = CGFloat::from(slice.iter().fold(0.0f32, |level, value| level.max(value.abs())));
            let height = (level * size.height).max(3.0);
            CGRect::new(
                CGPoint::new(index as CGFloat * (width + gap), (size.height - height) / 2.0),
                CGSize::new(width, height),
            )
        })
        .collect()
}

/// The line through every point of a trace (6002-6017).
pub fn trace_points(trace: &[f32], size: CGSize) -> Vec<CGPoint> {
    if trace.len() <= 1 {
        return Vec::new();
    }
    let mid_y = size.height / 2.0;
    let half_height = size.height / 2.0 - 2.0;
    let step = size.width / (trace.len() - 1) as CGFloat;
    trace
        .iter()
        .enumerate()
        .map(|(index, value)| {
            CGPoint::new(index as CGFloat * step, mid_y - CGFloat::from(*value) * half_height)
        })
        .collect()
}

// ---- view logic of NativeUntypeUILauncher.swift: UntypeRootView (3715-4436) ----

/// The rules of the main window.
pub enum UntypeRootView {}

impl UntypeRootView {
    /// Microphone, Accessibility and credentials are all there.
    fn is_set_up(settings: &UntypeUISettings) -> bool {
        UntypeStatusToneMap::microphone(&settings.microphone_status) == UntypeStatusTone::Ok
            && UntypeStatusToneMap::accessibility(&settings.accessibility_status) == UntypeStatusTone::Ok
            && UntypeStatusToneMap::credential(&settings.api_key_status) == UntypeStatusTone::Ok
    }

    /// When the window appears and when a status changes (3766-3780):
    /// whether to show the welcome sheet; None leaves it as it is.
    pub fn evaluate_onboarding(settings: &UntypeUISettings, recently_skipped: bool) -> Option<bool> {
        if settings.compact_window {
            return Some(false);
        }
        if recently_skipped {
            return None;
        }
        (!Self::is_set_up(settings)).then_some(true)
    }

    /// 3913-3919.
    pub fn appearance_icon(appearance: &str) -> &'static str {
        match appearance {
            "light" => "sun.max",
            "dark" => "moon.fill",
            _ => "circle.lefthalf.filled",
        }
    }

    /// 3884.
    pub fn appearance_help(appearance: &str) -> String {
        format!("Appearance: {}", NSString::from_str(appearance).capitalizedString())
    }

    /// 3829.
    pub fn sidebar_help(settings: &UntypeUISettings) -> &'static str {
        if settings.monitor_sidebar_expanded { "Hide Monitor Sidebar" } else { "Show Monitor Sidebar" }
    }

    /// 3943.
    pub fn session_symbol(is_running: bool) -> &'static str {
        if is_running { "record.circle.fill" } else { "circle" }
    }

    /// 3971-3978.
    pub fn output_symbol(settings: &UntypeUISettings) -> &'static str {
        match (settings.clipboard, settings.focused_input) {
            (true, true) => "doc.on.clipboard",
            (true, false) => "doc.on.doc",
            (false, true) => "keyboard",
            (false, false) => "circle.slash",
        }
    }

    /// 3980-3987.
    pub fn output_label(settings: &UntypeUISettings) -> &'static str {
        match (settings.clipboard, settings.focused_input) {
            (true, true) => "clipboard + input",
            (true, false) => "clipboard",
            (false, true) => "focused input",
            (false, false) => "off",
        }
    }

    /// 3989-3991.
    pub fn output_tone(settings: &UntypeUISettings) -> UntypeStatusTone {
        if settings.clipboard || settings.focused_input { UntypeStatusTone::Accent } else { UntypeStatusTone::Off }
    }

    /// 3993-3999.
    pub fn permission_label(settings: &UntypeUISettings) -> &'static str {
        if UntypeStatusToneMap::microphone(&settings.microphone_status) != UntypeStatusTone::Ok {
            return "needs mic";
        }
        if UntypeStatusToneMap::accessibility(&settings.accessibility_status) != UntypeStatusTone::Ok {
            return "needs ax";
        }
        "ok"
    }

    /// 4001-4003.
    pub fn permission_tone(settings: &UntypeUISettings) -> UntypeStatusTone {
        if Self::permission_label(settings) == "ok" { UntypeStatusTone::Ok } else { UntypeStatusTone::Warn }
    }

    /// The Hotkey line of the sidebar (4023).
    pub fn hotkey_line(settings: &UntypeUISettings) -> (&str, UntypeStatusTone) {
        if settings.hotkey_enabled {
            (&settings.hotkey, UntypeStatusTone::Accent)
        } else {
            ("disabled", UntypeStatusTone::Off)
        }
    }

    /// The Events pane is shown, else History (4086-4091).
    pub fn shows_events(selected_monitor_tab: &str) -> bool {
        selected_monitor_tab == "events"
    }

    /// Under "Events" (4105-4107).
    pub fn events_line(shown: usize, all: usize) -> String {
        if all == 0 { "No events yet".to_string() } else { format!("{shown} of {all} shown") }
    }

    /// In place of the list when no event is shown (4136).
    pub fn events_empty_text(all: usize, filter: &str) -> String {
        if all == 0 { "No events yet.".to_string() } else { format!("No events match the {filter} filter.") }
    }

    /// The filters: label and value (4168-4175).
    pub const EVENTS_FILTER_CHOICES: [(&'static str, &'static str); 6] = [
        ("All", "all"),
        ("Warnings", "warnings"),
        ("Provider", "provider"),
        ("Audio", "audio"),
        ("Hotkey", "hotkey"),
        ("Protocol", "protocol"),
    ];

    /// 4200-4218.
    pub fn filtered_events<'a>(events: &'a [String], filter: &str) -> Vec<&'a String> {
        let words: &[&str] = match filter {
            "warnings" => &["warning", "error"],
            "provider" => {
                const WORDS: [&str; 6] = ["soniox", "elevenlabs", "google", "llm", "provider", "stt"];
                return events
                    .iter()
                    .filter(|event| {
                        let lower = swift_compat::lowercased(event);
                        WORDS.iter().any(|word| swift_compat::contains(&lower, word))
                    })
                    .collect();
            }
            "audio" => &["audio", "capture", "mic"],
            "hotkey" => &["hotkey", "ptt", "push"],
            "protocol" => &["protocol", "operator", "section"],
            _ => return events.iter().collect(),
        };
        let words: Vec<_> = words.iter().map(|word| NSString::from_str(word)).collect();
        events
            .iter()
            .filter(|event| {
                let event = NSString::from_str(event);
                words.iter().any(|word| event.localizedCaseInsensitiveContainsString(word))
            })
            .collect()
    }

    /// The colour of an event line (4220-4225): red, gold, or None, the primary colour.
    pub fn event_line_tone(line: &str) -> Option<UntypeStatusTone> {
        let lower = swift_compat::lowercased(line);
        if swift_compat::contains(&lower, "error") {
            return Some(UntypeStatusTone::Recording);
        }
        swift_compat::contains(&lower, "warning").then_some(UntypeStatusTone::Warn)
    }

    /// Under "History" (4234).
    pub fn history_line(count: usize) -> String {
        if count == 0 { "No conversation history yet".to_string() } else { format!("{count} retained conversations") }
    }

    /// The beginning of a long text of the history, which is folded away
    /// under it; None: the text is shown whole (4351-4369).
    pub fn history_preview(text: &str) -> Option<&str> {
        (swift_compat::count(text) > 280).then(|| swift_compat::prefix(text, 120))
    }

    /// The colour of a status of the history (4410-4415): gold, amber, or
    /// None, the secondary colour.
    pub fn history_status_tone(status: &str) -> Option<UntypeStatusTone> {
        let lower = swift_compat::lowercased(status);
        let has = |words: [&str; 3]| words.iter().any(|word| swift_compat::contains(&lower, word));
        if has(["warn", "issue", "error"]) {
            return Some(UntypeStatusTone::Warn);
        }
        has(["closed", "done", "recorded"]).then_some(UntypeStatusTone::Accent)
    }
}

// ---- view logic of NativeUntypeUILauncher.swift: UntypeCredentialsEditorView (6030-6197) ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CredentialField {
    pub key: &'static str,
    pub label: &'static str,
    pub secret: bool,
    pub hint: &'static str,
}

const fn field(key: &'static str, label: &'static str, secret: bool, hint: &'static str) -> CredentialField {
    CredentialField { key, label, secret, hint }
}

/// The state of the sheet that edits the provider keys. `values` come from
/// the model's `loadCredentialValues()`, the changes go to its
/// `saveCredentials(_:)`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UntypeCredentialsEditor {
    values: HashMap<String, String>,
    original: HashMap<String, String>,
    pub error_message: Option<String>,
}

impl UntypeCredentialsEditor {
    /// "Speech-to-text (at least one)".
    pub const SPEECH_FIELDS: [CredentialField; 4] = [
        field("SONIOX_API_KEY", "Soniox API key", true, "Required when the provider is Soniox (default)."),
        field("SONIOX_ORGANIZATION_API_KEY", "Soniox organization key", true, "Optional; reads the balance for the low-balance warning."),
        field("ELEVENLABS_API_KEY", "ElevenLabs API key", true, "Required when the provider is ElevenLabs."),
        field("GOOGLE_API_KEY", "Google Gemini API key", true, "Required when the provider is Google; also used for refinement with the google LLM provider."),
    ];

    /// "LLM refinement and translation (optional)".
    pub const LLM_FIELDS: [CredentialField; 8] = [
        field("AZURE_OPENAI_API_KEY", "Azure OpenAI API key", true, "Required for refinement with the azure-openai provider."),
        field("AZURE_OPENAI_ENDPOINT", "Azure OpenAI endpoint", false, "https://<resource>.openai.azure.com"),
        field("AZURE_OPENAI_DEPLOYMENT", "Azure OpenAI deployment", false, "Deployment name, e.g. gpt-5.4"),
        field("AZURE_OPENAI_API_VERSION", "Azure OpenAI API version", false, "Leave empty to use the built-in default."),
        field("ANTHROPIC_FOUNDRY_API_KEY", "Claude on Azure Foundry key", true, "Foundry resource key; required with the azure-anthropic provider."),
        field("ANTHROPIC_FOUNDRY_RESOURCE", "Foundry resource name", false, "e.g. my-resource (https://my-resource.services.ai.azure.com)"),
        field("ANTHROPIC_API_KEY", "Anthropic API key", true, "Required with the anthropic provider (api.anthropic.com)."),
        field("DEEPSEEK_API_KEY", "DeepSeek API key", true, "Required with the deepseek provider (api.deepseek.com)."),
    ];

    fn all_keys() -> impl Iterator<Item = &'static str> {
        Self::SPEECH_FIELDS.iter().chain(&Self::LLM_FIELDS).map(|field| field.key)
    }

    /// When the sheet appears.
    pub fn load(&mut self, current: HashMap<String, String>) {
        self.original = current.clone();
        self.values = current;
    }

    pub fn value(&self, key: &str) -> &str {
        self.values.get(key).map_or("", String::as_str)
    }

    pub fn set_value(&mut self, key: &str, value: &str) {
        self.values.insert(key.to_string(), value.to_string());
    }

    /// The word "set" is next to the field (6132).
    pub fn is_set(&self, key: &str) -> bool {
        self.original.get(key).is_some_and(|value| !value.is_empty())
    }

    fn changed_keys(&self) -> impl Iterator<Item = &'static str> {
        Self::all_keys().filter(|key| {
            let original = self.original.get(*key).map_or("", String::as_str);
            !swift_compat::strings_equal(self.value(key), original)
        })
    }

    /// Save is enabled.
    pub fn has_changes(&self) -> bool {
        self.changed_keys().next().is_some()
    }

    pub fn changed_summary(&self) -> String {
        match self.changed_keys().count() {
            0 => "No changes".to_string(),
            count => format!("{count} change{} pending", if count == 1 { "" } else { "s" }),
        }
    }

    /// What Save gives to the model; with nothing changed the sheet just closes.
    pub fn changes(&self) -> HashMap<String, String> {
        self.changed_keys().map(|key| (key.to_string(), self.value(key).to_string())).collect()
    }

    /// Save (6181-6196). True: the sheet is closed.
    pub fn save(&mut self, save: impl FnOnce(HashMap<String, String>) -> anyhow::Result<()>) -> bool {
        let changes = self.changes();
        if changes.is_empty() {
            return true;
        }
        match save(changes) {
            Ok(()) => true,
            Err(error) => {
                self.error_message = Some(swift_compat::localized_description(&error));
                false
            }
        }
    }
}

// ---- view logic of NativeUntypeUILauncher.swift: UntypeOnboardingView (6200-6596) ----

/// One of the three cards (6256-6280, 6525-6582).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OnboardingStep {
    pub number: i64,
    pub title: String,
    pub body: &'static str,
    pub tone: UntypeStatusTone,
    /// None: the step is done and has no button.
    pub action_label: Option<&'static str>,
    /// What the button opens; None: the sheet with the keys.
    pub deep_link: Option<String>,
}

impl OnboardingStep {
    /// The word next to the dot (6544).
    pub fn badge(&self) -> &'static str {
        match self.tone {
            UntypeStatusTone::Ok => "ready",
            UntypeStatusTone::Warn => "action",
            _ => "set up",
        }
    }
}

/// A block of the step-by-step guide (6366-6403, 6445-6485).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PermissionGuideBlock {
    pub title: String,
    /// The status with its tone, where untype knows it.
    pub status: Option<(String, UntypeStatusTone)>,
    pub steps: Vec<String>,
    pub settings_url: String,
    pub settings_label: String,
}

/// What the main button of the welcome sheet does (6341-6350).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OnboardingPrimaryAction {
    OpenSettings(String),
    ShowCredentials,
    Dismiss,
}

/// The rules of the welcome sheet.
pub enum UntypeOnboardingView {}

impl UntypeOnboardingView {
    pub fn needs_mic(settings: &UntypeUISettings) -> bool {
        UntypeStatusToneMap::microphone(&settings.microphone_status) != UntypeStatusTone::Ok
    }

    pub fn needs_accessibility(settings: &UntypeUISettings) -> bool {
        UntypeStatusToneMap::accessibility(&settings.accessibility_status) != UntypeStatusTone::Ok
    }

    pub fn needs_credential(settings: &UntypeUISettings) -> bool {
        UntypeStatusToneMap::credential(&settings.api_key_status) != UntypeStatusTone::Ok
    }

    /// The guide is open when the sheet appears, and has the badge
    /// "action needed" (6229, 6427).
    pub fn needs_permission(settings: &UntypeUISettings) -> bool {
        Self::needs_mic(settings) || Self::needs_accessibility(settings)
    }

    pub fn steps(settings: &UntypeUISettings) -> [OnboardingStep; 3] {
        [
            OnboardingStep {
                number: 1,
                title: "Microphone access".to_string(),
                body: "Required for AVAudioEngine to capture input.",
                tone: UntypeStatusToneMap::microphone(&settings.microphone_status),
                action_label: Self::needs_mic(settings).then_some("Grant"),
                deep_link: Some(UntypeSettingsDeepLink::url(UntypeSettingsDeepLinkPane::Microphone)),
            },
            OnboardingStep {
                number: 2,
                title: UntypeSettingsDeepLink::accessibility_card_title(),
                body: "Lets untype listen for the push-to-talk hotkey and insert text into the focused field.",
                tone: UntypeStatusToneMap::accessibility(&settings.accessibility_status),
                action_label: Self::needs_accessibility(settings).then_some("Grant"),
                deep_link: Some(UntypeSettingsDeepLink::url(UntypeSettingsDeepLinkPane::Accessibility)),
            },
            OnboardingStep {
                number: 3,
                title: "Provider credentials".to_string(),
                body: "At least one STT key (Soniox, ElevenLabs or Google) and an LLM key if you want refinement.",
                tone: UntypeStatusToneMap::credential(&settings.api_key_status),
                action_label: Self::needs_credential(settings).then_some("Set keys…"),
                deep_link: None,
            },
        ]
    }

    /// The title of the guide (6424).
    pub fn guide_title() -> String {
        format!(
            "How to enable Microphone, {} and Input Monitoring",
            UntypeSettingsDeepLink::accessibility_pane_name()
        )
    }

    pub fn guide(settings: &UntypeUISettings) -> [PermissionGuideBlock; 3] {
        let pane = UntypeSettingsDeepLink::accessibility_pane_name();
        [
            PermissionGuideBlock {
                title: "Microphone".to_string(),
                status: Some((
                    settings.microphone_status.clone(),
                    UntypeStatusToneMap::microphone(&settings.microphone_status),
                )),
                steps: vec![
                    "Click Start Listening (or hold the hotkey) once. macOS asks \"untype would like to access the microphone\": click Allow.".to_string(),
                    "If there was no prompt, or you clicked Don't Allow earlier: System Settings › Privacy & Security › Microphone, switch untype on. untype appears in that list only after it has asked once, so do the first step first.".to_string(),
                ],
                settings_url: UntypeSettingsDeepLink::url(UntypeSettingsDeepLinkPane::Microphone),
                settings_label: "Open Microphone settings".to_string(),
            },
            PermissionGuideBlock {
                title: format!("{pane} (push-to-talk hotkey and text insertion)"),
                status: Some((
                    settings.accessibility_status.clone(),
                    UntypeStatusToneMap::accessibility(&settings.accessibility_status),
                )),
                steps: vec![
                    format!("{}.", UntypeSettingsDeepLink::accessibility_pane_path()),
                    "Click the + button below the list, pick Applications › untype, click Open, then make sure the switch next to untype is on. macOS may ask for your password or Touch ID.".to_string(),
                    "Quit untype and open it again.".to_string(),
                    "If the switch is already on but untype still reports \"not trusted\" (typical after an update changed the app's signature): select untype in the list, click −, add it again with +, then quit and reopen untype.".to_string(),
                ],
                settings_url: UntypeSettingsDeepLink::url(UntypeSettingsDeepLinkPane::Accessibility),
                settings_label: format!("Open {pane} settings"),
            },
            PermissionGuideBlock {
                title: "Input Monitoring (only if the hotkey does not fire while another app is in front)".to_string(),
                status: None,
                steps: vec![
                    "System Settings › Privacy & Security › Input Monitoring.".to_string(),
                    "Click +, pick Applications › untype, click Open, switch it on. If an older untype entry is already there, remove it with − first.".to_string(),
                    "Quit untype and open it again.".to_string(),
                ],
                settings_url: UntypeSettingsDeepLink::url(UntypeSettingsDeepLinkPane::InputMonitoring),
                settings_label: "Open Input Monitoring settings".to_string(),
            },
        ]
    }

    /// The keys of the hotkey, one cap each (6487-6490).
    pub fn hotkey_tokens(settings: &UntypeUISettings) -> Vec<String> {
        let separator = if swift_compat::first_index_of(&settings.hotkey, "+").is_some() { "+" } else { "-" };
        swift_compat::split_character(&settings.hotkey, separator).into_iter().map(str::to_string).collect()
    }

    /// 6504-6510.
    pub fn footer_summary(settings: &UntypeUISettings) -> String {
        let ready =
            [Self::needs_mic(settings), Self::needs_accessibility(settings), Self::needs_credential(settings)]
                .into_iter()
                .filter(|needs| !needs)
                .count();
        // PORT-NOTE: the words of the Swift app, "Swift 6" included.
        format!("{ready} of 3 ready · macOS 14+ · Swift 6 · untype")
    }

    /// 6512-6517.
    pub fn primary_action_title(settings: &UntypeUISettings) -> String {
        if Self::needs_accessibility(settings) {
            return format!("Grant {}", UntypeSettingsDeepLink::accessibility_pane_name());
        }
        if Self::needs_mic(settings) {
            return "Grant Microphone".to_string();
        }
        if Self::needs_credential(settings) { "Set keys".to_string() } else { "Get started".to_string() }
    }

    /// 6341-6350, 6519-6523.
    pub fn primary_action(settings: &UntypeUISettings) -> OnboardingPrimaryAction {
        let open = |pane| OnboardingPrimaryAction::OpenSettings(UntypeSettingsDeepLink::url(pane));
        if Self::needs_accessibility(settings) {
            open(UntypeSettingsDeepLinkPane::Accessibility)
        } else if Self::needs_mic(settings) {
            open(UntypeSettingsDeepLinkPane::Microphone)
        } else if Self::needs_credential(settings) {
            OnboardingPrimaryAction::ShowCredentials
        } else {
            OnboardingPrimaryAction::Dismiss
        }
    }

    // Onboarding skip persistence — non-secret, 24h re-prompt suppression.
    pub const SKIP_KEY: &'static str = "untype.onboardingSkippedAt";

    fn unix_seconds(now: Timestamp) -> f64 {
        now.as_nanosecond() as f64 / 1e9
    }

    /// "Skip for now". The app passes `UserDefaults.standard` and the time.
    pub fn mark_skipped(defaults: &NSUserDefaults, now: Timestamp) {
        defaults.setDouble_forKey(Self::unix_seconds(now), &NSString::from_str(Self::SKIP_KEY));
    }

    pub fn recently_skipped(defaults: &NSUserDefaults, now: Timestamp) -> bool {
        let skipped_at = defaults.doubleForKey(&NSString::from_str(Self::SKIP_KEY));
        skipped_at > 0.0 && Self::unix_seconds(now) - skipped_at < 24.0 * 60.0 * 60.0
    }
}

// ---- view logic of NativeUntypeUILauncher.swift: UntypeMiniView (6601-6701) ----

/// A chip of the compact window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MiniOperatorChip {
    pub letter: &'static str,
    pub label: &'static str,
    pub is_on: bool,
    pub key: OperatorKey,
}

/// The rules of the compact window.
pub enum UntypeMiniView {}

impl UntypeMiniView {
    /// The state with its tone (6613-6614), the caption over the text (6636)
    /// and the word next to the waveform (6692).
    pub fn labels(is_running: bool) -> (&'static str, UntypeStatusTone, &'static str, &'static str) {
        if is_running {
            ("RECORDING", UntypeStatusTone::Recording, "LIVE · PARTIAL", "live")
        } else {
            ("WARM", UntypeStatusTone::Accent, "IDLE", "silent")
        }
    }

    /// What is being said, or in italics how to begin (6605, 6640-6642).
    /// True: it is what is being said.
    pub fn live_text(partial: Option<&UntypeUILivePartial>, settings: &UntypeUISettings) -> (String, bool) {
        match partial.map(|partial| partial.text.as_str()).filter(|text| !text.is_empty()) {
            Some(text) => (text.to_string(), true),
            None => (format!("press {}", settings.hotkey), false),
        }
    }

    /// 6652-6689.
    pub fn chips(settings: &UntypeUISettings) -> Vec<MiniOperatorChip> {
        let chip = |letter, label, is_on, key| MiniOperatorChip { letter, label, is_on, key };
        let mut chips = vec![
            chip("R", "Refine", settings.refine, OperatorKey::Refine),
            chip("T", "Translate", settings.translate, OperatorKey::Translate),
            chip("A", "Ask", settings.ask, OperatorKey::Ask),
            chip("F", "Follow-up", settings.followup, OperatorKey::Followup),
            chip("S", "Selection", settings.selection, OperatorKey::Selection),
            chip("L", "Alt LLM", settings.alternative, OperatorKey::Alternative),
            chip("W", "Screenshot", settings.screenshot, OperatorKey::Screenshot),
            chip("X", "Window text", settings.window_text, OperatorKey::WindowText),
            chip("C", "Clipboard", settings.clipboard, OperatorKey::Clipboard),
            chip("I", "Input", settings.focused_input, OperatorKey::Input),
        ];
        chips.retain(|chip| settings.is_available(chip.key));
        chips
    }
}

// ---- CaretIndicatorController of CaretIndicator.swift (193-295) ----

/// The small window of the processing line (273-294): borderless, not
/// activating, transparent, never taking the mouse, at the level of the
/// status bar on every Space; its view draws [`caret_indicator_line`].
pub trait CaretIndicatorPanel: Send + Sync {
    fn is_visible(&self) -> bool;
    fn frame(&self) -> CGRect;
    /// `setFrame(_:display: true)`.
    fn set_frame(&self, frame: CGRect);
    fn order_front_regardless(&self);
    /// `orderOut(nil)`.
    fn order_out(&self);
}

/// Looks for the caret and tells where it is.
pub type CaretFound = Arc<dyn Fn(Option<CGRect>) + Send + Sync>;

/// The calls of the controller to the system.
pub trait CaretIndicatorSystem: Send + Sync {
    /// Makes the panel, `CaretIndicatorLayout::SIZE` big, not yet on screen.
    fn make_panel(&self) -> Arc<dyn CaretIndicatorPanel>;
    /// `NSScreen.screens`.
    fn screens(&self) -> Vec<ScreenInfo>;

    /// `CaretLocator.caretRect(excludingPID: own)` now and every 200 ms,
    /// off the main thread; what it finds comes back on the main thread.
    fn follow_caret(&self, found: CaretFound) -> Cancel {
        let stopped = Arc::new(AtomicBool::new(false));
        let ended = stopped.clone();
        std::thread::spawn(move || {
            while !ended.load(Ordering::SeqCst) {
                let next = std::time::Instant::now() + CaretIndicatorController::INTERVAL;
                let rect = CaretLocator::caret_rect(Some(std::process::id() as libc::pid_t));
                let found = found.clone();
                dispatch_main(move || found(rect));
                std::thread::sleep(next.saturating_duration_since(std::time::Instant::now()));
            }
        });
        Arc::new(move || stopped.store(true, Ordering::SeqCst))
    }
}

struct CaretState {
    panel: Option<Arc<dyn CaretIndicatorPanel>>,
    timer: Option<Cancel>,
    is_visible: bool,
    generation: i64,
    on_visibility_change: Option<Arc<dyn Fn(bool) + Send + Sync>>,
}

/// A small animated line next to the text caret while a turn is being
/// processed. It never takes the mouse or the focus.
///
/// Main thread (`@MainActor`).
pub struct CaretIndicatorController {
    this: Weak<Self>,
    system: Arc<dyn CaretIndicatorSystem>,
    state: Mutex<CaretState>,
}

impl CaretIndicatorController {
    pub const INTERVAL: Duration = Duration::from_millis(200);

    pub fn new(system: Arc<dyn CaretIndicatorSystem>) -> Arc<Self> {
        Arc::new_cyclic(|this| Self {
            this: this.clone(),
            system,
            state: Mutex::new(CaretState {
                panel: None,
                timer: None,
                is_visible: false,
                generation: 0,
                on_visibility_change: None,
            }),
        })
    }

    pub fn is_visible(&self) -> bool {
        lock(&self.state).is_visible
    }

    pub fn is_running(&self) -> bool {
        lock(&self.state).timer.is_some()
    }

    fn place(&self, caret: Option<CGRect>, generation: i64) {
        {
            let state = lock(&self.state);
            if generation != state.generation || state.timer.is_none() {
                return;
            }
        }
        let screens = self.system.screens();
        let visible_frames: Vec<CGRect> = screens.iter().map(|screen| screen.visible_frame).collect();
        let frame = caret.zip(screens.first()).and_then(|(caret, primary)| {
            CaretIndicatorLayout::frame(caret, primary.frame.size.height, &visible_frames)
        });
        let Some(frame) = frame else {
            self.order_out();
            self.set_visible(false);
            return;
        };
        let existing = lock(&self.state).panel.clone();
        let panel = existing.unwrap_or_else(|| self.system.make_panel());
        lock(&self.state).panel = Some(panel.clone());
        if panel.frame() != frame {
            panel.set_frame(frame);
        }
        if !panel.is_visible() {
            panel.order_front_regardless();
        }
        self.set_visible(true);
    }

    fn order_out(&self) {
        let panel = lock(&self.state).panel.clone();
        if let Some(panel) = panel {
            panel.order_out();
        }
    }

    fn set_visible(&self, visible: bool) {
        let handler = {
            let mut state = lock(&self.state);
            if state.is_visible == visible {
                return;
            }
            state.is_visible = visible;
            state.on_visibility_change.clone()
        };
        if let Some(handler) = handler {
            handler(visible);
        }
    }
}

impl ProcessingLine for CaretIndicatorController {
    /// Starts following the caret of the focused control.
    fn start(&self) {
        let generation = {
            let mut state = lock(&self.state);
            if state.timer.is_some() {
                return;
            }
            state.generation += 1;
            state.generation
        };
        let me = self.this.clone();
        let timer = self.system.follow_caret(Arc::new(move |rect| {
            if let Some(this) = me.upgrade() {
                this.place(rect, generation);
            }
        }));
        lock(&self.state).timer = Some(timer);
    }

    fn stop(&self) {
        let timer = {
            let mut state = lock(&self.state);
            state.generation += 1;
            state.timer.take()
        };
        if let Some(cancel) = timer {
            cancel();
        }
        self.order_out();
        self.set_visible(false);
    }

    fn set_on_visibility_change(&self, handler: Option<Arc<dyn Fn(bool) + Send + Sync>>) {
        lock(&self.state).on_visibility_change = handler;
    }
}

/// The processing line: a travelling wave in a small dark capsule, readable
/// over light and dark text fields (`CaretIndicatorView`, 303-322): its
/// points, drawn 1.4 wide. `time`: seconds since the reference date.
pub fn caret_indicator_line(size: CGSize, time: f64) -> Vec<CGPoint> {
    let inset: CGFloat = 6.0;
    let width = size.width - inset * 2.0;
    let mid_y = size.height / 2.0;
    let amplitude = (size.height / 2.0 - 3.0) * (0.75 + 0.25 * (time * 2.4).sin());
    let steps = 40;
    (0..=steps)
        .map(|index| {
            let x = f64::from(index) / f64::from(steps);
            let envelope = (x * std::f64::consts::PI).sin();
            let y = amplitude * envelope * (x * 2.0 * std::f64::consts::PI * 2.0 - time * 6.0).sin();
            CGPoint::new(inset + x * width, mid_y - y)
        })
        .collect()
}

// ---- UntypeAppDelegate of NativeUntypeUILauncher.swift (54-339) ----

/// The rules of the main window's size and of the launch.
pub enum UntypeAppWindowRules {}

impl UntypeAppWindowRules {
    /// The compact window, its smallest size too.
    pub const MINI_SIZE: CGSize = CGSize { width: 440.0, height: 260.0 };
    pub const MAIN_MIN_SIZE: CGSize = CGSize { width: 860.0, height: 620.0 };

    /// `contentMinSize` (105, 234, 240).
    pub const fn content_min_size(compact: bool) -> CGSize {
        if compact { Self::MINI_SIZE } else { Self::MAIN_MIN_SIZE }
    }

    /// The size of the window's content at launch (92-97), and when it
    /// leaves or enters the compact mode.
    pub fn content_size(settings: &UntypeUISettings) -> CGSize {
        if settings.compact_window {
            Self::MINI_SIZE
        } else {
            CGSize::new(settings.window_width, settings.window_height)
        }
    }

    /// The window's frame after the compact mode was switched (229-247),
    /// shown animated; its top edge stays about where it is.
    /// `frame_size`: `frameRect(forContentRect:)` of `content`.
    ///
    /// PORT-NOTE: as in Swift, the height of the title bar is not in the
    /// change of the origin.
    pub fn switched_frame(frame: CGRect, content: CGSize, frame_size: CGSize) -> CGRect {
        CGRect::new(
            CGPoint::new(frame.origin.x, frame.origin.y + (frame.size.height - content.height)),
            frame_size,
        )
    }

    /// After a resize (257-271): the size to keep in the settings. `size`:
    /// that of `contentLayoutRect`. The compact window's is fixed, and a
    /// restored autosaved frame can be smaller than the persisted minimum
    /// (the content area excludes the toolbar); such a size is not saved.
    pub fn size_to_keep(compact: bool, size: CGSize) -> Option<(f64, f64)> {
        (!compact && size.width >= Self::MAIN_MIN_SIZE.width && size.height >= Self::MAIN_MIN_SIZE.height)
            .then_some((size.width, size.height))
    }

    /// Same rule as the welcome sheet: show the window at launch while
    /// microphone, Accessibility or credentials still need attention (219-227).
    pub fn needs_setup(settings: &UntypeUISettings, recently_skipped: bool) -> bool {
        !(settings.compact_window || recently_skipped) && !UntypeRootView::is_set_up(settings)
    }
}

/// What an item of the application's menu does (285-338).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MainMenuAction {
    About,
    /// `settingsWindow?.show(tab: nil)`.
    Settings,
    Hide,
    HideOthers,
    ShowAll,
    Quit,
    /// `performClose` of the key window.
    CloseWindow,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    /// The main window at the tab "history".
    History,
    Minimize,
}

/// An item of the application's menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MainMenuItem {
    pub title: &'static str,
    pub action: MainMenuAction,
    /// `keyEquivalent`, with Command; empty: none.
    pub key: &'static str,
    pub option: bool,
    pub shift: bool,
}

/// The menu bar (285-338): the title of each menu (the first has none, it is
/// the application's) and its items, None being a separator. "Window" is
/// also `NSApplication.windowsMenu`.
pub fn main_menu() -> [(&'static str, Vec<Option<MainMenuItem>>); 4] {
    use MainMenuAction as Action;
    let item = |title, action, key| Some(MainMenuItem { title, action, key, option: false, shift: false });
    [
        ("", vec![
            item("About untype", Action::About, ""),
            None,
            item("Settings…", Action::Settings, ","),
            None,
            item("Hide untype", Action::Hide, "h"),
            item("Hide Others", Action::HideOthers, "h").map(|item| MainMenuItem { option: true, ..item }),
            item("Show All", Action::ShowAll, ""),
            None,
            item("Quit untype", Action::Quit, "q"),
        ]),
        ("File", vec![item("Close Window", Action::CloseWindow, "w")]),
        ("Edit", vec![
            item("Undo", Action::Undo, "z"),
            item("Redo", Action::Redo, "z").map(|item| MainMenuItem { shift: true, ..item }),
            None,
            item("Cut", Action::Cut, "x"),
            item("Copy", Action::Copy, "c"),
            item("Paste", Action::Paste, "v"),
            item("Select All", Action::SelectAll, "a"),
        ]),
        ("Window", vec![
            item("History", Action::History, "2"),
            None,
            item("Minimize", Action::Minimize, "m"),
        ]),
    ]
}
