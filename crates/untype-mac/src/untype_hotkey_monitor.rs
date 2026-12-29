//! Port of Sources/UntypeMac/NativeUntypeUILauncher.swift — UntypeHotkeyMonitor (lines 6703–6926)

use std::cell::{Cell, RefCell};
use std::ptr::{self, NonNull};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use block2::RcBlock;
use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2_app_kit::{
    NSEvent, NSEventMask, NSEventModifierFlags, NSEventType, NSWorkspace, NSWorkspaceDidActivateApplicationNotification,
};
use objc2_application_services::AXIsProcessTrusted;
use objc2_core_graphics::CGKeyCode;
use objc2_foundation::{NSNotification, NSOperationQueue};
use untype_core::untype_error::UntypeError;

use crate::keystroke_forwarding_apps::KeystrokeForwardingApps;
use crate::untype_carbon_hotkey_monitor::UntypeCarbonHotkeyMonitor;
use crate::untype_hotkey_descriptor::{HotkeyModifiers, UntypeHotkeyDescriptor, operator_key_for_hotkey_key};
use crate::untype_hotkey_event::{UntypeHotkeyEvent, UntypeHotkeyEventHandler, is_untype_synthetic_keyboard_event};
use crate::untype_hotkey_shared_state::UntypeHotkeySharedState;
use crate::untype_quartz_hotkey_event_tap::UntypeQuartzHotkeyEventTap;
use crate::untype_ui_settings::UntypeUISettings;

/// What the Swift monitor writes into the UI model besides the hotkey
/// actions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UntypeHotkeyMonitorNotice {
    /// `model.hotkeyMonitorStatus = …`
    Status(String),
    /// `model.events.append(…)`
    Event(String),
    /// `model.appendEvent(…)`
    AppendEvent(String),
}

pub type UntypeHotkeyMonitorNoticeHandler = Arc<dyn Fn(UntypeHotkeyMonitorNotice) + Send + Sync>;

/// Push-to-talk's ears: the Quartz event tap, the Carbon hotkey and the
/// AppKit monitors, which share one press/release state.
///
/// PORT-NOTE: Swift holds the UI model weakly and calls it. Here the model is
/// two handlers, both always called on the main thread:
/// - `on_event`: `Press` → `model.handleHotkeyPress`, `Release` →
///   `handleHotkeyRelease`, `ToggleOperator` → `toggleOperator`,
///   `AskPress` → `handle_ask_hotkey_press` (not in Swift), `SelectionHotkey` → `handleSelectionHotkey`. Called from a block of the
///   main queue of its own, never from inside a listener's callback or
///   `configure`. `Warning` and `Trace` never arrive here; they become
///   notices with the texts of the Swift code.
/// - `on_notice`: called in the same order as Swift writes to the model.
///   From `configure` it is called synchronously, on the caller's stack, so
///   a handler that updates the entity from which `configure` is called has
///   to pass the notice on (e.g. through a channel) instead of updating it
///   there and then.
///
/// To keep their order, send both to the same channel.
pub struct UntypeHotkeyMonitor {
    inner: Rc<Inner>,
}

struct Inner {
    mtm: MainThreadMarker,
    /// Itself, for the blocks and handlers (Swift `[weak self]`).
    this: Weak<Inner>,
    /// The same, to be carried through the main queue.
    sendable_this: Arc<MainThreadBound<Weak<Inner>>>,
    on_event: UntypeHotkeyEventHandler,
    on_notice: UntypeHotkeyMonitorNoticeHandler,
    local_monitor: RefCell<Option<Retained<AnyObject>>>,
    global_monitor: RefCell<Option<Retained<AnyObject>>>,
    descriptor: RefCell<Option<Rc<UntypeHotkeyDescriptor>>>,
    /// The selection hotkey (no press/release state: one action per press).
    selection_descriptor: RefCell<Option<Rc<UntypeHotkeyDescriptor>>>,
    /// The push-to-ask hotkey.
    ask_descriptor: RefCell<Option<Rc<UntypeHotkeyDescriptor>>>,
    /// The hotkey of "Only my voice".
    voice_descriptor: RefCell<Option<Rc<UntypeHotkeyDescriptor>>>,
    event_tap: RefCell<Option<UntypeQuartzHotkeyEventTap>>,
    carbon_monitor: RefCell<Option<UntypeCarbonHotkeyMonitor>>,
    state: Arc<UntypeHotkeySharedState>,
    activation_observer: RefCell<Option<Retained<ProtocolObject<dyn NSObjectProtocol>>>>,
    /// The hotkey is left to a virtual machine or remote desktop in front.
    yielding_to_forwarding_app: Cell<bool>,
}

