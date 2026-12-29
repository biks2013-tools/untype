//! SwiftUI's `.confirmationDialog(_:isPresented:titleVisibility: .visible)` on macOS: an `NSAlert`
//! begun as a sheet on the view's window.
//!
//! Measured on a SwiftUI dialog with a destructive and a cancel button (macOS 27, SDK stamp 14.0):
//! the sheet is an `_NSAlertPanel` 260 points wide with the app's icon, the title as the message
//! text and the message as the informative text. The buttons are added in the order of the Swift
//! source; the destructive one has `hasDestructiveAction` and NO key equivalent (Return does
//! nothing), the cancel one has Escape. AppKit places them (Cancel left, Delete right).

use std::cell::RefCell;

use block2::RcBlock;
use gpui_kit::{App, Window};
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSModalResponse};
use objc2_foundation::NSString;

use super::ns_window;

/// `ButtonRole` of a dialog's button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogButtonRole {
    /// `Button(title)`.
    Normal,
    /// `Button(title, role: .destructive)`.
    Destructive,
    /// `Button(title, role: .cancel)`.
    Cancel,
}

/// A button of a [`ConfirmationDialog`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogButton {
    pub title: String,
    pub role: DialogButtonRole,
}

/// What a confirmation dialog shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfirmationDialog {
    pub title: String,
    pub message: String,
    pub buttons: Vec<DialogButton>,
}

impl ConfirmationDialog {
    pub fn new(title: impl Into<String>, message: impl Into<String>) -> Self {
        ConfirmationDialog { title: title.into(), message: message.into(), buttons: Vec::new() }
    }

    pub fn button(mut self, title: impl Into<String>, role: DialogButtonRole) -> Self {
        self.buttons.push(DialogButton { title: title.into(), role });
        self
    }
}

thread_local! {
    static OPEN_ALERT: RefCell<Option<Retained<NSAlert>>> = const { RefCell::new(None) };
}

/// The dialog that is shown now, if any: for probes and tests (`buttons()[i].performClick`).
pub fn open_dialog() -> Option<Retained<NSAlert>> {
    OPEN_ALERT.with(|open| open.borrow().clone())
}

/// Shows the dialog as a sheet of `window`. `on_done` gets the index of the pressed button (in the
/// order they were added), with the window and the app free to update; `None` when the sheet was
/// ended in another way.
pub fn confirmation_dialog(
    dialog: ConfirmationDialog,
    window: &mut Window,
    cx: &mut App,
    on_done: impl FnOnce(Option<usize>, &mut Window, &mut App) + 'static,
) {
    let Some(parent) = ns_window(window) else { return };
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let alert = NSAlert::new(mtm);
        alert.setMessageText(&NSString::from_str(&dialog.title));
        alert.setInformativeText(&NSString::from_str(&dialog.message));
        for button in &dialog.buttons {
            let added = alert.addButtonWithTitle(&NSString::from_str(&button.title));
            match button.role {
                DialogButtonRole::Normal => {}
                DialogButtonRole::Destructive => {
                    added.setHasDestructiveAction(true);
                    added.setKeyEquivalent(&NSString::new());
                }
                DialogButtonRole::Cancel => added.setKeyEquivalent(&NSString::from_str("\u{1b}")),
            }
        }
        let (sender, receiver) = tokio::sync::oneshot::channel::<NSModalResponse>();
        let sender = RefCell::new(Some(sender));
        let block = RcBlock::new(move |response: NSModalResponse| {
            if let Some(sender) = sender.borrow_mut().take() {
                let _ = sender.send(response);
            }
        });
        OPEN_ALERT.with(|open| *open.borrow_mut() = Some(alert.clone()));
        alert.beginSheetModalForWindow_completionHandler(&parent, Some(&block));
        let response = receiver.await;
        OPEN_ALERT.with(|open| *open.borrow_mut() = None);
        let pressed = response
            .ok()
            .and_then(|response| usize::try_from(response - NSAlertFirstButtonReturn).ok())
            .filter(|index| *index < dialog.buttons.len());
        let _ = cx.update(|cx| handle.update(cx, |_, window, cx| on_done(pressed, window, cx)));
    })
    .detach();
}
