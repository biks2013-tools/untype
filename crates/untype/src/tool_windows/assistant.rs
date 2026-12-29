//! Port of Sources/UntypeMac/MeetingAssistant.swift, lines 694-1000: the window of
//! `UntypeAssistantWindowController.makeWindow()`, `MeetingAssistantModelPicker` (also in Settings →
//! Meetings) and `UntypeAssistantView`. The Markdown rendering (955-959) is in `markdown`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{App, AppContext, Context, Div, Entity, EntityId, FocusHandle, IntoElement, ParentElement, Render, Styled, Task, Window, div, px, size};
use untype_mac::meeting_assistant::{AssistantRole, MeetingAssistantModel, MeetingAssistantState};
use untype_mac::observable::ObserverToken;
use untype_mac::untype_menu_bar_controller::{
    MeetingAssistantModelPicker as PickerRules, UntypeAssistantView as Rules, UntypeAssistantWindowController,
};

use super::markdown::markdown_runs;
use super::support::*;
use crate::design::*;
use crate::model_view::{ModelSubscription, observe_model_with};
use crate::shell::popover::{POPOVER_VEIL, Popover};

const PADDING: f32 = 12.0;
const HEADER_HEIGHT: f32 = 32.0;
const BODY: SystemFont = SystemFont::system(13.0);
const NOTE: SystemFont = SystemFont::system(12.0);
const SMALL: SystemFont = SystemFont::system(11.0);
/// `.lineLimit(1...6)` of the question.
const QUESTION_LINES: usize = 6;
const WARNING_SYMBOL: &str = "exclamationmark.triangle";

/// What the views need of `MeetingAssistantModel`.
pub trait AssistantViewModel: Send + Sync {
    fn state(&self) -> MeetingAssistantState;
    fn observe(&self, callback: Arc<dyn Fn() + Send + Sync>) -> ObserverToken;
    fn is_available(&self) -> bool;
    fn load_catalog(&self);
    fn choose(&self, provider: &str, model: &str);
    fn ask(&self, text: &str);
    fn stop(&self);
}

impl AssistantViewModel for MeetingAssistantModel {
    fn state(&self) -> MeetingAssistantState {
        MeetingAssistantModel::state(self)
    }

    fn observe(&self, callback: Arc<dyn Fn() + Send + Sync>) -> ObserverToken {
        MeetingAssistantModel::observe(self, callback)
    }

    fn is_available(&self) -> bool {
        MeetingAssistantModel::is_available(self)
    }

    fn load_catalog(&self) {
        MeetingAssistantModel::load_catalog(self);
    }

    fn choose(&self, provider: &str, model: &str) {
        MeetingAssistantModel::choose(self, provider, model);
    }

    fn ask(&self, text: &str) {
        MeetingAssistantModel::ask(self, text);
    }

    fn stop(&self) {
        MeetingAssistantModel::stop(self);
    }
}

// ---------------------------------------------------------------------------------------------
// The model picker
// ---------------------------------------------------------------------------------------------

/// The choice of the assistant's model: provider and model, from the helper's catalog. In the
/// assistant window and in Settings → Meetings.
pub struct MeetingAssistantModelPicker {
    model: Arc<dyn AssistantViewModel>,
    rules: PickerRules,
    choice: Option<untype_mac::meeting_assistant::MeetingAssistantChoice>,
    width: f32,
    /// In a popover: the texts are drawn vibrantly.
    on_material: bool,
    provider: PopUpControl,
    model_id: PopUpControl,
    use_model: LabelledButton,
    _model: ModelSubscription,
}

