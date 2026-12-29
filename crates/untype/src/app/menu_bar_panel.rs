//! Port of Sources/UntypeMac/UntypeMenuBarPanel.swift — `UntypeMenuBarPanel` (12–419),
//! `UntypeMenuBarActionRow` (422–452) and `UntypeUpdateMenuRow` (455–472).
//!
//! The texts and the rules are `untype_mac::untype_menu_bar_controller::UntypeMenuBarPanel`; the
//! numbers are those of the view dumps of the reference scenes `menubar-*`.
//!
//! The dropdown under the menu-bar icon: the state, the hotkey switches flipped day to day, and the
//! way into the Transcript, History and Settings windows. The operator switches are on the screen
//! overlay too. While the overlay is kept on screen the dropdown leaves them to it and only names
//! the ones that are on; otherwise they sit in a second tab.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement, Render, Rgba,
    StatefulInteractiveElement as _, Styled, Window, div, px,
};
use untype_core::untype_app_version::UntypeAppVersion;
use untype_mac::untype_menu_bar_controller::{
    ColorScheme, MenuBarActionRow, MenuBarPanelAction, MenuBarPanelTab, OperatorEntry, UntypeMenuBarPanel as Rules,
    UntypeStatusTone as Tone, UntypeUpdateView, preferred_color_scheme,
};
use untype_mac::untype_ui_model::{UntypeUILayoutPatch, UntypeUIModel, UntypeUIState};
use untype_mac::untype_ui_settings::UntypeUISettingsPatch;

use super::main_thread::later;
use super::overlay_drawing::{Frame, fit_tail, frame, text, text_width};
use crate::design::{
    Appearance, BLACK, ButtonLabel, CAPSULE_RADIUS, CONTROL_HEIGHT, Design, LabelledButton, Palette, PlainButton, PopUpControl, SMALL_CONTROL_HEIGHT,
    SWITCH_SIZE, SegmentedControl, SwiftTextStyle, SwitchControl, SystemFont, UntypeBrandMark, UntypeDesignTokens, UntypeStatusDot, UntypeStatusTone,
    WHITE, Weight, button_title_width, continuous_rounded_rectangle, help, labelled_button, measured_symbol_frame, pop_up, segmented, sf_symbol,
    swift_label, swift_text, swift_text_width, swiftui_pixel_rounding, switch, textkit_lines, to_hsla, with_opacity,
};
use crate::model_view::{ModelSubscription, observe_model};
use crate::shell::ns_window;

const WIDTH: f32 = Rules::WIDTH as f32;
/// `.padding(.horizontal, 14)`.
const EDGE: f32 = 14.0;
const INNER: f32 = WIDTH - 2.0 * EDGE;
/// The height of a row that ends with a switch.
const ROW: f32 = SWITCH_SIZE.1;
/// Where a text of 15 points stands in such a row.
const IN_ROW: f32 = (ROW - 15.0) / 2.0;
/// Where a key cap (18) stands in it.
const CAP_IN_ROW: f32 = (ROW - 18.0) / 2.0;

/// What the dropdown asks of its owner.
#[derive(Clone)]
pub struct PanelActions {
    pub open_history: Rc<dyn Fn()>,
    pub open_settings: Rc<dyn Fn()>,
    pub quit: Rc<dyn Fn()>,
    /// Escape.
    pub close: Rc<dyn Fn()>,
    /// The content is so many points high now.
    pub resized: Rc<dyn Fn(f32)>,
}

