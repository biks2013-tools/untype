//! Port of Sources/UntypeMac/NativeUntypeUILauncher.swift, `UntypeRootView` (3715-4436): the
//! content of the main window, its toolbar and title-bar controls, and the switch between the
//! normal and the compact layout. Its rules are `untype_mac`'s `UntypeRootView`.
//!
//! The layout is computed here from the window's size: SwiftUI's stacks have fixed distances, and
//! the scrolled lists draw only the rows that show (`LazyVStack`), which needs every row's height.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, CursorStyle, DispatchPhase, Div, Entity, FocusHandle, InteractiveElement,
    IntoElement, KeyBinding, MouseButton, MouseMoveEvent, MouseUpEvent, ParentElement, Render, Rgba, SharedString,
    StatefulInteractiveElement, Styled, Window, canvas, div, px,
};
use objc2_foundation::NSUserDefaults;
use untype_core::settings_deep_links::UntypeSettingsDeepLink;
use untype_core::untype_ui_export::{UntypeUITranscriptSectionCopyKind, UntypeUITranscriptSectionCopyPayload};
use untype_core::untype_ui_timeline::{UntypeUIConversationHistoryRecordKind, UntypeUIConversationHistoryTurn};
use untype_mac::untype_overlay_controller::{UntypeOnboardingView as OnboardingRules, UntypeRootView as Rules};
use untype_mac::untype_ui_model::{UntypeUILayoutPatch, UntypeUIModel, UntypeUIState};
use untype_mac::untype_ui_settings::UntypeUISettings;

use super::mini_view::UntypeMiniView;
use super::onboarding::{TRIANGLE_WIDTH, at, disclosure_triangle, triangle_color};
use super::sheets::{PresentedSheet, present_onboarding};
use super::support::{
    ScrollPane, SelectableTexts, can_export_events, can_export_transcript, layered, measure_text, primary_session_button_title,
    read_state, stack_widths, tone, truncate_middle, wrapped_text,
};
use super::window::{AFTER_TOOLBAR, TITLEBAR_HEIGHT, ToolbarAction, WindowChrome, apply_color_scheme};
use crate::design::*;
use crate::model_view::{ModelSubscription, observe_model};
use crate::shell::menu::{Menu, MenuAnchor, MenuItem, show_menu};

gpui_kit::actions!(untype_main_window, [ToggleRecording, OpenPermissionSetup, ToggleCompactMode]);

const KEY_CONTEXTS: &str = "GpuiLibControls UntypeMainWindow";
const KEY_CONTEXT: &str = "UntypeMainWindow";

/// The `.keyboardShortcut`s of 3854, 3869, 3809 and 3894.
pub(super) fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-r", ToggleRecording, Some(KEY_CONTEXT)),
        KeyBinding::new("cmd-alt-p", OpenPermissionSetup, Some(KEY_CONTEXT)),
        KeyBinding::new("cmd-alt-m", ToggleCompactMode, Some(KEY_CONTEXT)),
    ]);
}

/// `.navigationSplitViewColumnWidth(min: 200, ideal: 220, max: 260)`.
const SIDEBAR_MIN: f32 = 200.0;
const SIDEBAR_IDEAL: f32 = 220.0;
const SIDEBAR_MAX: f32 = 260.0;
const DIVIDER: f32 = 1.0;

fn mono(size: f32, weight: Weight) -> SystemFont {
    SystemFont::new(size, weight, Design::Monospaced)
}

fn system(size: f32, weight: Weight) -> SystemFont {
    SystemFont::new(size, weight, Design::Default)
}

const HISTORY_TEXT: SystemFont = SystemFont::system(13.0);

struct Buttons {
    refresh: LabelledButton,
    permissions: LabelledButton,
    settings: LabelledButton,
    compact: LabelledButton,
    copy_events: LabelledButton,
    save_events: LabelledButton,
    copy_history: LabelledButton,
    save_history: LabelledButton,
    clear_history: LabelledButton,
}

/// What `.onChange(of:)` of the root view compares.
#[derive(Clone, PartialEq)]
struct Statuses {
    api_key: String,
    microphone: String,
    accessibility: String,
}

impl Statuses {
    fn of(settings: &UntypeUISettings) -> Self {
        Statuses {
            api_key: settings.api_key_status.clone(),
            microphone: settings.microphone_status.clone(),
            accessibility: settings.accessibility_status.clone(),
        }
    }
}

pub struct UntypeRootView {
    model: Arc<UntypeUIModel>,
    chrome: Option<WindowChrome>,
    mini: Entity<UntypeMiniView>,
    buttons: Buttons,
    focus: FocusHandle,
    /// 1: the sidebar is shown.
    sidebar: Transition,
    sidebar_width: f32,
    /// The divider is being dragged.
    dragging_divider: bool,
    record: Transition,
    history: ScrollPane,
    events: ScrollPane,
    texts: SelectableTexts,
    /// The open `DisclosureGroup`s of the history: turn and section.
    expanded: HashSet<(i64, usize)>,
    /// `showOnboarding`.
    onboarding: Option<PresentedSheet>,
    /// `.onAppear` ran, with the statuses seen last.
    statuses: Option<Statuses>,
    history_count: Option<i64>,
    events_count: Option<usize>,
    _model: ModelSubscription,
}

/// The colours of the detail pane and of what lies on it.
struct Look {
    palette: Palette,
    /// Foregrounds on a material.
    vibrant: Palette,
    /// What `.thinMaterial` adds to the window's background.
    panel: Rgba,
    /// What a turn's `.regularMaterial` adds to that.
    turn: Rgba,
}

impl Look {
    fn of(window: &Window) -> Self {
        let palette = Palette::of(window);
        // Captures (window background, panel, turn): light 241/240/239, 238/237/235, 236/235/235;
        // dark 50/48/47, 51/48/48, 50/47/47.
        let (panel, turn) = match palette.appearance {
            Appearance::Light => (srgb(0.1, 0.1, 0.0, 0.014), srgb(0.0, 0.0, 0.4, 0.008)),
            Appearance::Dark => (srgb(1.0, 0.2, 1.0, 0.005), srgb(0.0, 0.0, 0.0, 0.016)),
        };
        Look { palette, vibrant: palette.on_material(), panel, turn }
    }
}

/// One of the boxes in a turn (`conversationHistorySection`, 4343-4377).
struct Section {
    title: String,
    status: String,
    text: String,
    copy_kind: Option<UntypeUITranscriptSectionCopyKind>,
    accent: Rgba,
    background: Rgba,
}