impl MeetingAssistantModelPicker {
    /// `.onAppear` runs here: the catalog is asked for.
    pub fn new(model: Arc<dyn AssistantViewModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let this = cx.weak_entity();
        let provider = pop_up(&["Choose…"], Some(0), false, window, move |index, _, cx| {
            let _ = this.update(cx, |view, cx| {
                let catalog = view.model.state().catalog;
                let id = catalog.as_ref().and_then(|catalog| PickerRules::providers(catalog).into_iter().nth(index.checked_sub(1)?));
                view.rules.set_provider(&id.map(|(_, id)| id).unwrap_or_default(), catalog.as_ref());
                cx.notify();
            });
        });
        let this = cx.weak_entity();
        let model_id = pop_up(&["Choose…"], Some(0), false, window, move |index, _, cx| {
            let _ = this.update(cx, |view, cx| {
                let catalog = view.model.state().catalog;
                let id = catalog.and_then(|catalog| view.rules.models(&catalog).into_iter().nth(index.checked_sub(1)?));
                view.rules.model_id = id.map(|(_, id)| id).unwrap_or_default();
                cx.notify();
            });
        });
        let this = cx.weak_entity();
        let use_model = labelled_button(false, window, move |_, cx| {
            let chosen = this.update(cx, |view, _| (view.model.clone(), view.rules.clone()));
            if let Ok((model, rules)) = chosen {
                model.choose(&rules.provider, &rules.model_id);
            }
        });
        let observed = model.clone();
        let subscription = observe_model_with(
            cx,
            move |callback| observed.observe(callback),
            |view: &mut Self, cx| {
                let state = view.model.state();
                if state.choice != view.choice {
                    view.choice = state.choice.clone();
                    view.rules.sync_from_choice(state.choice.as_ref(), state.catalog.as_ref());
                }
                cx.notify();
            },
        );
        model.load_catalog();
        let state = model.state();
        let mut rules = PickerRules::default();
        rules.sync_from_choice(state.choice.as_ref(), state.catalog.as_ref());
        follow_window(window, cx);
        MeetingAssistantModelPicker {
            model,
            rules,
            choice: state.choice,
            width: 0.0,
            on_material: false,
            provider,
            model_id,
            use_model,
            _model: subscription,
        }
    }

    /// The width it fills. Call before each `render`.
    pub fn place(&mut self, width: f32) {
        self.width = width;
    }

    /// Its height for `width` points.
    pub fn height(model: &dyn AssistantViewModel, width: f32) -> f32 {
        let state = model.state();
        if state.catalog.is_some() {
            CONTROL_HEIGHT * 3.0 + GAP * 2.0
        } else if let Some(problem) = &state.catalog_problem {
            plain_layout(problem, SMALL, width).height()
        } else if model.is_available() {
            SPINNER_SIZE
        } else {
            plain_layout(NOT_PART, SMALL, width).height()
        }
    }
}

/// Between two rows of the picker.
const GAP: f32 = 8.0;

const NOT_PART: &str = "The assistant is not part of this build of untype.";

impl Render for MeetingAssistantModelPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::of(window);
        let mut palette = if self.on_material { palette.on_material() } else { palette };
        if self.on_material && palette.appearance.is_dark() {
            // On the popover's material (measured): stronger than on `.regularMaterial`.
            palette.secondary = with_opacity(WHITE, 0.82);
        }
        let state = self.model.state();
        let width = self.width;
        let page = div().relative().w(px(width)).h(px(Self::height(&*self.model, width)));
        let secondary = to_hsla(palette.secondary);
        let Some(catalog) = &state.catalog else {
            if let Some(problem) = &state.catalog_problem {
                return page.child(rich_text(plain_layout(problem, SMALL, width), secondary));
            }
            if !self.model.is_available() {
                return page.child(rich_text(plain_layout(NOT_PART, SMALL, width), secondary));
            }
            return page.child(spinner("catalog", window, cx));
        };
        let with_choose = |rows: &[(String, String)]| -> Vec<String> {
            std::iter::once("Choose…".to_string()).chain(rows.iter().map(|(title, _)| title.clone())).collect()
        };
        // The row whose id is chosen; an id that is not offered shows nothing, as in SwiftUI.
        let index = |rows: &[(String, String)], id: &str| {
            if id.is_empty() { Some(0) } else { rows.iter().position(|(_, row)| row == id).map(|index| index + 1) }
        };
        let providers = PickerRules::providers(catalog);
        let models = self.rules.models(catalog);
        self.provider.set_items(&with_choose(&providers), index(&providers, &self.rules.provider));
        self.model_id.set_items(&with_choose(&models), index(&models, &self.rules.model_id));
        self.model_id.set_enabled(!self.rules.provider.is_empty());
        let can_use = self.rules.can_use(state.choice.as_ref());
        let mut page = page;
        let mut top = 0.0;
        for (title, control) in [("Provider", &self.provider), ("Model", &self.model_id)] {
            let left = text_width(title, BODY, window) + 8.0;
            control.set_width(Some(width - left));
            page = page
                .child(at(0.0, top + (CONTROL_HEIGHT - 16.0) / 2.0, swift_text(title, BODY, to_hsla(palette.primary))))
                .child(at(left, top, control.element(window, cx)));
            top += CONTROL_HEIGHT + GAP;
        }
        let label = ButtonLabel::text("Use this model");
        let button_width = self.use_model.layout_size(&label, window).0;
        page.child(at(0.0, top, self.use_model.element(label, can_use, window, cx))).children(
            PickerRules::now_line(state.choice.as_ref())
                .map(|line| at(button_width + 8.0, top + (CONTROL_HEIGHT - 14.0) / 2.0, swift_text(line, SMALL, secondary)).w(px(width - button_width - 8.0))),
        )
    }
}

