use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{
    ActivationPolicy, AnyWindowHandle, App, AppContext as _, AsyncApp, Bounds, Context, IntoElement, Render, Styled,
    TitlebarOptions, Window, WindowBounds, WindowOptions, div, point, px, size,
};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSWindow};
use untype::design::{Appearance, bind_focus_traversal_keys};
use untype::main_window::*;
use untype::shell::ns_window;
use untype_core::resolved_config::ResolvedConfig;
use untype_core::untype_home::untype_home_directory;
use untype_mac::main_queue::main_hop;
use untype_mac::untype_runtime_factory::{UIRuntimeOptions, UntypeRuntimeSession};
use untype_mac::untype_ui_model::system::UntypeUISystem;
use untype_mac::untype_ui_model::{UntypeUIModel, UntypeUIState};

#[path = "probe.rs"]
mod probe;
#[path = "metrics.rs"]
mod metrics;

/// The Mac without what a test may not touch.
struct Stand;

impl UntypeUISystem for Stand {
    fn write_to_clipboard(&self, text: &str) -> anyhow::Result<()> {
        println!("STAND clipboard {} characters", text.chars().count());
        Ok(())
    }
    fn make_for_ui(&self, _: &ResolvedConfig, _: UIRuntimeOptions) -> anyhow::Result<Arc<dyn UntypeRuntimeSession>> {
        println!("STAND session asked for");
        Err(anyhow::anyhow!("no session in this example"))
    }
    fn open(&self, path: &Path) {
        println!("STAND open {}", path.display());
    }
    fn reveal(&self, path: &Path) {
        println!("STAND reveal {}", path.display());
    }
    fn notify(&self, title: &str, _: &str, _: &str) {
        println!("STAND notify {title}");
    }
    fn output_volume(&self) -> Option<f32> {
        None
    }
    fn set_output_volume(&self, _: f32) -> bool {
        false
    }
    fn run_save_panel(&self, title: &str, file_name: &str) -> Option<PathBuf> {
        println!("STAND save panel {title:?} {file_name:?}");
        None
    }
}

const EVENT_ROWS: [&str; 12] = [
    "diagnostic.info: [untype] running untype 0.1.0 · build 112",
    "session.state: starting",
    "session.ready: soniox stt-rt-v6 16000 Hz",
    "session.state: listening",
    "audio.activity: active",
    "transcript.final: καλημέρα, στείλε μου το συμβόλαιο μέχρι την Παρασκευή",
    "operator.refine: done in 412 ms",
    "focused_input.ok: 54 characters",
    "diagnostic.warning: [untype] the Soniox balance is low: $3.20 left",
    "session.state: stopping",
    "session.state: stopped",
    "config.saved: settings",
];

fn history_rows(state: &mut UntypeUIState) {
    let timeline = &mut state.timeline;
    let time = |time| Some(time);
    timeline.commit_final_with("καλημέρα, στείλε μου το συμβόλαιο μέχρι την Παρασκευή", "final", time("10:24"));
    timeline.commit_processed_with("Καλημέρα, στείλε μου το συμβόλαιο μέχρι την Παρασκευή.", "processed", time("10:24"));
    timeline.seal_current_turn();
    timeline.commit_final_with("what is the capital of australia", "final", time("10:26"));
    timeline.commit_processed_with("The capital of Australia is Canberra.", "processed", time("10:26"));
    timeline.seal_current_turn();
    timeline.commit_final_with(
        "remind the team that the release notes are due tomorrow and that the build number changes with every package",
        "final",
        time("10:28"),
    );
    timeline.seal_current_turn();
}

fn warm(state: &mut UntypeUIState, capture: &str, audio: &str) {
    state.settings.hotkey_enabled = true;
    state.hotkey_monitor_status = "global event tap + carbon hotkey ready".to_string();
    state.is_running = true;
    state.session_state = "listening".to_string();
    state.capture_state = capture.to_string();
    state.audio_status = audio.to_string();
}

fn missing(state: &mut UntypeUIState) {
    state.settings.microphone_status = "not determined".to_string();
    state.settings.accessibility_status = "not trusted".to_string();
    key_missing(state);
}

fn key_missing(state: &mut UntypeUIState) {
    state.settings.api_key_status = "missing".to_string();
    state.settings.storage_status = "not found".to_string();
}