fn sections(turn: &UntypeUIConversationHistoryTurn, look: &Look) -> Vec<Section> {
    let mut sections = Vec::new();
    if let Some(text) = &turn.user_text {
        sections.push(Section {
            title: "User said".to_string(),
            status: "recorded".to_string(),
            text: text.clone(),
            copy_kind: Some(UntypeUITranscriptSectionCopyKind::Raw),
            accent: look.vibrant.secondary,
            background: with_opacity(look.palette.primary, 0.04),
        });
    }
    for record in &turn.records {
        let issue = record.kind == UntypeUIConversationHistoryRecordKind::Issue;
        let color = if issue { UntypeDesignTokens::WARN_GOLD } else { UntypeDesignTokens::ACCENT_AMBER };
        sections.push(Section {
            title: record.label.clone(),
            status: record.status.clone(),
            text: record.text.clone(),
            copy_kind: (!issue).then_some(UntypeUITranscriptSectionCopyKind::Processed),
            accent: color,
            background: with_opacity(color, if issue { 0.12 } else { 0.08 }),
        });
    }
    sections
}

impl Section {
    /// `transcriptSectionCopyButton` is there only for a text that can be copied (4417-4421).
    fn has_copy_button(&self) -> bool {
        self.copy_kind.is_some_and(|kind| UntypeUITranscriptSectionCopyPayload::new(kind, self.text.clone()).is_some())
    }

    fn head_height(&self) -> f32 {
        if self.has_copy_button() { 22.0 } else { mono(10.5, Weight::Bold).line_height() }
    }

    /// The height of the box, `width` wide.
    fn height(&self, width: f32, expanded: bool, window: &Window) -> f32 {
        let text = || measure_text(&self.text, HISTORY_TEXT, width - 16.0, window).height(HISTORY_TEXT);
        16.0 + match (Rules::history_preview(&self.text).is_some(), expanded) {
            (false, _) => self.head_height() + 4.0 + text(),
            // The label of a `DisclosureGroup` has 4 points above and below.
            (true, false) => 8.0 + self.head_height(),
            (true, true) => 8.0 + self.head_height() + 4.0 + text(),
        }
    }
}

/// The main column of a turn is this much narrower than its card: paddings, gutter, spacing.
const TURN_CHROME: f32 = 10.0 + 56.0 + 12.0 + 10.0;