/// The popover's content: the picker with 14 points of padding, 340 points wide.
struct PickerPopover {
    picker: Entity<MeetingAssistantModelPicker>,
}

const POPOVER_WIDTH: f32 = 340.0;
const POPOVER_PADDING: f32 = 14.0;

fn popover_size(model: &dyn AssistantViewModel) -> gpui_kit::Size<gpui_kit::Pixels> {
    let height = MeetingAssistantModelPicker::height(model, POPOVER_WIDTH - 2.0 * POPOVER_PADDING);
    size(px(POPOVER_WIDTH), px(height + 2.0 * POPOVER_PADDING))
}

impl Render for PickerPopover {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.picker.update(cx, |picker, _| {
            picker.on_material = true;
            picker.place(POPOVER_WIDTH - 2.0 * POPOVER_PADDING);
        });
        with_focus_traversal(div())
            .size_full()
            .child(swiftui_pixel_rounding().child(at(POPOVER_PADDING, POPOVER_PADDING, self.picker.clone())))
    }
}

// ---------------------------------------------------------------------------------------------
// The window's view
// ---------------------------------------------------------------------------------------------

pub(super) struct UntypeAssistantView {
    model: Arc<dyn AssistantViewModel>,
    state: MeetingAssistantState,
    draft: String,
    focus: FocusHandle,
    scroll: ScrollPane,
    /// `proxy.scrollTo(bottomID, anchor: .bottom)` was asked for.
    to_bottom: bool,
    texts: SelectableTexts,
    input: GrowingField,
    model_button: LabelledButton,
    model_button_place: Anchor,
    popover: Rc<RefCell<Option<Popover>>>,
    popover_closed: Rc<Cell<Option<Instant>>>,
    /// The picker in the conversation, when no model is chosen.
    picker: Option<Entity<MeetingAssistantModelPicker>>,
    _model: ModelSubscription,
}