/// The state of a scene (`Scenes.swift`), on top of the fixed values of `Harness.makeModel`.
fn patch(scene: &str, appearance: &str, state: &mut UntypeUIState) {
    let settings = &mut state.settings;
    settings.appearance = appearance.to_string();
    settings.microphone_status = "authorized".to_string();
    settings.accessibility_status = "trusted".to_string();
    settings.api_key_status = "configured".to_string();
    settings.storage_status = "~/.tool-agents/untype/.env".to_string();
    settings.expiry_status = "not set".to_string();
    match scene {
        "main-history" => history_rows(state),
        "main-events" => {
            state.settings.selected_monitor_tab = "events".to_string();
            state.events = EVENT_ROWS.map(str::to_string).to_vec();
        }
        "main-warm" => {
            warm(state, "warm", "silent");
            history_rows(state);
        }
        "main-recording" => {
            warm(state, "recording", "active");
            state.hotkey_pressed = true;
            history_rows(state);
            state.timeline.update_partial("and add the invoice number to the");
        }
        "main-finalizing" => {
            warm(state, "finalizing", "silent");
            history_rows(state);
            state.timeline.commit_final_with("and add the invoice number to the subject", "final", Some("10:30"));
        }
        "main-error" => {
            history_rows(state);
            state.timeline.commit_final_with("translate this into english", "final", Some("10:29"));
            state.timeline.commit_error_with(
                "Translate did not run: the language model answered 401 (the API key was refused). The text was delivered as dictated.",
                "error",
                Some("10:29"),
            );
        }
        "main-sidebar-collapsed" => {
            state.settings.monitor_sidebar_expanded = false;
            history_rows(state);
        }
        "main-compact" => state.settings.compact_window = true,
        "main-compact-recording" => {
            warm(state, "recording", "active");
            state.settings.hotkey_enabled = false;
            state.hotkey_pressed = true;
            state.settings.compact_window = true;
            state.settings.refine = true;
            state.settings.focused_input = true;
            state.timeline.update_partial("and add the invoice number to the");
        }
        "main-onboarding" | "onboarding-missing" => missing(state),
        "onboarding-key-missing" | "onboarding-credentials" => key_missing(state),
        // Not a reference scene: a text over 280 characters, folded and open.
        "main-long" | "main-long-open" => {
            let long = "The quick brown fox jumps over the lazy dog. ".repeat(12);
            state.timeline.commit_final_with(long.trim(), "final", Some("10:24"));
            state.timeline.seal_current_turn();
        }
        _ => {}
    }
}

fn write_keys() {
    let folder = untype_home_directory().join(".tool-agents/untype");
    std::fs::create_dir_all(&folder).expect("the temporary home");
    std::fs::write(
        folder.join(".env"),
        "SONIOX_API_KEY=reference-soniox-key-0000000000000000\nAZURE_OPENAI_API_KEY=reference-azure-key-1111111111111111\nAZURE_OPENAI_ENDPOINT=https://reference.openai.azure.com\nOPENAI_API_KEY=reference-openai-key-2222222222222222\n",
    )
    .expect("the keys");
}

/// Stands for the Settings window under a sheet: 860 x 640, empty.
struct Backdrop;
impl Render for Backdrop {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().bg(gpui_kit::Hsla::from(untype::design::Palette::of(window).window_background))
    }
}

pub fn pause(cx: &AsyncApp, millis: u64) -> gpui_kit::Task<()> {
    cx.background_executor().timer(Duration::from_millis(millis))
}

fn innermost(window: &NSWindow) -> objc2::rc::Retained<NSWindow> {
    let mut window = objc2::Message::retain(window);
    while let Some(sheet) = window.attachedSheet() {
        window = sheet;
    }
    window
}

/// Brings the window to the front as the app does, until it (or its sheet) is key; prints it.
async fn announce(scene: &str, handle: AnyWindowHandle, settle: u64, cx: &mut AsyncApp) {
    let window = cx.update(|cx| handle.update(cx, |_, window, _| ns_window(window))).ok().flatten().expect("the window");
    let mtm = MainThreadMarker::new().unwrap();
    pause(cx, settle).await;
    for _ in 0..20 {
        if NSApplication::sharedApplication(mtm).isActive() && innermost(&window).isKeyWindow() {
            break;
        }
        cx.update(|cx| cx.activate(true));
        innermost(&window).makeKeyAndOrderFront(None);
        pause(cx, 150).await;
    }
    pause(cx, 300).await;
    let frame = window.frame();
    println!(
        "WINDOW {} {scene} {}x{} at={},{} key={} layout={}x{}",
        window.windowNumber(),
        frame.size.width,
        frame.size.height,
        frame.origin.x,
        frame.origin.y,
        innermost(&window).isKeyWindow(),
        window.contentLayoutRect().size.width,
        window.contentLayoutRect().size.height,
    );
    println!("CAPTURE {scene} {}", window.windowNumber());
    // Another app can take the front while the picture is taken: the script then runs the scene again.
    let mut held = true;
    for _ in 0..9 {
        pause(cx, 100).await;
        held &= NSApplication::sharedApplication(mtm).isActive() && innermost(&window).isKeyWindow();
    }
    println!("HELD {held}");
}

/// Empties this program's preferences. `CFFIXED_USER_HOME` does not isolate them: `cfprefsd` keeps
/// the domain (named after the program, not the app's) in the account's own Library.
pub fn forget_preferences() {
    let name = objc2_foundation::NSString::from_str("main_window_scenes");
    objc2_foundation::NSUserDefaults::standardUserDefaults().removePersistentDomainForName(&name);
}

/// Ends the program. Not `cx.quit()`: AppKit does not end an app that shows a sheet.
pub fn finish() -> ! {
    forget_preferences();
    std::process::exit(0)
}

