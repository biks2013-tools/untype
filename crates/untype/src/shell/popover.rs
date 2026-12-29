//! The popovers of the app (the menu-bar dropdown, the assistant's choice of a model): the library's
//! `gpui_lib::kept::Popover`, a real `NSPopover` whose content is a GPUI window, moved there from here on
//! 2026-12-29. Measured results and what is inexact: `docs/design/ui-architecture.md`, decision 3.

pub use gpui_lib::kept::Popover;

/// How much of the window colour covers the popover's glass: the user's choice (build 121).
pub const POPOVER_VEIL: f64 = 0.55;
