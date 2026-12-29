//! Port of Sources/UntypeMac/NativeUntypeUILauncher.swift — `NativeUntypeUILauncher`,
//! `NativeUntypeUIApplication` and `UntypeAppDelegate` (10–339).
//!
//! The delegate's wiring is the same for the app and for the test that plays a dictation through it:
//! what is around it (the model, the hotkey monitor, the watches that reach the network) comes in a
//! [`LaunchEnvironment`].

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::Context as _;
use dispatch2::MainThreadBound;
use gpui_kit::{App, WindowingRequest};
use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplicationWillTerminateNotification, NSWindow};
use objc2_core_foundation::CGSize;
use objc2_foundation::{NSPoint, NSRect, NSSize, NSUserDefaults};
use untype_core::exit_code::ExitCode;
use untype_core::untype_app_version::UntypeAppVersion;
use untype_core::untype_error::UntypeError;
use untype_mac::observable::ObserverToken;
use untype_mac::push_to_act_panel::PushToActPanelController;
use untype_mac::untype_hotkey_monitor::UntypeHotkeyMonitor;
use untype_mac::untype_menu_bar_controller::{
    AppActivation, UntypeAssistantWindowController, UntypeMenuBarController, UntypeTranscriptionWindowController,
    UntypeUpdateWindowController,
};
use untype_mac::untype_overlay_controller::{
    CaretIndicatorController, CaretIndicatorSystem, OverlaySystem, UntypeAppWindowRules, UntypeOnboardingView,
    UntypeOverlayController, UntypeOverlayModel,
};
use untype_mac::untype_ui_model::collaborators::UntypeUIHotkeyMonitor;
use untype_mac::untype_ui_model::{UntypeUILayoutPatch, UntypeUIModel};

use super::caret_indicator::GpuiCaretSystem;
use super::hosted_window::{GpuiAppWindow, NSApplicationActivation};
use super::main_menu::{MainMenuTarget, configure_application_menu};
use super::main_thread::{self, NotificationObserver};
use super::menu_bar_item::GpuiMenuBarItem;
use super::overlay_system::{GpuiOverlaySystem, ModelOverlay, OverlayModel};
use super::push_to_act::{GpuiPushToActSystem, ModelPushToActPanel};
use super::windows;

/// Swift `NativeUntypeUILauncher` (10–32).
pub enum NativeUntypeUILauncher {}

impl NativeUntypeUILauncher {
    /// Shows the UI and returns when the app has ended (`NSApplication.run`; quitting ends the
    /// process inside it, as in Swift).
    pub fn launch_blocking_on_current_thread() -> anyhow::Result<i32> {
        if MainThreadMarker::new().is_none() {
            return Err(UntypeError::invalid_configuration("Native UI must be launched from the main thread.").into());
        }
        NativeUntypeUIApplication::run()
    }
}

/// Swift `NativeUntypeUIApplication` (34–43).
enum NativeUntypeUIApplication {}

impl NativeUntypeUIApplication {
    fn run() -> anyhow::Result<i32> {
        // PORT-NOTE: Swift's concurrency runtime is there by itself. The tokio runtime is made here,
        // before the model, and entered on the main thread for as long as the app runs: the models
        // start their tasks on the runtime of the thread they are called on.
        let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().context("the tokio runtime")?;
        let entered = runtime.enter();
        run_application(LaunchEnvironment::mac(), |_| {});
        drop(entered);
        // Reached only when the run loop was stopped without `terminate:`. The tasks that are left
        // are not waited for: Swift's end with the process.
        runtime.shutdown_background();
        Ok(ExitCode::Success.raw_value())
    }
}

