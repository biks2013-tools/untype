//! Port of `UntypeSettingsView` (UntypeSettingsWindow.swift 228-374): the sidebar, the header and
//! the pane.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use dispatch2::MainThreadBound;
use gpui_kit::{
    App, AppContext, Context, Div, Entity, FocusHandle, InteractiveElement, IntoElement, KeyBinding, KeyDownEvent,
    ParentElement, Render, ScrollHandle, StatefulInteractiveElement, Styled, Task, Window, div, point, px,
};
use objc2::MainThreadMarker;
use objc2_app_kit::NSAppearanceCustomization as _;
use objc2_core_foundation::CGFloat;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use untype_mac::main_queue::MainHop;
use untype_mac::pane_scroll_memory::{
    PaneScrollView, UntypePaneScrollCoordinator, UntypePaneScrollStore, UntypeSettingsPane, UntypeSettingsView as Rules,
};
use untype_mac::untype_menu_bar_controller::{ColorScheme, preferred_color_scheme};
use untype_mac::untype_ui_model::UntypeUIModel;

use super::context::{PaneContext, Request, SettingsHost, Snapshot};
use super::controls::{AfterEvent, ControlStore, Wheel};
use super::layout::{FormCanvas, form_document};
use super::panes::pane_content;
use super::prompts::UntypePromptSettingsView;
use super::sheets::SettingsSheets;
use super::sidebar;
use crate::design::{
    Appearance, GroupedFormColors, LEGACY_SCROLLER_WIDTH, Palette, SwiftTextStyle, SystemFont, Weight, help, scroll_bar, swift_label, swift_text,
    swiftui_pixel_rounding, to_hsla, uses_legacy_scrollers, with_focus_traversal,
};
use crate::model_view::{ModelSubscription, observe_model, observe_model_with};
use crate::shell::ns_window;
use crate::shell::panels::{OpenPanelOptions, open_panel};

gpui_kit::actions!(untype_settings, [SavePrompt]);

/// The key context of the Settings window.
const KEY_CONTEXT: &str = "UntypeSettings";

/// Binds ⌘S to the Save button of the Prompts pane. Call once at start, before the window opens.
pub fn bind_settings_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("cmd-s", SavePrompt, Some(KEY_CONTEXT))]);
}

pub(super) const SIDEBAR_WIDTH: f32 = 215.0;
const HEADER_HEIGHT: f32 = 52.0;
/// The divider beside the sidebar, and the one under the header.
const DIVIDER: f32 = 1.0;

/// Changes the state a scene shows, after it was read from the model.
pub type SnapshotOverride = Rc<dyn Fn(&mut Snapshot)>;

/// Reports to the view from anywhere on the main thread, also from inside AppKit's events.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Wake {
    /// The wheel over a selectable text.
    Wheel(f32),
    /// Draw again.
    Redraw,
}

/// The form's scroll view, for `UntypePaneScrollCoordinator`.
struct FormScrollView {
    scroll: MainThreadBound<ScrollHandle>,
    wake: UnboundedSender<Wake>,
}

impl FormScrollView {
    fn on_main<T>(&self, read: impl FnOnce(&ScrollHandle) -> T) -> T {
        read(self.scroll.get(MainThreadMarker::new().expect("the Settings window is used on the main thread")))
    }
}

impl PaneScrollView for FormScrollView {
    fn offset(&self) -> CGFloat {
        self.on_main(|scroll| -f32::from(scroll.offset().y) as CGFloat)
    }

    fn document_height(&self) -> CGFloat {
        self.on_main(|scroll| f32::from(scroll.max_offset().y + scroll.bounds().size.height) as CGFloat)
    }

    fn viewport_height(&self) -> CGFloat {
        self.on_main(|scroll| f32::from(scroll.bounds().size.height) as CGFloat)
    }

    fn scroll_to(&self, offset: CGFloat) {
        self.on_main(|scroll| scroll.set_offset(point(px(0.0), px(-offset as f32))));
        let _ = self.wake.send(Wake::Redraw);
    }
}

