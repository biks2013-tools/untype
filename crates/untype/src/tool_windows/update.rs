//! Port of Sources/UntypeMac/UntypeUpdater.swift, lines 550-661: the window of
//! `UntypeUpdateWindowController.makeWindow()` and `UntypeUpdateView`. (The Settings rows, 664-694,
//! belong to the Settings window.)


use std::sync::Arc;

use gpui_kit::{App, AppContext, Context, FocusHandle, InteractiveElement, IntoElement, ParentElement, Render, Styled, Task, Window, div, px, size};
use untype_mac::observable::ObserverToken;
use untype_mac::untype_menu_bar_controller::{UntypeUpdateView as Rules, UntypeUpdateWindowController};
use untype_mac::untype_updater::{UntypeUpdateModel, UntypeUpdatePhase, UntypeUpdateState};

use super::markdown::markdown_runs;
use super::support::*;
use crate::design::*;
use crate::model_view::{ModelSubscription, observe_model};
use crate::shell::ns_window;

const PADDING: f32 = 18.0;
const SPACING: f32 = 12.0;
/// 24 wider than the Swift window: the four buttons are.
const WIDTH: f32 = 484.0;
const INNER: f32 = WIDTH - 2.0 * PADDING;
const NOTES_HEIGHT: f32 = 220.0;
const FAILED_SYMBOL: &str = "exclamationmark.triangle";

/// What the view needs of `UntypeUpdateModel`.
pub trait UpdateViewModel: Send + Sync {
    fn state(&self) -> UntypeUpdateState;
    fn observe(&self, callback: Arc<dyn Fn() + Send + Sync>) -> ObserverToken;
    fn skip(&self);
    fn install(&self);
}

impl UpdateViewModel for UntypeUpdateModel {
    fn state(&self) -> UntypeUpdateState {
        UntypeUpdateModel::state(self)
    }

    fn observe(&self, callback: Arc<dyn Fn() + Send + Sync>) -> ObserverToken {
        UntypeUpdateModel::observe(self, callback)
    }

    fn skip(&self) {
        UntypeUpdateModel::skip(self);
    }

    fn install(&self) {
        UntypeUpdateModel::install(self);
    }
}

struct UntypeUpdateView {
    model: Arc<dyn UpdateViewModel>,
    focus: FocusHandle,
    notes: ScrollPane,
    texts: SelectableTexts,
    skip: LabelledButton,
    page: LabelledButton,
    later: LabelledButton,
    install: LabelledButton,
    close: LabelledButton,
    _model: ModelSubscription,
}

/// The height SwiftUI's hosting view gives the window's content.
fn content_height(state: &UntypeUpdateState) -> f32 {
    if state.release.is_none() {
        return PADDING + 16.0 + SPACING + CONTROL_HEIGHT + PADDING;
    }
    PADDING + 19.0 + SPACING + 15.0 + SPACING + NOTES_HEIGHT + SPACING + status_height(&state.phase) + SPACING + CONTROL_HEIGHT + PADDING
}

fn status_height(phase: &UntypeUpdatePhase) -> f32 {
    match phase {
        UntypeUpdatePhase::Installing(_) => SPINNER_SIZE,
        UntypeUpdatePhase::Failed(message) => wrapped_label_height(message, FAILED_SYMBOL, SystemFont::system(12.0), INNER),
        other => plain_layout(Rules::status(other), SystemFont::system(11.0), INNER).height(),
    }
}

/// The window closes itself (`window?.close()`).
fn close(window: &mut Window) {
    if let Some(window) = ns_window(window) {
        window.orderOut(None);
    }
}

impl UntypeUpdateView {
    fn new(model: Arc<dyn UpdateViewModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let for_skip = model.clone();
        let for_page = model.clone();
        let for_install = model.clone();
        let observed = model.clone();
        follow_window(window, cx);
        UntypeUpdateView {
            focus: cx.focus_handle(),
            notes: ScrollPane::default(),
            texts: SelectableTexts::default(),
            skip: labelled_button(false, window, move |window, _| {
                for_skip.skip();
                close(window);
            }),
            page: labelled_button(false, window, move |_, _| {
                if let Some(release) = for_page.state().release {
                    open_url(&release.page);
                }
            }),
            later: labelled_button(false, window, |window, _| close(window)),
            install: labelled_button(false, window, move |_, _| for_install.install()),
            close: labelled_button(false, window, |window, _| close(window)),
            _model: observe_model(cx, move |callback| observed.observe(callback)),
            model,
        }
    }
}

