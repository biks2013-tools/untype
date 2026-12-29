//! See `../app_press_to_deliver.rs`.

#[path = "../../../untype-mac/tests/ui_model_support/mod.rs"]
mod ui_model_support;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use futures_util::FutureExt as _;
use objc2::rc::Retained;
use objc2::runtime::NSObjectProtocol as _;
use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSEventType, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask, NSWorkspace};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSProcessInfo, NSString, NSUserDefaults};
use serde_json::json;
use ui_model_support::{Player, StepRecord};
use untype::app::caret_indicator::GpuiCaretSystem;
use untype::app::launcher::{LaunchEnvironment, UntypeAppDelegate, run_application};
use untype::app::main_thread::main_thread;
use untype::app::overlay_system::GpuiOverlaySystem;
use untype::shell::after_delay_in_common_modes;
use untype_core::resolved_config::{InteractionMode, MarkerConfig, OperatorState, TranslationPolicy};
use untype_core::transcription_session_types::{
    AudioSourceEventHandlers, RuntimeAudioSource, RuntimeTranscriber, TranscriberEventHandlers,
};
use untype_mac::focused_input_delivery::FocusedInputDeliveryResult;
use untype_mac::live_focused_input_typer::LiveInputReconciliation;
use untype_mac::observable::ObserverToken;
use untype_mac::release_latency_logger::{ReleaseLatencyLogRecord, ReleaseLatencyLogWriting};
use untype_mac::transcription_session_runtime::{TranscriptionSessionRuntime, TranscriptionSessionRuntimeOptions};
use untype_mac::untype_menu_bar_controller::UntypeMenuBarController;
use untype_mac::untype_ui_model::UntypeUILayoutPatch;
use untype_mac::untype_ui_settings::{UntypeOverlayPosition, UntypeUISettingsPatch};
use untype_mac::untype_overlay_controller::{
    Cancel, CaretFound, CaretIndicatorPanel, CaretIndicatorSystem, NamingKeys, OverlayPanel, OverlaySystem, ScreenInfo,
    UntypeOnboardingView, UntypeOverlayController,
};
use untype_mac::untype_runtime_factory::UITranscriptRenderer;
use untype_mac::voice_agent_protocol_controller::VoiceAgentProtocolController;

// ---- the stand-ins of crates/untype-mac/tests/untype_ui_model_runtime_tests.rs ----

#[derive(Default)]
struct Microphone(Mutex<Option<AudioSourceEventHandlers>>);

#[async_trait::async_trait]
impl RuntimeAudioSource for Microphone {
    async fn start(&self, handlers: AudioSourceEventHandlers) -> anyhow::Result<()> {
        *self.0.lock().unwrap() = Some(handlers);
        Ok(())
    }
    async fn stop(&self) -> anyhow::Result<()> {
        Ok(())
    }
}

#[derive(Default)]
struct Provider {
    handlers: Mutex<Option<TranscriberEventHandlers>>,
    heard: Mutex<Vec<Bytes>>,
}

#[async_trait::async_trait]
impl RuntimeTranscriber for Provider {
    fn set_handlers(&self, handlers: TranscriberEventHandlers) {
        *self.handlers.lock().unwrap() = Some(handlers);
    }
    async fn start(&self) -> anyhow::Result<()> {
        Ok(())
    }
    async fn push_audio(&self, pcm: Bytes) -> anyhow::Result<()> {
        self.heard.lock().unwrap().push(pcm);
        Ok(())
    }
    async fn commit(&self) -> anyhow::Result<()> {
        Ok(())
    }
    async fn stop(&self) -> anyhow::Result<()> {
        Ok(())
    }
}

#[derive(Default)]
struct Latency(Mutex<Vec<ReleaseLatencyLogRecord>>);

impl ReleaseLatencyLogWriting for Latency {
    fn append(&self, record: &ReleaseLatencyLogRecord) -> anyhow::Result<()> {
        self.0.lock().unwrap().push(record.clone());
        Ok(())
    }
}

/// The real overlay panel and the real mouse poll, with a mouse of the test's own.
struct Overlay {
    mouse: Mutex<CGPoint>,
}

struct NoKeys;

impl NamingKeys for NoKeys {
    fn start(&self) -> bool {
        false
    }
    fn stop(&self) {}
}