pub struct UntypeSettingsView {
    model: Arc<UntypeUIModel>,
    context: PaneContext,
    host: Rc<dyn SettingsHost>,
    sheets: SettingsSheets,
    screen_recording_granted: bool,
    /// The pane drawn last (`onChange(of: pane)`).
    shown_pane: Option<UntypeSettingsPane>,
    /// What `.task(id:)` of the Language Models pane ran for last.
    deployment_note_for: Option<String>,
    /// `onChange(of: model.choice)` of the assistant's picker.
    assistant_choice: Option<untype_mac::meeting_assistant::MeetingAssistantChoice>,
    controls: Rc<RefCell<ControlStore>>,
    after: AfterEvent,
    scroll: ScrollHandle,
    scroll_view: Arc<FormScrollView>,
    coordinator: Arc<UntypePaneScrollCoordinator>,
    prompts: Entity<UntypePromptSettingsView>,
    sidebar_focus: FocusHandle,
    /// Has the keyboard when nothing else has, so that Tab and ⌘S reach the window.
    root_focus: FocusHandle,
    focused_field: Option<String>,
    snapshot_override: Option<SnapshotOverride>,
    _subscriptions: Vec<ModelSubscription>,
    _window_subscriptions: Vec<gpui_kit::Subscription>,
    _wake: Task<()>,
}

impl UntypeSettingsView {
    pub fn new(
        model: Arc<UntypeUIModel>,
        scroll_memory: Arc<UntypePaneScrollStore>,
        host: Rc<dyn SettingsHost>,
        sheets: SettingsSheets,
        hop: MainHop,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (wake, mut woken) = unbounded_channel::<Wake>();
        let task = cx.spawn(async move |view, cx| {
            while let Some(event) = woken.recv().await {
                let updated = view.update(cx, |view: &mut Self, cx| {
                    if let Wake::Wheel(delta) = event {
                        view.scroll_by(-delta);
                    }
                    cx.notify();
                });
                if updated.is_err() {
                    return;
                }
            }
        });
        let this = cx.weak_entity();
        let after: AfterEvent = Rc::new(move |window, cx| {
            let _ = this.update(cx, |view, cx| view.after_event(window, cx));
        });
        let wheel_wake = wake.clone();
        let wheel: Wheel = Rc::new(move |delta| {
            let _ = wheel_wake.send(Wake::Wheel(delta));
        });
        let scroll = ScrollHandle::new();
        let mtm = MainThreadMarker::new().expect("a GPUI window is used on the main thread");
        let scroll_view = Arc::new(FormScrollView { scroll: MainThreadBound::new(scroll.clone(), mtm), wake });

        let subscriptions = vec![
            observe_model(cx, |callback| model.observe(callback)),
            observe_model(cx, |callback| model.updater.observe(callback)),
            observe_model_with(cx, |callback| model.assistant.observe(callback), |view: &mut Self, cx| {
                view.assistant_changed();
                cx.notify();
            }),
        ];
        let window_subscriptions = vec![
            cx.observe_window_appearance(window, |_, _, cx| cx.notify()),
            // PORT-NOTE: `NSApplication.didBecomeActiveNotification` (271-273); the window follows
            // the app's activation when it is its key window, and it asks again when a pane opens.
            cx.observe_window_activation(window, |view, window, cx| {
                if window.is_window_active() {
                    view.refresh_screen_recording_grant(cx);
                }
                cx.notify();
            }),
        ];
        let prompts = cx.new(|cx| UntypePromptSettingsView::new(model.clone(), host.clone(), window, cx));
        let mut view = UntypeSettingsView {
            context: PaneContext::new(model.clone()),
            assistant_choice: model.assistant.state().choice,
            model,
            host,
            sheets,
            screen_recording_granted: false,
            shown_pane: None,
            deployment_note_for: None,
            controls: Rc::new(RefCell::new(ControlStore::new(after.clone(), wheel))),
            after,
            scroll,
            scroll_view,
            coordinator: UntypePaneScrollCoordinator::new(scroll_memory, hop),
            prompts,
            sidebar_focus: cx.focus_handle().tab_stop(true),
            root_focus: cx.focus_handle(),
            focused_field: None,
            snapshot_override: None,
            _subscriptions: subscriptions,
            _window_subscriptions: window_subscriptions,
            _wake: task,
        };
        view.refresh_screen_recording_grant(cx);
        view
    }

