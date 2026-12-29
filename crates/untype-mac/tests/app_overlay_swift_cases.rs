//! The overlay and the caret's processing line against what the Swift code
//! did in the same sequences of events.
#![cfg(feature = "app")]

mod app_support;

use std::sync::{Arc, Mutex, Weak};

use app_support::*;
use jiff::Timestamp;
use objc2_core_foundation::{CGFloat, CGPoint, CGRect, CGSize};
use serde_json::{Map, Value, json};
use untype_core::protocol_state_machine::OperatorKey;
use untype_core::resolved_config::TranslationPolicy;
use untype_mac::untype_overlay_controller::*;
use untype_mac::untype_overlay_layout::UntypeWaveformBuffer;
use untype_mac::untype_ui_settings::{UntypeOverlayPosition, UntypeUISettings, UntypeUISettingsPatch};

struct Panel {
    number: usize,
    log: Log,
    screens: Arc<Mutex<Vec<ScreenInfo>>>,
    state: Mutex<(CGRect, bool, CGFloat, bool)>,
}

impl Panel {
    fn add(&self, line: String) {
        self.log.add(format!("w{}.{line}", self.number));
    }
}

impl OverlayPanel for Panel {
    fn is_visible(&self) -> bool {
        self.state.lock().unwrap().1
    }
    fn alpha_value(&self) -> CGFloat {
        self.state.lock().unwrap().2
    }
    fn set_alpha_value(&self, alpha: CGFloat) {
        self.add(format!("alpha {alpha:?}"));
        self.state.lock().unwrap().2 = alpha;
    }
    fn frame(&self) -> CGRect {
        self.state.lock().unwrap().0
    }
    fn set_frame(&self, frame: CGRect) {
        self.add(format!("setFrame {}", written(frame)));
        self.state.lock().unwrap().0 = frame;
    }
    fn set_frame_origin(&self, origin: CGPoint) {
        self.add(format!("setOrigin {:?},{:?}", origin.x, origin.y));
        self.state.lock().unwrap().0.origin = origin;
    }
    fn screen(&self) -> Option<u32> {
        let frame = self.frame();
        let middle = CGPoint::new(frame.origin.x + frame.size.width / 2.0, frame.origin.y + frame.size.height / 2.0);
        self.screens.lock().unwrap().iter().find(|screen| contains(screen.frame, middle)).map(|screen| screen.id)
    }
    fn order_front_regardless(&self) {
        self.add("orderFront".into());
        self.state.lock().unwrap().1 = true;
    }
    fn order_out(&self) {
        self.add("orderOut".into());
        self.state.lock().unwrap().1 = false;
    }
    fn close(&self) {
        self.add("close".into());
        self.state.lock().unwrap().1 = false;
    }
    fn ignores_mouse_events(&self) -> bool {
        self.state.lock().unwrap().3
    }
    fn set_ignores_mouse_events(&self, ignores: bool) {
        self.add(format!("ignores {ignores}"));
        self.state.lock().unwrap().3 = ignores;
    }
}

type Tick = Arc<dyn Fn() + Send + Sync>;
type OnKey = Arc<dyn Fn(bool) + Send + Sync>;
type Pending = Option<(u64, f64, Box<dyn FnOnce() + Send>)>;

#[derive(Default)]
struct System {
    log: Log,
    screens: Arc<Mutex<Vec<ScreenInfo>>>,
    mouse: Mutex<(f64, f64)>,
    made: Mutex<usize>,
    hide: Arc<Mutex<Pending>>,
    ticks: Arc<Mutex<Vec<(u64, Tick)>>>,
    next: Mutex<u64>,
    on_key: Mutex<Option<OnKey>>,
    keys_allowed: Arc<Mutex<bool>>,
}

impl System {
    fn id(&self) -> u64 {
        let mut next = self.next.lock().unwrap();
        *next += 1;
        *next
    }
    fn tick(&self) {
        let ticks: Vec<Tick> = self.ticks.lock().unwrap().iter().map(|(_, tick)| tick.clone()).collect();
        ticks.iter().for_each(|tick| tick());
    }
}

struct Keys(Log, Arc<Mutex<bool>>);

