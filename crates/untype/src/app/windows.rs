//! How the app delegate gets each of untype's windows. This is the only place that knows the modules
//! of the other windows: joining one to the app is filling in its function here.
//!
//! A function answers with what opens the window, **not shown**, and with what closing it does. The
//! frame memory (`setFrameAutosaveName`), hiding instead of closing, and the show rule
//! (`NSWindow.showOnActiveDesktop`) are `GpuiAppWindow`'s and the ported controllers'.

use std::rc::Rc;
use std::sync::{Arc, Weak};

use dispatch2::MainThreadBound;
use gpui_kit::{App, AppContext as _, Context, IntoElement, ParentElement, Render, Styled, Window, div, px};
use objc2_core_foundation::CGSize;
use untype_mac::pane_scroll_memory::UntypeSettingsWindowController;
use untype_mac::untype_menu_bar_controller::{AppActivation, AppWindowSpec, MakeAppWindow};
use untype_mac::untype_overlay_controller::UntypeAppWindowRules;
use untype_mac::untype_ui_model::UntypeUIModel;
use untype_mac::untype_ui_settings::UntypeUISettings;

use super::hosted_window::{GpuiAppWindow, OnClose, OpenWindow, open_view, window_options};
use super::main_thread::main_thread;
use crate::design::{Palette, SystemFont, swift_text, to_hsla};

/// A window to be made: what opens it, and what closing it does.
pub type Content = (OpenWindow, OnClose);

// ---- one function for every window ----

/// The main window. Closing it is the menu-bar controller's (`handle_close_request`), so `on_close`
/// is given.
#[cfg(feature = "ui-main")]
fn main_content(model: &Arc<UntypeUIModel>, _spec: &AppWindowSpec) -> OpenWindow {
    use crate::main_window::{MainWindowOptions, open_main_window};
    let model = model.clone();
    Box::new(move |cx| {
        let opening = open_main_window(model, MainWindowOptions { bounds: None, show: false }, cx);
        cx.spawn(async move |_| opening.await.map(|(handle, _)| handle))
    })
}

#[cfg(not(feature = "ui-main"))]
fn main_content(_model: &Arc<UntypeUIModel>, spec: &AppWindowSpec) -> OpenWindow {
    not_built(spec)
}

/// The key bindings of the windows. Once, before the first is opened.
pub fn bind_keys(cx: &mut App) {
    crate::design::bind_focus_traversal_keys(cx);
    #[cfg(feature = "ui-main")]
    crate::main_window::bind_main_window_keys(cx);
    #[cfg(feature = "ui-settings")]
    crate::settings_window::bind_settings_keys(cx);
}

/// `settingsWindow?.show(tab:)` (⌘, the dropdown, the model). Main thread.
#[derive(Clone)]
pub struct Settings(Arc<dyn Fn(Option<&str>) + Send + Sync>);

impl Settings {
    pub fn show(&self, tab: Option<&str>) {
        (self.0)(tab);
    }

    /// The window makes itself and keeps its own rule for closing. Its sheets are the main window's.
    #[cfg(feature = "ui-settings")]
    pub fn new(model: &Arc<UntypeUIModel>, app: Arc<dyn AppActivation>, cx: &App) -> Self {
        use crate::settings_window::{MacSettingsHost, SettingsWindow};
        let window = SettingsWindow::new(model.clone(), Rc::new(MacSettingsHost), settings_sheets(model), app, cx);
        // It is not a `GpuiAppWindow`: until it is on screen for the first time, `AppActivation` is told
        // that it is coming, or the dropdown that opened it would hide the app when it closes. It is
        // coming for a moment only: nobody may ask while it is on screen, and it can be closed since.
        let asked: Rc<std::cell::Cell<Option<std::time::Instant>>> = Rc::default();
        let coming = asked.clone();
        super::hosted_window::count_as_opening(move || {
            coming.get().is_some_and(|asked| asked.elapsed() < std::time::Duration::from_secs(1))
                && !super::hosted_window::is_on_screen(UntypeSettingsWindowController::SPEC.title)
        });
        let first = std::cell::Cell::new(true);
        let window = MainThreadBound::new((window, asked, first), main_thread());
        Self(Arc::new(move |tab| {
            let (window, asked, first) = window.get(main_thread());
            if first.replace(false) {
                asked.set(Some(std::time::Instant::now()));
            }
            window.show(tab);
        }))
    }