    /// Shows a state the model is not in (the reference scenes).
    pub fn set_snapshot_override(&mut self, change: Option<SnapshotOverride>) {
        self.snapshot_override = change;
    }

    /// The form's scroll view, for the rule at closing.
    pub fn pane_scroll_view(&self) -> Arc<dyn PaneScrollView> {
        self.scroll_view.clone()
    }

    pub fn prompts(&self) -> &Entity<UntypePromptSettingsView> {
        &self.prompts
    }

    /// The panes' own state (`@State`).
    pub fn context(&self) -> &PaneContext {
        &self.context
    }

    /// The keyboard of the sidebar's list.
    pub fn focus_sidebar(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.sidebar_focus, cx);
    }

    /// Operates a control of the shown pane inside the process: for the behaviour script.
    pub fn operate(&self, operation: Operation, window: &mut Window, cx: &mut App) -> bool {
        let controls = self.controls.borrow();
        match operation {
            Operation::Click(key) => controls.click(key, cx),
            Operation::Choose(key, index) => controls.choose(key, index, cx),
            Operation::Step(key, delta) => controls.step(key, delta, cx),
            Operation::Focus(key) => controls.focus(key, window, cx),
            Operation::Return(key) => controls.press_return(key, window, cx),
            Operation::Type { key, text, select_all } => controls.type_text(key, text, select_all, window, cx),
        }
    }

    /// What has the keyboard: the key of a field, "sidebar", or "-".
    pub fn keyboard_owner(&self, window: &Window, cx: &App) -> String {
        if self.sidebar_focus.is_focused(window) {
            return "sidebar".into();
        }
        self.controls.borrow().focused_field(window, cx).unwrap_or_else(|| "-".into())
    }

    /// The keys of the shown controls and what each shows.
    pub fn control_descriptions(&self, cx: &App) -> Vec<(String, Option<String>)> {
        let controls = self.controls.borrow();
        controls.keys().into_iter().map(|key| (key.clone(), controls.describe(&key, cx))).collect()
    }

    fn snapshot(&self) -> Snapshot {
        let mut snapshot = Snapshot::read(&self.model, self.screen_recording_granted);
        if let Some(change) = &self.snapshot_override {
            change(&mut snapshot);
        }
        snapshot
    }

    /// `refreshScreenRecordingGrant()` (688-698).
    fn refresh_screen_recording_grant(&mut self, cx: &mut Context<Self>) {
        let ask = self.host.screen_recording_granted();
        cx.spawn(async move |view, cx| {
            let granted = cx.background_executor().spawn(async move { ask() }).await;
            let _ = view.update(cx, |view, cx| {
                if view.screen_recording_granted != granted {
                    view.screen_recording_granted = granted;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn assistant_changed(&mut self) {
        let choice = self.model.assistant.state().choice;
        if self.assistant_choice != choice {
            self.assistant_choice = choice;
            self.context.sync_assistant_from_choice();
        }
    }

    /// What appearing, changing and disappearing do in the Swift panes.
    fn pane_changed(&mut self, opened: UntypeSettingsPane, cx: &mut Context<Self>) {
        let before = self.shown_pane.replace(opened);
        if before == Some(opened) {
            return;
        }
        if before.is_some() && Rules::refreshes_screen_recording(opened) {
            self.refresh_screen_recording_grant(cx);
        }
        if opened == UntypeSettingsPane::Meetings {
            // `onAppear` of the calendar field (652) and of the assistant's picker.
            self.context.drafts.borrow_mut().calendar_command =
                self.model.settings().meeting.calendar_command.unwrap_or_default();
            self.model.assistant.load_catalog();
            self.context.sync_assistant_from_choice();
        }
        if opened == UntypeSettingsPane::Speech {
            let model = self.model.clone();
            cx.defer(move |_| model.refresh_local_speech());
        }
        if opened != UntypeSettingsPane::Models {
            self.deployment_note_for = None;
        }
    }

    /// `.task(id: "\(llmProvider)|\(llmModel)")` (1093-1095).
    fn refresh_deployment_note(&mut self, pane: UntypeSettingsPane, cx: &mut Context<Self>) {
        if pane != UntypeSettingsPane::Models {
            return;
        }
        let id = self.model.read(|state| format!("{}|{}", state.settings.llm_provider, state.settings.llm_model));
        if self.deployment_note_for.as_ref() != Some(&id) {
            self.deployment_note_for = Some(id);
            let model = self.model.clone();
            // Not from inside the drawing: the model tells its observers.
            cx.defer(move |_| model.refresh_primary_deployment_note());
        }
    }

    /// After a control did its work: what it asked of the window, and a new drawing.
    fn after_event(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let requests = std::mem::take(&mut *self.context.requests.borrow_mut());
        for request in requests {
            match request {
                Request::ShowCredentials => {
                    let present = self.sheets.credentials.clone();
                    window.defer(cx, move |window, cx| present(window, cx));
                }
                Request::ShowOnboarding => {
                    let present = self.sheets.onboarding.clone();
                    window.defer(cx, move |window, cx| present(window, cx));
                }
                Request::OpenUrl(url) => self.host.open_url(&url),
                Request::ChooseMeetingFolder => self.choose_meeting_folder(window, cx),
            }
        }
        cx.notify();
    }

    /// `chooseMeetingFolder()` (399-413).
    fn choose_meeting_folder(&self, window: &mut Window, cx: &mut Context<Self>) {
        let options = OpenPanelOptions {
            can_choose_directories: true,
            can_choose_files: false,
            can_create_directories: true,
            allows_multiple_selection: false,
            directory: Some(self.model.settings().meeting.folder_url()),
            prompt: Some("Use Folder".into()),
            ..Default::default()
        };
        let context = self.context.clone();
        open_panel(options, window, cx, move |paths, _, _| {
            if let Some(folder) = paths.and_then(|paths| paths.into_iter().next()) {
                context.meeting_folder_chosen(folder);
            }
        });
    }

    fn scroll_by(&self, distance: f32) {
        let highest = f32::from(self.scroll.max_offset().y);
        let offset = (-f32::from(self.scroll.offset().y) + distance).clamp(0.0, highest);
        self.scroll.set_offset(point(px(0.0), px(-offset)));
    }

    /// A field that gets the keyboard is scrolled into view, as AppKit does along the key view loop.
    fn show_focused_field(&mut self, focused: Option<String>, fields: &[(String, f32, f32)], viewport: f32, document: f32) {
        if self.focused_field == focused {
            return;
        }
        self.focused_field = focused;
        let Some((_, top, height)) = fields.iter().find(|(key, _, _)| Some(key) == self.focused_field.as_ref()) else { return };
        let offset = -f32::from(self.scroll.offset().y);
        let wanted = offset.min(*top).max(top + height - viewport).clamp(0.0, (document - viewport).max(0.0));
        if wanted != offset {
            self.scroll.set_offset(point(px(0.0), px(-wanted)));
        }
    }

    // MARK: Detail

    /// The header (328-348): the pane's name and what it is for, and the lock.
    fn header(&self, pane: UntypeSettingsPane, locked: bool, width: f32, window: &mut Window, cx: &mut App) -> Div {
        let palette = Palette::of(window);
        let caption = SwiftTextStyle::Caption.font();
        let mut header = div().absolute().left(px(SIDEBAR_WIDTH + DIVIDER)).top(px(0.0)).w(px(width)).h(px(HEADER_HEIGHT));
        let mut room = width - 40.0;
        if locked {
            let label = "Locked while a session is active";
            let label_width = sidebar::label_width(label, "lock.fill", caption, window, cx);
            let tip = help("settings.locked", "Some settings of this pane cannot change while a session is active", window, cx);
            // The header's stack is as tall as the title and the summary (33); the lock is centred.
            header = header.child(
                div()
                    .absolute()
                    .left(px(width - 20.0 - label_width))
                    .top(px(19.5))
                    .child(div().relative().child(swift_label(label, "lock.fill", caption, palette.secondary)).child(tip)),
            );
            room -= label_width + 24.0;
        }
        header
            .bg(palette.window_background)
            .child(div().absolute().left(px(20.0)).top(px(9.5)).child(swift_text(
                pane.title(),
                SystemFont::system(15.0).weight(Weight::Semibold),
                to_hsla(palette.primary),
            )))
            .child(
                div()
                    .absolute()
                    .left(px(20.0))
                    .top(px(29.5))
                    .max_w(px(room))
                    .child(swift_text(pane.summary(), caption, to_hsla(palette.secondary))),
            )
    }

    fn form(&mut self, pane: UntypeSettingsPane, snapshot: &Snapshot, size: (f32, f32), window: &mut Window, cx: &mut Context<Self>) -> Div {
        let appearance = Appearance::of(window);
        let colors = GroupedFormColors::of(appearance);
        let sections = pane_content(pane, snapshot, &self.context);
        let controls = self.controls.clone();
        let mut controls = controls.borrow_mut();
        let mut canvas = FormCanvas {
            controls: &mut controls,
            window: &mut *window,
            cx: &mut *cx,
            appearance,
            colors,
            palette: Palette::new(appearance),
            after: self.after.clone(),
            fields: Vec::new(),
        };
        let (document, height) = form_document(&sections, size.0, &mut canvas);
        let fields = std::mem::take(&mut canvas.fields);
        self.show_focused_field(controls.focused_field(window, cx), &fields, size.1, height);
        let scroller = uses_legacy_scrollers()
            .then(|| {
                let offset = (-f32::from(self.scroll.offset().y)).clamp(0.0, (height - size.1).max(0.0));
                let (this, scroll) = (cx.entity_id(), self.scroll.clone());
                let scrolled = move |to: f32, _: &mut Window, cx: &mut App| {
                    scroll.set_offset(point(px(0.0), px(-to)));
                    cx.notify(this);
                };
                scroll_bar("settings-scroll-bar", size.1, height, offset, scrolled, window, cx)
            })
            .flatten()
            .map(|bar| div().absolute().left(px(size.0 - LEGACY_SCROLLER_WIDTH)).top(px(0.0)).child(bar));
        div()
            .absolute()
            .left(px(SIDEBAR_WIDTH + DIVIDER))
            .top(px(HEADER_HEIGHT + DIVIDER))
            .w(px(size.0))
            .h(px(size.1))
            .bg(colors.form_background)
            .child(
                div()
                    .id("settings-form")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    // The scroller shows where the wheel scrolled to.
                    .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
                    .child(document),
            )
            .children(scroller)
    }

    /// `UntypeWindowAppearance` (71-105).
    fn apply_appearance(&self, setting: &str, window: &Window) {
        let Some(ns_window) = ns_window(window) else { return };
        let wanted = preferred_color_scheme(setting).map(|scheme| match scheme {
            ColorScheme::Light => Appearance::Light.ns_appearance(),
            ColorScheme::Dark => Appearance::Dark.ns_appearance(),
        });
        let name = |appearance: &objc2_app_kit::NSAppearance| appearance.name().to_string();
        if ns_window.appearance().as_deref().map(name) != wanted.as_deref().map(name) {
            ns_window.setAppearance(wanted.as_deref());
        }
    }

    /// The arrow keys in the sidebar's list.
    fn sidebar_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let panes = UntypeSettingsPane::ALL_CASES;
        let shown = UntypeSettingsPane::shown(&self.model.read(|state| state.settings_tab.clone()));
        let index = panes.iter().position(|pane| *pane == shown).unwrap_or(0);
        let next = match event.keystroke.key.as_str() {
            "up" => index.saturating_sub(1),
            "down" => (index + 1).min(panes.len() - 1),
            _ => return,
        };
        cx.stop_propagation();
        if next != index {
            self.model.set_settings_tab(panes[next].as_str());
        }
    }
}

/// See [`UntypeSettingsView::operate`].
#[derive(Clone, Copy, Debug)]
pub enum Operation<'a> {
    Click(&'a str),
    Choose(&'a str, usize),
    Step(&'a str, i64),
    Focus(&'a str),
    /// Return in a field that has the keyboard.
    Return(&'a str),
    Type { key: &'a str, text: &'a str, select_all: bool },
}

impl Render for UntypeSettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pane = UntypeSettingsPane::shown(&self.model.read(|state| state.settings_tab.clone()));
        if window.focused(cx).is_none() {
            window.focus(&self.root_focus, cx);
        }
        self.pane_changed(pane, cx);
        self.refresh_deployment_note(pane, cx);
        let snapshot = self.snapshot();
        self.apply_appearance(&snapshot.settings().appearance, window);

        let appearance = Appearance::of(window);
        let colors = GroupedFormColors::of(appearance);
        let viewport = window.viewport_size();
        let (width, height) = (f32::from(viewport.width), f32::from(viewport.height));
        let detail_width = width - SIDEBAR_WIDTH - DIVIDER;
        let body = (detail_width, height - HEADER_HEIGHT - DIVIDER);

        self.controls.borrow_mut().begin();
        let content = if pane == UntypeSettingsPane::Prompts {
            // PORT-NOTE: Swift keeps the prompts view mounted under the form at opacity 0, so that
            // unsaved edits survive a visit to another pane; here the view's entity lives on and is
            // only drawn while its pane is shown.
            div()
                .absolute()
                .left(px(SIDEBAR_WIDTH + DIVIDER))
                .top(px(HEADER_HEIGHT + DIVIDER))
                .w(px(body.0))
                .h(px(body.1))
                .child(self.prompts.clone())
        } else {
            let scroll_view: Arc<dyn PaneScrollView> = self.scroll_view.clone();
            self.coordinator.pane_changed(pane, || Some(scroll_view));
            self.form(pane, &snapshot, body, window, cx)
        };
        let gone = self.controls.borrow_mut().end();
        if !gone.is_empty() {
            cx.spawn(async move |_, _| drop(gone)).detach();
        }

        let locked = pane.locks_while_session_active() && !snapshot.can_reshape_session;
        let model = self.model.clone();
        let focus = self.sidebar_focus.clone();
        let list = sidebar::sidebar(
            pane,
            &snapshot.version_label,
            height,
            self.sidebar_focus.is_focused(window),
            Rc::new(move |pane: UntypeSettingsPane, window: &mut Window, cx: &mut App| {
                window.focus(&focus, cx);
                model.set_settings_tab(pane.as_str());
            }),
            window,
            cx,
        );
        let header = self.header(pane, locked, detail_width, window, cx);
        with_focus_traversal(swiftui_pixel_rounding().key_context(KEY_CONTEXT))
            .track_focus(&self.root_focus)
            .on_action(cx.listener(|view, _: &SavePrompt, _, cx| {
                view.prompts.update(cx, |prompts, cx| prompts.save_shortcut(cx));
            }))
            .bg(colors.form_background)
            // First: Tab goes through the elements in this order.
            .child(
                div()
                    .track_focus(&self.sidebar_focus)
                    .on_key_down(cx.listener(|view, event, _, cx| view.sidebar_key(event, cx)))
                    .absolute()
                    .left(px(0.0))
                    .top(px(0.0))
                    .w(px(SIDEBAR_WIDTH))
                    .h_full()
                    .child(list),
            )
            .child(content)
            .child(header)
            .child(
                div()
                    .absolute()
                    .left(px(SIDEBAR_WIDTH + DIVIDER))
                    .top(px(HEADER_HEIGHT))
                    .w(px(detail_width))
                    .h(px(DIVIDER))
                    .bg(colors.header_divider),
            )
            .child(div().absolute().left(px(SIDEBAR_WIDTH)).top(px(0.0)).w(px(DIVIDER)).h_full().bg(colors.sidebar_divider))
    }
}

/// The divider under the header, and between the list and the editor of the Prompts pane.
pub(super) fn divider_color(appearance: Appearance) -> gpui_kit::Rgba {
    GroupedFormColors::of(appearance).header_divider
}