impl UntypeHotkeyMonitor {
    pub fn new(
        mtm: MainThreadMarker,
        on_event: UntypeHotkeyEventHandler,
        on_notice: UntypeHotkeyMonitorNoticeHandler,
    ) -> Self {
        Self {
            inner: Rc::new_cyclic(|this| Inner {
                mtm,
                this: this.clone(),
                sendable_this: Arc::new(MainThreadBound::new(this.clone(), mtm)),
                on_event,
                on_notice,
                local_monitor: RefCell::new(None),
                global_monitor: RefCell::new(None),
                descriptor: RefCell::new(None),
                selection_descriptor: RefCell::new(None),
                ask_descriptor: RefCell::new(None),
                voice_descriptor: RefCell::new(None),
                event_tap: RefCell::new(None),
                carbon_monitor: RefCell::new(None),
                state: Arc::new(UntypeHotkeySharedState::new()),
                activation_observer: RefCell::new(None),
                yielding_to_forwarding_app: Cell::new(false),
            }),
        }
    }

    pub fn configure(&self, settings: &UntypeUISettings) {
        self.stop();
        if !settings.hotkey_enabled {
            self.inner.notice(UntypeHotkeyMonitorNotice::Status("disabled".to_string()));
            return;
        }
        if let Err(error) = self.inner.start(settings) {
            self.inner.notice(UntypeHotkeyMonitorNotice::Status("invalid hotkey".to_string()));
            self.inner.notice(UntypeHotkeyMonitorNotice::Event(format!("diagnostic.warning: {error}")));
        }
    }

    pub fn stop(&self) {
        self.inner.stop();
    }
}

// PORT-NOTE: Swift relies on `stop()` being called before the object goes
// (the app delegate does it); here dropping does it too.
impl Drop for UntypeHotkeyMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Inner {
    fn notice(&self, notice: UntypeHotkeyMonitorNotice) {
        (self.on_notice)(notice);
    }

