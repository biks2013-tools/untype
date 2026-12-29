//! Port of Sources/UntypeMac/NativeUntypeUILauncher.swift — UntypeReturnEscapeKeyTap, untypeNamingKeyTapCallback (lines 7257–7409)

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::ffi::c_void;
use std::ptr::{self, NonNull};
use std::rc::Rc;
use std::sync::Arc;

use objc2::MainThreadMarker;
use objc2_core_foundation::{CFMachPort, CFRetained, CFRunLoop, CFRunLoopSource, kCFRunLoopCommonModes};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventMask, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventTapProxy, CGEventType,
};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::hands_free_punctuation::UserKeystroke;
use crate::untype_hotkey_descriptor::UntypeHotkeyDescriptor;
use crate::untype_hotkey_event::is_untype_synthetic_keyboard_event;

/// Return and Esc caught before the app in front sees them (the overlay
/// never takes the keyboard focus), only while they have a meaning for
/// untype: naming a meeting, or finishing a hands-free dictation turn.
/// Independent of the push-to-talk hotkey monitors; every other key, and
/// any key with a modifier, passes through untouched, but for the shortcuts
/// of `set_shortcuts`.
///
/// Both handlers are called on the main thread, inside the tap callback and
/// before macOS gets its answer: they must return at once (Swift hops to the
/// main queue in them).
pub struct UntypeReturnEscapeKeyTap {
    context: Rc<Context>,
}

/// `true`: Return or Enter (confirm); `false`: Esc (cancel).
pub type OnReturnEscapeKey = Arc<dyn Fn(bool) + Send + Sync>;
pub type OnUserKeystroke = Arc<dyn Fn(UserKeystroke) + Send + Sync>;
/// A shortcut to catch, and what its press does (on the main thread, as the other handlers).
pub type CaughtShortcut = (UntypeHotkeyDescriptor, Arc<dyn Fn() + Send + Sync>);

/// What the callback's `userInfo` points to. Being an `Rc`, it keeps the tap
/// on the thread that made it.
struct Context {
    on_key: OnReturnEscapeKey,
    event_tap: RefCell<Option<CFRetained<CFMachPort>>>,
    run_loop_source: RefCell<Option<CFRetained<CFRunLoopSource>>>,
    /// Keys whose press was caught, so their release is caught too.
    caught: RefCell<HashSet<i64>>,
    on_user_keystroke: RefCell<Option<OnUserKeystroke>>,
    ignored_shortcut_key: Cell<Option<i64>>,
    shortcuts: RefCell<Vec<CaughtShortcut>>,
}

const RETURN_KEYS: [i64; 2] = [36, 76];
const ESCAPE_KEY: i64 = 53;
const BACKSPACE_KEY: i64 = 51;
/// Arrows, Home, End, Page Up, Page Down, forward Delete, Tab.
const CARET_KEYS: [i64; 10] = [123, 124, 125, 126, 115, 119, 116, 121, 117, 48];

impl UntypeReturnEscapeKeyTap {
    /// What a key press does to the text before the caret.
    pub fn keystroke(key: i64, flags: CGEventFlags, characters: &str) -> Option<UserKeystroke> {
        let command_or_option = CGEventFlags::MaskCommand | CGEventFlags::MaskAlternate;
        // Control+J is a line feed: the new line of terminal prompts.
        if key == 38 && flags.contains(CGEventFlags::MaskControl) && !flags.intersects(command_or_option) {
            return Some(UserKeystroke::Text("\n".to_string()));
        }
        // Control+W erases the word before the caret in terminal prompts.
        if key == 13 && flags.contains(CGEventFlags::MaskControl) && !flags.intersects(command_or_option) {
            return Some(UserKeystroke::EraseWord);
        }
        if flags.intersects(CGEventFlags::MaskCommand | CGEventFlags::MaskControl) || CARET_KEYS.contains(&key) {
            return Some(UserKeystroke::Move);
        }
        if key == BACKSPACE_KEY {
            // Option+Backspace erases the word before the caret.
            return Some(if flags.contains(CGEventFlags::MaskAlternate) {
                UserKeystroke::EraseWord
            } else {
                UserKeystroke::Erase
            });
        }
        if RETURN_KEYS.contains(&key) {
            return Some(UserKeystroke::Text("\n".to_string()));
        }
        // `char::is_control` is the general category Cc, as Swift's `.control`.
        let printable: String = characters
            .graphemes(true)
            .filter(|character| {
                !character.chars().any(|scalar| scalar.is_control() || ('\u{F700}'..='\u{F8FF}').contains(&scalar))
            })
            .collect();
        if printable.is_empty() { None } else { Some(UserKeystroke::Text(printable)) }
    }

    pub fn new(on_key: OnReturnEscapeKey) -> Self {
        Self {
            context: Rc::new(Context {
                on_key,
                event_tap: RefCell::new(None),
                run_loop_source: RefCell::new(None),
                caught: RefCell::new(HashSet::new()),
                on_user_keystroke: RefCell::new(None),
                ignored_shortcut_key: Cell::new(None),
                shortcuts: RefCell::new(Vec::new()),
            }),
        }
    }