pub fn main() {
    let scene = std::env::var("SCENE").expect("set SCENE");
    let appearance = std::env::var("SCENE_APPEARANCE").unwrap_or_else(|_| "light".to_string());
    let fixed_home = std::env::var_os("CFFIXED_USER_HOME").filter(|home| !home.is_empty());
    let Some(home) = fixed_home else {
        eprintln!("refusing to run without CFFIXED_USER_HOME: this would use the real settings");
        std::process::exit(2);
    };
    assert_eq!(untype_home_directory(), PathBuf::from(&home), "the home is not the temporary one");
    forget_preferences();
    if scene.starts_with("credentials-") {
        write_keys();
    }
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("tokio");
    let runtime = Box::leak(Box::new(runtime)).handle().clone();
    gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(move |cx| {
        gpui_kit::init(cx);
        bind_focus_traversal_keys(cx);
        bind_main_window_keys(cx);
        cx.set_activation_policy(ActivationPolicy::Accessory);
        let mtm = MainThreadMarker::new().unwrap();
        let wanted = if appearance == "dark" { Appearance::Dark } else { Appearance::Light };
        NSApplication::sharedApplication(mtm).setAppearance(Some(&wanted.ns_appearance()));
        // A run that hangs must not stay on the screen.
        let limit = if scene.starts_with("probe") { 40.0 } else { 15.0 };
        // From another thread, so that it also ends a run whose main thread is stuck.
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs_f64(limit));
            println!("TIMEOUT");
            std::process::exit(3)
        });
        let model = UntypeUIModel::new_with(Arc::new(Stand), main_hop(), runtime.clone());
        model.set_show_settings_window(Some(Arc::new(|tab| println!("STAND settings window {tab:?}"))));
        if scene.starts_with("probe") {
            probe::run(&scene, &appearance, model, cx);
            return;
        }
        let for_patch = (scene.clone(), appearance.clone());
        set_main_scene(MainScene {
            patch: Some(Rc::new(move |state| patch(&for_patch.0, &for_patch.1, state))),
            primary_session_button_title: Some(match scene.as_str() {
                "main-warm" => "Stop Warm Session",
                "main-recording" => "Stop Recording",
                "main-finalizing" => "Stop Listening",
                _ => "Start Listening",
            }),
            reveal_secrets: scene == "credentials-revealed",
            show_credentials: scene == "onboarding-credentials",
        });
        cx.spawn(async move |cx| {
            show(&scene, model, cx).await;
            pause(cx, 200).await;
            finish();
        })
        .detach();
    });
}

async fn show(scene: &str, model: Arc<UntypeUIModel>, cx: &mut AsyncApp) {
    if scene.starts_with("main") {
        let compact = scene.starts_with("main-compact");
        // The compact window of the reference is 258 points tall.
        let bounds = compact.then(|| Bounds::new(point(px(1060.0), px(398.0)), size(px(440.0), px(260.0))));
        let opened = cx.update(|cx| open_main_window(model, MainWindowOptions { bounds, show: false }, cx));
        let (handle, view) = opened.await.expect("the main window");
        cx.update(|cx| {
            handle.update(cx, |_, window, cx| {
                let window = ns_window(window).unwrap();
                window.center();
                window.makeKeyAndOrderFront(None);
                cx.activate(true);
            })
        })
        .unwrap();
        if std::env::var_os("METRICS").is_some() {
            let _ = cx.update(|cx| handle.update(cx, |_, window, cx| metrics::run(window, cx)));
        }
        if scene == "main-long-open" {
            pause(cx, 300).await;
            cx.update(|cx| {
                let id = 0;
                view.update(cx, |view, cx| (0..3).for_each(|turn| view.toggle_section(id + turn, 0, cx)));
            });
        }
        announce(scene, handle, if scene == "main-onboarding" { 1600 } else { 900 }, cx).await;
        return;
    }
    let handle = open_backdrop(cx).await;
    let credentials = scene.starts_with("credentials");
    cx.update(|cx| {
        handle.update(cx, |_, window, cx| {
            if credentials { present_credentials(window, model, cx) } else { present_onboarding(window, model, cx) }
        })
    })
    .unwrap();
    announce(scene, handle, if scene == "onboarding-credentials" { 2300 } else { 1500 }, cx).await;
}

async fn open_backdrop(cx: &mut AsyncApp) -> AnyWindowHandle {
    let options = WindowOptions {
        titlebar: Some(TitlebarOptions { title: Some("untype Settings".into()), appears_transparent: true, traffic_light_position: None }),
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(850.0), px(300.0)), size(px(860.0), px(640.0))))),
        ..Default::default()
    };
    let opened = cx.update(|cx| gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| Backdrop)));
    let (handle, _) = opened.await.expect("the backdrop");
    cx.update(|cx: &mut App| {
        handle.update(cx, |_, window, cx| {
            let window = ns_window(window).unwrap();
            window.center();
            window.makeKeyAndOrderFront(None);
            cx.activate(true);
        })
    })
    .unwrap();
    pause(cx, 300).await;
    handle
}