impl NamingKeys for Keys {
    fn start(&self) -> bool {
        self.0.add("keys.start");
        *self.1.lock().unwrap()
    }
    fn stop(&self) {
        self.0.add("keys.stop");
    }
}

impl OverlaySystem for System {
    fn make_panel(&self, _controller: &Arc<UntypeOverlayController>, size: CGSize) -> Arc<dyn OverlayPanel> {
        *self.made.lock().unwrap() += 1;
        let panel = Panel {
            number: *self.made.lock().unwrap(),
            log: self.log.clone(),
            screens: self.screens.clone(),
            state: Mutex::new((CGRect::new(CGPoint::new(0.0, 0.0), size), false, 1.0, false)),
        };
        panel.add(format!("make {:?}x{:?}", size.width, size.height));
        panel.set_ignores_mouse_events(true);
        Arc::new(panel)
    }
    fn mouse_location(&self) -> CGPoint {
        let mouse = *self.mouse.lock().unwrap();
        CGPoint::new(mouse.0, mouse.1)
    }
    fn screens(&self) -> Vec<ScreenInfo> {
        self.screens.lock().unwrap().clone()
    }
    fn main_screen(&self) -> Option<ScreenInfo> {
        self.screens.lock().unwrap().last().copied()
    }
    fn make_naming_keys(&self, on_key: OnKey) -> Option<Arc<dyn NamingKeys>> {
        *self.on_key.lock().unwrap() = Some(on_key);
        Some(Arc::new(Keys(self.log.clone(), self.keys_allowed.clone())))
    }
    fn dispatch(&self, block: Box<dyn FnOnce() + Send>) {
        block();
    }
    fn after(&self, seconds: f64, block: Box<dyn FnOnce() + Send>) -> Cancel {
        let id = self.id();
        *self.hide.lock().unwrap() = Some((id, seconds, block));
        let hide = self.hide.clone();
        Arc::new(move || {
            let mut hide = hide.lock().unwrap();
            if hide.as_ref().is_some_and(|pending| pending.0 == id) {
                *hide = None;
            }
        })
    }
    fn every(&self, seconds: f64, tick: Tick) -> Cancel {
        assert_eq!(seconds, 1.0 / 30.0);
        let id = self.id();
        self.ticks.lock().unwrap().push((id, tick));
        let ticks = self.ticks.clone();
        Arc::new(move || ticks.lock().unwrap().retain(|(other, _)| *other != id))
    }
}

#[derive(Default)]
struct Line {
    log: Log,
    visible: Mutex<bool>,
    handler: Mutex<Option<Arc<dyn Fn(bool) + Send + Sync>>>,
}

impl Line {
    fn show(&self, visible: bool) {
        if std::mem::replace(&mut *self.visible.lock().unwrap(), visible) != visible {
            let handler = self.handler.lock().unwrap().clone().unwrap();
            handler(visible);
        }
    }
}

impl ProcessingLine for Line {
    fn start(&self) {
        self.log.add("caret.start");
    }
    fn stop(&self) {
        self.log.add("caret.stop");
        self.show(false);
    }
    fn set_on_visibility_change(&self, handler: Option<Arc<dyn Fn(bool) + Send + Sync>>) {
        *self.handler.lock().unwrap() = handler;
    }
}

struct Model {
    log: Log,
    settings: Mutex<UntypeUISettings>,
    can_reshape: Mutex<bool>,
    has_microphone: bool,
    waveform: Arc<UntypeWaveformBuffer>,
}