impl UntypeRootView {
    pub(super) fn new(model: Arc<UntypeUIModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = read_state(&model);
        let this = cx.entity().downgrade();
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel::<ToolbarAction>();
        let chrome = WindowChrome::install(window, state.settings.compact_window, move |action| {
            let _ = sender.send(action);
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Some(action) = receiver.recv().await {
                if this.update_in(cx, |this, window, cx| this.toolbar_pressed(action, window, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();

        let button = |small: bool, help: Option<&'static str>, action: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            let this = this.clone();
            let button = labelled_button(small, window, move |window, cx| {
                let _ = this.update(cx, |this, cx| action(this, window, cx));
            });
            button.set_tooltip(help);
            // What VoiceOver reads for a button without a title.
            if let Some(help) = help {
                button.set_name(help);
            }
            button
        };
        let buttons = Buttons {
            refresh: button(true, Some("Refresh credentials and permission status"), |this, _, _| this.model.refresh_credentials()),
            permissions: button(true, Some("Open permission setup"), |this, window, cx| this.present_permission_setup(window, cx)),
            settings: button(true, Some("Settings and prompts (⌘,)"), |this, _, _| this.model.show_settings_window(None)),
            compact: button(true, Some("Enter Compact Mode"), |this, _, _| this.set_compact(true)),
            copy_events: button(false, None, |this, _, _| this.model.copy_events_export()),
            save_events: button(false, None, |this, _, cx| this.run_unborrowed(cx, |model| model.save_events_export())),
            copy_history: button(false, None, |this, _, _| this.model.copy_transcript_export()),
            save_history: button(false, None, |this, _, cx| this.run_unborrowed(cx, |model| model.save_transcript_export())),
            clear_history: button(false, None, |this, _, _| this.model.clear_transcript_timeline()),
        };
        let subscription = {
            let model = model.clone();
            observe_model(cx, move |callback| model.observe(callback))
        };
        cx.observe_window_appearance(window, |_, _, cx| cx.notify()).detach();
        cx.observe_window_activation(window, |_, _, cx| cx.notify()).detach();
        cx.observe_window_visibility(window, |_, _, _, cx| cx.notify()).detach();
        let mini = {
            let model = model.clone();
            cx.new(|cx| UntypeMiniView::new(model, window, cx))
        };
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        UntypeRootView {
            chrome,
            mini,
            buttons,
            focus,
            sidebar: Transition::new(if state.settings.monitor_sidebar_expanded { 1.0 } else { 0.0 }, sites::MONITOR_SIDEBAR),
            sidebar_width: SIDEBAR_IDEAL,
            dragging_divider: false,
            record: Transition::new(if state.is_running { 1.0 } else { 0.0 }, sites::RECORD_BUTTON),
            history: ScrollPane::new("history-scroll", window, cx),
            events: ScrollPane::new("events-scroll", window, cx),
            texts: SelectableTexts::default(),
            expanded: HashSet::new(),
            onboarding: None,
            statuses: None,
            history_count: None,
            events_count: None,
            _model: subscription,
            model,
        }
    }

    /// Runs a model call that opens a modal panel, with no view borrowed: AppKit's modal loop
    /// calls back into GPUI.
    fn run_unborrowed(&self, cx: &mut Context<Self>, call: impl FnOnce(&UntypeUIModel) + 'static) {
        let model = self.model.clone();
        cx.spawn(async move |_, _| call(&model)).detach();
    }

    /// The welcome sheet, for the example that exercises it.
    #[doc(hidden)]
    pub fn onboarding_sheet(&self) -> Option<&PresentedSheet> {
        self.onboarding.as_ref()
    }

    /// Named controls, for the example that exercises them.
    #[doc(hidden)]
    pub fn probe_button(&self, name: &str) -> Option<&LabelledButton> {
        match name {
            "refresh" => Some(&self.buttons.refresh),
            "permissions" => Some(&self.buttons.permissions),
            "settings" => Some(&self.buttons.settings),
            "compact" => Some(&self.buttons.compact),
            "clear" => Some(&self.buttons.clear_history),
            _ => None,
        }
    }

    /// How far the shown list is scrolled, for the example.
    #[doc(hidden)]
    pub fn scroll_offset(&self) -> f32 {
        let events = Rules::shows_events(&read_state(&self.model).settings.selected_monitor_tab);
        -f32::from(if events { &self.events } else { &self.history }.handle.offset().y)
    }

    #[doc(hidden)]
    pub fn toggle_section(&mut self, turn: i64, section: usize, cx: &mut Context<Self>) {
        if !self.expanded.remove(&(turn, section)) {
            self.expanded.insert((turn, section));
        }
        cx.notify();
    }

    fn toolbar_pressed(&mut self, action: ToolbarAction, _window: &mut Window, _cx: &mut Context<Self>) {
        match action {
            ToolbarAction::ToggleSidebar => self.toggle_sidebar(),
            ToolbarAction::Settings => self.model.show_settings_window(None),
            ToolbarAction::ExitCompact => self.set_compact(false),
        }
    }

    fn toggle_sidebar(&self) {
        let expanded = self.model.read(|state| state.settings.monitor_sidebar_expanded);
        self.model.update_layout(UntypeUILayoutPatch { monitor_sidebar_expanded: Some(!expanded), ..Default::default() });
    }

    fn set_compact(&self, compact: bool) {
        self.model.update_layout(UntypeUILayoutPatch { compact_window: Some(compact), ..Default::default() });
    }

    /// The action of the record button (3851): also ⌘R.
    fn toggle_recording(&self) {
        if self.model.read(|state| state.is_running) { self.model.stop_primary_session() } else { self.model.start_manual_session() }
    }

    /// 3766-3780.
    fn evaluate_onboarding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let recently_skipped =
            OnboardingRules::recently_skipped(&NSUserDefaults::standardUserDefaults(), jiff::Timestamp::now());
        match Rules::evaluate_onboarding(&read_state(&self.model).settings, recently_skipped) {
            Some(true) => self.show_onboarding(window, cx),
            Some(false) => {
                if let Some(sheet) = self.onboarding.take() {
                    sheet.close(cx);
                }
            }
            None => {}
        }
    }

    /// `showOnboarding = true`.
    fn show_onboarding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.onboarding.as_ref().is_some_and(PresentedSheet::is_presented) {
            self.onboarding = Some(present_onboarding(window, self.model.clone(), cx));
        }
    }

    /// 3782-3785.
    fn present_permission_setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.model.refresh_credentials();
        self.show_onboarding(window, cx);
    }

    // MARK: Titlebar Controls

    /// The brand button of `toolbarBrandContent` (3815-3831).
    fn brand(&self, settings: &UntypeUISettings, x: f32, palette: &Palette, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let color = palette.on_material().primary;
        let tip = help("brand-help", Rules::sidebar_help(settings), window, cx).into_any_element();
        let button = PlainButton::new("brand", move |state, _, _| {
            let dim = state.dim();
            div()
                .relative()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(UntypeBrandMark::new().size(20.0).dim(dim))
                .child(swift_text("untype", system(13.0, Weight::Semibold), with_opacity(color, dim)))
                .into_any_element()
        })
        .on_click(cx.listener(|this, _, _, _| this.toggle_sidebar()));
        div().absolute().left(px(x)).top(px((TITLEBAR_HEIGHT - 20.0) / 2.0)).child(button).child(tip).into_any_element()
    }

    /// `titlebarControls` (3845-3904).
    fn titlebar_controls(&mut self, state: &UntypeUIState, right: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let palette = Palette::of(window);
        let settings = &state.settings;
        let now = Instant::now();
        self.record.set(if state.is_running { 1.0 } else { 0.0 }, now);
        if self.record.is_running(now) {
            window.request_animation_frame();
        }
        let title = primary_session_button_title(&self.model);
        let title_width = swift_text_width(title, &system(13.0, Weight::Semibold), 0.0, window);
        let record_width = 14.0 + 16.0 + 9.0 + title_width + 14.0;
        let symbol_font = SystemFont::system(11.0);
        // The menu's face is 6 points wider than its image.
        let icon = Rules::appearance_icon(&settings.appearance);
        let menu_width = 6.0 + symbol_bitmap(icon, symbol_font, WHITE, window.scale_factor(), cx).map_or(14.0, |icon| icon.frame.0);

        let labels = [
            (&self.buttons.refresh, "arrow.clockwise"),
            (&self.buttons.permissions, "lock.shield"),
            (&self.buttons.settings, "gearshape"),
            (&self.buttons.compact, "rectangle.compress.vertical"),
        ];
        let sizes = labels.each_ref().map(|(button, symbol)| {
            button.layout_size(&ButtonLabel::symbol(symbol), window)
        });
        let width = 10.0 + record_width + sizes.iter().map(|size| 10.0 + size.0).sum::<f32>() + 10.0 + menu_width + 10.0;
        let height = 7.0 + 30.0 + 7.0;
        let fill = match palette.appearance {
            Appearance::Light => srgb(0.1, 0.1, 0.0, 0.012),
            Appearance::Dark => srgb(0.0, 0.0, 0.0, 0.004),
        };
        let mut view = div().absolute().left(px(right - width)).top(px(8.0)).w(px(width)).h(px(height)).child(
            continuous_rounded_rectangle(UntypeDesignTokens::CORNER_CHIP)
                .fill(to_hsla(fill))
                .stroke_border(with_opacity(palette.primary, 0.08), 1.0),
        );
        view = view.child(at(
            10.0,
            7.0,
            UntypeRecordButton::new("record", state.is_running)
                .title_idle(title)
                .title_recording(title)
                .progress(Some(self.record.value(now)))
                .on_click(cx.listener(|this, _, _, _| this.toggle_recording())),
        ));
        let mut x = 10.0 + record_width + 10.0;
        for (index, (button, symbol)) in labels.iter().enumerate() {
            if index == 2 {
                view = view.child(at(x, (height - 14.0) / 2.0, self.appearance_menu(settings, icon, palette, menu_width, window, cx)));
                x += menu_width + 10.0;
            }
            let element = button.element(ButtonLabel::symbol(symbol), true, window, cx);
            view = view.child(at(x, half_nearest((height - sizes[index].1) / 2.0), element));
            x += sizes[index].0 + 10.0;
        }
        view.into_any_element()
    }

    /// The appearance `Menu` with its inline `Picker` (3871-3884).
    fn appearance_menu(&self, settings: &UntypeUISettings, icon: &'static str, palette: Palette, width: f32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let tip = help("appearance-help", Rules::appearance_help(&settings.appearance), window, cx).into_any_element();
        let face = std::rc::Rc::new(std::cell::Cell::new(gpui_kit::Bounds::default()));
        let placed = face.clone();
        let (model, current) = (self.model.clone(), settings.appearance.clone());
        div()
            .relative()
            .w(px(width))
            .h(px(14.0))
            .flex()
            .items_center()
            .justify_center()
            .child(canvas(move |bounds, _, _| placed.set(bounds), |_, _, _, _| ()).absolute().size_full())
            .child(sf_symbol(icon, SystemFont::system(11.0), palette.primary))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                let mut menu = Menu::new();
                for (title, symbol, value) in
                    [("System", "circle.lefthalf.filled", "system"), ("Light", "sun.max", "light"), ("Dark", "moon.fill", "dark")]
                {
                    let model = model.clone();
                    menu = menu.item(MenuItem::new(title).symbol(symbol).checked(current == value).on_select(move |_, _| {
                        model.update_layout(UntypeUILayoutPatch { appearance: Some(value.to_string()), ..Default::default() });
                    }));
                }
                show_menu(menu, MenuAnchor::PullDown { bounds: face.get() }, window, cx);
            })
            .child(tip)
    }

    /// `statusStrip` (3921-3969), 30 points tall.
    fn status_strip(&self, state: &UntypeUIState, width: f32, look: &Look) -> impl IntoElement {
        let settings = &state.settings;
        let provider = div()
            .relative()
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .gap(px(6.0))
            .px(px(10.0))
            .py(px(5.0))
            .child(
                continuous_rounded_rectangle(UntypeDesignTokens::CORNER_CHIP)
                    .fill(to_hsla(look.panel))
                    .stroke_border(with_opacity(look.palette.primary, 0.06), 1.0),
            )
            .child(swift_text(settings.provider.clone(), mono(11.0, Weight::Semibold), UntypeDesignTokens::ACCENT_AMBER))
            .child(swift_text("·", SystemFont::system(13.0), look.vibrant.secondary))
            .child(swift_text(settings.protocol_mode.clone(), mono(11.0, Weight::Regular), look.vibrant.secondary));
        div().id("status-strip").w(px(width)).h(px(30.0)).overflow_x_scroll().child(
            div()
                .flex()
                .flex_row()
                .flex_none()
                .items_center()
                .gap(px(8.0))
                .py(px(2.0))
                .child(provider)
                .child(UntypeStatusPill::new(
                    Rules::session_symbol(state.is_running),
                    "Session",
                    state.session_state.clone(),
                    UntypeStatusToneMap::session(state.is_running, state.hotkey_pressed),
                ).fill(look.panel))
                .child(UntypeStatusPill::new("waveform", "Audio", state.audio_status.clone(), UntypeStatusToneMap::audio(&state.audio_status)).fill(look.panel))
                .child(UntypeStatusPill::new(
                    Rules::output_symbol(settings),
                    "Output",
                    Rules::output_label(settings),
                    tone(Rules::output_tone(settings)),
                ).fill(look.panel))
                .child(UntypeStatusPill::new(
                    "lock.shield",
                    "Permissions",
                    Rules::permission_label(settings),
                    tone(Rules::permission_tone(settings)),
                ).fill(look.panel)),
        )
    }

    // MARK: Sidebar

    /// `sidebarPane` (4007-4032), `width` wide.
    fn sidebar_pane(&self, state: &UntypeUIState, width: f32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let settings = &state.settings;
        let palette = Palette::of(window);
        let vibrant = palette.on_material();
        let header = |title: &'static str| {
            swift_text(title, system(11.0, Weight::Semibold), palette.secondary).uppercase().tracking(0.8)
        };
        let accessibility_name = UntypeSettingsDeepLink::accessibility_pane_name();
        let (hotkey, hotkey_tone) = Rules::hotkey_line(settings);
        let lines = [
            ("Microphone", settings.microphone_status.as_str(), UntypeStatusToneMap::microphone(&settings.microphone_status)),
            (accessibility_name.as_str(), settings.accessibility_status.as_str(), UntypeStatusToneMap::accessibility(&settings.accessibility_status)),
            (settings.api_key_name.as_str(), settings.api_key_status.as_str(), UntypeStatusToneMap::credential(&settings.api_key_status)),
            ("Hotkey", hotkey, tone(hotkey_tone)),
        ];
        let card_width = width - 16.0;
        // Captures: 228/227/227 becomes 231/230/229 in light, 74/73/72 becomes 60/59/58 in dark.
        let card_fill = match palette.appearance {
            Appearance::Light => srgb(1.0, 1.0, 1.0, 0.1),
            Appearance::Dark => srgb(0.0, 0.0, 0.0, 0.19),
        };
        div()
            .relative()
            .w(px(width))
            .h_full()
            .child(at(12.0, TITLEBAR_HEIGHT + 14.0, header("Monitor")))
            .child(at(
                8.0,
                78.0,
                self.sidebar_row("History", "clock.arrow.circlepath", "history", state.is_running, settings, card_width, &palette, cx),
            ))
            .child(at(8.0, 118.0, self.sidebar_row("Events", "list.bullet.indent", "events", false, settings, card_width, &palette, cx)))
            .child(at(12.0, 166.0, header("Status")))
            .child(at(
                8.0,
                192.0,
                div()
                    .relative()
                    .w(px(card_width))
                    .p(px(10.0))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(continuous_rounded_rectangle(UntypeDesignTokens::CORNER_MEDIUM).fill(to_hsla(card_fill)))
                    .children(lines.map(|(key, value, tone)| status_line(key, value, tone, card_width - 20.0, &vibrant, window))),
            ))
    }

    /// `sidebarRow(…)` (4034-4064).
    #[allow(clippy::too_many_arguments)]
    fn sidebar_row(
        &self,
        title: &'static str,
        symbol: &'static str,
        tag: &'static str,
        live: bool,
        settings: &UntypeUISettings,
        width: f32,
        palette: &Palette,
        cx: &mut Context<Self>,
    ) -> PlainButton {
        let selected = settings.selected_monitor_tab == tag;
        // `Color.primary` and `Color.secondary` here, not the hierarchical styles.
        let (primary, secondary) = (palette.primary, palette.secondary);
        PlainButton::new(SharedString::from(format!("sidebar-{tag}")), move |state, _, _| {
            let dim = state.dim();
            let amber = with_opacity(UntypeDesignTokens::ACCENT_AMBER, dim);
            let red = with_opacity(UntypeDesignTokens::RECORDING_RED, dim);
            let title_font = system(13.0, if selected { Weight::Semibold } else { Weight::Medium });
            div()
                .relative()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .w(px(width))
                .px(px(10.0))
                .py(px(6.0))
                .when(selected, |this| this.child(continuous_rounded_rectangle(8.0).fill(to_hsla(with_opacity(amber, 0.14)))))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .w(px(18.0))
                        .h(px(16.0))
                        .child(sf_symbol(symbol, SystemFont::system(13.0), if selected { amber } else { with_opacity(secondary, dim) })),
                )
                .child(swift_text(title, title_font, with_opacity(if selected { primary } else { secondary }, dim)))
                .child(div().flex_1())
                .when(live, |this| {
                    this.child(
                        div()
                            .relative()
                            .flex_none()
                            .px(px(5.0))
                            .py(px(1.0))
                            .child(continuous_rounded_rectangle(4.0).fill(to_hsla(with_opacity(red, 0.18))))
                            .child(swift_text("LIVE", mono(9.0, Weight::Bold), red)),
                    )
                })
                .into_any_element()
        })
        .on_click(cx.listener(move |this, _, _, _| {
            this.model.update_layout(UntypeUILayoutPatch { selected_monitor_tab: Some(tag.to_string()), ..Default::default() });
        }))
    }

    // MARK: Content

    /// The row over a list: title, line under it, buttons at the trailing edge. 34 points tall.
    fn list_head(
        title: &'static str,
        line: String,
        buttons: [Option<(&LabelledButton, ButtonLabel, bool)>; 3],
        width: f32,
        look: &Look,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        let mut head = div().relative().w(px(width)).h(px(34.0)).child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(swift_text(title, system(15.0, Weight::Semibold), look.palette.primary))
                .child(swift_text(line, SwiftTextStyle::Caption.font(), look.palette.secondary)),
        );
        let mut right = width;
        for (button, label, enabled) in buttons.into_iter().rev().flatten() {
            let size = button.layout_size(&label, window);
            right -= size.0;
            head = head.child(at(right, (34.0 - size.1) / 2.0, button.element(label, enabled, window, cx)));
            right -= 8.0;
        }
        head
    }

    /// The panel of a list, with its hairline over the scrolled content.
    fn list_panel(width: f32, height: f32, look: &Look, scroll: Div) -> Div {
        let radius = UntypeDesignTokens::CORNER_MEDIUM;
        div()
            .relative()
            .w(px(width))
            .h(px(height))
            .child(continuous_rounded_rectangle(radius).fill(to_hsla(look.panel)))
            .child(scroll)
            .child(continuous_rounded_rectangle(radius).stroke_border(with_opacity(look.palette.primary, 0.06), 1.0))
    }

    /// `eventsPane` (4097-4166).
    fn events_pane(&mut self, state: &UntypeUIState, width: f32, height: f32, look: &Look, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let filter = &state.settings.selected_events_filter;
        let filtered = Rules::filtered_events(&state.events, filter);
        let can_export = can_export_events(state);
        let head = Self::list_head(
            "Events",
            Rules::events_line(filtered.len(), state.events.len()),
            [
                None,
                Some((&self.buttons.copy_events, ButtonLabel::label("Copy", "doc.on.doc"), can_export)),
                Some((&self.buttons.save_events, ButtonLabel::label("Save", "square.and.arrow.down"), can_export)),
            ],
            width,
            look,
            window,
            cx,
        );
        let mut chips = div().flex().flex_row().gap(px(6.0));
        for (label, value) in Rules::EVENTS_FILTER_CHOICES {
            chips = chips.child(self.events_filter_chip(label, value, filter == value, look, cx));
        }

        let panel_height = height - 34.0 - 10.0 - 22.0 - 10.0;
        let row_font = mono(11.5, Weight::Regular);
        let rows_height = |inner: f32| -> f32 {
            if filtered.is_empty() {
                return 120.0;
            }
            let rows: f32 = filtered.iter().map(|line| measure_text(line, row_font, inner, window).height(row_font)).sum();
            rows + 4.0 * (filtered.len() - 1) as f32
        };
        let full = rows_height(width - 20.0) + 20.0;
        let content_width = ScrollPane::content_width(width, panel_height, full);
        let content_height = if content_width < width { rows_height(content_width - 20.0) + 20.0 } else { full };

        // `.onChange(of: filtered.count)`: to the last row.
        let count = filtered.len();
        if self.events_count.replace(count).is_some_and(|before| before != count) && count > 0 {
            self.events.scroll_to(content_height - 10.0, panel_height);
        }
        let mut rows = div().relative();
        if filtered.is_empty() {
            rows = rows.child(empty_text(Rules::events_empty_text(state.events.len(), filter), content_width, 10.0, 120.0, look, window));
        } else {
            let (from, to) = self.events.visible(panel_height);
            let mut y = 10.0;
            for (index, line) in filtered.iter().enumerate() {
                let measured = measure_text(line, row_font, content_width - 20.0, window);
                let row_height = measured.height(row_font);
                if y + row_height >= from - panel_height && y <= to + panel_height {
                    let color = Rules::event_line_tone(line).map_or(look.palette.primary, |line_tone| tone(line_tone).color(&look.palette));
                    rows = rows.child(at(
                        10.0,
                        y,
                        self.texts.element(
                            format!("event-{index}"),
                            line,
                            &measured,
                            row_font,
                            false,
                            color,
                            look.panel,
                            Some(&self.events.wheel),
                            window,
                            cx,
                        ),
                    ));
                }
                y += row_height + 4.0;
            }
        }
        let scroll = self.events.element((width, panel_height), content_height, rows, window, cx);
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(head)
            .child(chips)
            .child(Self::list_panel(width, panel_height, look, scroll))
    }

    /// `eventsFilterChip(label:value:)` (4177-4198).
    fn events_filter_chip(&self, label: &'static str, value: &'static str, is_on: bool, look: &Look, cx: &mut Context<Self>) -> PlainButton {
        let palette = look.palette;
        PlainButton::new(SharedString::from(format!("filter-{value}")), move |state, _, _| {
            let dim = state.dim();
            let amber = with_opacity(UntypeDesignTokens::ACCENT_AMBER, dim);
            let primary = with_opacity(palette.primary, dim);
            let (fill, stroke) = if is_on {
                (with_opacity(amber, 0.18), with_opacity(amber, 0.45))
            } else {
                (with_opacity(primary, 0.05), with_opacity(primary, 0.10))
            };
            div()
                .relative()
                .px(px(10.0))
                .py(px(4.0))
                .child(continuous_rounded_rectangle(UntypeDesignTokens::CORNER_CHIP).fill(to_hsla(fill)).stroke_border(stroke, 1.0))
                .child(swift_text(label, system(11.0, Weight::Semibold), if is_on { primary } else { with_opacity(palette.secondary, dim) }))
                .into_any_element()
        })
        .accessibility_label(format!("Filter events by {label}"))
        .on_click(cx.listener(move |this, _, _, _| {
            this.model.update_layout(UntypeUILayoutPatch { selected_events_filter: Some(value.to_string()), ..Default::default() });
        }))
    }

    /// `historyPane` (4227-4288).
    fn history_pane(&mut self, state: &UntypeUIState, width: f32, height: f32, look: &Look, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let history = state.timeline.conversation_history();
        let can_export = can_export_transcript(state);
        let head = Self::list_head(
            "History",
            Rules::history_line(history.len()),
            [
                Some((&self.buttons.copy_history, ButtonLabel::label("Copy", "doc.on.doc"), can_export)),
                Some((&self.buttons.save_history, ButtonLabel::label("Save", "square.and.arrow.down"), can_export)),
                Some((&self.buttons.clear_history, ButtonLabel::label("Clear", "trash"), state.timeline.visible_item_count() != 0)),
            ],
            width,
            look,
            window,
            cx,
        );

        let panel_height = height - 34.0 - 10.0;
        let turns: Vec<Vec<Section>> = history.iter().map(|turn| sections(turn, look)).collect();
        let turn_height = |index: usize, card_width: f32| -> f32 {
            let boxes: f32 = turns[index]
                .iter()
                .enumerate()
                .map(|(at, section)| {
                    6.0 + section.height(card_width - TURN_CHROME, self.expanded.contains(&(history[index].id, at)), window)
                })
                .sum();
            let gutter = mono(10.5, Weight::Medium).line_height() + 3.0 + mono(9.0, Weight::Semibold).line_height();
            20.0 + gutter.max(system(11.0, Weight::Semibold).line_height() + boxes)
        };
        let all_heights = |content_width: f32| -> Vec<f32> { (0..turns.len()).map(|index| turn_height(index, content_width - 24.0)).collect() };
        let total = |heights: &[f32]| -> f32 {
            if heights.is_empty() { 140.0 + 24.0 } else { heights.iter().sum::<f32>() + 14.0 * (heights.len() - 1) as f32 + 24.0 }
        };
        let mut heights = all_heights(width);
        let content_width = ScrollPane::content_width(width, panel_height, total(&heights));
        if content_width < width {
            heights = all_heights(content_width);
        }
        let content_height = total(&heights);

        // `.onChange(of: conversationHistoryItemCount)`: to the last turn.
        let count = state.timeline.conversation_history_item_count();
        if self.history_count.replace(count).is_some_and(|before| before != count) && !history.is_empty() {
            self.history.scroll_to(content_height - 12.0, panel_height);
        }
        let mut rows = div().relative();
        if history.is_empty() {
            rows = rows.child(empty_text("No conversations recorded in this session.".to_string(), content_width, 12.0, 140.0, look, window));
        } else {
            let (from, to) = self.history.visible(panel_height);
            let mut y = 12.0;
            for ((turn, sections), height) in history.iter().zip(&turns).zip(&heights) {
                if y + height >= from - panel_height && y <= to + panel_height {
                    rows = rows.child(at(12.0, y, self.turn_view(turn, sections, content_width - 24.0, *height, look, window, cx)));
                }
                y += height + 14.0;
            }
        }
        let scroll = self.history.element((width, panel_height), content_height, rows, window, cx);
        div().flex().flex_col().gap(px(10.0)).child(head).child(Self::list_panel(width, panel_height, look, scroll))
    }

    /// `conversationHistoryTurnView(_:)` (4290-4341).
    #[allow(clippy::too_many_arguments)]
    fn turn_view(
        &mut self,
        turn: &UntypeUIConversationHistoryTurn,
        sections: &[Section],
        width: f32,
        height: f32,
        look: &Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let radius = UntypeDesignTokens::CORNER_MEDIUM;
        let status_color = Rules::history_status_tone(&turn.status).map_or(look.vibrant.secondary, |status| tone(status).color(&look.palette));
        // Left gutter: time + status
        let gutter = div()
            .absolute()
            .left(px(10.0))
            .top(px(10.0))
            .w(px(56.0))
            .flex()
            .flex_col()
            .items_end()
            .gap(px(3.0))
            .child(swift_text(turn.time.clone(), mono(10.5, Weight::Medium), look.vibrant.secondary))
            .child(swift_text(turn.status.clone(), mono(9.0, Weight::Semibold), status_color).uppercase());
        // Main column
        let column = width - TURN_CHROME;
        let title_font = system(11.0, Weight::Semibold);
        let mut card = div()
            .relative()
            .w(px(width))
            .h(px(height))
            .child(continuous_rounded_rectangle(radius).fill(to_hsla(look.turn)).stroke_border(with_opacity(look.palette.primary, 0.05), 1.0))
            .child(gutter)
            .child(at(78.0, 10.0, swift_text(turn.title.clone(), title_font, look.vibrant.secondary).uppercase().tracking(0.5)));
        let mut y = 10.0 + title_font.line_height();
        for (index, section) in sections.iter().enumerate() {
            y += 6.0;
            let expanded = self.expanded.contains(&(turn.id, index));
            let height = section.height(column, expanded, window);
            card = card.child(at(78.0, y, self.section_view((turn.id, index), section, column, height, expanded, look, window, cx)));
            y += height;
        }
        card
    }

    /// `conversationHistorySection(…)` (4343-4377).
    #[allow(clippy::too_many_arguments)]
    fn section_view(
        &mut self,
        id: (i64, usize),
        section: &Section,
        width: f32,
        height: f32,
        expanded: bool,
        look: &Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let preview = Rules::history_preview(&section.text);
        let is_long = preview.is_some();
        // The label of a `DisclosureGroup` starts after the triangle and ends 4 points early.
        let (indent, label_end) = if is_long { (TRIANGLE_WIDTH, 4.0) } else { (0.0, 0.0) };
        let mut view = div()
            .relative()
            .w(px(width))
            .h(px(height))
            .child(continuous_rounded_rectangle(UntypeDesignTokens::CORNER_SMALL).fill(to_hsla(section.background)));
        let mut y = 8.0;
        if is_long {
            y += 4.0;
            let this = cx.entity().downgrade();
            view = view.child(at(
                8.0,
                y + (section.head_height() - 24.0) / 2.0,
                disclosure_triangle(
                    SharedString::from(format!("section-{}-{}", id.0, id.1)),
                    expanded,
                    triangle_color(&look.vibrant),
                    move |_, cx| {
                        let _ = this.update(cx, |this, cx| this.toggle_section(id.0, id.1, cx));
                    },
                ),
            ));
        }
        view = view.child(at(8.0 + indent, y, self.row_head(id, section, preview, width - 16.0 - indent - label_end, look, window, cx)));
        y += section.head_height() + if is_long { 4.0 } else { 0.0 };
        if !is_long || expanded {
            y += 4.0;
            let measured = measure_text(&section.text, HISTORY_TEXT, width - 16.0, window);
            view = view.child(at(
                8.0,
                y,
                self.texts.element(
                    format!("history-{}-{}", id.0, id.1),
                    &section.text,
                    &measured,
                    HISTORY_TEXT,
                    false,
                    look.palette.primary,
                    layered(&[look.panel, look.turn, section.background]),
                    Some(&self.history.wheel),
                    window,
                    cx,
                ),
            ));
        }
        view
    }

    /// `historyRowHeader(…)` (4379-4408).
    #[allow(clippy::too_many_arguments)]
    fn row_head(
        &self,
        id: (i64, usize),
        section: &Section,
        preview: Option<&str>,
        width: f32,
        look: &Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let height = section.head_height();
        let title_font = mono(10.5, Weight::Bold);
        let status_font = mono(9.5, Weight::Medium);
        let title = section.title.to_uppercase();
        let title_width = swift_text_width(&title, &title_font, 0.5, window);
        let status_width = swift_text_width(&section.status, &status_font, 0.0, window);
        let center = |of: f32| (height - of) / 2.0;
        let mut right = width - status_width;
        let mut head = div()
            .relative()
            .w(px(width))
            .h(px(height))
            .child(at(0.0, center(title_font.line_height()), swift_text(title, title_font, section.accent).tracking(0.5)))
            .child(at(right, center(status_font.line_height()), swift_text(section.status.clone(), status_font, look.vibrant.secondary)));
        if let Some(kind) = section.copy_kind.filter(|_| section.has_copy_button()) {
            right -= 8.0 + 22.0;
            head = head.child(at(right, 0.0, self.copy_button(id, section.text.clone(), kind, look, window, cx)));
        }
        if let Some(preview) = preview {
            // Title, preview, spacer (8 at least) and what follows, 8 apart.
            let room = right - 8.0 - 8.0 - 8.0 - title_width - 8.0;
            let font = SystemFont::system(11.0);
            let line = format!("· {}", preview.replace('\n', " "));
            head = head.child(at(
                title_width + 8.0,
                center(font.line_height()),
                div().w(px(room.max(0.0))).child(swift_text(line, font, look.vibrant.secondary)),
            ));
        }
        head
    }

    /// `transcriptSectionCopyButton(text:kind:)` (4417-4435).
    ///
    /// PORT-NOTE: a borderless button; its pressed look is the plain button's.
    fn copy_button(
        &self,
        id: (i64, usize),
        text: String,
        kind: UntypeUITranscriptSectionCopyKind,
        look: &Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let name = format!("copy-{}-{}", id.0, id.1);
        let color = look.vibrant.secondary;
        let tip = help(SharedString::from(format!("{name}-help")), format!("Copy {}", kind.display_name()), window, cx).into_any_element();
        let model = self.model.clone();
        div()
            .relative()
            .child(
                PlainButton::new(SharedString::from(name), move |state, _, _| {
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(22.0))
                        .h(px(22.0))
                        .child(sf_symbol("doc.on.doc", system(11.5, Weight::Semibold), with_opacity(color, state.dim())))
                        .into_any_element()
                })
                .accessibility_label(format!("Copy {}", kind.display_name()))
                .on_click(move |_, _, _| model.copy_transcript_section(&text, kind)),
            )
            .child(tip)
    }

    /// The divider of the split view: a hairline that can be dragged. Past the smallest width the
    /// sidebar folds away, as an `NSSplitView` column does.
    fn divider(&self, x: f32, palette: &Palette, cx: &mut Context<Self>) -> Div {
        let (first, second) = match palette.appearance {
            // Captures: 216 and 205 on 228 and 241.
            Appearance::Light => (srgb(0.0, 0.0, 0.0, 0.1), srgb(0.0, 0.0, 0.0, 0.15)),
            Appearance::Dark => (BLACK, BLACK),
        };
        let this = cx.entity().downgrade();
        let dragging = self.dragging_divider;
        div()
            .absolute()
            .left(px(x - 2.0))
            .top_0()
            .w(px(5.0))
            .h_full()
            .cursor(CursorStyle::ResizeLeftRight)
            .child(div().absolute().left(px(2.0)).top_0().w(px(0.5)).h_full().bg(to_hsla(first)))
            .child(div().absolute().left(px(2.5)).top_0().w(px(0.5)).h_full().bg(to_hsla(second)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.dragging_divider = true;
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .when(dragging, |divider| {
                divider.child(
                    canvas(
                        |_, _, _| (),
                        move |_, _, window, _| {
                            let moved = this.clone();
                            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                                if phase == DispatchPhase::Capture {
                                    let x = f32::from(event.position.x);
                                    let _ = moved.update(cx, |this, cx| this.divider_moved(x, cx));
                                }
                            });
                            let released = this.clone();
                            window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                                if phase == DispatchPhase::Capture {
                                    let _ = released.update(cx, |this, cx| {
                                        this.dragging_divider = false;
                                        cx.notify();
                                    });
                                }
                            });
                        },
                    )
                    .size_full(),
                )
            })
    }

    fn divider_moved(&mut self, x: f32, cx: &mut Context<Self>) {
        let expanded = self.model.read(|state| state.settings.monitor_sidebar_expanded);
        let wanted = x >= SIDEBAR_MIN / 2.0;
        self.sidebar_width = x.clamp(SIDEBAR_MIN, SIDEBAR_MAX);
        if wanted != expanded {
            // `monitorSidebarVisibility` saves only a change (3836-3841).
            self.model.update_layout(UntypeUILayoutPatch { monitor_sidebar_expanded: Some(wanted), ..Default::default() });
        }
        cx.notify();
    }

    /// What SwiftUI does outside `body`: `.preferredColorScheme`, `.onAppear`, `.onChange`, and
    /// the window's toolbar and sidebar.
    fn follow_state(&mut self, state: &UntypeUIState, window: &mut Window, cx: &mut Context<Self>) {
        let settings = &state.settings;
        if let Some(chrome) = &self.chrome {
            apply_color_scheme(chrome.window(), &settings.appearance);
            chrome.set_compact(settings.compact_window);
            chrome.set_sidebar_expanded(settings.monitor_sidebar_expanded);
        }
        let statuses = Statuses::of(settings);
        let compact_with_sheet = settings.compact_window && self.onboarding.as_ref().is_some_and(PresentedSheet::is_presented);
        // AppKit does not show a sheet on a window that is not on the screen; SwiftUI presents it when
        // the window appears. The window is drawn again then (`observe_window_visibility`).
        let on_screen = self.chrome.as_ref().is_none_or(|chrome| chrome.window().isVisible());
        if on_screen && (self.statuses.as_ref() != Some(&statuses) || compact_with_sheet) {
            // PORT-NOTE: Swift closes the sheet in compact mode at the next status change; a sheet
            // cannot be left without the view that presented it, so SwiftUI takes it away with the
            // layout. Here that is this call.
            self.statuses = Some(statuses);
            cx.defer_in(window, |this, window, cx| this.evaluate_onboarding(window, cx));
        }
    }
}