impl OverlaySystem for Overlay {
    fn make_panel(&self, controller: &Arc<UntypeOverlayController>, size: CGSize) -> Arc<dyn OverlayPanel> {
        // How long the overlay needs to be on screen.
        fn wait(asked: std::time::Instant) {
            if overlay_panel().is_some() {
                println!("TIME overlay on screen {:.1} ms after it was asked for", asked.elapsed().as_secs_f64() * 1000.0);
            } else {
                untype_mac::main_queue::dispatch_main_after(0.001, move || wait(asked));
            }
        }
        wait(std::time::Instant::now());
        GpuiOverlaySystem.make_panel(controller, size)
    }
    fn mouse_location(&self) -> CGPoint {
        *self.mouse.lock().unwrap()
    }
    fn screens(&self) -> Vec<ScreenInfo> {
        GpuiOverlaySystem.screens()
    }
    fn main_screen(&self) -> Option<ScreenInfo> {
        GpuiOverlaySystem.main_screen()
    }
    /// No key tap.
    fn make_naming_keys(&self, _: Arc<dyn Fn(bool) + Send + Sync>) -> Option<Arc<dyn NamingKeys>> {
        Some(Arc::new(NoKeys))
    }
}

/// The real indicator panel at a caret the test makes up: the app in front is not asked.
struct Caret;

impl CaretIndicatorSystem for Caret {
    fn make_panel(&self) -> Arc<dyn CaretIndicatorPanel> {
        GpuiCaretSystem.make_panel()
    }
    fn screens(&self) -> Vec<ScreenInfo> {
        GpuiCaretSystem.screens()
    }
    fn follow_caret(&self, found: CaretFound) -> Cancel {
        let caret = CGRect::new(CGPoint::new(600.0, 400.0), CGSize::new(2.0, 18.0));
        untype_mac::main_queue::dispatch_main(move || found(Some(caret)));
        Arc::new(|| {})
    }
}

// ---- what is looked at ----

fn front() -> i32 {
    NSWorkspace::sharedWorkspace().frontmostApplication().map_or(0, |app| app.processIdentifier())
}

/// The panels of this app that are on screen, by their size.
fn panel(width: f64, height: Option<f64>) -> Option<Retained<NSWindow>> {
    NSApplication::sharedApplication(main_thread()).windows().iter().find(|window| {
        let size = window.frame().size;
        window.isVisible() && window.isKindOfClass(objc2::class!(NSPanel)) && size.width == width && height.is_none_or(|height| size.height == height)
    })
}

fn overlay_panel() -> Option<Retained<NSWindow>> {
    panel(274.0, Some(84.0))
}

struct Test {
    player: Player,
    delegate: Rc<UntypeAppDelegate>,
    system: Arc<Overlay>,
    microphone: Arc<Microphone>,
    provider: Arc<Provider>,
    latency: Arc<Latency>,
    /// Every change of the overlay's phase and card, and every line of the stand-ins, in order.
    story: Arc<Mutex<Vec<String>>>,
    front: i32,
    checks: usize,
    first_panel: isize,
    before: CGRect,
    defaults: Retained<NSUserDefaults>,
    _phases: ObserverToken,
    /// What the next part waits for.
    awaited: Option<(&'static str, fn(&Test) -> bool)>,
}

impl Test {
    fn step(&mut self, step: serde_json::Value) -> StepRecord {
        let record = self.player.step(step);
        self.story.lock().unwrap().extend(record.log.iter().cloned());
        record
    }

    fn check(&mut self, what: &str, holds: bool) {
        self.checks += 1;
        println!("RESULT {} {what}", if holds { "ok" } else { "FAILED" });
        if !holds {
            println!("STORY {:#?}", self.story.lock().unwrap());
            for window in NSApplication::sharedApplication(main_thread()).windows() {
                println!("WINDOW {:?} visible={} level={} style={} {:?}", window.title().to_string(), window.isVisible(), window.level(), window.styleMask().0, window.frame());
            }
            finish(1);
        }
    }

    /// What must hold at every moment.
    fn watch(&mut self, moment: &str) {
        let now = front();
        self.check(&format!("{moment}: the app in front is still {}", self.front), now == self.front);
        self.check(&format!("{moment}: untype did not come to the front"), now != std::process::id() as i32);
        if let Some(overlay) = overlay_panel() {
            self.check(&format!("{moment}: the overlay is not key or main and cannot be"), {
                !overlay.isKeyWindow() && !overlay.isMainWindow() && !overlay.canBecomeKeyWindow() && !overlay.canBecomeMainWindow()
            });
        }
    }

    fn speak(&self, sound: &Bytes) -> Option<Bytes> {
        let handlers = self.microphone.0.lock().unwrap().clone().unwrap();
        self.player.runtime().block_on((handlers.audio)(sound.clone()));
        self.provider.heard.lock().unwrap().pop()
    }