/// Runs GPUI's application on this thread, the main one, with the delegate in it. `launched` runs
/// after the launch.
pub fn run_application(environment: LaunchEnvironment, launched: impl FnOnce(&Rc<UntypeAppDelegate>) + 'static) {
    gpui_kit::application()
        // Menu-bar app: no Dock icon; the window is opened from the menu-bar icon
        // (`setActivationPolicy(.accessory)`).
        .with_windowing(WindowingRequest::Headless)
        // `applicationShouldTerminateAfterLastWindowClosed`: false.
        .with_quit_mode(gpui_kit::QuitMode::Explicit)
        .run(move |cx| {
            gpui_kit::init(cx);
            windows::bind_keys(cx);
            main_thread::install(cx);
            let delegate = UntypeAppDelegate::application_did_finish_launching(environment, cx);
            launched(&delegate);
            // As long as the app.
            DELEGATE.with(|kept| *kept.borrow_mut() = Some(delegate));
        });
}

thread_local! {
    static DELEGATE: RefCell<Option<Rc<UntypeAppDelegate>>> = const { RefCell::new(None) };
}

/// What the delegate is launched with.
pub struct LaunchEnvironment {
    /// `UntypeUIModel()`.
    pub make_model: Box<dyn FnOnce() -> Arc<UntypeUIModel>>,
    /// `UntypeHotkeyMonitor(model:)`, given to the model; its `stop()` comes back.
    pub install_hotkey_monitor: Box<dyn FnOnce(&Arc<UntypeUIModel>, MainThreadMarker) -> StopHotkeyMonitor>,
    pub overlay_system: Arc<dyn OverlaySystem>,
    pub caret_system: Arc<dyn CaretIndicatorSystem>,
    /// `UserDefaults.standard`.
    pub defaults: Retained<NSUserDefaults>,
    /// The watches of the calendar, the balance, the releases and the digest requests: they read the
    /// user's files and reach the network.
    pub start_watches: bool,
}

pub type StopHotkeyMonitor = Rc<dyn Fn()>;

impl LaunchEnvironment {
    /// The Mac itself.
    pub fn mac() -> Self {
        Self {
            make_model: Box::new(UntypeUIModel::new),
            install_hotkey_monitor: Box::new(install_hotkey_monitor),
            overlay_system: Arc::new(GpuiOverlaySystem),
            caret_system: Arc::new(GpuiCaretSystem),
            defaults: NSUserDefaults::standardUserDefaults(),
            start_watches: true,
        }
    }
}

/// `UntypeUIModel::install_hotkey_monitor`, with a hand on the monitor for the end of the app.
fn install_hotkey_monitor(model: &Arc<UntypeUIModel>, mtm: MainThreadMarker) -> StopHotkeyMonitor {
    let (events, notices) = (Arc::downgrade(model), Arc::downgrade(model));
    let monitor = UntypeHotkeyMonitor::new(
        mtm,
        Arc::new(move |event| {
            if let Some(model) = events.upgrade() {
                model.handle_hotkey_event(event);
            }
        }),
        Arc::new(move |notice| {
            if let Some(model) = notices.upgrade() {
                model.handle_hotkey_notice(notice);
            }
        }),
    );
    let monitor = Arc::new(MainThreadBound::new(monitor, mtm));
    let configured: Arc<dyn UntypeUIHotkeyMonitor> = monitor.clone();
    model.set_hotkey_monitor(Some(configured));
    Rc::new(move || monitor.get(main_thread::main_thread()).stop())
}

/// Runs `changed` with the value after a change of the model, on the next turn of the main queue
/// (`model.$property.removeDuplicates().receive(on: RunLoop.main).sink`): at once with the value
/// there is, then with every new one.
fn on_change<T: PartialEq + Clone + Send + 'static>(
    model: &Arc<UntypeUIModel>,
    read: impl Fn(&UntypeUIModel) -> T + Send + Sync + 'static,
    changed: impl Fn(T) + 'static,
) -> ObserverToken {
    let last: Mutex<Option<T>> = Mutex::new(None);
    let changed = Arc::new(MainThreadBound::new(changed, main_thread::main_thread()));
    let source = Arc::downgrade(model);
    let look = move || {
        let Some(model) = source.upgrade() else { return };
        let value = read(&model);
        {
            let mut last = last.lock().unwrap_or_else(PoisonError::into_inner);
            if last.as_ref() == Some(&value) {
                return;
            }
            *last = Some(value.clone());
        }
        let changed = changed.clone();
        untype_mac::main_queue::dispatch_main(move || changed.get(main_thread::main_thread())(value));
    };
    look();
    model.observe(Arc::new(look))
}