impl UntypeAssistantView {
    fn new(model: Arc<dyn AssistantViewModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let this = cx.weak_entity();
        let input = growing_field("Ask about the meeting", &BODY, QUESTION_LINES, window, cx, move |event, window, cx| {
            let _ = this.update(cx, |view, cx| match event {
                TextFieldEvent::Changed(text) => {
                    view.draft = text;
                    cx.notify();
                }
                TextFieldEvent::Submitted(text) => {
                    view.draft = text;
                    view.send(window, cx);
                }
                TextFieldEvent::EditingEnded(_) => {}
            });
        });
        let this = cx.weak_entity();
        let model_button = labelled_button(true, window, move |window, cx| {
            let _ = this.update(cx, |view, cx| view.toggle_popover(window, cx));
        });
        model_button.set_tooltip(Some("The model the assistant answers with"));
        let observed = model.clone();
        follow_window(window, cx);
        UntypeAssistantView {
            state: model.state(),
            draft: String::new(),
            focus: cx.focus_handle(),
            scroll: ScrollPane::default(),
            to_bottom: false,
            texts: SelectableTexts::default(),
            input,
            model_button,
            model_button_place: Anchor::default(),
            popover: Rc::default(),
            popover_closed: Rc::default(),
            picker: None,
            _model: observe_model_with(cx, move |callback| observed.observe(callback), |view: &mut Self, cx| view.changed(cx)),
            model,
        }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        let state = self.model.state();
        self.to_bottom |= state.messages.len() != self.state.messages.len()
            || state.streaming != self.state.streaming
            || state.activity != self.state.activity;
        self.state = state;
        if let Some(popover) = self.popover.borrow().as_ref() {
            popover.set_content_size(popover_size(&*self.model));
        }
        cx.notify();
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = Rules::send(&self.draft, &self.model.state()) else { return };
        self.draft.clear();
        self.input.set_text("", window, cx);
        cx.notify();
        let model = self.model.clone();
        // Outside the view's update: the model calls its observers.
        cx.defer(move |_| model.ask(&text));
    }

