//! The Settings window. See docs/design/ui-architecture.md.
//!
//! Port of `Sources/UntypeMac/UntypeSettingsWindow.swift`, `UntypePromptSettingsView.swift` and of
//! `UntypeUpdateSettingsRows` (UntypeUpdater.swift 664-694). The rules inside the views (captions,
//! disabled states, patches) are ported in `untype_mac::pane_scroll_memory`.
//!
//! | module | what |
//! |---|---|
//! | `window` | `UntypeSettingsWindowController` (9-61, 1420-1432): the window, showing and closing |
//! | `view` | `UntypeSettingsView` (228-374): sidebar, header, pane, scroll memory, appearance |
//! | `sidebar` | 286-322 |
//! | `panes` | the pane builders (415-1257) as data ([`form`]), with what each control does |
//! | `layout`, `controls`, `text` | SwiftUI's grouped `Form`: placing the rows, keeping the control of each |
//! | `prompts` | `UntypePromptSettingsView` |
//! | `sheets` | the two sheets of the main window's group, as callbacks |
//! | `context` | the state the panes show and what their controls write to |

mod context;
mod controls;
pub mod form;
mod layout;
mod number;
mod panes;
mod prompts;
mod sheets;
mod sidebar;
mod text;
mod view;
mod window;

pub use context::{Drafts, PaneContext, Request, SettingsHost, Snapshot};
pub use panes::pane_content;
pub use prompts::UntypePromptSettingsView;
pub use sheets::{PresentSheet, SettingsSheets};
pub use view::{Operation, SavePrompt, SnapshotOverride, UntypeSettingsView, bind_settings_keys};
pub use window::{MacSettingsHost, SettingsWindow};