    /// The `do` block of Swift's `configure`.
    fn start(&self, settings: &UntypeUISettings) -> Result<(), UntypeError> {
        let descriptor = UntypeHotkeyDescriptor::new(&settings.hotkey)?;
        *self.descriptor.borrow_mut() = Some(Rc::new(descriptor.clone()));
        let selection_descriptor = if settings.selection_hotkey_enabled {
            Some(UntypeHotkeyDescriptor::new(&settings.selection_hotkey)?)
        } else {
            None
        };
        *self.selection_descriptor.borrow_mut() = selection_descriptor.clone().map(Rc::new);
        let ask_descriptor = settings.ask_hotkey.as_deref().map(UntypeHotkeyDescriptor::new).transpose()?;
        *self.ask_descriptor.borrow_mut() = ask_descriptor.clone().map(Rc::new);
        let voice_descriptor =
            settings.voice_hotkey_keys().as_deref().map(UntypeHotkeyDescriptor::new).transpose()?;
        *self.voice_descriptor.borrow_mut() = voice_descriptor.clone().map(Rc::new);
        self.state.reset();
        // SAFETY: only reads the state of the permission.
        if !unsafe { AXIsProcessTrusted() } {
            self.notice(UntypeHotkeyMonitorNotice::Event(
                "diagnostic.warning: Accessibility/Input Monitoring may be required for global hotkey release detection."
                    .to_string(),
            ));
        }
        let operator_shortcuts = settings
            .held_operator_keys()
            .into_iter()
            .map(|(keys, operator)| Ok((UntypeHotkeyDescriptor::new(&keys)?, operator)))
            .collect::<Result<_, UntypeError>>()?;
        let carbon_monitor =
            UntypeCarbonHotkeyMonitor::new(descriptor.clone(), Arc::clone(&self.state), self.emit_handler());
        let carbon_started = carbon_monitor.start(self.mtm);
        if carbon_started {
            *self.carbon_monitor.borrow_mut() = Some(carbon_monitor);
        } else {
            self.notice(UntypeHotkeyMonitorNotice::Event(CARBON_UNAVAILABLE.to_string()));
        }
        let tap = UntypeQuartzHotkeyEventTap::new(
            descriptor,
            selection_descriptor,
            Arc::clone(&self.state),
            self.emit_handler(),
        )
        .with_ask(ask_descriptor)
        .with_voice(voice_descriptor)
        .with_operator_shortcuts(operator_shortcuts);
        let tap_started = tap.start(self.mtm);
        if tap_started {
            *self.event_tap.borrow_mut() = Some(tap);
        }
        let listeners = ListenersOutcome::new(carbon_started, tap_started);
        self.state.set_release_hook_available(listeners.release_hook_available);
        self.notice(UntypeHotkeyMonitorNotice::Status(listeners.status.to_string()));
        if let Some(warning) = listeners.warning {
            self.notice(UntypeHotkeyMonitorNotice::Event(warning));
        }
        if listeners.needs_global_monitor {
            let this = self.this.clone();
            let block = RcBlock::new(move |event: NonNull<NSEvent>| {
                if let Some(this) = this.upgrade() {
                    // SAFETY: AppKit passes a valid event for the call.
                    this.handle(unsafe { event.as_ref() }, "global-monitor");
                }
            });
            *self.global_monitor.borrow_mut() =
                NSEvent::addGlobalMonitorForEventsMatchingMask_handler(monitored_events(), &block);
        }
        let this = self.this.clone();
        let block = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
            let Some(this) = this.upgrade() else {
                return event.as_ptr();
            };
            // SAFETY: AppKit passes a valid event for the call.
            if this.handle(unsafe { event.as_ref() }, "local-monitor") { ptr::null_mut() } else { event.as_ptr() }
        });
        // SAFETY: the block returns null or the event it was given.
        *self.local_monitor.borrow_mut() =
            unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(monitored_events(), &block) };
        self.notice(UntypeHotkeyMonitorNotice::AppendEvent(format!(
            "diagnostic.info: [untype] hotkey monitor: {} ({})",
            listeners.status, settings.hotkey
        )));
        let this = self.this.clone();
        let block = RcBlock::new(move |_: NonNull<NSNotification>| {
            if let Some(this) = this.upgrade() {
                this.follow_app_in_front();
            }
        });
        // SAFETY: the block runs on the main queue, where `this` lives.
        let observer = unsafe {
            NSWorkspace::sharedWorkspace().notificationCenter().addObserverForName_object_queue_usingBlock(
                Some(NSWorkspaceDidActivateApplicationNotification),
                None,
                Some(&NSOperationQueue::mainQueue()),
                &block,
            )
        };
        *self.activation_observer.borrow_mut() = Some(observer);
        self.follow_app_in_front();
        Ok(())
    }

    /// Swift `emit: { [weak self] event in dispatchToUI { self?.dispatch(event) } }`.
    fn emit_handler(&self) -> UntypeHotkeyEventHandler {
        let this = Arc::clone(&self.sendable_this);
        Arc::new(move |event| {
            let this = Arc::clone(&this);
            dispatch_to_ui(move |mtm| {
                if let Some(this) = this.get(mtm).upgrade() {
                    this.dispatch(event);
                }
            });
        })
    }

    /// A virtual machine or remote desktop in front gets the hotkey, for an
    /// untype running inside it (FR-107); any other app, untype keeps it.
    /// While a press of untype's own is held, nothing changes until its
    /// release.
    fn follow_app_in_front(&self) {
        let frontmost = NSWorkspace::sharedWorkspace().frontmostApplication();
        let bundle_identifier = frontmost.and_then(|app| app.bundleIdentifier()).map(|id| id.to_string());
        let yielding = KeystrokeForwardingApps::contains(bundle_identifier.as_deref());
        self.state.set_yielding(yielding);
        if self.state.is_pressed() {
            return;
        }
        if let Some(carbon_monitor) = self.carbon_monitor.borrow().as_ref() {
            if yielding {
                carbon_monitor.suspend();
            } else {
                carbon_monitor.resume();
            }
        }
        if yielding != self.yielding_to_forwarding_app.replace(yielding) {
            self.notice(UntypeHotkeyMonitorNotice::AppendEvent(
                if yielding {
                    "diagnostic.info: [untype] a virtual machine or remote desktop is in front: the push-to-talk hotkey is left to it"
                } else {
                    "diagnostic.info: [untype] the push-to-talk hotkey is untype's again"
                }
                .to_string(),
            ));
        }
    }

    fn stop(&self) {
        if let Some(observer) = self.activation_observer.take() {
            let observer: &AnyObject = (*observer).as_ref();
            // SAFETY: the observer this notification center returned.
            unsafe { NSWorkspace::sharedWorkspace().notificationCenter().removeObserver(observer) };
        }
        self.yielding_to_forwarding_app.set(false);
        if let Some(event_tap) = self.event_tap.take() {
            event_tap.stop();
        }
        if let Some(carbon_monitor) = self.carbon_monitor.take() {
            carbon_monitor.stop();
        }
        if let Some(local_monitor) = self.local_monitor.take() {
            // SAFETY: a monitor AppKit returned, removed once.
            unsafe { NSEvent::removeMonitor(&local_monitor) };
        }
        if let Some(global_monitor) = self.global_monitor.take() {
            // SAFETY: a monitor AppKit returned, removed once.
            unsafe { NSEvent::removeMonitor(&global_monitor) };
        }
        // `descriptor` stays, as in Swift.
        self.selection_descriptor.take();
        self.ask_descriptor.take();
        self.voice_descriptor.take();
        self.state.reset();
    }

    /// True when the event is swallowed (the local monitor only).
    fn handle(&self, event: &NSEvent, source: &str) -> bool {
        let descriptor = self.descriptor.borrow().clone();
        let selection_descriptor = self.selection_descriptor.borrow().clone();
        let ask_descriptor = self.ask_descriptor.borrow().clone();
        let Some(descriptor) = descriptor else {
            return false;
        };
        let voice_descriptor = self.voice_descriptor.borrow().clone();
        let key_event = AppKitKeyEvent::new(event);
        if let Some(voice) = voice_descriptor
            && !self.state.passes_through()
            && presses(&voice, &key_event)
        {
            if !key_event.is_a_repeat {
                self.dispatch(UntypeHotkeyEvent::VoiceHotkey { source: source.to_string() });
            }
            return true;
        }
        handle_app_kit_event_with_ask(
            &descriptor,
            ask_descriptor.as_deref(),
            selection_descriptor.as_deref(),
            &self.state,
            &key_event,
            source,
            &mut |event| self.dispatch(event),
        )
    }

    fn dispatch(&self, event: UntypeHotkeyEvent) {
        let this = Arc::clone(&self.sendable_this);
        let on_event = Arc::clone(&self.on_event);
        let on_notice = Arc::clone(&self.on_notice);
        dispatch_to_ui(move |mtm| {
            let is_release = matches!(event, UntypeHotkeyEvent::Release { .. });
            deliver_to_model(event, &*on_event, &*on_notice);
            if is_release && let Some(this) = this.get(mtm).upgrade() {
                // A press held while a virtual machine came to the front:
                // the hotkey is handed over now that it is released.
                this.follow_app_in_front();
            }
        });
    }
}

