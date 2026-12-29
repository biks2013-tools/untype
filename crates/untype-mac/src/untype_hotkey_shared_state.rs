//! Port of Sources/UntypeMac/NativeUntypeUILauncher.swift — UntypeHotkeySharedState (lines 7071–7146)

use std::sync::{Mutex, MutexGuard, PoisonError};

#[derive(Debug, Default)]
struct State {
    pressed: bool,
    /// The press that is held came from the push-to-ask hotkey.
    ask: bool,
    has_release_hook: bool,
    /// A virtual machine or remote desktop is in front: the hotkey is left
    /// to it (an untype running inside it), so a new press is not caught
    /// here. A press already caught still gets its release (FR-107).
    yielding: bool,
}

/// The one press/release state that all listeners (Quartz tap, Carbon,
/// AppKit monitors) share, so a press seen by several of them counts once.
#[derive(Debug, Default)]
pub struct UntypeHotkeySharedState {
    state: Mutex<State>,
}

impl UntypeHotkeySharedState {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn reset(&self) {
        *self.lock() = State::default();
    }

    pub fn set_yielding(&self, value: bool) {
        self.lock().yielding = value;
    }

    /// True when the hotkey must pass through untouched: yielding, and no
    /// press of untype's own waiting for its release.
    pub fn passes_through(&self) -> bool {
        let state = self.lock();
        state.yielding && !state.pressed
    }

    pub fn set_release_hook_available(&self, available: bool) {
        self.lock().has_release_hook = available;
    }

    pub fn release_hook_available(&self) -> bool {
        self.lock().has_release_hook
    }

    pub fn is_pressed(&self) -> bool {
        self.lock().pressed
    }

    /// True when this call made the change.
    pub fn mark_pressed(&self) -> bool {
        self.press(false)
    }

    /// The same for the push-to-ask hotkey.
    pub fn mark_ask_pressed(&self) -> bool {
        self.press(true)
    }

    fn press(&self, ask: bool) -> bool {
        let mut state = self.lock();
        if state.pressed {
            return false;
        }
        (state.pressed, state.ask) = (true, ask);
        true
    }

    /// Whether what is held is the push-to-ask hotkey: its release is looked for, not push-to-talk's.
    pub fn is_ask_pressed(&self) -> bool {
        let state = self.lock();
        state.pressed && state.ask
    }

    /// True when this call made the change.
    pub fn mark_released(&self) -> bool {
        std::mem::replace(&mut self.lock().pressed, false)
    }

    /// The new state.
    pub fn toggle_pressed(&self) -> bool {
        let mut state = self.lock();
        state.pressed = !state.pressed;
        state.ask = false;
        state.pressed
    }
}