impl UntypeOverlayModel for Model {
    fn settings(&self) -> UntypeUISettings {
        self.settings.lock().unwrap().clone()
    }
    fn can_reshape_session(&self) -> bool {
        *self.can_reshape.lock().unwrap()
    }
    fn update(&self, patch: UntypeUISettingsPatch) {
        self.log.add("update");
        let merged = self.settings().merged(&patch).unwrap();
        *self.settings.lock().unwrap() = merged;
    }
    fn toggle_operator(&self, key: OperatorKey) {
        self.log.add(format!("toggle {}", key.as_str()));
    }
    fn toggle_pinned_operator(&self, letter: &str) {
        self.log.add(format!("pin {letter}"));
    }
    fn set_overlay_position(&self, position: Option<UntypeOverlayPosition>) {
        self.log.add(match position {
            Some(position) => format!("position {:?},{:?}", position.x, position.y),
            None => "position nil".to_string(),
        });
        self.settings.lock().unwrap().overlay_position = position;
    }
    fn microphone_waveform(&self) -> Option<Arc<UntypeWaveformBuffer>> {
        self.has_microphone.then(|| self.waveform.clone())
    }
    fn meeting_waveforms(&self) -> (Arc<UntypeWaveformBuffer>, Arc<UntypeWaveformBuffer>) {
        (self.waveform.clone(), self.waveform.clone())
    }
    fn naming_waveform(&self) -> Arc<UntypeWaveformBuffer> {
        self.waveform.clone()
    }
    fn finish_meeting_naming(&self) {
        self.log.add("finishNaming");
    }
    fn cancel_meeting_naming(&self) {
        self.log.add("cancelNaming");
    }
    fn record_reminded_meeting(&self) {
        self.log.add("record");
    }
    fn dismiss_reminder(&self) {
        self.log.add("dismiss");
    }
    fn toggle_meeting_recording(&self) {
        self.log.add("toggleMeeting");
    }
    fn attach_clipboard_to_meeting(&self) {
        self.log.add("attach");
    }
    fn show_settings_window(&self) {
        self.log.add("showSettings nil");
    }
    fn show_transcription_window(&self) {
        self.log.add("showTranscription");
    }
}

/// The sound the recorder put in every waveform.
fn waveform() -> Arc<UntypeWaveformBuffer> {
    let pcm: Vec<u8> = (0..2400i64)
        .flat_map(|i| (((i as f64 * 0.07).sin() * 900.0 * (1 + i / 400) as f64) as i64 as i16).to_le_bytes())
        .collect();
    let buffer = UntypeWaveformBuffer::default();
    buffer.configure(16_000);
    buffer.append(&pcm, 10.0);
    buffer.append(&pcm, 10.15);
    Arc::new(buffer)
}

fn title_and_detail(text: Option<OverlayText>) -> Value {
    text.map_or(Value::Null, |text| json!([text.title, text.detail]))
}

fn state_of(controller: &UntypeOverlayController, system: &System) -> Value {
    let state = controller.state();
    json!({
        "phase": state.phase, "atCaret": state.processing_shown_at_caret, "notice": state.notice,
        "hovered": state.hovered_chip, "inside": state.pointer_inside, "meeting": state.meeting_start.is_some(),
        "tray": state.tray_open, "action": state.notice_action.is_some(), "detail": state.notice_detail,
        "rename": state.notice_rename_action.is_some(), "renameLabel": state.notice_rename_label,
        "heard": state.naming_heard, "reminder": state.reminder_meeting_id, "caption": state.reminder_caption,
        "title": state.reminder_title, "rdetail": state.reminder_detail, "working": state.naming_working,
        "cancelling": state.naming_cancelling, "keys": state.naming_keys_active, "hint": state.hands_free_hint,
        "hide": system.hide.lock().unwrap().as_ref().map(|pending| pending.1),
        "timers": system.ticks.lock().unwrap().len(),
    })
}

fn view_of(view: &OverlayView) -> Value {
    let content = match view.content() {
        OverlayContent::Naming => "naming",
        OverlayContent::Reminder => "reminder",
        OverlayContent::Saved(_) => "saved",
        OverlayContent::Notice(_) => "notice",
        OverlayContent::Tray => "tray",
        OverlayContent::Meeting => "meeting",
        OverlayContent::InvisibleTray => "invisible",
        OverlayContent::Trace { .. } => "trace",
    };
    let shown: Vec<String> =
        view.shown_operators().iter().map(|item| format!("{}|{}|{}", item.label, item.name, item.enabled)).collect();
    let choices: Vec<String> = view
        .offered_translation_choices()
        .iter()
        .map(|choice| format!("{}|{}|{}", choice.label, choice.title, choice.detail))
        .collect();
    json!({
        "content": content, "tooltip": title_and_detail(view.tooltip()), "status": title_and_detail(view.tray_status()),
        "opacity": view.chip_opacity(), "shown": shown, "choices": choices, "tray": view.shows_tray(),
        "collapsed": view.chips_collapsed(),
    })
}