    /// The model button: `showsModel.toggle()`.
    fn toggle_popover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(popover) = self.popover.borrow().as_ref() {
            if popover.is_shown() {
                popover.close();
                return;
            }
            // The click that closed the transient popover does not open it again.
            if self.popover_closed.get().is_some_and(|closed| closed.elapsed() < Duration::from_millis(300)) {
                return;
            }
            if let Some(view) = ns_view(window) {
                popover.set_content_size(popover_size(&*self.model));
                popover.keep_keyboard_in_popover(Appearance::of(window).is_dark());
                popover.show_below(&view, self.model_button_place.bounds());
            }
            return;
        }
        let (model, closed) = (self.model.clone(), self.popover_closed.clone());
        let opened = Popover::new(popover_size(&*model), POPOVER_VEIL, cx, move || closed.set(Some(Instant::now())), move |window, cx| {
            let picker = cx.new(|cx| MeetingAssistantModelPicker::new(model, window, cx));
            cx.new(|_| PickerPopover { picker })
        });
        let (kept, place) = (self.popover.clone(), self.model_button_place.clone());
        let Some(view) = ns_view(window) else { return };
        let dark = Appearance::of(window).is_dark();
        cx.spawn(async move |_, _| {
            if let Ok(popover) = opened.await {
                popover.keep_keyboard_in_popover(dark);
                popover.show_below(&view, place.bounds());
                *kept.borrow_mut() = Some(popover);
            }
        })
        .detach();
    }

    fn header(&self, width: f32, palette: &Palette, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let dot = if self.state.is_recording { palette.red } else { with_opacity(palette.secondary, 0.5) };
        let text = Rules::header_text(&self.state);
        let label = ButtonLabel::label(Rules::model_button(&self.state).to_string(), "cpu");
        // The dot, the line, `Spacer(minLength: 6)` and the button, 6 points apart: the shorter of
        // the line and the button takes what it needs, up to half of the row.
        let room = width - 2.0 * PADDING - 7.0 - 6.0 - 18.0;
        let base = self.model_button.layout_size(&label.clone().title_width(Some(0.0)), window).0;
        let button_own = base + label.own_title_width(self.model_button.is_small(), window);
        let text_own = text_width(&text, SMALL, window);
        let button_room = if button_own <= text_own { room / 2.0 } else { room - text_own.min(room / 2.0) };
        let label = if button_own > button_room { label.title_width(Some((button_room - base).max(0.0))) } else { label };
        let (button_width, button_height) = self.model_button.layout_size(&label, window);
        let button_left = half_nearest(width - PADDING - button_width);
        let text = truncated_middle(&text, SMALL, button_left - 25.0 - 18.0, window);
        div()
            .relative()
            .w(px(width))
            .h(px(HEADER_HEIGHT))
            .child(block(PADDING, 12.5, 7.0, 7.0, dot).rounded_full())
            .child(at(25.0, 9.0, swift_text(text, SMALL, to_hsla(palette.secondary))))
            .child(
                at(button_left, (HEADER_HEIGHT - button_height) / 2.0, self.model_button.element(label, true, window, cx))
                    .child(self.model_button_place.mark()),
            )
    }

    /// The rows of the conversation for `width` points: each with its height, drawn by `draw` when
    /// it is on screen.
    fn conversation_rows(&self, width: f32) -> Vec<Row> {
        let mut rows = Vec::new();
        if let Some(problem) = &self.state.problem {
            rows.push(Row::Notice(problem.clone(), wrapped_label_height(problem, WARNING_SYMBOL, NOTE, width)));
            if self.state.choice.is_none() && self.model.is_available() {
                let height = MeetingAssistantModelPicker::height(&*self.model, width - 20.0) + 20.0;
                rows.push(Row::Picker(height));
            }
        } else if self.state.messages.is_empty() && !self.state.is_busy {
            let text = Rules::empty_text(&self.state);
            rows.push(Row::Empty(text, 40.0 + plain_layout(text, BODY, width - 40.0).height()));
        }
        let mut bubble = |key: u64, role: AssistantRole, text: &str| {
            let layout = match role {
                // `Spacer(minLength: 40)` and the bubble's padding.
                AssistantRole::User => plain_layout(text, BODY, width - 40.0 - 20.0),
                AssistantRole::Assistant => rich_layout(&markdown_runs(text, BODY), BODY, width),
                AssistantRole::Note => plain_layout(text, NOTE, width),
            };
            rows.push(Row::Bubble(key, role, layout));
        };
        for message in &self.state.messages {
            bubble(message.id as u64, message.role, &message.text);
        }
        if !self.state.streaming.is_empty() {
            bubble(u64::MAX, AssistantRole::Assistant, &self.state.streaming);
        }
        if let Some(activity) = &self.state.activity {
            rows.push(Row::Activity(activity.clone()));
        }
        rows
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_row(&mut self, row: &Row, width: f32, palette: &Palette, view: EntityId, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let surface = palette.text_background;
        let secondary = to_hsla(palette.secondary);
        match row {
            Row::Notice(text, _) => wrapped_label(text, WARNING_SYMBOL, NOTE, UntypeDesignTokens::ACCENT_AMBER, width, window, cx),
            Row::Picker(height) => {
                let model = self.model.clone();
                let picker = self.picker.get_or_insert_with(|| cx.new(|cx| MeetingAssistantModelPicker::new(model, window, cx))).clone();
                let fill = with_opacity(palette.secondary, 0.08);
                picker.update(cx, |picker, _| picker.place(width - 20.0));
                div().relative().child(rounded_block(0.0, 0.0, width, *height, 8.0, fill)).child(at(10.0, 10.0, picker))
            }
            Row::Empty(text, _) => {
                div().relative().child(at(20.0, 40.0, centered_text(text, BODY, palette.secondary, width - 40.0, window)))
            }
            Row::Bubble(key, AssistantRole::User, layout) => {
                let fill = with_opacity(palette.accent, 0.18);
                let box_width = layout.width(window) + 20.0;
                let text = self.texts.text(*key, layout, palette.primary, Some(over(fill, surface)), view, window, cx);
                div().relative().child(
                    rounded_block(width - box_width, 0.0, box_width, layout.height() + 14.0, 10.0, fill).child(at(10.0, 7.0, text)),
                )
            }
            Row::Bubble(key, AssistantRole::Assistant, layout) => {
                div().relative().child(self.texts.text(*key, layout, palette.primary, Some(surface), view, window, cx))
            }
            Row::Bubble(_, AssistantRole::Note, layout) => div().relative().child(rich_text(layout.clone(), secondary)),
            Row::Activity(text) => {
                div()
                    .relative()
                    .w(px(width))
                    .child(spinner("activity", window, cx))
                    .child(at(22.0, 0.5, swift_text(text.clone(), NOTE, secondary)))
            }
        }
    }

    fn conversation(&mut self, width: f32, height: f32, palette: &Palette, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let measure = |width: f32| {
            let rows = self.conversation_rows(width - 2.0 * PADDING);
            PADDING + rows.iter().map(|row| row.height() + 10.0).sum::<f32>() + 1.0 + PADDING
        };
        let (content_width, total) = ScrollPane::fit(width, height, measure);
        if std::mem::take(&mut self.to_bottom) {
            self.scroll.set_offset(ScrollPane::bottom(height, total));
        }
        let inner = content_width - 2.0 * PADDING;
        let (from, to) = self.scroll.visible(height);
        let view = cx.entity_id();
        let mut content = div();
        let mut top = PADDING;
        let rows = self.conversation_rows(inner);
        for row in &rows {
            if top + row.height() > from - 100.0 && top < to + 100.0 {
                content = content.child(at(PADDING, top, self.draw_row(row, inner, palette, view, window, cx)));
            }
            top += row.height() + 10.0;
        }
        if !rows.iter().any(|row| matches!(row, Row::Picker(_))) {
            self.picker = None;
        }
        div().bg(palette.text_background).child(self.scroll.element(
            "conversation",
            view,
            (width, height),
            (content_width, total),
            content,
            window,
            cx,
        ))
    }

    /// The question's field and the send (or stop) button. `height`: of the field's box.
    fn input_row(&self, width: f32, height: f32, palette: &Palette, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let fill = with_opacity(palette.secondary, 0.1);
        self.input.set_enabled(self.state.has_meeting);
        let color = palette.primary;
        let font = SystemFont::system(22.0);
        let symbol = move |name: &'static str| {
            move |state: PlainButtonState, _: &mut Window, _: &mut App| {
                sf_symbol(name, font, with_opacity(color, state.dim())).into_any_element()
            }
        };
        let (name, help_text) =
            if self.state.is_busy { ("stop.circle.fill", "Stop the answer") } else { ("arrow.up.circle.fill", "Ask (Return)") };
        let button = if self.state.is_busy {
            let model = self.model.clone();
            PlainButton::new("stop", symbol(name)).on_click(move |_, _, _| model.stop())
        } else {
            let this = cx.weak_entity();
            PlainButton::new("ask", symbol(name)).disabled(!Rules::can_send(&self.draft, &self.state)).on_click(move |_, window, cx| {
                let _ = this.update(cx, |view, cx| view.send(window, cx));
            })
        };
        let icon = symbol_frame(name, font, window, cx);
        let field_width = width - 20.0 - 8.0 - icon.0;
        div()
            .relative()
            .child(rounded_block(10.0, 10.0, field_width, height, 8.0, fill))
            .child(at(20.0, 17.0, self.input.element(field_width - 20.0, height - 14.0, window, cx)))
            .child(at(
                width - 10.0 - icon.0,
                10.0 + height - icon.1,
                div().relative().child(button).child(help(("send-help", u64::from(self.state.is_busy)), help_text, window, cx)),
            ))
    }
}

