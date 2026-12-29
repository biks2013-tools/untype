//! Port of Sources/UntypeMac/NativeUntypeUILauncher.swift — UntypeCarbonHotkeyMonitor, untypeCarbonHotkeyEventHandler (lines 6928–7058)
//!
//! `objc2-carbon` 0.3.2 has no declarations at all, so the few functions and
//! constants of HIToolbox used here are declared at the end of this file.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr;
use std::rc::Rc;
use std::sync::Arc;

use objc2::MainThreadMarker;

use crate::untype_hotkey_descriptor::UntypeHotkeyDescriptor;
use crate::untype_hotkey_event::{UntypeHotkeyEvent, UntypeHotkeyEventHandler};
use crate::untype_hotkey_shared_state::UntypeHotkeySharedState;

const SIGNATURE: u32 = 0x554E_5450; // UNTP
const SOURCE: &str = "carbon-hotkey";

/// The hotkey registered with macOS itself; needs no permission.
///
/// `emit` is called on the main thread, inside the Carbon event handler: it
/// must return at once and must not start, stop or drop anything (Swift hops
/// to the main queue in it, and so does `UntypeHotkeyMonitor`).
pub struct UntypeCarbonHotkeyMonitor {
    context: Rc<Context>,
}

/// What the handler's `userInfo` points to. Being an `Rc`, it keeps the
/// monitor on the thread that made it.
struct Context {
    descriptor: UntypeHotkeyDescriptor,
    state: Arc<UntypeHotkeySharedState>,
    emit: UntypeHotkeyEventHandler,
    hotkey_refs: RefCell<Vec<EventHotKeyRef>>,
    handler_ref: Cell<EventHandlerRef>,
}

impl UntypeCarbonHotkeyMonitor {
    pub fn new(
        descriptor: UntypeHotkeyDescriptor,
        state: Arc<UntypeHotkeySharedState>,
        emit: UntypeHotkeyEventHandler,
    ) -> Self {
        Self {
            context: Rc::new(Context {
                descriptor,
                state,
                emit,
                hotkey_refs: RefCell::new(Vec::new()),
                handler_ref: Cell::new(ptr::null_mut()),
            }),
        }
    }

    /// Registers the hotkey again after `suspend()`.
    pub fn resume(&self) {
        if !self.is_suspended() || self.context.handler_ref.get().is_null() {
            return;
        }
        self.register_hotkeys();
    }

    /// Gives the key combination back to the system, so the app in front
    /// gets it; the handler stays installed.
    pub fn suspend(&self) {
        for hotkey_ref in self.context.hotkey_refs.take() {
            // SAFETY: registered by `register_hotkeys` and removed only once.
            unsafe { UnregisterEventHotKey(hotkey_ref) };
        }
    }

    pub fn is_suspended(&self) -> bool {
        self.context.hotkey_refs.borrow().is_empty()
    }

    /// Carbon delivers the events on the main thread, through the run loop
    /// of `NSApplication`.
    pub fn start(&self, _mtm: MainThreadMarker) -> bool {
        if self.context.descriptor.carbon_key_code().is_none() {
            return false;
        }
        let event_types = [
            EventTypeSpec { event_class: K_EVENT_CLASS_KEYBOARD, event_kind: K_EVENT_HOT_KEY_PRESSED },
            EventTypeSpec { event_class: K_EVENT_CLASS_KEYBOARD, event_kind: K_EVENT_HOT_KEY_RELEASED },
        ];
        let mut handler_ref: EventHandlerRef = ptr::null_mut();
        // SAFETY: the pointers are valid for the call, and `userInfo` stays
        // valid until `stop()` (at the latest in `drop`) removes the handler.
        let handler_status = unsafe {
            InstallEventHandler(
                GetApplicationEventTarget(),
                Some(untype_carbon_hotkey_event_handler),
                event_types.len() as _,
                event_types.as_ptr(),
                Rc::as_ptr(&self.context).cast_mut().cast::<c_void>(),
                &mut handler_ref,
            )
        };
        self.context.handler_ref.set(handler_ref);
        if handler_status != NO_ERR {
            return false;
        }
        self.register_hotkeys();
        if self.is_suspended() {
            self.stop();
            return false;
        }
        true
    }

    fn register_hotkeys(&self) {
        let Some(key_code) = self.context.descriptor.carbon_key_code() else {
            return;
        };
        for (id, modifiers) in (1u32..).zip(self.context.descriptor.carbon_modifier_combinations()) {
            let mut hotkey_ref: EventHotKeyRef = ptr::null_mut();
            let hotkey_id = EventHotKeyID { signature: SIGNATURE, id };
            // SAFETY: plain values and a valid place for the result.
            let status = unsafe {
                RegisterEventHotKey(
                    u32::from(key_code),
                    modifiers,
                    hotkey_id,
                    GetApplicationEventTarget(),
                    0,
                    &mut hotkey_ref,
                )
            };
            if status == NO_ERR && !hotkey_ref.is_null() {
                self.context.hotkey_refs.borrow_mut().push(hotkey_ref);
            }
        }
    }