/// The same object; whole numbers may be written as `1` or `1.0`.
fn assert_same(found: &Value, expected: &Map<String, Value>, place: &str) {
    for (key, expected) in expected {
        let found = &found[key];
        let equal = match (found.as_f64(), expected.as_f64()) {
            (Some(found), Some(expected)) => found == expected,
            _ => found == expected,
        };
        assert!(equal, "{place}, {key}: {found} is not {expected}");
    }
}

#[test]
fn the_overlay_does_what_swifts_does_step_by_step() {
    let start = Timestamp::from_second(1_790_000_000).unwrap();
    let sequences = list(&FIXTURE["overlay"]["sequences"]);
    assert_eq!(sequences.len(), 48);
    for (place, sequence) in sequences.iter().enumerate() {
        let log = Log::default();
        let system = Arc::new(System { log: log.clone(), ..Default::default() });
        *system.mouse.lock().unwrap() = (700.0, 400.0);
        *system.keys_allowed.lock().unwrap() = true;
        *system.screens.lock().unwrap() = screens(sequence["layout"].as_u64().unwrap() as usize);
        let model = Arc::new(Model {
            log: log.clone(),
            settings: Mutex::new(SETTINGS[sequence["settings"].as_u64().unwrap() as usize].clone()),
            can_reshape: Mutex::new(true),
            has_microphone: sequence["mic"].as_bool().unwrap(),
            waveform: waveform(),
        });
        let line = Arc::new(Line { log: log.clone(), ..Default::default() });
        let weak: Weak<dyn UntypeOverlayModel> = {
            let shared: Arc<dyn UntypeOverlayModel> = model.clone();
            Arc::downgrade(&shared)
        };
        let c = UntypeOverlayController::new(weak, system.clone(), line.clone());
        let mouse = UntypeOverlayMouse::default();
        let action = |on: &Value, name: &'static str| {
            let log = log.clone();
            on.as_bool().unwrap().then(|| Arc::new(move || log.add(name)) as Arc<dyn Fn() + Send + Sync>)
        };
        let (mut state, mut view) = (Map::new(), Map::new());
        for (index, step) in list(&sequence["steps"]).iter().enumerate() {
            let op = &step["op"];
            let place = format!("sequence {place}, step {index} {op}");
            match text(&op[0]) {
                "show" => c.show(text(&op[1])),
                "applyAlways" => c.apply_always_visible(),
                "refreshOperators" => c.refresh_operators(),
                "hint" => c.set_hands_free_hint(optional(&op[1])),
                "meeting" => c.set_meeting(op[1].as_bool().unwrap().then_some(start)),
                "notice" => {
                    let renames = op[5].as_bool().unwrap();
                    c.show_notice(OverlayNotice {
                        detail: optional(&op[2]).map(str::to_string),
                        seconds: number(&op[3]),
                        action: action(&op[4], "action"),
                        rename_action: action(&op[5], "rename"),
                        rename_label: if renames { "Rename" } else { "Name" }.to_string(),
                        ..OverlayNotice::new(text(&op[1]))
                    });
                }
                "rename" => c.perform_rename_action(),
                "reminder" => c.show_reminder("m1", "Starting now", "Budget", "Eva and 3 others"),
                "caption" => c.update_reminder_caption(text(&op[1])),
                "record" => c.record_reminder(),
                "dismiss" => c.dismiss_reminder(),
                "naming" => c.show_naming(),
                "heard" => c.set_naming_heard(text(&op[1])),
                "working" => c.show_naming_working(text(&op[1])),
                "finishNaming" => c.finish_naming(),
                "cancelNaming" => c.cancel_naming(),
                "key" => {
                    let on_key = system.on_key.lock().unwrap().clone().unwrap();
                    on_key(op[1].as_bool().unwrap());
                }
                "noticeAction" => c.perform_notice_action(),
                "hideAfterDelay" => c.hide_after_delay(),
                "hideNow" => c.hide_now(),
                "fireHide" => {
                    let pending = system.hide.lock().unwrap().take();
                    if let Some((_, _, block)) = pending {
                        block();
                    }
                }
                "mouse" => {
                    *system.mouse.lock().unwrap() = (number(&op[1]), number(&op[2]));
                    system.tick();
                }
                "caret" => line.show(op[1].as_bool().unwrap()),
                "always" => model.settings.lock().unwrap().overlay_always_visible = op[1].as_bool().unwrap(),
                "screens" => *system.screens.lock().unwrap() = screens(op[1].as_u64().unwrap() as usize),
                "frames" => {
                    c.set_chip_frames(list(&op[1]).iter().map(|pair| (text(&pair[0]).to_string(), rect(&pair[1]))));
                }
                "down" => {
                    if !mouse.mouse_down(Some(&c), op[1].as_i64().unwrap()) {
                        log.add("super.down");
                    }
                }
                "dragged" => {
                    *system.mouse.lock().unwrap() = (number(&op[1]), number(&op[2]));
                    if !mouse.mouse_dragged(Some(&c)) {
                        log.add("super.dragged");
                    }
                }
                "up" => {
                    if !mouse.mouse_up(Some(&c)) {
                        log.add("super.up");
                    }
                }
                "toggle" => {
                    c.toggle_operator(text(&op[1]));
                    c.toggle_pin(text(&op[1]));
                }
                "policy" => {
                    *model.can_reshape.lock().unwrap() = op[2].as_bool().unwrap();
                    c.set_translation_policy(TranslationPolicy::from_raw(text(&op[1])).unwrap());
                }
                "buttons" => {
                    c.open_settings();
                    c.open_transcription_window();
                    c.attach_clipboard();
                    c.toggle_meeting();
                }
                "keysAllowed" => *system.keys_allowed.lock().unwrap() = op[1].as_bool().unwrap(),
                other => panic!("{other}"),
            }
            assert_eq!(log.take(), strings(&step["calls"]), "{place}");
            merge(&mut state, &step["state"]);
            merge(&mut view, &step["view"]);
            assert_same(&state_of(&c, &system), &state, &place);
            assert_same(&view_of(&c.view()), &view, &place);
            if let Some(time) = step.get("time") {
                let time = number(time);
                let traces = [c.oscilloscope_trace(24, time), c.meeting_trace(24, time), c.naming_trace(24, time)];
                for (trace, expected) in traces.iter().zip(list(&step["traces"])) {
                    let bits: Vec<u64> = trace.iter().map(|value| u64::from(value.to_bits())).collect();
                    let expected: Vec<u64> = list(expected).iter().map(|value| value.as_u64().unwrap()).collect();
                    assert_eq!(bits, expected, "{place}, the traces");
                }
            }
        }
        c.destroy();
        assert_eq!(log.take(), strings(&sequence["destroy"]), "sequence {place}, destroy");
    }
}