impl Render for UntypeUpdateView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.model.state();
        let palette = Palette::of(window);
        let body = SystemFont::system(13.0);
        self.texts.sweep();
        // The hosting view keeps the window as tall as its content.
        let height = content_height(&state);
        if f32::from(window.viewport_size().height) != height {
            window.on_next_frame(move |window, _| window.resize(size(px(WIDTH), px(height))));
        }
        let mut page = div().relative().size_full();
        let Some(release) = &state.release else {
            // The column is as wide as its text and centred in the 460 points.
            let text = "untype is up to date.";
            let left = half_nearest(PADDING + (INNER - text_width(text, body, window)) / 2.0);
            page = page.child(at(left, PADDING, swift_text(text, body, to_hsla(palette.primary)))).child(at(
                left,
                PADDING + 16.0 + SPACING,
                self.close.element(ButtonLabel::text("Close"), true, window, cx),
            ));
            return root(&self.focus).child(swiftui_pixel_rounding().child(page));
        };
        let is_installing = Rules::is_installing(&state.phase);
        let secondary = to_hsla(palette.secondary);
        page = page
            .child(at(
                PADDING,
                PADDING,
                swift_text(Rules::headline(release), SystemFont::system(15.0).weight(Weight::Semibold), to_hsla(palette.primary)),
            ))
            .child(at(PADDING, 49.0, swift_text(Rules::current_line(), SystemFont::system(12.0), secondary)));

        // The notes: 8 points of padding inside the scroll view.
        let notes_font = SystemFont::system(12.0);
        let runs = markdown_runs(&release.changes(), notes_font);
        let layout_for = |width: f32| rich_layout(&runs, notes_font, width - 16.0);
        let fitted = ScrollPane::fit(INNER, NOTES_HEIGHT, |width| layout_for(width).height() + 16.0);
        let fill = with_opacity(palette.secondary, 0.08);
        let backing = fill;
        let view = cx.entity_id();
        let text = self.texts.text(0, &layout_for(fitted.0), palette.primary, Some(backing), view, window, cx);
        let content = div().child(at(8.0, 8.0, text));
        let notes = self.notes.element("notes", view, (INNER, NOTES_HEIGHT), fitted, content, window, cx);
        page = page.child(rounded_block(PADDING, 76.0, INNER, NOTES_HEIGHT, 8.0, fill)).child(at(PADDING, 76.0, notes));

        // The status line.
        let top = 76.0 + NOTES_HEIGHT + SPACING;
        let message = Rules::status(&state.phase);
        match &state.phase {
            UntypeUpdatePhase::Installing(_) => {
                page = page
                    .child(at(PADDING, top, spinner("installing", window, cx)))
                    .child(at(PADDING + 22.0, top + 0.5, swift_text(message.to_string(), notes_font, secondary)));
            }
            UntypeUpdatePhase::Failed(_) => {
                let color = UntypeDesignTokens::ACCENT_AMBER;
                page = page.child(at(PADDING, top, wrapped_label(message, FAILED_SYMBOL, notes_font, color, INNER, window, cx)));
            }
            _ => {
                page = page.child(at(PADDING, top, rich_text(plain_layout(message, SystemFont::system(11.0), INNER), secondary)));
            }
        }

        // The buttons: two at the leading edge, two at the trailing edge.
        let top = top + status_height(&state.phase) + SPACING;
        self.install.set_tint(ButtonTint::Default);
        let label = |title: &'static str| ButtonLabel::text(title);
        let skip = label("Skip this version");
        let skip_width = self.skip.layout_size(&skip, window).0;
        let install = label("Install and restart");
        let install_left = WIDTH - PADDING - self.install.layout_size(&install, window).0;
        let later = label("Later");
        let later_left = install_left - 8.0 - self.later.layout_size(&later, window).0;
        page = page
            .child(at(PADDING, top, self.skip.element(skip, !is_installing, window, cx)))
            .child(at(PADDING + skip_width + 8.0, top, self.page.element(label("Release page"), true, window, cx)))
            .child(at(later_left, top, self.later.element(later, !is_installing, window, cx)))
            .child(at(install_left, top, self.install.element(install, !is_installing, window, cx)));

        let model = self.model.clone();
        root(&self.focus)
            .on_key_down(move |event, _, _| {
                if event.keystroke.key == "enter" && !is_installing {
                    model.install();
                }
            })
            .child(swiftui_pixel_rounding().child(page))
    }
}

/// The update window (Swift `UntypeUpdateWindowController.makeWindow`): titled and closable, at the
/// floating level, as tall as its content. Show it with `orderFrontRegardless`, so that it does not
/// take the keyboard.
pub fn open_update(model: Arc<dyn UpdateViewModel>, cx: &mut App) -> Task<gpui_kit::Result<ToolWindow>> {
    let mut spec = UntypeUpdateWindowController::SPEC;
    spec.width = f64::from(WIDTH);
    spec.height = f64::from(content_height(&model.state()));
    open_tool_window(&spec, None, cx, |_, _| {}, move |window, cx| {
        cx.new(|cx| {
            let view = UntypeUpdateView::new(model, window, cx);
            window.focus(&view.focus, cx);
            view
        })
    })
}