pub struct UntypeMenuBarPanel {
    model: Arc<UntypeUIModel>,
    actions: PanelActions,
    selected_tab: MenuBarPanelTab,
    tabs: SegmentedControl,
    mode: SegmentedControl,
    hotkey: SwitchControl,
    overlay: SwitchControl,
    experimental: SwitchControl,
    operators: Vec<(&'static str, SwitchControl)>,
    target: PopUpControl,
    record: LabelledButton,
    attach: LabelledButton,
    folder: LabelledButton,
    hovered: Option<MenuBarPanelAction>,
    height: Cell<f32>,
    focus: FocusHandle,
    _model: ModelSubscription,
    _updater: ModelSubscription,
}

/// SwiftUI's tone from the rules' one.
fn tone(tone: Tone) -> UntypeStatusTone {
    match tone {
        Tone::Ok => UntypeStatusTone::Ok,
        Tone::Warn => UntypeStatusTone::Warn,
        Tone::Recording => UntypeStatusTone::Recording,
        Tone::Accent => UntypeStatusTone::Accent,
        Tone::Off => UntypeStatusTone::Off,
    }
}

const fn font(size: f32, weight: Weight) -> SystemFont {
    SystemFont::new(size, weight, Design::Default)
}

const fn mono(size: f32, weight: Weight) -> SystemFont {
    SystemFont::new(size, weight, Design::Monospaced)
}

/// The height of a row of the lower part: its symbol or its title (15), and 5 above and below.
fn action_row_height(row: &MenuBarActionRow) -> f32 {
    row_symbol(row).1.max(15.0) + 10.0
}

/// The symbols take the default font (`.body`).
fn row_symbol(row: &MenuBarActionRow) -> (f32, f32) {
    measured_symbol_frame(row.symbol, 13.0, Weight::Regular).unwrap_or((16.0, 16.0))
}

/// Where the parts are that depend on the state, from the top.
struct Heights {
    /// Under the tab picker, or under the header.
    section: f32,
    section_end: f32,
    total: f32,
}

fn hint_lines(state: &UntypeUIState) -> Vec<String> {
    textkit_lines(Rules::hotkey_hint(&state.settings), &font(11.0, Weight::Regular).ns_font(), INNER)
}

fn summary_lines(state: &UntypeUIState) -> Vec<String> {
    let names = Rules::operators_on(&state.settings).unwrap_or_else(|| "No operators".to_string());
    textkit_lines(&names, &font(12.0, Weight::Regular).ns_font(), INNER - 60.0)
}

/// The height of the small pop-up picker's row.
const TARGET_ROW: f32 = SMALL_CONTROL_HEIGHT;

/// The height of the row of small buttons.
const MEETING_ROW: f32 = SMALL_CONTROL_HEIGHT;

fn controls_height(state: &UntypeUIState) -> f32 {
    let mut height = ROW + 10.0 + CONTROL_HEIGHT + 10.0 + hint_lines(state).len() as f32 * 14.0 + 10.0;
    if state.settings.selection_hotkey_enabled {
        height += 18.0 + 10.0;
    }
    height += 1.0 + 10.0;
    height += ROW + 8.0 + ROW + 8.0 + MEETING_ROW + 8.0;
    if !Rules::shows_operators_tab(&state.settings) {
        height += summary_lines(state).len() as f32 * 15.0 + 8.0;
        if state.settings.translate {
            height += TARGET_ROW + 8.0;
        }
    }
    height + 13.0
}

fn operators_height(state: &UntypeUIState) -> f32 {
    let mut height = 0.0;
    for entry in Rules::operator_entries(&state.settings) {
        height += ROW + 6.0;
        if entry.letter == "T" && entry.is_on {
            height += TARGET_ROW + 6.0;
        }
    }
    height + 2.0 + 13.0
}

fn heights(state: &UntypeUIState, selected: MenuBarPanelTab, has_update: bool) -> Heights {
    let section = if Rules::shows_operators_tab(&state.settings) { 52.0 + CONTROL_HEIGHT + 10.0 } else { 52.0 };
    let content = match Rules::tab(&state.settings, selected) {
        MenuBarPanelTab::Controls => controls_height(state),
        MenuBarPanelTab::Operators => operators_height(state),
    };
    let section_end = section + 1.0 + 12.0 + content + 12.0;
    let rows: f32 = Rules::ACTION_ROWS.iter().map(action_row_height).sum();
    // A divider with 4 above and below before Quit, 6 around the rows; then the update row and the version.
    let update = if has_update { UPDATE_ROW } else { 0.0 };
    Heights { section, section_end, total: section_end + 1.0 + 6.0 + rows + 9.0 + 6.0 + 1.0 + update + 25.0 }
}

/// A caption line and 2 above and below.
const UPDATE_ROW: f32 = 13.0 + 4.0;

/// The keys a dropdown row has with Command.
fn row_for_key(key: &str) -> Option<MenuBarPanelAction> {
    Rules::ACTION_ROWS
        .iter()
        .find(|row| row.shortcut.strip_prefix('⌘').is_some_and(|shortcut| shortcut.eq_ignore_ascii_case(key)))
        .map(|row| row.action)
}

impl UntypeMenuBarPanel {
    /// The height it opens with.
    pub fn height_of(model: &UntypeUIModel) -> f32 {
        let has_update = Self::update_row(model).is_some();
        model.read(|state| heights(state, MenuBarPanelTab::Controls, has_update).total)
    }

    fn update_row(model: &UntypeUIModel) -> Option<String> {
        UntypeUpdateView::menu_row(model.updater.is_update_available(), model.updater.release().as_ref())
    }