/// Swift `UntypeAppDelegate` (54–339). Main thread.
pub struct UntypeAppDelegate {
    pub model: Arc<UntypeUIModel>,
    pub overlay: Arc<UntypeOverlayController>,
    pub push_to_act: Arc<PushToActPanelController>,
    pub window: Arc<GpuiAppWindow>,
    pub menu_bar: Arc<UntypeMenuBarController>,
    pub menu_bar_item: Arc<GpuiMenuBarItem>,
    pub settings_window: windows::Settings,
    pub transcription_window: Arc<UntypeTranscriptionWindowController>,
    pub assistant_window: Arc<UntypeAssistantWindowController>,
    pub update_window: Arc<UntypeUpdateWindowController>,
    stop_hotkey_monitor: StopHotkeyMonitor,
    was_compact_window: Cell<bool>,
    _menu: Retained<MainMenuTarget>,
    observers: RefCell<Vec<ObserverToken>>,
    _terminate: NotificationObserver,
}

impl UntypeAppDelegate {
    /// Swift `applicationDidFinishLaunching(_:)` (73–197). The numbers are the lines of the Swift
    /// file; the order is the same.
    pub fn application_did_finish_launching(environment: LaunchEnvironment, cx: &mut App) -> Rc<Self> {
        let mtm = main_thread::main_thread();
        let LaunchEnvironment { make_model, install_hotkey_monitor, overlay_system, caret_system, defaults, start_watches } =
            environment;
        let app: Arc<dyn AppActivation> = Arc::new(NSApplicationActivation);
        // The delegate, for what is called after the launch.
        let me: Rc<RefCell<std::rc::Weak<Self>>> = Rc::default();
        let with_me = |call: fn(&Self)| -> Rc<dyn Fn()> {
            let me = me.clone();
            Rc::new(move || {
                let this = me.borrow().upgrade();
                if let Some(this) = this {
                    call(&this);
                }
            })
        };

        // 74
        let menu = configure_application_menu(
            with_me(|this| this.settings_window.show(None)),
            with_me(|this| this.show_main_window("history")),
        );
        // 75
        let model = make_model();
        // 76
        let overlay_model: Arc<dyn UntypeOverlayModel> = Arc::new(OverlayModel(Arc::downgrade(&model)));
        let overlay = UntypeOverlayController::new(
            Arc::downgrade(&overlay_model),
            overlay_system,
            CaretIndicatorController::new(caret_system),
        );
        // PORT-NOTE: the overlay holds its model weakly, and the model is reached through this
        // adapter: it lives as long as the app.
        std::mem::forget(overlay_model);
        // 78; the monitor of 77 is made and given to the model (79) in one step.
        model.set_overlay(Some(Arc::new(ModelOverlay(overlay.clone()))));
        // 77, 79
        let stop_hotkey_monitor = install_hotkey_monitor(&model, mtm);
        // PORT-NOTE: Swift's model makes its Push-to-Act panel at the first use.
        let push_to_act = PushToActPanelController::new(Arc::new(GpuiPushToActSystem));
        model.set_push_to_act_panel(Some(Arc::new(ModelPushToActPanel(push_to_act.clone()))));
        // 83
        model.append_event(&format!("diagnostic.info: [untype] running untype {}", UntypeAppVersion::current().label()));
        // 84
        model.configure_hotkey_services();
        // 85
        overlay.apply_always_visible();
        if start_watches {
            // 86
            model.start_calendar_watch();
            // 87
            model.start_balance_watch();
        }

        // 89–113
        let initial_compact = model.settings().compact_window;
        let window = Arc::new(windows::make_main(&model, with_me(|this| this.menu_bar.handle_close_request())));
        {
            let me = me.clone();
            window.on_resize(move |window| {
                let this = me.borrow().upgrade();
                if let Some(this) = this {
                    this.window_did_resize(window);
                }
            });
        }
        // `window.center()` (112) is in the menu-bar controller too, when no frame is kept.

        // 115
        let settings_window = windows::Settings::new(&model, app.clone(), cx);
        // 117
        let menu_bar_item = GpuiMenuBarItem::new(model.clone());
        let main = Arc::new(MainThreadBound::new(me.clone(), mtm));
        let show_main: Arc<dyn Fn(&str) + Send + Sync> = {
            let main = main.clone();
            Arc::new(move |tab| {
                let this = main.get(main_thread::main_thread()).borrow().upgrade();
                if let Some(this) = this {
                    this.show_main_window(tab);
                }
            })
        };
        let for_menu = settings_window.clone();
        let menu_bar = Arc::new(UntypeMenuBarController::new(
            window.clone(),
            menu_bar_item.clone(),
            app.clone(),
            defaults.clone(),
            show_main.clone(),
            Arc::new(move || for_menu.show(None)),
        ));
        menu_bar_item.set_controller(&menu_bar);
        // PORT-NOTE: the views call the `show…Window` closures of the model while GPUI is in use, and
        // AppKit answers a window that is ordered in by calling GPUI back. They only put the work on
        // the main queue.
        // 124
        model.set_show_main_window(Some(Arc::new(move |tab| {
            let (show_main, tab) = (show_main.clone(), tab.to_string());
            main_thread::later(move || show_main(&tab));
        })));
        // 127
        let for_model = settings_window.clone();
        model.set_show_settings_window(Some(Arc::new(move |tab| {
            let (settings, tab) = (for_model.clone(), tab.map(str::to_string));
            main_thread::later(move || settings.show(tab.as_deref()));
        })));
        // 132: updates (plan-079): look for a newer release from time to time and offer it.
        let update_window = Arc::new(UntypeUpdateWindowController::new(
            windows::make_update(&model, with_me(|this| this.update_window.close())),
            app.clone(),
        ));
        // 134
        let weak = Arc::downgrade(&model);
        let append: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(move |line| {
            if let Some(model) = weak.upgrade() {
                model.append_event(line);
            }
        });
        model.updater.set_on_event(append.clone());
        // 137
        let weak = Arc::downgrade(&model);
        model.updater.set_busy_reason(Arc::new(move || weak.upgrade().and_then(|model| model.update_busy_reason())));
        // 140
        let weak = Arc::downgrade(&update_window);
        model.updater.set_show_offer(Arc::new(move || {
            let update = weak.clone();
            main_thread::later(move || {
                if let Some(update) = update.upgrade() {
                    update.show();
                }
            });
        }));
        // 143
        if start_watches {
            model.updater.start();
        }
        // 145: the meeting assistant (plan-078).
        let assistant_window = Arc::new(UntypeAssistantWindowController::new(
            model.assistant.clone(),
            windows::make_assistant(&model),
            app.clone(),
        ));
        // 147
        model.assistant.set_on_event(append.clone());
        // 150
        let weak = Arc::downgrade(&assistant_window);
        model.set_assistant_window_is_key(Some(Arc::new(move || weak.upgrade().is_some_and(|assistant| assistant.is_key()))));
        // 153
        let (assistant, weak) = (Arc::downgrade(&assistant_window), Arc::downgrade(&model));
        model.set_show_assistant_window(Some(Arc::new(move || {
            let (model, assistant) = (weak.clone(), assistant.clone());
            main_thread::later(move || {
                if let Some(model) = model.upgrade() {
                    model.prepare_assistant_meeting();
                }
                if let Some(assistant) = assistant.upgrade() {
                    assistant.show();
                }
            });
        })));
        // 173
        let transcription_window =
            Arc::new(UntypeTranscriptionWindowController::new(windows::make_transcription(&model), app));
        // 177
        let weak = Arc::downgrade(&transcription_window);
        model.set_show_transcription_window(Some(Arc::new(move || {
            let transcription = weak.clone();
            main_thread::later(move || {
                if let Some(transcription) = transcription.upgrade() {
                    transcription.show();
                }
            });
        })));

        let this = Rc::new(Self {
            model: model.clone(),
            overlay,
            push_to_act,
            window,
            menu_bar: menu_bar.clone(),
            menu_bar_item,
            settings_window,
            transcription_window,
            assistant_window,
            update_window,
            stop_hotkey_monitor,
            was_compact_window: Cell::new(initial_compact),
            _menu: menu,
            observers: RefCell::new(Vec::new()),
            _terminate: NotificationObserver::new(
                unsafe { NSApplicationWillTerminateNotification },
                None,
                {
                    let end = with_me(Self::application_will_terminate);
                    move || end()
                },
            ),
        });
        *me.borrow_mut() = Rc::downgrade(&this);

        // 180
        let recording = {
            let menu_bar = menu_bar.clone();
            on_change(
                &model,
                |model| model.read(|state| state.capture_state == "recording"),
                move |recording| menu_bar.set_recording(recording),
            )
        };
        // 187
        let recently_skipped = UntypeOnboardingView::recently_skipped(&defaults, super::clock::now());
        menu_bar.present_at_launch(UntypeAppWindowRules::needs_setup(&model.settings(), recently_skipped));
        // 190: react to compact-window toggles from the toolbar.
        let compact = {
            let me = me.clone();
            on_change(
                &model,
                |model| model.read(|state| state.settings.compact_window),
                move |compact| {
                    let this = me.borrow().upgrade();
                    if let Some(this) = this {
                        this.apply_compact_window(compact);
                    }
                },
            )
        };
        this.observers.borrow_mut().extend([recording, compact]);
        this
    }

