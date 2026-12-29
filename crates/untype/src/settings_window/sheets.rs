//! The two sheets the Settings window shows (UntypeSettingsWindow.swift 274-283). Their views
//! (`UntypeCredentialsEditorView`, `UntypeOnboardingView`) belong to the main window's group: the
//! integration fills this struct with calls to them:
//!
//! ```ignore
//! let (for_keys, for_guide) = (model.clone(), model.clone());
//! SettingsSheets {
//!     credentials: Rc::new(move |window, cx| { main_window::present_credentials(window, for_keys.clone(), cx); }),
//!     onboarding: Rc::new(move |window, cx| { main_window::present_onboarding(window, for_guide.clone(), cx); }),
//! }
//! ```

use std::rc::Rc;

use gpui_kit::{App, Window};

/// Presents a sheet on the Settings window. It is called with GPUI free to update; the sheet
/// closes itself (Swift's closure sets `isPresented` back to false).
pub type PresentSheet = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone)]
pub struct SettingsSheets {
    /// "Edit Keys…": `UntypeCredentialsEditorView(model:)`, 620 x 560.
    pub credentials: PresentSheet,
    /// "Open Permission Setup…": `UntypeOnboardingView(model:)`, 760 x 640.
    pub onboarding: PresentSheet,
}

impl SettingsSheets {
    /// Shows nothing: for tests and for the scenes, which show the window alone.
    pub fn none() -> Self {
        SettingsSheets { credentials: Rc::new(|_, _| {}), onboarding: Rc::new(|_, _| {}) }
    }
}