    pub fn new(model: Arc<UntypeUIModel>, actions: PanelActions, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = model.state();
        let settings = &state.settings;
        // Every change of a control runs in the model on a turn of its own: the model may show,
        // hide or resize a window.
        let change = |apply: Rc<dyn Fn(&UntypeUIModel)>| {
            let model = model.clone();
            move || {
                let (model, apply) = (model.clone(), apply.clone());
                later(move || apply(&model));
            }
        };
        let this = cx.weak_entity();
        let tabs = segmented(&["Controls", "Operators"], Some(0), false, window, move |index, _, cx| {
            let _ = this.update(cx, |this, cx| {
                this.selected_tab = if index == 1 { MenuBarPanelTab::Operators } else { MenuBarPanelTab::Controls };
                cx.notify();
            });
        });
        let chosen = Rules::PROTOCOL_MODES.iter().position(|(_, mode)| *mode == settings.protocol_mode);
        let titles = Rules::PROTOCOL_MODES.map(|(title, _)| title);
        let for_mode = model.clone();
        let mode = segmented(&titles, chosen, false, window, move |index, _, _| {
            let (model, mode) = (for_mode.clone(), Rules::PROTOCOL_MODES[index].1.to_string());
            later(move || model.update(UntypeUISettingsPatch { protocol_mode: Some(mode), ..Default::default() }));
        });
        // `.tint(accentAmber)` of every switch here.
        let amber = |control: SwitchControl, name: &str| {
            control.set_tint(Some(UntypeDesignTokens::ACCENT_AMBER));
            control.set_name(name);
            control
        };
        let made = |name: &str, on: bool, set: fn(&UntypeUIModel, bool)| {
            let model = model.clone();
            let control = switch(on, window, move |on, _, _| {
                let model = model.clone();
                later(move || set(&model, on));
            });
            amber(control, name)
        };
        let hotkey = made("Hotkey", settings.hotkey_enabled, |model, on| {
            model.update(UntypeUISettingsPatch { hotkey_enabled: Some(on), ..Default::default() });
        });
        let overlay = made("Overlay: keep on screen", settings.overlay_always_visible, |model, on| {
            model.update_layout(UntypeUILayoutPatch { overlay_always_visible: Some(on), ..Default::default() });
        });
        let experimental = made("Experimental operators", settings.experimental_operators, |model, on| {
            model.update(UntypeUISettingsPatch { experimental_operators: Some(on), ..Default::default() });
        });
        // Every operator there can be; the ones that are offered are drawn.
        let mut all = settings.clone();
        all.experimental_operators = true;
        let operators = Rules::operator_entries(&all)
            .into_iter()
            .map(|OperatorEntry { key, letter, is_on, title, .. }| {
                let model = model.clone();
                let control = switch(is_on, window, move |on, _, _| {
                    let model = model.clone();
                    later(move || {
                        let is_on = Rules::operator_entries(&model.settings())
                            .iter()
                            .any(|entry| entry.key == key && entry.is_on);
                        if on != is_on {
                            model.toggle_operator(key);
                        }
                    });
                });
                (letter, amber(control, title))
            })
            .collect();
        let for_target = model.clone();
        let target = pop_up(
            &Rules::TRANSLATION_TARGETS.map(|(title, _)| title),
            Self::target_index(&settings.translation_policy),
            true,
            window,
            move |index, _, _| {
                let (model, policy) = (for_target.clone(), Rules::TRANSLATION_TARGETS[index].1.to_string());
                later(move || model.update(UntypeUISettingsPatch { translation_policy: Some(policy), ..Default::default() }));
            },
        );
        let press = |apply: fn(&UntypeUIModel)| {
            let press = change(Rc::new(apply));
            labelled_button(true, window, move |_, _| press())
        };
        let record = press(UntypeUIModel::toggle_meeting_recording);
        let attach = press(UntypeUIModel::attach_clipboard_to_meeting);
        let folder = press(UntypeUIModel::open_meetings_folder);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let (observed, updater) = (model.clone(), model.updater.clone());
        Self {
            height: Cell::new(Self::height_of(&model)),
            model,
            actions,
            selected_tab: MenuBarPanelTab::Controls,
            tabs,
            mode,
            hotkey,
            overlay,
            experimental,
            operators,
            target,
            record,
            attach,
            folder,
            hovered: None,
            focus,
            _model: observe_model(cx, move |changed| observed.observe(changed)),
            _updater: observe_model(cx, move |changed| updater.observe(changed)),
        }
    }

    /// For the scenes.
    pub fn select_tab(&mut self, tab: MenuBarPanelTab, cx: &mut Context<Self>) {
        self.selected_tab = tab;
        cx.notify();
    }

    fn target_index(policy: &str) -> Option<usize> {
        Rules::TRANSLATION_TARGETS.iter().position(|(_, target)| *target == policy)
    }

