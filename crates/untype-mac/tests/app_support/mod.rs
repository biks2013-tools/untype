//! What the fixture tests of the app group share.
#![allow(dead_code)]

use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};

use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use serde_json::{Map, Value};
use untype_core::swift_compat::JSONDecodable;
use untype_mac::untype_menu_bar_controller::{AppActivation, AppWindow, AppWindowSpec, MakeAppWindow};
use untype_mac::untype_overlay_controller::ScreenInfo;
use untype_mac::untype_ui_settings::UntypeUISettings;

/// `fixtures/app_ui_group.json`: what the real Swift code of untype-s did
/// with stand-ins for its windows (macOS 27); see
/// test_scripts/swift-recorders/uistate.
pub static FIXTURE: LazyLock<Value> = LazyLock::new(|| {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/app_ui_group.json");
    let home = untype_core::untype_home::untype_home_directory();
    let text = std::fs::read_to_string(path).unwrap().replace("$HOME", home.to_str().unwrap());
    serde_json::from_str(&text).unwrap()
});

pub static SETTINGS: LazyLock<Vec<UntypeUISettings>> = LazyLock::new(|| {
    list(&FIXTURE["settings"]).iter().map(|value| UntypeUISettings::decode_json(value).unwrap()).collect()
});

/// The calls the stand-ins heard.
#[derive(Clone, Default)]
pub struct Log(Arc<Mutex<Vec<String>>>);

impl Log {
    pub fn add(&self, line: impl Into<String>) {
        self.0.lock().unwrap().push(line.into());
    }

    pub fn take(&self) -> Vec<String> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

pub fn list(value: &Value) -> &Vec<Value> {
    value.as_array().unwrap()
}

pub fn strings(value: &Value) -> Vec<String> {
    list(value).iter().map(|text| text.as_str().unwrap().to_string()).collect()
}

pub fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

/// `null` or a text.
pub fn optional(value: &Value) -> Option<&str> {
    value.as_str()
}

pub fn number(value: &Value) -> f64 {
    value.as_f64().unwrap()
}

pub fn rect(value: &Value) -> CGRect {
    CGRect::new(
        CGPoint::new(number(&value[0]), number(&value[1])),
        CGSize::new(number(&value[2]), number(&value[3])),
    )
}

pub fn same(found: f64, expected: &Value, what: &str) {
    let expected = number(expected);
    assert!((found - expected).abs() <= 1e-9 * expected.abs().max(1.0), "{what}: {found} is not {expected}");
}

/// Adds a step's changes to the state before it.
pub fn merge(state: &mut Map<String, Value>, changes: &Value) {
    for (key, value) in changes.as_object().unwrap() {
        state.insert(key.clone(), value.clone());
    }
}

/// As the recorder writes a rectangle.
pub fn written(rect: CGRect) -> String {
    format!("{:?},{:?},{:?},{:?}", rect.origin.x, rect.origin.y, rect.size.width, rect.size.height)
}

/// The screens of a layout; the last one is `NSScreen.main`.
pub fn screens(layout: usize) -> Vec<ScreenInfo> {
    list(&FIXTURE["overlay"]["layouts"][layout])
        .iter()
        .enumerate()
        .map(|(index, screen)| ScreenInfo {
            id: (layout * 10 + index + 1) as u32,
            frame: rect(&screen[0]),
            visible_frame: rect(&screen[1]),
        })
        .collect()
}

pub fn contains(rect: CGRect, point: CGPoint) -> bool {
    point.x >= rect.origin.x
        && point.x < rect.origin.x + rect.size.width
        && point.y >= rect.origin.y
        && point.y < rect.origin.y + rect.size.height
}

/// The stand-in for `NSApp`.
pub struct FakeApp {
    pub log: Log,
    pub active: Mutex<bool>,
    pub window: Mutex<Option<Arc<FakeWindow>>>,
}

impl FakeApp {
    pub fn new(log: &Log) -> Arc<Self> {
        Arc::new(Self { log: log.clone(), active: Mutex::new(false), window: Mutex::new(None) })
    }
}

impl AppActivation for FakeApp {
    fn activate_ignoring_other_apps(&self) {
        self.log.add("app.activate");
        *self.active.lock().unwrap() = true;
    }