/// `statusLine(_:value:tone:)` (4066-4079).
fn status_line(key: &str, value: &str, line_tone: UntypeStatusTone, width: f32, vibrant: &Palette, window: &Window) -> Div {
    let key_font = SystemFont::system(11.0);
    let value_font = mono(10.5, Weight::Regular);
    // Dot, key, spacer (6 at least), value, 6 apart.
    let widths = stack_widths(
        width - 6.0 - 18.0 - 6.0,
        &[(0.0, swift_text_width(key, &key_font, 0.0, window)), (0.0, swift_text_width(value, &value_font, 0.0, window))],
    );
    let key_text = measure_text(key, key_font, widths[0], window);
    let value = truncate_middle(value, &value_font, widths[1], window);
    let value_width = swift_text_width(&value, &value_font, 0.0, window);
    let height = key_text.height(key_font);
    let value_color = if line_tone == UntypeStatusTone::Warn { UntypeDesignTokens::WARN_GOLD } else { vibrant.primary };
    div()
        .relative()
        .w(px(width))
        .h(px(height))
        .child(at(0.0, (height - 6.0) / 2.0, UntypeStatusDot::new(line_tone).size(6.0)))
        .child(at(12.0, 0.0, wrapped_text(&key_text, key_font, vibrant.secondary)))
        .child(at(width - value_width, (height - value_font.line_height()) / 2.0, swift_text(value, value_font, value_color)))
}