    fn perform(&self, action: MenuBarPanelAction) {
        let show = |show: fn(&UntypeUIModel)| {
            let model = self.model.clone();
            later(move || show(&model));
        };
        match action {
            MenuBarPanelAction::History => {
                let open = self.actions.open_history.clone();
                later(move || open());
            }
            MenuBarPanelAction::TranscriptionWindow => show(UntypeUIModel::show_transcription_window),
            MenuBarPanelAction::MeetingAssistant => show(UntypeUIModel::show_assistant_window),
            MenuBarPanelAction::NewConversation => show(UntypeUIModel::start_new_ask_conversation),
            MenuBarPanelAction::Settings => {
                let open = self.actions.open_settings.clone();
                later(move || open());
            }
            MenuBarPanelAction::Quit => {
                let quit = self.actions.quit.clone();
                later(move || quit());
            }
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        if keystroke.key == "escape" {
            (self.actions.close)();
            cx.stop_propagation();
        } else if modifiers.platform && !modifiers.control && !modifiers.alt && !modifiers.shift
            && let Some(action) = row_for_key(&keystroke.key)
        {
            self.perform(action);
            cx.stop_propagation();
        }
    }

    // MARK: Header (92–135)

    fn header(&self, state: &UntypeUIState, palette: &Palette, window: &Window) -> Vec<AnyElement> {
        let vibrant = on_popover(*palette);
        let provider = mono(10.5, Weight::Regular);
        let label_font = mono(10.0, Weight::Bold);
        let label = Rules::state_label(&state.capture_state, state.is_running);
        let tone = tone(Rules::state_tone(&state.capture_state));
        let color = tone.color(palette);
        let label_width = crate::design::half_up(swift_text_width(label, &label_font, 0.6, window));
        let pill = frame(WIDTH - EDGE - label_width - 28.0, 17.5, label_width + 28.0, 19.0);
        let name_left = EDGE + 26.0 + 10.0;
        let (line, line_width) = fit_tail(&Rules::provider_line(&state.settings), &provider, pill.x - 18.0 - name_left, window);
        vec![
            frame(EDGE, 14.0, 26.0, 26.0).element().child(UntypeBrandMark::new().size(26.0)).into_any_element(),
            text((name_left, 12.0), 120.0, "untype", font(13.0, Weight::Semibold), vibrant.primary),
            text((name_left, 29.0), line_width, line, provider, vibrant.secondary),
            pill.element()
                .child(continuous_rounded_rectangle(f32::from(CAPSULE_RADIUS)).fill(to_hsla(with_opacity(color, 0.14))))
                .into_any_element(),
            frame(pill.x + 8.0, pill.y + 6.0, 7.0, 7.0).element().child(UntypeStatusDot::new(tone).size(7.0)).into_any_element(),
            div()
                .absolute()
                .left(px(pill.x + 20.0))
                .top(px(pill.y + 3.0))
                .w(px(label_width))
                .child(swift_text(label, label_font, to_hsla(color)).tracking(0.6))
                .into_any_element(),
        ]
    }

    // MARK: Controls (139–265)

    fn place(control: gpui_kit::Div, at: Frame) -> AnyElement {
        at.element().child(control).into_any_element()
    }

    /// The switch at the end of a row.
    fn row_switch(control: &SwitchControl, on: bool, enabled: bool, y: f32, window: &mut Window, cx: &mut App) -> AnyElement {
        control.set_on(on);
        control.set_enabled(enabled);
        let (width, height) = SWITCH_SIZE;
        Self::place(control.element(window, cx), frame(WIDTH - EDGE - width, y + (ROW - height) / 2.0, width, height))
    }

    fn row_label(title: &str, y: f32, color: Rgba) -> AnyElement {
        text((EDGE, y), 52.0, title, font(12.0, Weight::Medium), color)
    }

    /// `UntypeKbd`, vibrant on the popover's material.
    fn kbd(keys: &str, x: f32, y: f32, palette: &Palette, window: &Window) -> (AnyElement, f32) {
        let keys_font = mono(11.0, Weight::Semibold);
        let width = text_width(keys, &keys_font, window) + 12.0;
        let element = frame(x, y, width, 18.0)
            .element()
            .child(
                continuous_rounded_rectangle(5.0)
                    .fill(to_hsla(with_opacity(palette.primary, 0.06)))
                    .stroke_border(with_opacity(palette.primary, 0.10), 1.0),
            )
            .child(text((6.0, 2.0), width - 12.0, keys, keys_font, on_popover(*palette).primary))
            .into_any_element();
        (element, width)
    }

    fn row_help(id: &'static str, y: f32, height: f32, tip: impl Into<gpui_kit::SharedString>, window: &mut Window, cx: &mut App) -> AnyElement {
        frame(EDGE, y, INNER, height).element().child(help(id, tip, window, cx)).into_any_element()
    }

    fn controls(&self, state: &UntypeUIState, top: f32, palette: &Palette, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
        let vibrant = on_popover(*palette);
        let settings = &state.settings;
        let can_reshape = self.model.can_reshape_session();
        let mut parts = Vec::new();
        let mut y = top;

        parts.push(Self::row_help("help-hotkey", y, ROW, Rules::hotkey_help(can_reshape), window, cx));
        parts.push(Self::row_label("Hotkey", y + IN_ROW, vibrant.primary));
        parts.push(Self::kbd(&settings.hotkey, EDGE + 60.0, y + CAP_IN_ROW, palette, window).0);
        parts.push(Self::row_switch(&self.hotkey, settings.hotkey_enabled, can_reshape, y, window, cx));
        y += ROW + 10.0;

        parts.push(Self::row_label("Mode", y + (CONTROL_HEIGHT - 15.0) / 2.0, vibrant.primary));
        self.mode.set_selected(Rules::PROTOCOL_MODES.iter().position(|(_, value)| *value == settings.protocol_mode));
        self.mode.set_enabled(can_reshape);
        self.mode.set_width(Some(INNER - 60.0));
        parts.push(Self::place(self.mode.element(window, cx), frame(EDGE + 60.0, y, INNER - 60.0, CONTROL_HEIGHT)));
        y += CONTROL_HEIGHT + 10.0;

        let hint_color = if settings.hotkey_enabled { vibrant.secondary } else { UntypeDesignTokens::WARN_GOLD };
        for line in hint_lines(state) {
            parts.push(text((EDGE, y), INNER, line, font(11.0, Weight::Regular), hint_color));
            y += 14.0;
        }
        y += 10.0;

        if settings.selection_hotkey_enabled {
            let (keys, width) = Self::kbd(&settings.selection_hotkey, EDGE, y, palette, window);
            parts.push(keys);
            let line_font = font(11.0, Weight::Regular);
            let left = EDGE + width + 8.0;
            let (line, line_width) = fit_tail("Push-to-Act on the selected text", &line_font, WIDTH - EDGE - left, window);
            parts.push(text((left, y + 2.0), line_width, line, line_font, vibrant.secondary));
            y += 28.0;
        }
        parts.push(divider(EDGE, y, INNER, palette));
        y += 11.0;

        // `overlaySection`.
        let experimental_font = font(12.0, Weight::Medium);
        parts.push(Self::row_help(
            "help-overlay",
            y,
            ROW,
            "Keep the dictation overlay on screen when you are not dictating. Also in Settings → General.",
            window,
            cx,
        ));
        parts.push(Self::row_label("Overlay", y + IN_ROW, vibrant.primary));
        parts.push(text((EDGE + 60.0, y + IN_ROW), 160.0, "Keep on screen", font(12.0, Weight::Regular), vibrant.secondary));
        parts.push(Self::row_switch(&self.overlay, settings.overlay_always_visible, true, y, window, cx));
        y += ROW + 8.0;

        parts.push(Self::row_help(
            "help-experimental",
            y,
            ROW,
            "Offer the experimental operators: Follow-up (F), Selection (S), Screenshot (W) and Window text (X). Off: they are switched off and hidden. Also in Settings → Operators.",
            window,
            cx,
        ));
        let experimental_width = text_width("Experimental", &experimental_font, window);
        parts.push(text((EDGE, y + IN_ROW), experimental_width, "Experimental", experimental_font, vibrant.primary));
        parts.push(text((EDGE + experimental_width + 8.0, y + IN_ROW), 160.0, "Operators F, S, W, X", font(12.0, Weight::Regular), vibrant.secondary));
        parts.push(Self::row_switch(&self.experimental, settings.experimental_operators, true, y, window, cx));
        y += ROW + 8.0;

        parts.push(Self::row_help(
            "help-meeting",
            y,
            MEETING_ROW,
            "Record both sides of a call into a transcript. Also from the overlay's tray (⏺).",
            window,
            cx,
        ));
        parts.extend(self.meeting_row(state, y, palette, window, cx));
        y += MEETING_ROW + 8.0;

        if !Rules::shows_operators_tab(settings) {
            // `operatorsSummary`.
            parts.push(Self::row_label("On now", y, vibrant.primary));
            let names = Rules::operators_on(settings);
            let color = if names.is_some() { vibrant.primary } else { vibrant.secondary };
            for line in summary_lines(state) {
                parts.push(text((EDGE + 60.0, y), INNER - 60.0, line, font(12.0, Weight::Regular), color));
                y += 15.0;
            }
            y += 8.0;
            if settings.translate {
                let label_width = text_width("Translate to", &experimental_font, window);
                parts.push(text((EDGE, y + (TARGET_ROW - 15.0) / 2.0), label_width, "Translate to", experimental_font, vibrant.primary));
                parts.push(self.target_picker(state, EDGE + label_width + 8.0, y, can_reshape, window, cx));
                y += TARGET_ROW + 8.0;
            }
        }
        parts.push(text((EDGE, y), INNER, Rules::overlay_note(settings), font(10.5, Weight::Regular), vibrant.tertiary));
        parts
    }

    /// Record, Attach and "Open folder" (229–256).
    ///
    /// How SwiftUI's HStack shares the row: every button in turn, the one that can shrink least
    /// first, is offered an equal part of what is left, and its title is cut to that.
    fn meeting_row(&self, state: &UntypeUIState, y: f32, palette: &Palette, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
        let recording = state.meeting_recording;
        let height = MEETING_ROW;
        let mut parts = vec![Self::row_label("Meeting", y + (height - 15.0) / 2.0, on_popover(*palette).primary)];
        let (title, symbol) = Rules::meeting_button(recording);
        let label = |title: &str, symbol: Option<&'static str>| match symbol {
            Some(symbol) => ButtonLabel::label(title.to_string(), symbol),
            None => ButtonLabel::text(title.to_string()),
        };
        // Attach, the folder, Record: the order in which they are offered room.
        let mut buttons: Vec<(&LabelledButton, &str, Option<&'static str>, bool)> = Vec::new();
        if recording {
            buttons.push((&self.attach, "Attach", Some("paperclip"), true));
        }
        buttons.push((&self.folder, "Open folder", None, true));
        buttons.push((&self.record, title, Some(symbol), !state.meeting_busy));
        // The label (52), the least of the spacer (6), and 6 between all of them: 2 less than the Swift
        // app, whose buttons are narrower.
        const GAP: f32 = 6.0;
        let mut left = INNER - 52.0 - 6.0 - (buttons.len() as f32 + 1.0) * GAP;
        let mut placed = Vec::new();
        for (index, (button, title, symbol, enabled)) in buttons.iter().enumerate() {
            let share = left / (buttons.len() - index) as f32;
            let natural = label(title, *symbol);
            let (width, button_height) = button.layout_size(&natural, window);
            // SwiftUI compares rounded widths: half a point too much still fits.
            let (shown, width) = if width <= share + 0.5 {
                (natural, width)
            } else {
                // The library cuts the title to the width that is given.
                let around = width - button_title_width(title, true, window);
                let room = (share - around).max(0.0);
                (natural.title_width(Some(room)), room + around)
            };
            left -= width;
            placed.push((*button, shown, width, button_height, *enabled));
        }
        let folder_at = if recording { 1 } else { 0 };
        for (index, (button, shown, width, button_height, enabled)) in placed.iter().enumerate() {
            let x = if index == folder_at {
                WIDTH - EDGE - width
            } else if index == placed.len() - 1 {
                EDGE + 60.0
            } else {
                EDGE + 60.0 + placed.last().map_or(0.0, |record| record.2) + GAP
            };
            let at = frame(x, y + (height - button_height) / 2.0, *width, *button_height);
            let element = button.element(shown.clone(), *enabled, window, cx);
            parts.push(at.element().child(element).into_any_element());
            if recording && index == 0 {
                button.set_tooltip(Some("Attach what the clipboard holds (text, a screenshot, copied files) to this moment of the meeting"));
            }
        }
        parts
    }

    /// 357–367.
    fn target_picker(&self, state: &UntypeUIState, x: f32, y: f32, enabled: bool, window: &mut Window, cx: &mut App) -> AnyElement {
        let target = &self.target;
        target.set_selected(Self::target_index(&state.settings.translation_policy));
        target.set_enabled(enabled);
        target.set_tooltip(Some("Language Translate turns the text into"));
        let (width, height) = target.layout_size(window);
        Self::place(target.element(window, cx), frame(x, y + (TARGET_ROW - height) / 2.0, width, height))
    }

    // MARK: Operators (320–398)

    fn operators(&self, state: &UntypeUIState, top: f32, palette: &Palette, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
        let vibrant = on_popover(*palette);
        let can_reshape = self.model.can_reshape_session();
        let mut parts = Vec::new();
        let mut y = top;
        for entry in Rules::operator_entries(&state.settings) {
            parts.push(Self::row_help(entry.letter, y, ROW, entry.help(), window, cx));
            let letter_font = mono(10.0, Weight::Bold);
            let letter_width = text_width(entry.letter, &letter_font, window);
            let (fill, color) = if entry.is_on {
                (UntypeDesignTokens::ACCENT_AMBER, with_opacity(BLACK, 0.8))
            } else {
                (with_opacity(palette.primary, 0.07), vibrant.secondary)
            };
            parts.push(
                frame(EDGE, y + CAP_IN_ROW, 18.0, 18.0)
                    .element()
                    .child(continuous_rounded_rectangle(5.0).fill(to_hsla(fill)))
                    .child(text(((18.0 - letter_width) / 2.0, 2.5), letter_width, entry.letter, letter_font, color))
                    .into_any_element(),
            );
            let title_font = font(12.0, Weight::Regular);
            let title_width = text_width(entry.title, &title_font, window);
            parts.push(text((EDGE + 26.0, y + IN_ROW), title_width, entry.title, title_font, vibrant.primary));
            if state.settings.is_per_turn(entry.key) {
                let once_font = SystemFont::new(9.5, Weight::Semibold, Design::Rounded);
                let at = frame(EDGE + 26.0 + title_width + 8.0, y + (ROW - 12.0) / 2.0, text_width("1×", &once_font, window), 12.0);
                parts.push(
                    at.element()
                        .child(text((0.0, 0.0), at.w, "1×", once_font, vibrant.secondary))
                        .child(help(
                            ("once", entry.letter.as_bytes()[0] as usize),
                            "This turn only: switched off again after each push-to-talk turn",
                            window,
                            cx,
                        ))
                        .into_any_element(),
                );
            }
            if let Some((_, control)) = self.operators.iter().find(|(letter, _)| *letter == entry.letter) {
                parts.push(Self::row_switch(control, entry.is_on, true, y, window, cx));
            }
            y += ROW + 6.0;
            if entry.letter == "T" && entry.is_on {
                parts.push(self.target_picker(state, EDGE + 26.0, y, can_reshape, window, cx));
                y += TARGET_ROW + 6.0;
            }
        }
        parts.push(text((EDGE, y + 2.0), INNER, "Or hold the hotkey and press the letter.", font(10.5, Weight::Regular), vibrant.tertiary));
        parts
    }

    // MARK: Actions (56–76, 402–404, 422–452)

    fn action_row(&self, row: &'static MenuBarActionRow, y: f32, palette: &Palette, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let vibrant = on_popover(*palette);
        let height = action_row_height(row);
        let hovering = self.hovered == Some(row.action);
        let shortcut_font = font(11.5, Weight::Regular);
        let shortcut_width = text_width(row.shortcut, &shortcut_font, window);
        let (symbol_width, symbol_height) = row_symbol(row);
        let action = row.action;
        let this = cx.weak_entity();
        let label = PlainButton::new(("row", action as usize), move |state, _, _| {
            let dim = state.dim();
            let icon = with_opacity(if hovering { vibrant.primary } else { vibrant.secondary }, dim);
            div()
                .relative()
                .w(px(WIDTH - 12.0))
                .h(px(height))
                .when(hovering, |this| {
                    this.child(
                        continuous_rounded_rectangle(6.0).fill(to_hsla(with_opacity(UntypeDesignTokens::ACCENT_AMBER, 0.18 * dim))),
                    )
                })
                .child(
                    frame(8.0 + (16.0 - symbol_width) / 2.0, (height - symbol_height) / 2.0, symbol_width, symbol_height)
                        .element()
                        .child(sf_symbol(row.symbol, SystemFont::system(13.0), icon)),
                )
                .child(text((34.0, (height - 15.0) / 2.0), 200.0, row.title, font(12.5, Weight::Regular), with_opacity(vibrant.primary, dim)))
                .child(text(
                    (WIDTH - 12.0 - 8.0 - shortcut_width, (height - 14.0) / 2.0),
                    shortcut_width,
                    row.shortcut,
                    shortcut_font,
                    with_opacity(vibrant.secondary, dim),
                ))
                .into_any_element()
        })
        .on_click(move |_, _, cx| {
            let _ = this.update(cx, |this, _| this.perform(action));
        });
        frame(6.0, y, WIDTH - 12.0, height)
            .element()
            .id(("row-hover", action as usize))
            .on_hover(cx.listener(move |this, inside: &bool, _, cx| {
                if *inside {
                    this.hovered = Some(action);
                } else if this.hovered == Some(action) {
                    this.hovered = None;
                }
                cx.notify();
            }))
            .child(label)
            .children(row.help.map(|tip| help(("row-help", action as usize), tip, window, cx)))
            .into_any_element()
    }

    /// `UntypeUpdateMenuRow`: shown while a newer build waits to be installed.
    fn update_menu_row(&self, title: String, y: f32, window: &Window) -> AnyElement {
        let caption = SwiftTextStyle::Caption.font();
        let icon = measured_symbol_frame("arrow.down.circle.fill", caption.size, caption.weight).map_or(12.0, |size| size.0);
        let width = icon + 8.0 + text_width(&title, &caption, window);
        let updater = self.model.updater.clone();
        frame(0.0, y + 2.0, WIDTH, 13.0)
            .element()
            .child(
                PlainButton::new("update-row", move |state, _, _| {
                    div()
                        .relative()
                        .w(px(WIDTH))
                        .h(px(13.0))
                        .child(div().absolute().left(px((WIDTH - width) / 2.0)).top(px(0.0)).child(swift_label(
                            title,
                            "arrow.down.circle.fill",
                            caption,
                            with_opacity(UntypeDesignTokens::ACCENT_AMBER, state.dim()),
                        )))
                        .into_any_element()
                })
                .on_click(move |_, _, _| {
                    let updater = updater.clone();
                    later(move || updater.show_offer());
                }),
            )
            .into_any_element()
    }
}

/// `Divider()`.
fn divider(x: f32, y: f32, width: f32, palette: &Palette) -> AnyElement {
    frame(x, y, width, 1.0).element().bg(to_hsla(on_popover(*palette).separator)).into_any_element()
}

/// The palette on the popover's material, where the secondary styles and the separator are stronger
/// than on a SwiftUI material (`Palette::on_material`): measured on the captures of the dropdown
/// (91, 154 and 193 on 218 in light, 224, 166 and 135 on 100 in dark).
fn on_popover(palette: Palette) -> Palette {
    let (ink, secondary, tertiary, separator) =
        if palette.appearance.is_dark() { (WHITE, 0.80, 0.426, 0.226) } else { (BLACK, 0.583, 0.294, 0.115) };
    Palette {
        secondary: with_opacity(ink, secondary),
        tertiary: with_opacity(ink, tertiary),
        separator: with_opacity(ink, separator),
        ..palette.on_material()
    }
}

impl Render for UntypeMenuBarPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.model.state();
        // `.preferredColorScheme` (87, 412–418).
        let scheme = preferred_color_scheme(&state.settings.appearance).map(|scheme| match scheme {
            ColorScheme::Light => Appearance::Light,
            ColorScheme::Dark => Appearance::Dark,
        });
        if let Some(ns_window) = ns_window(window) {
            later(move || {
                super::appearance::apply(&ns_window, scheme);
                // The popover's own window, with the material and the arrow.
                if let Some(popover) = ns_window.parentWindow() {
                    super::appearance::apply(&popover, scheme);
                }
            });
        }
        let palette = Palette::of(window);
        let vibrant = on_popover(palette);
        let update = Self::update_row(&self.model);
        let heights = heights(&state, self.selected_tab, update.is_some());
        if self.height.replace(heights.total) != heights.total {
            (self.actions.resized)(heights.total);
        }