/// Swift `dispatchToUI(_:)`.
fn dispatch_to_ui(work: impl FnOnce(MainThreadMarker) + Send + 'static) {
    DispatchQueue::main().exec_async(move || {
        work(MainThreadMarker::new().expect("the main queue runs on the main thread"));
    });
}

fn monitored_events() -> NSEventMask {
    NSEventMask::KeyDown | NSEventMask::KeyUp | NSEventMask::FlagsChanged
}

const CARBON_UNAVAILABLE: &str = "diagnostic.warning: Carbon global hotkey registration could not start. Background push-to-talk depends on the Quartz event tap or AppKit fallback monitors.";

/// Which listeners run, as decided by what macOS allowed: the branches of
/// Swift's `configure` without the system calls.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListenersOutcome {
    /// Without it a second press ends the recording (press-to-toggle).
    pub release_hook_available: bool,
    pub status: &'static str,
    pub warning: Option<String>,
    pub needs_global_monitor: bool,
}

impl ListenersOutcome {
    pub fn new(carbon_started: bool, tap_started: bool) -> Self {
        if tap_started {
            return Self {
                release_hook_available: true,
                status: if carbon_started {
                    "global event tap + carbon hotkey ready"
                } else {
                    "global event tap ready"
                },
                warning: None,
                needs_global_monitor: false,
            };
        }
        Self {
            release_hook_available: carbon_started,
            status: if carbon_started {
                "carbon global hotkey ready; event tap unavailable"
            } else {
                "fallback monitor active; press again if release is blocked"
            },
            warning: Some(format!(
                "diagnostic.warning: Quartz hotkey event tap could not start. {}",
                if carbon_started {
                    "Using Carbon global hotkey press/release fallback."
                } else {
                    "Falling back to NSEvent monitoring and press-to-toggle behavior if release is not detected."
                }
            )),
            needs_global_monitor: true,
        }
    }
}