    fn is_active(&self) -> bool {
        *self.active.lock().unwrap()
    }

    fn hide(&self) {
        self.log.add("app.hide");
        *self.active.lock().unwrap() = false;
    }

    fn terminate(&self) {
        self.log.add("app.terminate");
    }

    fn has_visible_titled_window(&self) -> bool {
        self.window.lock().unwrap().as_ref().is_some_and(|window| *window.visible.lock().unwrap())
    }
}

/// The stand-in for an `NSWindow`.
pub struct FakeWindow {
    pub number: usize,
    pub log: Log,
    pub visible: Mutex<bool>,
    /// A frame is kept under its name.
    pub kept: bool,
}

impl FakeWindow {
    pub fn new(number: usize, log: &Log, kept: bool) -> Arc<Self> {
        Arc::new(Self { number, log: log.clone(), visible: Mutex::new(false), kept })
    }

    fn add(&self, line: &str) {
        self.log.add(format!("w{}.{line}", self.number));
    }
}

impl AppWindow for FakeWindow {
    fn set_title(&self, title: &str) {
        self.add(&format!("title {title}"));
    }

    fn move_to_active_space(&self) {
        self.add("moveToActiveSpace");
    }

    fn make_key_and_order_front(&self) {
        self.add("makeKeyAndOrderFront");
        *self.visible.lock().unwrap() = true;
    }

    fn order_front_regardless(&self) {
        self.add("orderFront");
        *self.visible.lock().unwrap() = true;
    }

    fn order_out(&self) {
        self.add("orderOut");
        *self.visible.lock().unwrap() = false;
    }

    fn close(&self) {
        self.add("close");
        *self.visible.lock().unwrap() = false;
    }

    fn is_key_window(&self) -> bool {
        *self.visible.lock().unwrap()
    }

    fn set_frame_using_name(&self, name: &str) -> bool {
        self.add(&format!("setFrameUsingName {name}"));
        self.kept
    }

    fn set_frame_autosave_name(&self, name: &str) {
        self.add(&format!("autosave {name}"));
    }

    fn center(&self) {
        self.add("center");
    }
}

/// Makes window number 1, with its size and title in the log.
pub fn make_window(log: &Log) -> MakeAppWindow {
    let log = log.clone();
    Arc::new(move |spec: &AppWindowSpec| {
        log.add(format!("w1.make {:?}x{:?}", spec.width, spec.height));
        log.add(format!("w1.title {}", spec.title));
        FakeWindow::new(1, &log, false)
    })
}

/// Defaults of a domain of its own, emptied. The name is a path, so that its
/// file is in the temporary folder and not in ~/Library/Preferences.
pub fn defaults(name: &str) -> objc2::rc::Retained<objc2_foundation::NSUserDefaults> {
    use objc2::AnyThread as _;
    let file = std::env::temp_dir().join(format!("untype.tests.{name}.{}", std::process::id()));
    let name = objc2_foundation::NSString::from_str(file.to_str().unwrap());
    let defaults =
        objc2_foundation::NSUserDefaults::initWithSuiteName(objc2_foundation::NSUserDefaults::alloc(), Some(&name))
            .unwrap();
    defaults.removePersistentDomainForName(&name);
    defaults
}

/// Forgets the domain of [`defaults`].
pub fn forget_defaults(name: &str) {
    defaults(name);
}

type Block = Box<dyn FnOnce() + Send>;

/// A main queue that is run when the test says so.
#[derive(Clone, Default)]
pub struct Queue(Arc<Mutex<Vec<Block>>>);

impl Queue {
    pub fn hop(&self) -> untype_mac::main_queue::MainHop {
        let queue = self.0.clone();
        Arc::new(move |block| queue.lock().unwrap().push(block))
    }

    pub fn drain(&self) {
        loop {
            let next = {
                let mut blocks = self.0.lock().unwrap();
                if blocks.is_empty() { None } else { Some(blocks.remove(0)) }
            };
            match next {
                Some(block) => block(),
                None => return,
            }
        }
    }

    /// Lets the main queue and the tasks of a one-thread runtime run until
    /// they wait for something else.
    pub async fn settle(&self) {
        for _ in 0..100 {
            self.drain();
            tokio::task::yield_now().await;
        }
    }
}