        let mut parts = self.header(&state, &palette, window);
        if Rules::shows_operators_tab(&state.settings) {
            self.tabs.set_title(1, &Rules::operators_tab_title(&state.settings));
            self.tabs.set_selected(Some(if self.selected_tab == MenuBarPanelTab::Operators { 1 } else { 0 }));
            self.tabs.set_width(Some(INNER));
            parts.push(Self::place(self.tabs.element(window, cx), frame(EDGE, 52.0, INNER, CONTROL_HEIGHT)));
        }
        parts.push(divider(0.0, heights.section, WIDTH, &palette));
        let top = heights.section + 13.0;
        parts.extend(match Rules::tab(&state.settings, self.selected_tab) {
            MenuBarPanelTab::Controls => self.controls(&state, top, &palette, window, cx),
            MenuBarPanelTab::Operators => self.operators(&state, top, &palette, window, cx),
        });
        parts.push(divider(0.0, heights.section_end, WIDTH, &palette));
        let mut y = heights.section_end + 7.0;
        for row in &Rules::ACTION_ROWS {
            if row.action == MenuBarPanelAction::Quit {
                parts.push(divider(6.0, y + 4.0, WIDTH - 12.0, &palette));
                y += 9.0;
            }
            parts.push(self.action_row(row, y, &palette, window, cx));
            y += action_row_height(row);
        }
        y += 6.0;
        parts.push(divider(0.0, y, WIDTH, &palette));
        y += 1.0;
        if let Some(title) = update {
            parts.push(self.update_menu_row(title, y, window));
            y += UPDATE_ROW;
        }
        let version_font = SwiftTextStyle::Caption2.font();
        let version = format!("untype {}", UntypeAppVersion::current().label());
        let version_width = text_width(&version, &version_font, window);
        parts.push(
            frame(0.0, y, WIDTH, 25.0)
                .element()
                .child(text(((WIDTH - version_width) / 2.0, 6.0), version_width, version, version_font, vibrant.tertiary))
                .child(help("help-version", "The version and build of the untype that is running", window, cx))
                .into_any_element(),
        );

