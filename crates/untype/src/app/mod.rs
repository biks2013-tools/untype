//! The app shell: launcher, app delegate, menu-bar item and dropdown, overlay, caret indicator,
//! Push-to-Act. See docs/design/ui-architecture.md.

pub mod appearance;
pub mod caret_indicator;
pub mod clock;
pub mod hosted_window;
pub mod launcher;
pub mod main_menu;
pub mod main_thread;
pub mod menu_bar_item;
pub mod menu_bar_panel;
mod overlay_drawing;
pub mod overlay_system;
pub mod overlay_view;
pub mod push_to_act;
pub mod windows;

pub use launcher::NativeUntypeUILauncher;