    #[cfg(not(feature = "ui-settings"))]
    pub fn new(model: &Arc<UntypeUIModel>, app: Arc<dyn AppActivation>, _cx: &App) -> Self {
        let make = maker(model, |_, spec| (not_built(spec), OnClose::Hide));
        let controller =
            UntypeSettingsWindowController::new(Arc::new(NoTab), untype_mac::pane_scroll_memory::UntypePaneScrollStore::new(), make, app);
        Self(Arc::new(move |tab| controller.show(tab)))
    }
}

#[cfg(not(feature = "ui-settings"))]
struct NoTab;

#[cfg(not(feature = "ui-settings"))]
impl untype_mac::pane_scroll_memory::SettingsTabModel for NoTab {
    fn set_settings_tab(&self, _: &str) {}
}

#[cfg(all(feature = "ui-settings", feature = "ui-main"))]
fn settings_sheets(model: &Arc<UntypeUIModel>) -> crate::settings_window::SettingsSheets {
    let (for_keys, for_guide) = (model.clone(), model.clone());
    crate::settings_window::SettingsSheets {
        credentials: Rc::new(move |window, cx| {
            crate::main_window::present_credentials(window, for_keys.clone(), cx);
        }),
        onboarding: Rc::new(move |window, cx| {
            crate::main_window::present_onboarding(window, for_guide.clone(), cx);
        }),
    }
}

#[cfg(all(feature = "ui-settings", not(feature = "ui-main")))]
fn settings_sheets(_model: &Arc<UntypeUIModel>) -> crate::settings_window::SettingsSheets {
    crate::settings_window::SettingsSheets::none()
}

/// A window of `tool_windows`. It is hidden by `GpuiAppWindow`, which has to know whether it is on
/// screen: its own answer to the red button is replaced.
#[cfg(feature = "ui-tools")]
fn tool(
    open: impl FnOnce(&mut App) -> gpui_kit::Task<gpui_kit::Result<crate::tool_windows::ToolWindow>> + 'static,
) -> OpenWindow {
    Box::new(move |cx| {
        let opening = open(cx);
        cx.spawn(async move |_| opening.await.map(|window| window.handle))
    })
}

/// The transcription window; "Ask" opens the assistant.
#[cfg(feature = "ui-tools")]
fn transcription_content(model: &Arc<UntypeUIModel>, _spec: &AppWindowSpec) -> Content {
    let (feed, asked) = (model.transcript_feed.clone(), Arc::downgrade(model));
    let ask = Arc::new(move || {
        if let Some(model) = asked.upgrade() {
            model.show_assistant_window();
        }
    });
    (tool(move |cx| crate::tool_windows::open_transcription(feed, ask, cx)), OnClose::Hide)
}

#[cfg(not(feature = "ui-tools"))]
fn transcription_content(_model: &Arc<UntypeUIModel>, spec: &AppWindowSpec) -> Content {
    (not_built(spec), OnClose::Hide)
}

#[cfg(feature = "ui-tools")]
fn assistant_content(model: &Arc<UntypeUIModel>, _spec: &AppWindowSpec) -> Content {
    let assistant = model.assistant.clone();
    (tool(move |cx| crate::tool_windows::open_assistant(assistant, cx)), OnClose::Hide)
}

#[cfg(not(feature = "ui-tools"))]
fn assistant_content(_model: &Arc<UntypeUIModel>, spec: &AppWindowSpec) -> Content {
    (not_built(spec), OnClose::Hide)
}

/// The offer of an update.
#[cfg(feature = "ui-tools")]
fn update_content(model: &Arc<UntypeUIModel>, _spec: &AppWindowSpec, _close: Rc<dyn Fn()>) -> Content {
    let updater = model.updater.clone();
    (tool(move |cx| crate::tool_windows::open_update(updater, cx)), OnClose::Hide)
}

#[cfg(not(feature = "ui-tools"))]
fn update_content(_model: &Arc<UntypeUIModel>, spec: &AppWindowSpec, _close: Rc<dyn Fn()>) -> Content {
    (not_built(spec), OnClose::Hide)
}

// ---- what the delegate calls ----