#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppKitKeyEventKind {
    KeyDown,
    KeyUp,
    FlagsChanged,
}

/// What `handle_app_kit_event` needs of an `NSEvent`.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppKitKeyEvent {
    /// `None`: an event of another type.
    pub kind: Option<AppKitKeyEventKind>,
    pub key_code: CGKeyCode,
    pub modifier_flags: NSEventModifierFlags,
    pub is_a_repeat: bool,
    /// `charactersIgnoringModifiers ?? characters ?? ""`; left empty when the
    /// key code says which key it is.
    pub characters: String,
    /// One of untype's own live-typing keystrokes.
    pub is_synthetic: bool,
}

impl AppKitKeyEvent {
    pub fn new(event: &NSEvent) -> Self {
        let kind = match event.r#type() {
            NSEventType::KeyDown => Some(AppKitKeyEventKind::KeyDown),
            NSEventType::KeyUp => Some(AppKitKeyEventKind::KeyUp),
            NSEventType::FlagsChanged => Some(AppKitKeyEventKind::FlagsChanged),
            _ => None,
        };
        let key_code = event.keyCode();
        // AppKit throws when a modifier event is asked for its characters or
        // its repeat flag; Swift never asks either.
        let has_characters = matches!(kind, Some(AppKitKeyEventKind::KeyDown | AppKitKeyEventKind::KeyUp));
        let characters = if has_characters && UntypeHotkeyDescriptor::key_for_code(key_code).is_none() {
            event
                .charactersIgnoringModifiers()
                .or_else(|| event.characters())
                .map(|characters| characters.to_string())
                .unwrap_or_default()
        } else {
            String::new()
        };
        Self {
            kind,
            key_code,
            modifier_flags: event.modifierFlags(),
            is_a_repeat: kind == Some(AppKitKeyEventKind::KeyDown) && event.isARepeat(),
            characters,
            is_synthetic: event.CGEvent().is_some_and(|event| is_untype_synthetic_keyboard_event(&event)),
        }
    }
}

/// Whether the event is the press of a hotkey, by the user's own hand.
#[doc(hidden)]
pub fn presses(descriptor: &UntypeHotkeyDescriptor, event: &AppKitKeyEvent) -> bool {
    let key = UntypeHotkeyDescriptor::event_key_from(event.key_code, &event.characters);
    event.kind == Some(AppKitKeyEventKind::KeyDown)
        && !event.is_synthetic
        && descriptor.is_key(key.as_deref())
        && descriptor.modifiers_match(HotkeyModifiers::from(event.modifier_flags))
}

/// Swift `handle(event:source:suppress:)` (`suppress` is not used there).
#[doc(hidden)]
pub fn handle_app_kit_event(
    descriptor: &UntypeHotkeyDescriptor,
    selection_descriptor: Option<&UntypeHotkeyDescriptor>,
    state: &UntypeHotkeySharedState,
    event: &AppKitKeyEvent,
    source: &str,
    dispatch: &mut dyn FnMut(UntypeHotkeyEvent),
) -> bool {
    handle_app_kit_event_with_ask(descriptor, None, selection_descriptor, state, event, source, dispatch)
}