#[test]
fn tooltips_and_times_are_placed_and_written_as_in_swift() {
    let size = CGSize::new(274.0, 84.0);
    for tip in list(&FIXTURE["overlay"]["tips"]) {
        let origin =
            OverlayView::tooltip_origin(CGSize::new(number(&tip[1]), number(&tip[2])), rect(&tip[0]), size);
        assert_eq!((origin.x, origin.y), (number(&tip[3]), number(&tip[4])), "{tip}");
    }
    for case in list(&FIXTURE["overlay"]["elapsed"]) {
        assert_eq!(OverlayView::elapsed(case[0].as_i64().unwrap()), text(&case[1]));
    }
    assert_eq!(OverlayView::trace_count(), 700);
}

#[derive(Default)]
struct CaretSystem {
    log: Log,
    layout: Mutex<usize>,
    found: Mutex<Option<CaretFound>>,
    running: Arc<Mutex<bool>>,
    made: Arc<Mutex<usize>>,
}

struct CaretPanel(Log, Mutex<(CGRect, bool)>);

impl CaretIndicatorPanel for CaretPanel {
    fn is_visible(&self) -> bool {
        self.1.lock().unwrap().1
    }
    fn frame(&self) -> CGRect {
        self.1.lock().unwrap().0
    }
    fn set_frame(&self, frame: CGRect) {
        self.0.add(format!("w1.setFrame {}", written(frame)));
        self.1.lock().unwrap().0 = frame;
    }
    fn order_front_regardless(&self) {
        self.0.add("w1.orderFront");
        self.1.lock().unwrap().1 = true;
    }
    fn order_out(&self) {
        self.0.add("w1.orderOut");
        self.1.lock().unwrap().1 = false;
    }
}

