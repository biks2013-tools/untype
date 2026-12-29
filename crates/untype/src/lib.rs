//! The untype app drawn with GPUI: port of the SwiftUI/AppKit part of `Sources/UntypeMac`.
//!
//! Stage U1a: the design system (`design`), which every window of the later stages is built from.
//! Stage U1b: the building blocks the architecture decisions left (`design::controls` over the
//! user's library `gpui-lib`, `shell`); see `docs/design/ui-architecture.md`.

pub mod design;
pub mod shell;
pub mod model_view;

/// Launcher, app delegate, menu-bar item and dropdown, overlay, caret indicator, Push-to-Act.
#[cfg(feature = "ui-app")]
pub mod app;
/// Main window (normal and compact), onboarding sheet, credentials sheet.
#[cfg(feature = "ui-main")]
pub mod main_window;
/// Settings window with all its panes, prompts settings, update rows.
#[cfg(feature = "ui-settings")]
pub mod settings_window;
/// Transcription, assistant, update windows.
#[cfg(feature = "ui-tools")]
pub mod tool_windows;
