//! The pieces of the app shell that stay AppKit's own in the GPUI app: menus, sheets, the menu-bar
//! popover, the open and save panels. Each was measured against a GPUI-only alternative; the
//! numbers and the reasons are in `docs/design/ui-architecture.md`, the usage examples in
//! `crates/untype/examples/shell_blocks_probe.rs`.

pub mod dialog;
pub mod file_drop;
pub mod panel;
pub mod panels;
pub mod popover;
pub mod sheet;

pub use gpui_lib::appkit::{after_delay_in_common_modes, ns_window, open_clear_window, view_rect};
pub use gpui_lib::kept::menu;