        swiftui_pixel_rounding()
            .id("untype-menu-bar-panel")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            // A window is a whole number of points high: the half point of the content's height is
            // above it, as in the popover.
            .child(div().absolute().left_0().top(px(heights.total.ceil() - heights.total)).w(px(WIDTH)).h(px(heights.total)).children(parts))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shortcuts_are_those_of_the_rows() {
        assert_eq!(row_for_key("2"), Some(MenuBarPanelAction::History));
        assert_eq!(row_for_key("4"), Some(MenuBarPanelAction::MeetingAssistant));
        assert_eq!(row_for_key("5"), None);
        assert_eq!(row_for_key(","), Some(MenuBarPanelAction::Settings));
        assert_eq!(row_for_key("q"), Some(MenuBarPanelAction::Quit));
        // "New conversation" has none.
        assert_eq!(row_for_key(""), None);
        assert_eq!(row_for_key("n"), None);
    }

    /// The rows of the view dumps (`menubar-controls`): 25, 25.5, 26.5, 27, 26 and 25.5.
    #[test]
    fn the_rows_are_as_high_as_their_symbols() {
        let heights: Vec<f32> = Rules::ACTION_ROWS.iter().map(action_row_height).collect();
        assert_eq!(heights, [25.0, 25.5, 26.5, 27.0, 26.0, 25.5]);
    }
}