    pub fn stop(&self) {
        self.suspend();
        let handler_ref = self.context.handler_ref.replace(ptr::null_mut());
        if !handler_ref.is_null() {
            // SAFETY: installed by `start` and removed only once.
            unsafe { RemoveEventHandler(handler_ref) };
        }
    }

    /// `GetEventKind` of the event, or `None` for a missing event → the
    /// status the Carbon handler returns.
    #[doc(hidden)]
    pub fn handle(&self, event_kind: Option<u32>) -> i32 {
        self.context.handle(event_kind)
    }
}

// PORT-NOTE: Swift relies on `stop()` being called before the object goes;
// here dropping stops it too, since the handler would otherwise be left with
// a dangling pointer.
impl Drop for UntypeCarbonHotkeyMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Context {
    fn handle(&self, event_kind: Option<u32>) -> OSStatus {
        match event_kind {
            Some(K_EVENT_HOT_KEY_PRESSED) => {
                (self.emit)(UntypeHotkeyEvent::Trace(format!("{SOURCE} down")));
                if self.state.mark_pressed() {
                    (self.emit)(UntypeHotkeyEvent::Press { source: SOURCE.to_string() });
                }
                NO_ERR
            }
            Some(K_EVENT_HOT_KEY_RELEASED) => {
                (self.emit)(UntypeHotkeyEvent::Trace(format!("{SOURCE} up")));
                if self.state.mark_released() {
                    (self.emit)(UntypeHotkeyEvent::Release { source: SOURCE.to_string() });
                }
                NO_ERR
            }
            _ => EVENT_NOT_HANDLED_ERR,
        }
    }
}

unsafe extern "C-unwind" fn untype_carbon_hotkey_event_handler(
    _call: EventHandlerCallRef,
    event: EventRef,
    user_info: *mut c_void,
) -> OSStatus {
    if user_info.is_null() {
        return EVENT_NOT_HANDLED_ERR;
    }
    // SAFETY: `user_info` is the live `Rc<Context>` of `start`, and this is
    // the main thread, where that `Rc` lives. The extra count keeps the
    // context alive through the call.
    let context = unsafe {
        let context = user_info.cast_const().cast::<Context>();
        Rc::increment_strong_count(context);
        Rc::from_raw(context)
    };
    // SAFETY: Carbon passes a valid event for the time of the call.
    context.handle(if event.is_null() { None } else { Some(unsafe { GetEventKind(event) }) })
}

// Carbon.HIToolbox (CarbonEventsCore.h, CarbonEvents.h), 64-bit.

type OSStatus = i32;
type EventRef = *mut c_void;
type EventTargetRef = *mut c_void;
type EventHandlerRef = *mut c_void;
type EventHandlerCallRef = *mut c_void;
type EventHotKeyRef = *mut c_void;
type EventHandlerUPP = Option<unsafe extern "C-unwind" fn(EventHandlerCallRef, EventRef, *mut c_void) -> OSStatus>;

#[repr(C)]
struct EventTypeSpec {
    event_class: u32,
    event_kind: u32,
}

#[repr(C)]
struct EventHotKeyID {
    signature: u32,
    id: u32,
}

const NO_ERR: OSStatus = 0;
const EVENT_NOT_HANDLED_ERR: OSStatus = -9874;
const K_EVENT_CLASS_KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
const K_EVENT_HOT_KEY_PRESSED: u32 = 5;
const K_EVENT_HOT_KEY_RELEASED: u32 = 6;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C-unwind" {
    fn GetApplicationEventTarget() -> EventTargetRef;
    fn InstallEventHandler(
        target: EventTargetRef,
        handler: EventHandlerUPP,
        num_types: std::ffi::c_ulong,
        list: *const EventTypeSpec,
        user_data: *mut c_void,
        out_ref: *mut EventHandlerRef,
    ) -> OSStatus;
    fn RemoveEventHandler(handler: EventHandlerRef) -> OSStatus;
    fn GetEventKind(event: EventRef) -> u32;
    fn RegisterEventHotKey(
        key_code: u32,
        modifiers: u32,
        id: EventHotKeyID,
        target: EventTargetRef,
        options: u32,
        out_ref: *mut EventHotKeyRef,
    ) -> OSStatus;
    fn UnregisterEventHotKey(hotkey: EventHotKeyRef) -> OSStatus;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The values Swift sees in `Carbon.HIToolbox` (recorded in the
    /// constants of tests/fixtures/hotkey_group.json).
    #[test]
    fn carbon_constants() {
        assert_eq!(K_EVENT_CLASS_KEYBOARD, 1_801_812_322);
        assert_eq!((K_EVENT_HOT_KEY_PRESSED, K_EVENT_HOT_KEY_RELEASED), (5, 6));
        assert_eq!(EVENT_NOT_HANDLED_ERR, -9874);
        assert_eq!(SIGNATURE, 1_431_196_752);
    }
}