/// The smallest content of the main window: `UntypeAppWindowRules::content_min_size` for the content
/// under the toolbar, and the toolbar. SwiftUI's hosting view puts these on the window in place of
/// what the delegate set.
pub fn main_min_size(compact: bool) -> CGSize {
    const TITLE_BAR: f64 = 40.0;
    if compact { CGSize::new(440.0, 220.0 + TITLE_BAR) } else { CGSize::new(860.0, 620.0 + TITLE_BAR) }
}

/// The size the content gets when `wanted` is asked for.
pub fn main_content_size(wanted: CGSize, compact: bool) -> CGSize {
    let smallest = main_min_size(compact);
    CGSize::new(wanted.width.max(smallest.width), wanted.height.max(smallest.height))
}

/// The main window as `applicationDidFinishLaunching` makes it (89–113).
pub fn main_spec(settings: &UntypeUISettings) -> AppWindowSpec {
    let content = main_content_size(UntypeAppWindowRules::content_size(settings), settings.compact_window);
    let smallest = main_min_size(settings.compact_window);
    AppWindowSpec {
        title: "untype",
        width: content.width,
        height: content.height,
        min_size: Some((smallest.width, smallest.height)),
        resizable: true,
        full_size_content: true,
        floating: false,
        // The menu-bar controller's.
        frame_autosave_name: None,
    }
}

pub fn make_main(model: &Arc<UntypeUIModel>, handle_close_request: Rc<dyn Fn()>) -> GpuiAppWindow {
    let spec = main_spec(&model.settings());
    GpuiAppWindow::new(&spec, OnClose::Instead(handle_close_request), main_content(model, &spec))
}

/// A `MakeAppWindow` from a function of this file; the model is held weakly, it holds the window.
fn maker(model: &Arc<UntypeUIModel>, content: impl Fn(&Arc<UntypeUIModel>, &AppWindowSpec) -> Content + 'static) -> MakeAppWindow {
    let bound = MainThreadBound::new((Arc::downgrade(model), content), main_thread());
    Arc::new(move |spec| {
        let (model, content) = bound.get(main_thread());
        let (open, on_close) = match Weak::upgrade(model) {
            Some(model) => content(&model, spec),
            None => (not_built(spec), OnClose::Hide),
        };
        Arc::new(GpuiAppWindow::new(spec, on_close, open))
    })
}

pub fn make_transcription(model: &Arc<UntypeUIModel>) -> MakeAppWindow {
    maker(model, transcription_content)
}

pub fn make_assistant(model: &Arc<UntypeUIModel>) -> MakeAppWindow {
    maker(model, assistant_content)
}

pub fn make_update(model: &Arc<UntypeUIModel>, close: Rc<dyn Fn()>) -> MakeAppWindow {
    maker(model, move |model, spec| update_content(model, spec, close.clone()))
}

// ---- until a window is joined ----

struct NotBuilt(&'static str);

impl Render for NotBuilt {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::of(window);
        let line = format!("{} (this window is not joined to the app yet: app/windows.rs)", self.0);
        div()
            .size_full()
            .bg(to_hsla(palette.window_background))
            .pt(px(60.0))
            .pl(px(20.0))
            .child(swift_text(line, SystemFont::system(13.0), to_hsla(palette.primary)))
    }
}

fn not_built(spec: &AppWindowSpec) -> OpenWindow {
    let title = spec.title;
    open_view(window_options(spec), move |_, cx| cx.new(|_| NotBuilt(title)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The settings keep the size under the toolbar (`contentLayoutRect`), at least 860 x 620; it is
    /// asked for as the size of the whole content. As in Swift the smallest window is then the
    /// smallest again, and any other opens 38 points lower than it was saved, unless its frame is
    /// kept.
    #[test]
    fn the_smallest_saved_size_gives_the_smallest_window() {
        assert_eq!(main_content_size(CGSize::new(860.0, 620.0), false), CGSize::new(860.0, 660.0));
        assert_eq!(main_content_size(CGSize::new(1180.0, 760.0), false), CGSize::new(1180.0, 760.0));
        assert_eq!(main_content_size(CGSize::new(440.0, 260.0), true), CGSize::new(440.0, 260.0));
        let spec = main_spec(&UntypeUISettings::default());
        assert_eq!((spec.width, spec.height, spec.min_size), (1180.0, 760.0, Some((860.0, 660.0))));
    }
}
