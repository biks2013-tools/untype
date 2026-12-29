//! Port of Sources/UntypeMac/NativeUntypeUILauncher.swift — UntypeHotkeyEvent (lines 7060–7069)

use std::sync::Arc;

use untype_core::protocol_state_machine::OperatorKey;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UntypeHotkeyEvent {
    Press { source: String },
    /// Not in the Swift app: the press of the push-to-ask hotkey. Its release is `Release`.
    AskPress { source: String },
    Release { source: String },
    ToggleOperator { key: OperatorKey, source: String },
    SelectionHotkey { source: String },
    /// Not in the Swift app: "Only my voice" on or off.
    VoiceHotkey { source: String },
    Warning(String),
    /// Every raw down/up of the hotkey a listener sees, before deduplication,
    /// so a release that never arrives can be traced to the listener.
    Trace(String),
}

/// Swift `@Sendable (UntypeHotkeyEvent) -> Void`. Each user of this type
/// says on which thread it is called.
pub type UntypeHotkeyEventHandler = Arc<dyn Fn(UntypeHotkeyEvent) + Send + Sync>;

/// The marker and its check are declared once, with the live typer that
/// writes it (`live_focused_input_typer.rs`).
pub(crate) use crate::live_focused_input_typer::is_untype_synthetic_keyboard_event;