enum Row {
    Notice(String, f32),
    Picker(f32),
    Empty(&'static str, f32),
    Bubble(u64, AssistantRole, Rc<RichLayout>),
    Activity(String),
}

impl Row {
    fn height(&self) -> f32 {
        match self {
            Row::Notice(_, height) | Row::Picker(height) | Row::Empty(_, height) => *height,
            Row::Bubble(_, AssistantRole::User, layout) => layout.height() + 14.0,
            Row::Bubble(_, _, layout) => layout.height(),
            Row::Activity(_) => 16.0,
        }
    }
}

impl Render for UntypeAssistantView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::of(window);
        let (width, height) = (f32::from(window.viewport_size().width), f32::from(window.viewport_size().height));
        self.texts.sweep();
        let icon = symbol_frame("arrow.up.circle.fill", SystemFont::system(22.0), window, cx);
        let field_height = self.input.height(QUESTION_LINES, cx);
        let box_height = (field_height + 14.0).max(icon.1);
        let input_top = height - 20.0 - box_height;
        let list_top = HEADER_HEIGHT + 1.0;
        let page = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .child(self.header(width, &palette, window, cx))
            .child(block(0.0, HEADER_HEIGHT, width, 1.0, palette.separator))
            .child(at(0.0, list_top, self.conversation(width, (input_top - 1.0 - list_top).max(0.0), &palette, window, cx)))
            .child(block(0.0, input_top - 1.0, width, 1.0, palette.separator))
            .child(at(0.0, input_top, self.input_row(width, field_height + 14.0, &palette, window, cx)));
        root(&self.focus).child(swiftui_pixel_rounding().child(page))
    }
}