    /// The speech provider hears words, and a second passes on the model's clock (a press that is
    /// shorter is a tap).
    fn say(&mut self, words: &str) {
        let handlers = self.provider.handlers.lock().unwrap().clone().unwrap();
        (handlers.partial)(words.split(' ').next().unwrap().to_string());
        self.player.runtime().block_on((handlers.r#final)(words.to_string()));
        self.step(json!({"op": "advance", "s": 1}));
    }

    fn story_has(&self, lines: &[&str]) -> bool {
        let story = self.story.lock().unwrap();
        let mut rest = story.iter();
        lines.iter().all(|line| rest.any(|told| told.starts_with(line)))
    }
}

type Scene = (f64, fn(&mut Test));

fn overlay_is_shown(_: &Test) -> bool {
    overlay_panel().is_some()
}

fn overlay_is_gone(_: &Test) -> bool {
    overlay_panel().is_none() && panel(44.0, Some(14.0)).is_none()
}

fn pop_up_is_open(test: &Test) -> bool {
    test.delegate.push_to_act.is_visible() && panel(440.0, None).is_some_and(|pop_up| pop_up.isKeyWindow())
}

/// The seconds to wait before each part, and the part.
fn scenes() -> VecDeque<Scene> {
    VecDeque::from([
        (1.0, (|test| {
            test.watch("launched");
            test.check("nothing of the overlay is on screen at launch", overlay_panel().is_none());
            let events = test.player.model().state().events;
            test.check("the version is the first line of the launch", events.iter().any(|line| line.starts_with("diagnostic.info: [untype] running untype ")));
            test.check("the session is warm", test.player.model().state().capture_state == "warm");
            test.check("a warm session sends silence", test.speak(&Bytes::from_static(&[1, 2, 3, 4])) == Some(Bytes::from_static(&[0; 4])));
        }) as fn(&mut Test)),
        (0.1, |test| {
            let pressed = test.step(json!({"op": "press", "source": "event-tap"}));
            test.check("a press records", pressed.state["capture"] == "recording");
            test.check("the gate is open: the sound itself is sent", test.speak(&Bytes::from_static(&[1, 2, 3, 4])) == Some(Bytes::from_static(&[1, 2, 3, 4])));
            test.say("hello there");
            test.awaited = Some(("the overlay comes", overlay_is_shown));
        }),
        (0.4, |test| {
            test.watch("recording");
            let panel = overlay_panel();
            test.check("the overlay is on screen", panel.is_some());
            let panel = panel.unwrap();
            test.first_panel = panel.windowNumber();
            test.check("at the level of the status bar, on every Space, letting clicks through", {
                panel.level() == 25 && panel.collectionBehavior().0 == 337 && panel.styleMask().0 == 128 && panel.ignoresMouseEvents()
            });
            test.check("it stays when untype is not active", !panel.hidesOnDeactivate());
            let icon = test.delegate.menu_bar_item.button().and_then(|button| button.image()).and_then(|image| image.accessibilityDescription());
            test.check("the menu-bar icon says it records", icon.is_some_and(|text| text.to_string() == "untype, recording"));
            // The mouse on the first chip: the 30 Hz poll sees it.
            let chip = test.delegate.overlay.chip_frame("R").unwrap();
            let frame = panel.frame();
            *test.system.mouse.lock().unwrap() =
                CGPoint::new(frame.origin.x + chip.origin.x + 5.0, frame.origin.y + frame.size.height - chip.origin.y - 5.0);
            test.awaited = Some(("the mouse poll sees the chip", |_| overlay_panel().is_some_and(|panel| !panel.ignoresMouseEvents())));
        }),
        (0.3, |test| {
            test.watch("the mouse on a chip");
            let state = test.delegate.overlay.state();
            test.check("the chip is hovered", state.hovered_chip.as_deref() == Some("R") && state.pointer_inside);
            test.check("the panel takes the mouse there", !overlay_panel().unwrap().ignoresMouseEvents());
            *test.system.mouse.lock().unwrap() = CGPoint::new(1.0, 1.0);
            test.awaited = Some(("and that the mouse is gone", |_| overlay_panel().is_some_and(|panel| panel.ignoresMouseEvents())));
        }),
        (0.3, |test| {
            test.check("and lets it through again elsewhere", overlay_panel().unwrap().ignoresMouseEvents());
            let released = test.step(json!({"op": "release", "source": "event-tap"}));
            test.check("the release closes the gate", released.state["gate"] == "false");
            test.check("silence again", test.speak(&Bytes::from_static(&[1, 2, 3, 4])) == Some(Bytes::from_static(&[0; 4])));
            test.check("the overlay finalizes", test.delegate.overlay.phase() == "finalizing");
            // Nothing is delivered before the model's clock goes on.
            test.awaited = Some(("the processing line comes to the caret", |_| panel(44.0, Some(14.0)).is_some()));
        }),
        (0.4, |test| {
            test.watch("finalizing");
            let line = panel(44.0, Some(14.0));
            test.check("the processing line is at the caret", line.is_some());
            let line = line.unwrap();
            test.check("it never takes the mouse or the keyboard", line.ignoresMouseEvents() && !line.canBecomeKeyWindow());
            test.check("the overlay steps back", overlay_panel().is_none_or(|overlay| overlay.alphaValue() == 0.0));
            // The pauses of the delivery are on the model's clock.
            let delivered = test.step(json!({"op": "advance", "s": 1}));
            test.check("the text went to the field", delivered.log.contains(&"typer reconcile hello there".to_string()));
            test.check("the session is warm again", delivered.state["capture"] == "warm");
        }),
        (0.1, |test| {
            let records = test.latency.0.lock().unwrap().clone();
            test.check("one release in the latency log, focused_input.ok", {
                records.len() == 1 && records[0].trigger == "ui-hotkey-release" && records[0].focused_input.ok == Some(true)
            });
            test.check("in order: recording, typed, finalizing, delivered", test.story_has(&[
                "overlay phase recording",
                "typer final hello there",
                "overlay phase finalizing",
                "typer reconcile hello there",
            ]));
            test.awaited = Some(("the overlay goes", overlay_is_gone));
        }),
        (1.6, |test| {
            test.watch("after the turn");
            test.check("the overlay and the processing line are gone", overlay_panel().is_none() && panel(44.0, Some(14.0)).is_none());
            test.step(json!({"op": "press", "source": "event-tap"}));
            test.awaited = Some(("the overlay comes again", overlay_is_shown));
        }),
        (0.4, |test| {
            test.watch("the next turn");
            let panel = overlay_panel();
            test.check("the overlay is there again, in a new panel", panel.is_some_and(|panel| panel.windowNumber() != test.first_panel));
            test.say("and again");
            test.step(json!({"op": "release", "source": "event-tap"}));
        }),
        (0.3, |test| {
            test.step(json!({"op": "advance", "s": 1}));
            test.awaited = Some(("and goes again", overlay_is_gone));
        }),
        (1.6, |test| {
            test.check("and gone", overlay_panel().is_none());
            // A notice: Push-to-Act with nothing selected, no field and no prompt.
            test.step(json!({"op": "cfg", "set": {"ax": "nothing"}}));
            test.step(json!({"op": "selection", "source": "event-tap"}));
            test.awaited = Some(("a notice comes", overlay_is_shown));
        }),
        (0.4, |test| {
            test.watch("a notice");
            let notice = test.delegate.overlay.state().notice;
            test.check(&format!("the overlay says why nothing happens: {notice:?}"), notice.is_some());
            test.check("on screen", overlay_panel().is_some());
            // Push-to-Act on a selection.
            test.step(json!({"op": "cfg", "set": {"ax": "selected:Please find attached the revised offer."}}));
            test.step(json!({"op": "selection", "source": "event-tap"}));
            test.awaited = Some(("Push-to-Act comes", pop_up_is_open));
        }),
        (0.6, |test| {
            test.watch("Push-to-Act is open");
            test.check("the pop-up is open", test.delegate.push_to_act.is_visible());
            let pop_up = panel(440.0, None);
            test.check("on screen, key, never main, at the level of a modal panel", pop_up.is_some_and(|pop_up| {
                pop_up.isKeyWindow() && !pop_up.isMainWindow() && !pop_up.canBecomeMainWindow() && pop_up.level() == 8
            }));
            test.delegate.push_to_act.cancel();
            test.awaited = Some(("and goes", |_| panel(440.0, None).is_none()));
        }),
        (0.4, |test| {
            test.watch("Push-to-Act is cancelled");
            test.check("the pop-up is gone", panel(440.0, None).is_none() && !test.delegate.push_to_act.is_visible());
            let ran = test.story_has(&["selection run"]);
            test.check("nothing ran", !ran);
            test.step(json!({"op": "selection", "source": "event-tap"}));
            test.awaited = Some(("Push-to-Act comes", pop_up_is_open));
        }),
        (0.6, |test| {
            test.check("the pop-up opens again", panel(440.0, None).is_some());
            // A push-to-talk press goes before an open pop-up.
            test.step(json!({"op": "press", "source": "event-tap"}));
            test.awaited = Some(("the overlay takes its place", |_| overlay_panel().is_some() && panel(440.0, None).is_none()));
        }),
        (0.5, |test| {
            test.watch("a press while the pop-up is open");
            test.check("the pop-up is gone and the turn records", {
                panel(440.0, None).is_none() && test.player.model().state().capture_state == "recording" && overlay_panel().is_some()
            });
            test.say("and again");
            test.step(json!({"op": "release", "source": "event-tap"}));
        }),
        (0.3, |test| {
            test.step(json!({"op": "advance", "s": 1}));
        }),
        (0.3, |test| {
            println!("RESULT {} checks", test.checks);
            finish(0);
        }),
    ])
}

/// A mouse or key event for one window of this app, given to it as AppKit does. Nothing is posted
/// to the system.
fn send_mouse(window: &NSWindow, kind: NSEventType, clicks: isize) {
    let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        kind, CGPoint::new(5.0, 5.0), NSEventModifierFlags::empty(), 0.0, window.windowNumber(), None, 0, clicks, 1.0,
    );
    window.sendEvent(&event.unwrap());
}

fn send_key(window: &NSWindow, characters: &str, code: u16) {
    let characters = NSString::from_str(characters);
    let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        NSEventType::KeyDown, CGPoint::new(0.0, 0.0), NSEventModifierFlags::empty(), 0.0, window.windowNumber(), None, &characters, &characters, false, code,
    );
    window.sendEvent(&event.unwrap());
}

/// `SCENARIO=input`: the overlay is dragged and put back, and Push-to-Act is used with its keys.
fn input_scenes() -> VecDeque<Scene> {
    const START: CGPoint = CGPoint::new(400.0, 300.0);
    VecDeque::from([
        (0.5, (|test| {
            test.player.model().set_overlay_position(Some(UntypeOverlayPosition::new(START.x, START.y)));
            test.player.model().update(UntypeUISettingsPatch { overlay_always_visible: Some(true), ..Default::default() });
            test.delegate.overlay.apply_always_visible();
            test.awaited = Some(("the overlay stays on screen", overlay_is_shown));
        }) as fn(&mut Test)),
        (0.5, |test| {
            let (overlay, frame) = (test.delegate.overlay.clone(), overlay_panel().unwrap().frame());
            test.check(&format!("at its saved place: {frame:?}"), frame.origin == START);
            let chip = overlay.chip_frame("R").unwrap();
            *test.system.mouse.lock().unwrap() =
                CGPoint::new(frame.origin.x + chip.origin.x + 5.0, frame.origin.y + frame.size.height - chip.origin.y - 5.0);
            test.awaited = Some(("the tray opens", |test| test.delegate.overlay.state().tray_open));
        }),
        (0.4, |test| {
            // The first corner of the tray that is no control.
            *test.system.mouse.lock().unwrap() = CGPoint::new(START.x + 4.0, START.y + 80.0);
            test.awaited = Some(("the mouse is on the tray itself", |test| {
                test.delegate.overlay.state().hovered_chip.as_deref() == Some(UntypeOverlayController::HANDLE_KEY)
            }));
        }),
        (0.2, |test| {
            let panel = overlay_panel().unwrap();
            test.check("the panel takes the mouse", !panel.ignoresMouseEvents());
            send_mouse(&panel, NSEventType::LeftMouseDown, 1);
            for step in 1..=10 {
                *test.system.mouse.lock().unwrap() =
                    CGPoint::new(START.x + 4.0 + 12.0 * f64::from(step), START.y + 80.0 + 7.0 * f64::from(step));
                send_mouse(&panel, NSEventType::LeftMouseDragged, 1);
            }
            test.awaited = Some(("the overlay follows the mouse", |_| overlay_panel().is_some_and(|panel| panel.frame().origin == CGPoint::new(520.0, 370.0))));
        }),
        (0.1, |test| {
            send_mouse(&overlay_panel().unwrap(), NSEventType::LeftMouseUp, 1);
            test.awaited = Some(("the new place is kept", |test| {
                test.player.model().settings().overlay_position == Some(UntypeOverlayPosition::new(520.0, 370.0))
            }));
        }),
        (0.4, |test| {
            test.watch("dragged");
            send_mouse(&overlay_panel().unwrap(), NSEventType::LeftMouseDown, 2);
            test.awaited = Some(("a double-click puts it back", |test| {
                test.player.model().settings().overlay_position.is_none()
                    && overlay_panel().is_some_and(|panel| panel.frame().origin != CGPoint::new(520.0, 370.0))
            }));
        }),
        (0.2, |test| {
            *test.system.mouse.lock().unwrap() = CGPoint::new(1.0, 1.0);
            test.step(json!({"op": "cfg", "set": {"ax": "selected:Please find attached the revised offer."}}));
            test.step(json!({"op": "selection", "source": "event-tap"}));
            test.awaited = Some(("Push-to-Act comes", pop_up_is_open));
        }),
        (0.4, |test| {
            let pop_up = panel(440.0, None).unwrap();
            send_key(&pop_up, "\u{1b}", 53);
            test.awaited = Some(("Escape closes it", |_| panel(440.0, None).is_none()));
        }),
        (0.2, |test| {
            test.watch("after the keys");
            println!("RESULT {} checks", test.checks);
            finish(0);
        }),
    ])
}

/// `SCENARIO=finder`: a file is shown in Finder from inside a GPUI update, as a click does it, while
/// GPUI has work of its own waiting. Finder's answer is waited for in a nested event loop: when the
/// call is made at once, that work finds the app borrowed and ends it.
fn finder_scenes() -> VecDeque<Scene> {
    thread_local!(static RAN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    VecDeque::from([
        (0.5, (|test| {
            let file = std::env::current_exe().unwrap();
            untype::app::main_thread::with_app(|cx| {
                cx.spawn(async |cx| cx.update(|_| RAN.with(|ran| ran.set(true)))).detach();
                untype_mac::workspace::reveal(&file);
            });
            test.awaited = Some(("GPUI's own work ran", |_| RAN.with(std::cell::Cell::get)));
        }) as fn(&mut Test)),
        (2.0, |test| {
            test.check("the app goes on after Finder answered", true);
            println!("RESULT {} checks", test.checks);
            finish(0);
        }),
    ])
}

/// The main window: shown by its rule, hidden by closing it, its frame and its size kept, the compact
/// layout and back; the dropdown.
fn window_scenes() -> VecDeque<Scene> {
    fn main_window(test: &Test) -> Retained<NSWindow> {
        test.delegate.window.host().ns_window().expect("the main window is open")
    }
    fn flag(test: &Test) -> bool {
        test.defaults.boolForKey(&NSString::from_str(UntypeMenuBarController::WINDOW_OPEN_DEFAULTS_KEY))
    }
    VecDeque::from([
        (1.0, (|test| {
            let window = main_window(test);
            test.check("the main window is made and not shown", !window.isVisible());
            let bar = NSApplication::sharedApplication(main_thread()).mainMenu().unwrap();
            let titles: Vec<String> = (0..bar.numberOfItems())
                .filter_map(|index| bar.itemAtIndex(index)?.submenu())
                .map(|menu| format!("{} {}", menu.title(), menu.numberOfItems()))
                .collect();
            println!("RESULT ok menus {titles:?}");
            test.check("the menu bar has four menus", titles.len() == 4);
            test.delegate.show_main_window("history");
        }) as fn(&mut Test)),
        (0.8, |test| {
            let window = main_window(test);
            test.check("shown, on the active Space", window.isVisible() && window.collectionBehavior().contains(NSWindowCollectionBehavior::MoveToActiveSpace));
            test.check("untype came to the front with it", NSApplication::sharedApplication(main_thread()).isActive() && window.isKeyWindow());
            test.check("remembered as open", flag(test));
            test.check("under the name of the Swift app", window.frameAutosaveName().to_string() == UntypeMenuBarController::WINDOW_FRAME_AUTOSAVE_NAME);
            let smallest = window.contentMinSize();
            println!("RESULT ok frame {:?} layout {:?} smallest {smallest:?}", window.frame().size, window.contentLayoutRect().size);
            window.setContentSize(CGSize::new(1000.0, 720.0));
        }),
        (0.4, |test| {
            let layout = main_window(test).contentLayoutRect().size;
            let settings = test.player.model().settings();
            println!("RESULT ok layout {layout:?}, kept {} x {}", settings.window_width, settings.window_height);
            test.check("the size under the title bar is kept in the settings", (settings.window_width, settings.window_height) == (layout.width, layout.height));
            let name = format!("NSWindow Frame {}", UntypeMenuBarController::WINDOW_FRAME_AUTOSAVE_NAME);
            test.check("and the frame in the defaults", test.defaults.stringForKey(&NSString::from_str(&name)).is_some());
            test.before = main_window(test).frame();
            test.player.model().update_layout(UntypeUILayoutPatch { compact_window: Some(true), ..Default::default() });
        }),
        (1.0, |test| {
            let window = main_window(test);
            let (before, now) = (test.before, window.frame());
            println!("RESULT ok compact: {before:?} -> {now:?}");
            test.check("compact: 440 x 260", window.contentRectForFrameRect(now).size == CGSize::new(440.0, 260.0));
            let kept = test.player.model().settings();
            test.check("a compact size is not kept", kept.window_width == 1000.0);
            // History leaves the compact layout, which has no tabs.
            test.delegate.show_main_window("history");
        }),
        (1.0, |test| {
            let window = main_window(test);
            let settings = test.player.model().settings();
            println!("RESULT ok normal again: {:?}, kept {} x {}", window.frame(), settings.window_width, settings.window_height);
            test.check("the normal layout again", !settings.compact_window && window.frame().size.width == 1000.0);
            window.performClose(None);
        }),
        (0.5, |test| {
            test.check("closed: hidden, not gone", !main_window(test).isVisible());
            test.check("remembered as closed", !flag(test));
            test.delegate.menu_bar.show_window();
        }),
        (0.6, |test| {
            test.check("and shown again", main_window(test).isVisible());
            main_window(test).performClose(None);
            // As a view asks for it: while GPUI is in use.
            untype::app::main_thread::with_app(|_| test.player.model().show_settings_window(Some("speech")));
            test.awaited = Some(("the Settings window opens at its tab", |test| {
                test.player.model().state().settings_tab == "speech" && titled_windows() == ["untype Settings"]
            }));
        }),
        (0.1, |test| {
            let settings = NSApplication::sharedApplication(main_thread()).windows().iter().find(|window| window.title().to_string() == "untype Settings").unwrap();
            settings.performClose(None);
            test.awaited = Some(("closed, it goes back to its first pane", |test| {
                titled_windows().is_empty() && test.player.model().state().settings_tab == "general"
            }));
        }),
        (0.1, |test| {
            untype::app::main_thread::with_app(|_| {
                let model = test.player.model();
                model.show_transcription_window();
                model.show_assistant_window();
            });
            test.delegate.update_window.show();
            test.awaited = Some(("the three tool windows open, two of them asked for from inside GPUI", |_| titled_windows().len() == 3));
        }),
        (0.3, |test| {
            let shown = titled_windows();
            println!("RESULT ok {shown:?}");
            for window in NSApplication::sharedApplication(main_thread()).windows().iter().filter(|window| shown.contains(&window.title().to_string())) {
                window.performClose(None);
            }
            test.awaited = Some(("and close", |_| titled_windows().is_empty()));
        }),
        (0.1, |test| {
            test.delegate.menu_bar.status_item_clicked(false, false);
        }),
        (0.1, |test| {
            test.awaited = Some(DROPDOWN_OPENS);
        }),
        (0.1, |test| {
            test.delegate.menu_bar.choose_history();
            test.awaited = Some(("History opens the window and closes the dropdown", |test| {
                main_window(test).isVisible() && !test.delegate.menu_bar_item.popover().unwrap().is_shown()
            }));
        }),
        // Longer than the fade: nothing that comes late may hide the app.
        (0.9, |test| {
            let app = NSApplication::sharedApplication(main_thread());
            test.check("untype stays, with its window", app.isActive() && !app.isHidden());
            main_window(test).performClose(None);
            test.delegate.menu_bar.status_item_clicked(false, false);
        }),
        (0.1, |test| {
            test.awaited = Some(DROPDOWN_OPENS);
        }),
        (0.1, |test| {
            // A click on the icon while it is open.
            test.delegate.menu_bar.status_item_clicked(false, false);
            test.awaited = Some(("closed; with no window open, the front goes back", |test| {
                let app = NSApplication::sharedApplication(main_thread());
                !test.delegate.menu_bar_item.popover().unwrap().is_shown() && (app.isHidden() || !app.isActive())
            }));
        }),
        (0.1, |test| {
            println!("RESULT {} checks", test.checks);
            finish(0);
        }),
    ])
}

/// How long the overlay needs, with nothing else to do.
fn latency_scenes() -> VecDeque<Scene> {
    let show: fn(&mut Test) = |test| test.delegate.overlay.show("recording");
    let hide: fn(&mut Test) = |test| test.delegate.overlay.hide_now();
    let mut scenes = VecDeque::new();
    for _ in 0..6 {
        scenes.push_back((0.7, show));
        scenes.push_back((0.7, hide));
    }
    scenes.push_back((0.3, |_| finish(0)));
    scenes
}

const DROPDOWN_OPENS: (&str, fn(&Test) -> bool) =
    ("the dropdown opens", |test| test.delegate.menu_bar_item.popover().is_some_and(|popover| popover.is_shown()));

/// The titles of the ordinary windows on screen.
fn titled_windows() -> Vec<String> {
    let windows = NSApplication::sharedApplication(main_thread()).windows();
    windows
        .iter()
        .filter(|window| window.isVisible() && (window.level() == 0 || window.level() == 3) && window.styleMask().contains(NSWindowStyleMask::Titled))
        .map(|window| window.title().to_string())
        .collect()
}

fn run_scenes(test: Rc<RefCell<Test>>, mut scenes: VecDeque<Scene>) {
    let Some((seconds, scene)) = scenes.pop_front() else { return };
    after_delay_in_common_modes(seconds, move || {
        scene(&mut test.borrow_mut());
        let awaited = test.borrow_mut().awaited.take();
        match awaited {
            Some((what, holds)) => wait(test, scenes, what, holds, std::time::Instant::now()),
            None => run_scenes(test, scenes),
        }
    });
}

/// Goes on when `holds`; fails when it does not within two seconds. The slowest of them, a
/// dropdown that fades and gives the front back, took 0.8 s.
fn wait(test: Rc<RefCell<Test>>, scenes: VecDeque<Scene>, what: &'static str, holds: fn(&Test) -> bool, since: std::time::Instant) {
    let now = holds(&test.borrow());
    if now || since.elapsed().as_secs() >= 2 {
        println!("TIME {what}: {:.0} ms", since.elapsed().as_secs_f64() * 1000.0);
        test.borrow_mut().check(what, now);
        return run_scenes(test, scenes);
    }
    after_delay_in_common_modes(0.02, move || wait(test, scenes, what, holds, since));
}

const SUITE: &str = "app_press_to_deliver";

/// The defaults are not in the test's home but in the user's Library, under this process' name.
fn empty_defaults() {
    let name = NSProcessInfo::processInfo().processName();
    assert!(name.to_string().starts_with(SUITE), "not the domain of this test: {name}");
    let defaults = NSUserDefaults::standardUserDefaults();
    defaults.removePersistentDomainForName(&name);
    defaults.synchronize();
}

fn finish(code: i32) -> ! {
    empty_defaults();
    std::process::exit(code);
}

pub fn main() {
    let home = std::env::var("CFFIXED_USER_HOME").unwrap_or_default();
    assert!(home.contains("untype-ui-model"), "set CFFIXED_USER_HOME to a new folder with `untype-ui-model` in its name");
    empty_defaults();
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let _entered = runtime.enter();

    let mut player = Player::new(&home, &json!({"name": "app shell"}));
    let (microphone, provider, latency) =
        (Arc::new(Microphone::default()), Arc::new(Provider::default()), Arc::new(Latency::default()));
    let (mic, stt, log) = (microphone.clone(), provider.clone(), latency.clone());
    player.set_make(Arc::new(move |options| {
        let renderer = UITranscriptRenderer::new(options.transcript.clone());
        let focused = options.clone();
        let controller = VoiceAgentProtocolController::new(
            InteractionMode::Dictation,
            Arc::new(renderer),
            &MarkerConfig::new("command", "command send", vec![], "command cancel", "literal phrase"),
            OperatorState::new(false, false, false, true),
            TranslationPolicy::Opposite,
        )
        .with_turn_context(options.turn_context.clone())
        .with_focused_input_writer(Some(Arc::new(move |text| {
            let focused = focused.clone();
            async move {
                (focused.focused_input_preparation)().await;
                (focused.focused_input_sentence_delivery)(text.clone()).await;
                let reconciled = (focused.focused_input_reconciliation)(text).await;
                assert_eq!(reconciled, LiveInputReconciliation::Completed);
                (focused.focused_input_completion)(true).await;
                Ok(FocusedInputDeliveryResult::success("live-typed"))
            }
            .boxed()
        })));
        TranscriptionSessionRuntime::new(
            mic.clone(),
            stt.clone(),
            Arc::new(controller),
            TranscriptionSessionRuntimeOptions {
                audio_gate: options.audio_gate.clone(),
                emit: options.event_sink.clone(),
                release_latency_logger: Some(log.clone()),
                stt_provider_label: "soniox".to_string(),
                ..Default::default()
            },
        )
    }));

    let system = Arc::new(Overlay { mouse: Mutex::new(CGPoint::new(1.0, 1.0)) });
    let defaults = NSUserDefaults::standardUserDefaults();
    // The window for the setup is not for this test.
    UntypeOnboardingView::mark_skipped(&defaults, jiff::Timestamp::now());
    let model = player.model().clone();
    let in_front = front();
    let environment = LaunchEnvironment {
        make_model: Box::new(move || model),
        // The stand-in monitor the player gave the model stays.
        install_hotkey_monitor: Box::new(|_, _| Rc::new(|| {})),
        overlay_system: system.clone(),
        caret_system: Arc::new(Caret),
        defaults,
        start_watches: false,
    };
    run_application(environment, move |delegate| {
        let story: Arc<Mutex<Vec<String>>> = Arc::default();
        let (told, watched) = (story.clone(), Arc::downgrade(&delegate.overlay));
        let last = Mutex::new(String::new());
        let phases = delegate.overlay.observe(Arc::new(move || {
            let Some(overlay) = watched.upgrade() else { return };
            let phase = overlay.phase();
            let mut last = last.lock().unwrap();
            if *last != phase {
                told.lock().unwrap().push(format!("overlay phase {phase}"));
                *last = phase;
            }
        }));
        player.step(json!({"op": "advance", "s": 0}));
        let test = Test {
            player,
            delegate: delegate.clone(),
            system,
            microphone,
            provider,
            latency,
            story,
            front: in_front,
            checks: 0,
            first_panel: 0,
            before: CGRect::default(),
            defaults: NSUserDefaults::standardUserDefaults(),
            _phases: phases,
            awaited: None,
        };
        let scenes = match std::env::var("SCENARIO").as_deref() {
            Ok("windows") => window_scenes(),
            Ok("latency") => latency_scenes(),
            Ok("input") => input_scenes(),
            Ok("finder") => finder_scenes(),
            _ => scenes(),
        };
        run_scenes(Rc::new(RefCell::new(test)), scenes);
    });
}
