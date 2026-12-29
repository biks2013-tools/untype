//! The two sheets as things a window presents: SwiftUI's
//! `.sheet(isPresented: $showOnboarding) { UntypeOnboardingView(model:) { showOnboarding = false } }`
//! (3751-3755; UntypeSettingsWindow.swift:279-283) and the same for the credentials editor
//! (6223-6227; UntypeSettingsWindow.swift:274-278).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{App, AppContext as _, Entity, Render, Size, Window, px, size};
use untype_mac::untype_ui_model::UntypeUIModel;

use super::credentials::UntypeCredentialsEditorView;
use super::onboarding::UntypeOnboardingView;
use super::window::{apply_color_scheme, install_sheet_material};
use crate::shell::ns_window;
use crate::shell::sheet::{Sheet, present_clear_sheet};

/// `var onDismiss: () -> Void` of the two views.
pub(super) type OnDismiss = Rc<dyn Fn(&mut Window, &mut App)>;

enum State {
    Opening,
    Shown(Sheet),
    Closed,
}

/// A sheet on its way to the screen, shown, or closed: the `isPresented` of SwiftUI's `.sheet`.
///
/// The sheet does not depend on this value: it closes itself with its own buttons, and dropping
/// the value leaves it open. Keep it to ask whether the sheet is still there, or to close it.
#[derive(Clone)]
pub struct PresentedSheet(Rc<RefCell<State>>);

impl PresentedSheet {
    /// The `isPresented` binding: true from the call that presents the sheet until it is closed.
    pub fn is_presented(&self) -> bool {
        !matches!(*self.0.borrow(), State::Closed)
    }

    /// `isPresented = false`. Also right while the sheet is still opening, and when it is closed.
    pub fn close(&self, cx: &mut App) {
        let before = std::mem::replace(&mut *self.0.borrow_mut(), State::Closed);
        if let State::Shown(sheet) = before {
            // The sheet's own window may be the one being updated now (its button was pressed).
            cx.spawn(async move |cx| cx.update(|cx| sheet.close(cx))).detach();
        }
    }

    /// The GPUI window of the sheet, once it is on the screen.
    pub fn window(&self) -> Option<gpui_kit::AnyWindowHandle> {
        match &*self.0.borrow() {
            State::Shown(sheet) => Some(sheet.window),
            _ => None,
        }
    }

    /// Whether AppKit shows it as its parent's sheet.
    pub fn is_attached(&self) -> bool {
        matches!(&*self.0.borrow(), State::Shown(sheet) if sheet.is_attached())
    }
}

fn present<V: Render>(
    parent: &mut Window,
    sheet_size: Size<gpui_kit::Pixels>,
    model: &Arc<UntypeUIModel>,
    cx: &mut App,
    build: impl FnOnce(OnDismiss, &mut Window, &mut App) -> Entity<V> + 'static,
) -> PresentedSheet {
    let presented = PresentedSheet(Rc::new(RefCell::new(State::Opening)));
    let to_dismiss = presented.clone();
    let on_dismiss: OnDismiss = Rc::new(move |_, cx| to_dismiss.close(cx));
    let appearance = model.read(|state| state.settings.appearance.clone());
    let opened = present_clear_sheet(parent, sheet_size, cx, move |window, cx| {
        install_sheet_material(window);
        // The Theme setting reaches the sheets of the windows that follow it.
        if let Some(window) = ns_window(window) {
            apply_color_scheme(&window, &appearance);
        }
        build(on_dismiss, window, cx)
    });
    let shown = presented.clone();
    cx.spawn(async move |cx| {
        let sheet = opened.await;
        let closed_meanwhile = !shown.is_presented();
        match sheet {
            Ok(sheet) if closed_meanwhile => cx.update(|cx| sheet.close(cx)),
            Ok(sheet) => *shown.0.borrow_mut() = State::Shown(sheet),
            Err(error) => {
                eprintln!("untype: a sheet could not be shown: {error}");
                *shown.0.borrow_mut() = State::Closed;
            }
        }
    })
    .detach();
    presented
}

/// Shows the welcome and permission sheet (`UntypeOnboardingView`, 760 x 640) on `parent`.
///
/// Returns at once with a [`PresentedSheet`] (not the `Task<Result<Sheet>>` of
/// `shell::sheet::present_sheet`: the sheet closes itself with its own buttons, so nothing has to
/// be awaited or kept). It stands for SwiftUI's `isPresented`: keep it, and before presenting
/// again ask `is_presented()`; setting `true` twice shows one sheet.
///
/// ```ignore
/// if !self.onboarding.as_ref().is_some_and(PresentedSheet::is_presented) {
///     self.onboarding = Some(present_onboarding(window, self.model.clone(), cx));
/// }
/// ```
pub fn present_onboarding(parent: &mut Window, model: Arc<UntypeUIModel>, cx: &mut App) -> PresentedSheet {
    let for_view = model.clone();
    present(parent, size(px(760.0), px(640.0)), &model, cx, move |on_dismiss, window, cx| {
        cx.new(|cx| UntypeOnboardingView::new(for_view, on_dismiss, window, cx))
    })
}

/// Shows the provider keys editor (`UntypeCredentialsEditorView`, 620 x 560) on `parent`, which may
/// itself be a sheet. Returns as [`present_onboarding`] does.
pub fn present_credentials(parent: &mut Window, model: Arc<UntypeUIModel>, cx: &mut App) -> PresentedSheet {
    let for_view = model.clone();
    present(parent, size(px(620.0), px(560.0)), &model, cx, move |on_dismiss, window, cx| {
        cx.new(|cx| UntypeCredentialsEditorView::new(for_view, on_dismiss, window, cx))
    })
}