    /// Every other key the user presses, and their clicks, as far as they
    /// change what stands before the caret (never swallowed). Set before
    /// `start()`; `None`: not watched.
    pub fn set_on_user_keystroke(&self, handler: Option<OnUserKeystroke>) {
        *self.context.on_user_keystroke.borrow_mut() = handler;
    }

    /// A key that, pressed with a modifier, is untype's own hotkey and not
    /// a key of the user in the field.
    pub fn set_ignored_shortcut_key(&self, key: Option<i64>) {
        self.context.ignored_shortcut_key.set(key);
    }

    /// Not in the Swift app: shortcuts that are untype's own while the tap runs. The app in front never
    /// sees them; their repeats do nothing.
    pub fn set_shortcuts(&self, shortcuts: Vec<CaughtShortcut>) {
        *self.context.shortcuts.borrow_mut() = shortcuts;
    }

    /// False when macOS does not allow the tap: the buttons still work.
    pub fn start(&self, _mtm: MainThreadMarker) -> bool {
        if self.context.event_tap.borrow().is_some() {
            return true;
        }
        let mut mask: CGEventMask = (1 << CGEventType::KeyDown.0) | (1 << CGEventType::KeyUp.0);
        if self.context.on_user_keystroke.borrow().is_some() {
            mask |= 1 << CGEventType::LeftMouseDown.0;
        }
        // SAFETY: the callback has the right signature, and `userInfo` stays
        // valid until `stop()` (at the latest in `drop`) invalidates the port.
        let tap = unsafe {
            CGEvent::tap_create(
                CGEventTapLocation::SessionEventTap,
                CGEventTapPlacement::HeadInsertEventTap,
                CGEventTapOptions::Default,
                mask,
                Some(untype_naming_key_tap_callback),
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
        self.context.caught.borrow_mut().clear();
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
        self.context.caught.borrow_mut().clear();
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
impl Drop for UntypeReturnEscapeKeyTap {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Context {
    fn handle(&self, event_type: CGEventType, event: &CGEvent) -> bool {
        if event_type == CGEventType::TapDisabledByTimeout || event_type == CGEventType::TapDisabledByUserInput {
            if let Some(event_tap) = self.event_tap.borrow().as_deref() {
                CGEvent::tap_enable(event_tap, true);
            }
            return false;
        }
        if is_untype_synthetic_keyboard_event(event) {
            return false;
        }
        // Cloned, so that the handler may set another one.
        let on_user_keystroke = self.on_user_keystroke.borrow().clone();
        if event_type == CGEventType::LeftMouseDown {
            if let Some(on_user_keystroke) = on_user_keystroke {
                on_user_keystroke(UserKeystroke::Move);
            }
            return false;
        }
        let key = CGEvent::integer_value_field(Some(event), CGEventField::KeyboardEventKeycode);
        if event_type == CGEventType::KeyUp {
            return self.caught.borrow_mut().remove(&key);
        }
        if event_type != CGEventType::KeyDown {
            return false;
        }
        // Cloned, so that the handler may set others.
        let shortcut = self.shortcuts.borrow().iter().find(|(shortcut, _)| shortcut.matches(event)).cloned();
        if let Some((_, pressed)) = shortcut {
            self.caught.borrow_mut().insert(key);
            if CGEvent::integer_value_field(Some(event), CGEventField::KeyboardEventAutorepeat) == 0 {
                pressed();
            }
            return true;
        }
        let flags = CGEvent::flags(Some(event));
        let shortcut = CGEventFlags::MaskCommand | CGEventFlags::MaskControl | CGEventFlags::MaskAlternate;
        let answers = (RETURN_KEYS.contains(&key) || key == ESCAPE_KEY)
            // With a modifier it is some app's shortcut, not an answer.
            && !flags.intersects(shortcut | CGEventFlags::MaskShift);
        if !answers {
            let is_hotkey = Some(key) == self.ignored_shortcut_key.get() && flags.intersects(shortcut);
            if let Some(on_user_keystroke) = on_user_keystroke
                && key != ESCAPE_KEY
                && !is_hotkey
                && let Some(keystroke) =
                    UntypeReturnEscapeKeyTap::keystroke(key, flags, &keyboard_unicode_string(event))
            {
                on_user_keystroke(keystroke);
            }
            return false;
        }
        self.caught.borrow_mut().insert(key);
        if CGEvent::integer_value_field(Some(event), CGEventField::KeyboardEventAutorepeat) == 0 {
            (self.on_key)(key != ESCAPE_KEY);
        }
        true
    }
}

/// The characters of a key event, at most eight UTF-16 units as in Swift.
fn keyboard_unicode_string(event: &CGEvent) -> String {
    let mut length = 0;
    let mut units = [0u16; 8];
    // SAFETY: the buffer has room for the eight units asked for.
    unsafe {
        CGEvent::keyboard_get_unicode_string(Some(event), units.len() as _, &mut length, units.as_mut_ptr());
    }
    String::from_utf16_lossy(&units[..(length as usize).min(units.len())])
}

unsafe extern "C-unwind" fn untype_naming_key_tap_callback(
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