impl CaretIndicatorSystem for CaretSystem {
    fn make_panel(&self) -> Arc<dyn CaretIndicatorPanel> {
        *self.made.lock().unwrap() += 1;
        self.log.add("w1.make 44.0x14.0");
        self.log.add("w1.ignores true");
        let frame = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(44.0, 14.0));
        Arc::new(CaretPanel(self.log.clone(), Mutex::new((frame, false))))
    }
    fn screens(&self) -> Vec<ScreenInfo> {
        screens(*self.layout.lock().unwrap())
    }
    fn follow_caret(&self, found: CaretFound) -> Cancel {
        self.log.add("timer.start");
        *self.found.lock().unwrap() = Some(found);
        *self.running.lock().unwrap() = true;
        let (log, running) = (self.log.clone(), self.running.clone());
        Arc::new(move || {
            log.add("timer.cancel");
            *running.lock().unwrap() = false;
        })
    }
}

#[test]
fn the_caret_indicator_follows_the_caret_as_swifts_does() {
    for (number, sequence) in list(&FIXTURE["caret"]).iter().enumerate() {
        let layout = sequence["layout"].as_u64().unwrap() as usize;
        caret_sequence(list(&sequence["steps"]), layout).unwrap_or_else(|error| panic!("sequence {number}, {error}"));
    }
}

fn caret_sequence(steps: &[Value], layout: usize) -> Result<(), String> {
    let system = Arc::new(CaretSystem { layout: Mutex::new(layout), ..Default::default() });
    let log = system.log.clone();
    let controller = CaretIndicatorController::new(system.clone());
    let visibility = log.clone();
    controller.set_on_visibility_change(Some(Arc::new(move |visible| visibility.add(format!("visible {visible}")))));
    for (index, step) in steps.iter().enumerate() {
        let op = &step["op"];
        match text(&op[0]) {
            "start" => controller.start(),
            "stop" => controller.stop(),
            "screens" => *system.layout.lock().unwrap() = op[1].as_u64().unwrap() as usize,
            "late" => {
                // Found just before the stop, told after it.
                controller.stop();
                let found = system.found.lock().unwrap().clone();
                if let Some(found) = found {
                    found(Some(CGRect::new(CGPoint::new(10.0, 10.0), CGSize::new(1.0, 14.0))));
                }
            }
            _ => {
                let found = system.found.lock().unwrap().clone();
                let running = *system.running.lock().unwrap();
                if let Some(found) = found.filter(|_| running) {
                    found((!op[1].is_null()).then(|| rect(&op[1])));
                }
            }
        }
        let found = (log.take(), controller.is_visible(), controller.is_running());
        let expected = (strings(&step["calls"]), step["visible"] == json!(true), step["running"] == json!(true));
        if found != expected {
            return Err(format!("step {index} {op}: {found:?} is not {expected:?}"));
        }
    }
    Ok(())
}

#[test]
fn the_shapes_of_the_overlay_stay_in_their_frames() {
    let size = CGSize::new(90.0, 14.0);
    let trace: Vec<f32> = (0..700).map(|i| (i as f32 * 0.1).sin()).collect();
    let bars = level_bars(&trace, size, 16);
    assert_eq!(bars.len(), 16);
    assert!((bars[15].origin.x + bars[15].size.width - 90.0).abs() < 1e-9);
    assert!(bars.iter().all(|bar| bar.size.height >= 3.0 && bar.size.height <= 14.0));
    assert!(level_bars(&trace[..15], size, 16).is_empty());
    let points = trace_points(&trace, size);
    assert_eq!((points[0].x, points[0].y, points[699].x), (0.0, 7.0, 90.0));
    assert!(trace_points(&trace[..1], size).is_empty());
    assert_eq!(pulsing_dot_opacity(0.0), 0.775);
    let line = caret_indicator_line(CGSize::new(44.0, 14.0), 3.0);
    assert_eq!((line.len(), line[0].x, line[0].y, line[40].x), (41, 6.0, 7.0, 38.0));
}