/// The `.callout` text in the middle of an empty list, `height` tall.
fn empty_text(text: String, width: f32, padding: f32, height: f32, look: &Look, window: &Window) -> AnyElement {
    let font = SwiftTextStyle::Callout.font();
    let own = swift_text_width(&text, &font, 0.0, window);
    at((width - own) / 2.0, padding + (height - font.line_height()) / 2.0, swift_text(text, font, look.vibrant.secondary))
}

impl Render for UntypeRootView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = read_state(&self.model);
        self.follow_state(&state, window, cx);
        let settings = &state.settings;
        let size = window.viewport_size();
        let (width, height) = (f32::from(size.width), f32::from(size.height));

        let root = with_focus_traversal(div())
            .key_context(KEY_CONTEXTS)
            .track_focus(&self.focus)
            .size_full()
            .on_action(cx.listener(|this, _: &ToggleRecording, _, _| {
                // The compact layout has no ⌘R.
                if !this.model.read(|state| state.settings.compact_window) {
                    this.toggle_recording();
                }
            }))
            .on_action(cx.listener(|this, _: &OpenPermissionSetup, window, cx| {
                if !this.model.read(|state| state.settings.compact_window) {
                    this.present_permission_setup(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleCompactMode, _, _| {
                let compact = this.model.read(|state| state.settings.compact_window);
                this.set_compact(!compact);
            }));

        if settings.compact_window {
            if let Some(chrome) = &self.chrome {
                chrome.set_sidebar_width(0.0);
            }
            self.texts.sweep();
            return root.child(swiftui_pixel_rounding().child(self.mini.clone()));
        }

        // The sidebar slides in and out.
        let now = Instant::now();
        self.sidebar.set(if settings.monitor_sidebar_expanded { 1.0 } else { 0.0 }, now);
        if self.sidebar.is_running(now) {
            window.request_animation_frame();
        }
        let shown = self.sidebar.value(now);
        let side = (self.sidebar_width * shown * 2.0).round() / 2.0;
        if let Some(chrome) = &self.chrome {
            chrome.set_sidebar_width(side);
        }
        let detail = if side > 0.0 { side + DIVIDER } else { 0.0 };
        let look = Look::of(window);

        // `contentPane` (4083-4095).
        let inner = width - detail - 36.0;
        let pane_top = TITLEBAR_HEIGHT + 14.0;
        let pane_height = height - pane_top - 14.0 - 30.0 - 12.0;
        let list = if Rules::shows_events(&settings.selected_monitor_tab) {
            self.events_pane(&state, inner, pane_height, &look, window, cx)
        } else {
            self.history_pane(&state, inner, pane_height, &look, window, cx)
        };
        self.texts.sweep();
        let content = div()
            .absolute()
            .left(px(detail + 18.0))
            .top(px(pane_top))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(self.status_strip(&state, inner, &look))
            .child(list);

        let sidebar = (side > 0.0).then(|| {
            // The pane keeps its width and slides under the window's edge.
            div().absolute().left_0().top_0().w(px(side)).h_full().overflow_hidden().child(
                div()
                    .absolute()
                    .left(px(side - self.sidebar_width))
                    .top_0()
                    .h_full()
                    .child(self.sidebar_pane(&state, self.sidebar_width, window, cx)),
            )
        });
        let divider = (side > 0.0).then(|| self.divider(side, &look.palette, cx));
        // The toolbar item stands at the start of the detail pane, or after the sidebar button.
        let brand = self.brand(settings, (detail + 12.0).max(AFTER_TOOLBAR), &look.palette, window, cx);
        let controls = self.titlebar_controls(&state, width - 18.0, window, cx);
        root.child(
            swiftui_pixel_rounding().child(
                div()
                    .relative()
                    .size_full()
                    .child(content)
                    .children(sidebar)
                    .children(divider)
                    .child(brand)
                    .child(controls),
            ),
        )
    }
}