/// The assistant window (Swift `UntypeAssistantWindowController.makeWindow`).
pub fn open_assistant(model: Arc<dyn AssistantViewModel>, cx: &mut App) -> Task<gpui_kit::Result<ToolWindow>> {
    open_assistant_with(model, AssistantProbe::default(), cx)
}

/// The view behind an open window, for the behaviour probes of `examples/tool_windows_scenes`.
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct AssistantProbe(Rc<RefCell<Option<Entity<UntypeAssistantView>>>>);

#[doc(hidden)]
pub fn open_assistant_with(
    model: Arc<dyn AssistantViewModel>,
    probe: AssistantProbe,
    cx: &mut App,
) -> Task<gpui_kit::Result<ToolWindow>> {
    open_tool_window(&UntypeAssistantWindowController::SPEC, None, cx, |_, _| {}, move |window, cx| {
        let view = cx.new(|cx| {
            let view = UntypeAssistantView::new(model, window, cx);
            // `.onAppear { inputFocused = true }`: a disabled field does not take the keyboard.
            if view.state.has_meeting {
                view.input.focus(window, cx);
            } else {
                window.focus(&view.focus, cx);
            }
            view
        });
        *probe.0.borrow_mut() = Some(view.clone());
        view
    })
}

impl AssistantProbe {
    fn with<R>(&self, cx: &mut App, work: impl FnOnce(&mut UntypeAssistantView, &mut Context<UntypeAssistantView>) -> R) -> R {
        let view = self.0.borrow().clone().expect("the window is open");
        view.update(cx, work)
    }

    /// The model button's click.
    pub fn click_model_button(&self, cx: &mut App) {
        self.with(cx, |view, cx| view.model_button.perform_click(cx));
    }

    pub fn popover_is_shown(&self, cx: &mut App) -> bool {
        self.with(cx, |view, _| view.popover.borrow().as_ref().is_some_and(Popover::is_shown))
    }

    /// Puts a question in the field, as typing leaves it.
    pub fn set_draft(&self, text: &str, window: &mut Window, cx: &mut App) {
        self.with(cx, |view, cx| {
            view.input.set_text(text, window, cx);
            view.draft = text.to_string();
            cx.notify();
        });
    }

    pub fn send(&self, window: &mut Window, cx: &mut App) {
        self.with(cx, |view, cx| view.send(window, cx));
    }

    pub fn draft(&self, cx: &mut App) -> String {
        self.with(cx, |view, _| view.draft.clone())
    }

    /// What the question's field shows.
    pub fn field_text(&self, cx: &mut App) -> String {
        self.with(cx, |view, cx| view.input.text(cx))
    }

    pub fn input_has_keyboard(&self, window: &Window, cx: &mut App) -> bool {
        self.with(cx, |view, cx| view.input.is_focused(window, cx))
    }

    pub fn offset(&self, cx: &mut App) -> f32 {
        self.with(cx, |view, _| view.scroll.offset())
    }

    /// Puts the native label in the place of the message `id`.
    pub fn select_text(&self, id: Option<u64>, cx: &mut App) {
        self.with(cx, |view, cx| {
            view.texts.force(id);
            cx.notify();
        });
    }
}