/// The same with the push-to-ask hotkey, which the Swift app does not have.
#[doc(hidden)]
pub fn handle_app_kit_event_with_ask(
    descriptor: &UntypeHotkeyDescriptor,
    ask_descriptor: Option<&UntypeHotkeyDescriptor>,
    selection_descriptor: Option<&UntypeHotkeyDescriptor>,
    state: &UntypeHotkeySharedState,
    event: &AppKitKeyEvent,
    source: &str,
    dispatch: &mut dyn FnMut(UntypeHotkeyEvent),
) -> bool {
    // untype's own live-typing keystrokes: never a hotkey press, release
    // or operator toggle.
    if event.is_synthetic {
        return false;
    }
    if state.passes_through() {
        return false;
    }
    let Some(kind) = event.kind else {
        return false;
    };
    let modifiers = HotkeyModifiers::from(event.modifier_flags);
    let event_key = || UntypeHotkeyDescriptor::event_key_from(event.key_code, &event.characters);
    let matches = |descriptor: &UntypeHotkeyDescriptor| {
        descriptor.is_key(event_key().as_deref()) && descriptor.modifiers_match(modifiers)
    };
    if kind == AppKitKeyEventKind::KeyDown {
        let is_ask = ask_descriptor.is_some_and(matches);
        if !event.is_a_repeat && (matches(descriptor) || is_ask) {
            dispatch(UntypeHotkeyEvent::Trace(format!("{source} down")));
        }
        if event.is_a_repeat && (matches(descriptor) || is_ask) {
            return true;
        }
        if state.is_pressed()
            && let Some(key) = event_key().as_deref().and_then(operator_key_for_hotkey_key)
        {
            dispatch(UntypeHotkeyEvent::ToggleOperator { key, source: source.to_string() });
            return true;
        }
        if matches(descriptor) {
            if state.release_hook_available() {
                if state.mark_pressed() {
                    dispatch(UntypeHotkeyEvent::Press { source: source.to_string() });
                }
            } else if state.toggle_pressed() {
                dispatch(UntypeHotkeyEvent::Press { source: source.to_string() });
            } else {
                dispatch(UntypeHotkeyEvent::Release { source: source.to_string() });
            }
            return true;
        }
        if is_ask {
            if state.mark_ask_pressed() {
                dispatch(UntypeHotkeyEvent::AskPress { source: source.to_string() });
            } else if !state.release_hook_available() && state.mark_released() {
                // Without a release the second press ends the turn, as for push-to-talk.
                dispatch(UntypeHotkeyEvent::Release { source: source.to_string() });
            }
            return true;
        }
        if !state.is_pressed() && selection_descriptor.is_some_and(matches) {
            if !event.is_a_repeat {
                dispatch(UntypeHotkeyEvent::SelectionHotkey { source: source.to_string() });
            }
            return true;
        }
        return false;
    }
    // Swift `releases(_: NSEvent)`: a modifier event has no key.
    let is_key_up = kind == AppKitKeyEventKind::KeyUp;
    let held = ask_descriptor.filter(|_| state.is_ask_pressed()).unwrap_or(descriptor);
    let releases = (is_key_up && held.is_key(event_key().as_deref()))
        || held.required_modifier_was_released(modifiers);
    if releases {
        dispatch(UntypeHotkeyEvent::Trace(format!("{source} {}", if is_key_up { "up" } else { "flags" })));
    }
    if state.is_pressed() && releases && state.mark_released() {
        dispatch(UntypeHotkeyEvent::Release { source: source.to_string() });
        return is_key_up;
    }
    false
}

/// The `switch` of Swift's `dispatch(_:)`: which part of the model an event
/// reaches. (What follows a release is in `Inner::dispatch`.)
#[doc(hidden)]
pub fn deliver_to_model(
    event: UntypeHotkeyEvent,
    on_event: &(dyn Fn(UntypeHotkeyEvent) + Send + Sync),
    on_notice: &(dyn Fn(UntypeHotkeyMonitorNotice) + Send + Sync),
) {
    match event {
        UntypeHotkeyEvent::Press { .. }
        | UntypeHotkeyEvent::AskPress { .. }
        | UntypeHotkeyEvent::Release { .. }
        | UntypeHotkeyEvent::VoiceHotkey { .. }
        | UntypeHotkeyEvent::SelectionHotkey { .. } => on_event(event),
        UntypeHotkeyEvent::ToggleOperator { key, ref source } => {
            on_notice(UntypeHotkeyMonitorNotice::AppendEvent(format!(
                "diagnostic.info: [untype] protocol operator hotkey {} ({source})",
                key.as_str()
            )));
            on_event(event);
        }
        UntypeHotkeyEvent::Warning(message) => {
            on_notice(UntypeHotkeyMonitorNotice::Status("event tap warning".to_string()));
            on_notice(UntypeHotkeyMonitorNotice::Event(format!("diagnostic.warning: {message}")));
        }
        UntypeHotkeyEvent::Trace(message) => {
            on_notice(UntypeHotkeyMonitorNotice::AppendEvent(format!(
                "diagnostic.info: [untype] hotkey raw: {message}"
            )));
        }
    }
}
