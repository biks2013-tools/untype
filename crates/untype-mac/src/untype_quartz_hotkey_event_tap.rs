//! Port of Sources/UntypeMac/NativeUntypeUILauncher.swift — UntypeQuartzHotkeyEventTap, untypeHotkeyEventTapCallback (lines 7148–7255, 7411–7420)

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::{self, NonNull};
use std::rc::Rc;
use std::sync::Arc;

use objc2::MainThreadMarker;
use objc2_core_foundation::{CFMachPort, CFRetained, CFRunLoop, CFRunLoopSource, kCFRunLoopCommonModes};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventMask, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventTapProxy,
    CGEventType,
};

use untype_core::protocol_state_machine::OperatorKey;

use crate::untype_hotkey_descriptor::{UntypeHotkeyDescriptor, operator_key_for_hotkey_key};
use crate::untype_hotkey_event::{UntypeHotkeyEvent, UntypeHotkeyEventHandler, is_untype_synthetic_keyboard_event};
use crate::untype_hotkey_shared_state::UntypeHotkeySharedState;

const SOURCE: &str = "quartz-event-tap";

/// The session event tap that catches the hotkeys before any app sees them.
///
/// `emit` is called on the main thread, inside the tap callback and before
/// macOS gets the answer whether the event is swallowed: it must return at
/// once and must not start, stop or drop anything (Swift hops to the main
/// queue in it, and so does `UntypeHotkeyMonitor`).
pub struct UntypeQuartzHotkeyEventTap {
    context: Rc<Context>,
}

/// What the callback's `userInfo` points to. Being an `Rc`, it keeps the tap
/// on the thread that made it.
struct Context {
    descriptor: UntypeHotkeyDescriptor,
    selection_descriptor: Option<UntypeHotkeyDescriptor>,
    ask_descriptor: Option<UntypeHotkeyDescriptor>,
    voice_descriptor: Option<UntypeHotkeyDescriptor>,
    /// Shortcuts the user has chosen for operators, beside their letters.
    operator_shortcuts: Vec<(UntypeHotkeyDescriptor, OperatorKey)>,
    state: Arc<UntypeHotkeySharedState>,
    emit: UntypeHotkeyEventHandler,
    event_tap: RefCell<Option<CFRetained<CFMachPort>>>,
    run_loop_source: RefCell<Option<CFRetained<CFRunLoopSource>>>,
}

impl UntypeQuartzHotkeyEventTap {
    pub fn new(
        descriptor: UntypeHotkeyDescriptor,
        selection_descriptor: Option<UntypeHotkeyDescriptor>,
        state: Arc<UntypeHotkeySharedState>,
        emit: UntypeHotkeyEventHandler,
    ) -> Self {
        Self {
            context: Rc::new(Context {
                descriptor,
                selection_descriptor,
                ask_descriptor: None,
                voice_descriptor: None,
                operator_shortcuts: Vec::new(),
                state,
                emit,
                event_tap: RefCell::new(None),
                run_loop_source: RefCell::new(None),
            }),
        }
    }

    /// The push-to-ask hotkey, before `start`.
    pub fn with_ask(mut self, ask_descriptor: Option<UntypeHotkeyDescriptor>) -> Self {
        Rc::get_mut(&mut self.context).expect("the tap is not started yet").ask_descriptor = ask_descriptor;
        self
    }

    /// The hotkey of "Only my voice", before `start`.
    pub fn with_voice(mut self, voice_descriptor: Option<UntypeHotkeyDescriptor>) -> Self {
        Rc::get_mut(&mut self.context).expect("the tap is not started yet").voice_descriptor = voice_descriptor;
        self
    }

    /// The shortcuts that switch operators also while the hotkey is held, before the letters do; before `start`.
    pub fn with_operator_shortcuts(mut self, shortcuts: Vec<(UntypeHotkeyDescriptor, OperatorKey)>) -> Self {
        Rc::get_mut(&mut self.context).expect("the tap is not started yet").operator_shortcuts = shortcuts;
        self
    }

    /// False when macOS does not allow the tap. The marker is there because
    /// the source goes to the main run loop, so the callback runs on the
    /// main thread and must find its context there.
    pub fn start(&self, _mtm: MainThreadMarker) -> bool {
        let mask: CGEventMask =
            (1 << CGEventType::KeyDown.0) | (1 << CGEventType::KeyUp.0) | (1 << CGEventType::FlagsChanged.0);
        // SAFETY: the callback has the right signature, and `userInfo` stays
        // valid until `stop()` (at the latest in `drop`) invalidates the port.
        let tap = unsafe {
            CGEvent::tap_create(
                CGEventTapLocation::SessionEventTap,
                CGEventTapPlacement::HeadInsertEventTap,
                CGEventTapOptions::Default,
                mask,
                Some(untype_hotkey_event_tap_callback),
                Rc::as_ptr(&self.context).cast_mut().cast::<c_void>(),
            )
        };
        let Some(tap) = tap else {
            return false;
        };
        let Some(source) = CFMachPort::new_run_loop_source(None, Some(&tap), 0) else {
            tap.invalidate();
            return false;
        };
        *self.context.event_tap.borrow_mut() = Some(tap.clone());
        *self.context.run_loop_source.borrow_mut() = Some(source.clone());
        if let Some(main) = CFRunLoop::main() {
            // SAFETY: reads a constant of CoreFoundation.
            main.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
        }
        CGEvent::tap_enable(&tap, true);
        true
    }