    /// Main window at a monitor tab; leaves compact mode, which has no tabs (199–207).
    pub fn show_main_window(&self, tab: &str) {
        if self.model.settings().compact_window {
            self.model.update_layout(UntypeUILayoutPatch { compact_window: Some(false), ..Default::default() });
        }
        self.model.update_layout(UntypeUILayoutPatch { selected_monitor_tab: Some(tab.to_string()), ..Default::default() });
        self.menu_bar.show_window();
    }

    /// Swift `applyCompactWindow(_:)` (229–247).
    fn apply_compact_window(&self, compact: bool) {
        if self.was_compact_window.replace(compact) == compact {
            return;
        }
        let mut settings = self.model.settings();
        settings.compact_window = compact;
        let content = windows::main_content_size(UntypeAppWindowRules::content_size(&settings), compact);
        let smallest = windows::main_min_size(compact);
        self.window.host().call(move |window| {
            window.setContentMinSize(smallest);
            let frame_size = window.frameRectForContentRect(NSRect::new(NSPoint::new(0.0, 0.0), content)).size;
            let frame = UntypeAppWindowRules::switched_frame(window.frame(), content, frame_size);
            window.setFrame_display_animate(frame, true, true);
        });
    }

    /// Swift `windowDidResize(_:)` (257–271).
    fn window_did_resize(&self, window: &NSWindow) {
        let NSSize { width, height } = window.contentLayoutRect().size;
        let compact = self.model.settings().compact_window;
        if let Some((width, height)) = UntypeAppWindowRules::size_to_keep(compact, CGSize::new(width, height)) {
            self.model.update_layout(UntypeUILayoutPatch {
                window_width: Some(width),
                window_height: Some(height),
                ..Default::default()
            });
        }
    }

    /// Swift `applicationWillTerminate(_:)` (273–279).
    fn application_will_terminate(&self) {
        (self.stop_hotkey_monitor)();
        self.overlay.destroy();
        self.model.assistant.shut_down();
        self.model.restore_output_volume();
        self.model.stop_from_application_quit();
    }
}