    pub fn stop(&self) {
        if let Some(source) = self.context.run_loop_source.take()
            && let Some(main) = CFRunLoop::main()
        {
            // SAFETY: reads a constant of CoreFoundation.
            main.remove_source(Some(&source), unsafe { kCFRunLoopCommonModes });
        }
        if let Some(event_tap) = self.context.event_tap.take() {
            event_tap.invalidate();
        }
    }

    /// True when the event is swallowed.
    #[doc(hidden)]
    pub fn handle(&self, event_type: CGEventType, event: &CGEvent) -> bool {
        self.context.handle(event_type, event)
    }
}

// PORT-NOTE: Swift relies on `stop()` being called before the object goes;
// here dropping stops it too, since the callback would otherwise be left
// with a dangling pointer.
impl Drop for UntypeQuartzHotkeyEventTap {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Context {
    fn operator_key(&self, event: &CGEvent) -> Option<OperatorKey> {
        let chosen = self.operator_shortcuts.iter().find(|(shortcut, _)| shortcut.matches(event)).map(|(_, key)| *key);
        chosen.or_else(|| UntypeHotkeyDescriptor::event_key(event).and_then(operator_key_for_hotkey_key))
    }

    fn handle(&self, event_type: CGEventType, event: &CGEvent) -> bool {
        let emit = |event: UntypeHotkeyEvent| (self.emit)(event);
        let source = || SOURCE.to_string();
        if event_type == CGEventType::TapDisabledByTimeout || event_type == CGEventType::TapDisabledByUserInput {
            if let Some(event_tap) = self.event_tap.borrow().as_deref() {
                CGEvent::tap_enable(event_tap, true);
            }
            emit(UntypeHotkeyEvent::Warning(
                "Quartz hotkey event tap was disabled by macOS and was re-enabled. If this repeats, grant Input Monitoring permission to the launching app."
                    .to_string(),
            ));
            return false;
        }
        if is_untype_synthetic_keyboard_event(event) || self.state.passes_through() {
            return false;
        }
        let descriptor = &self.descriptor;
        let ask = self.ask_descriptor.as_ref();
        // Whose release is looked for.
        let held = ask.filter(|_| self.state.is_ask_pressed()).unwrap_or(descriptor);
        let is_ask = ask.is_some_and(|ask| ask.matches(event));
        let is_repeat = || CGEvent::integer_value_field(Some(event), CGEventField::KeyboardEventAutorepeat) != 0;
        let is_key_down = event_type == CGEventType::KeyDown;
        let is_key_up = event_type == CGEventType::KeyUp;
        let is_up_or_flags = is_key_up || event_type == CGEventType::FlagsChanged;
        if is_key_down && (descriptor.matches(event) || is_ask) && !is_repeat() {
            emit(UntypeHotkeyEvent::Trace(format!("{SOURCE} down")));
        } else if is_up_or_flags && held.releases(event) {
            emit(UntypeHotkeyEvent::Trace(format!("{SOURCE} {}", if is_key_up { "up" } else { "flags" })));
        }
        if is_key_down {
            // At any time, also while the push-to-talk hotkey is held.
            if self.voice_descriptor.as_ref().is_some_and(|voice| voice.matches(event)) {
                if !is_repeat() {
                    emit(UntypeHotkeyEvent::VoiceHotkey { source: source() });
                }
                return true;
            }
            if (descriptor.matches(event) || is_ask) && is_repeat() {
                return true;
            }
            if self.state.is_pressed()
                && let Some(key) = self.operator_key(event)
            {
                emit(UntypeHotkeyEvent::ToggleOperator { key, source: source() });
                return true;
            }
            if descriptor.matches(event) {
                if self.state.mark_pressed() {
                    emit(UntypeHotkeyEvent::Press { source: source() });
                }
                return true;
            }
            if is_ask {
                if self.state.mark_ask_pressed() {
                    emit(UntypeHotkeyEvent::AskPress { source: source() });
                }
                return true;
            }
            if !self.state.is_pressed()
                && self.selection_descriptor.as_ref().is_some_and(|selection| selection.matches(event))
            {
                if !is_repeat() {
                    emit(UntypeHotkeyEvent::SelectionHotkey { source: source() });
                }
                return true;
            }
            return false;
        }
        if is_up_or_flags {
            if self.state.is_pressed() && held.releases(event) && self.state.mark_released() {
                emit(UntypeHotkeyEvent::Release { source: source() });
                return is_key_up;
            }
            return false;
        }
        false
    }
}

unsafe extern "C-unwind" fn untype_hotkey_event_tap_callback(
    _proxy: CGEventTapProxy,
    event_type: CGEventType,
    event: NonNull<CGEvent>,
    user_info: *mut c_void,
) -> *mut CGEvent {
    if user_info.is_null() {
        return event.as_ptr();
    }
    // SAFETY: `user_info` is the live `Rc<Context>` of `start`, and this is
    // the main thread, where that `Rc` lives. The extra count keeps the
    // context alive through the call.
    let context = unsafe {
        let context = user_info.cast_const().cast::<Context>();
        Rc::increment_strong_count(context);
        Rc::from_raw(context)
    };
    // SAFETY: macOS passes a valid event for the time of the call.
    if context.handle(event_type, unsafe { event.as_ref() }) {
        return ptr::null_mut();
    }
    event.as_ptr()
}
