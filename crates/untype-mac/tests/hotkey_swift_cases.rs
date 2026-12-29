//! The hotkey group against what the real Swift code gave for the same
//! inputs (`fixtures/hotkey_group.json`, written by a Swift program that
//! compiles lines 6703–7773 of NativeUntypeUILauncher.swift; macOS 27).
//! No event tap, hotkey or monitor is installed: the events are made here
//! and handed to the handlers.
#![cfg(feature = "hotkeys")]

use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};

use objc2_app_kit::{NSEvent, NSEventModifierFlags};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{CGEvent, CGEventField, CGEventFlags, CGEventType};
use serde_json::{Value, json};
use untype_core::swift_compat;
use untype_core::untype_error::UntypeError;
use untype_mac::hands_free_punctuation::UserKeystroke;
use untype_mac::untype_carbon_hotkey_monitor::UntypeCarbonHotkeyMonitor;
use untype_mac::untype_hotkey_descriptor::{
    UntypeHotkeyDescriptor, operator_key_for_hotkey_key, ui_diagnostic_line,
};
use untype_mac::untype_hotkey_event::{UntypeHotkeyEvent, UntypeHotkeyEventHandler};
use untype_mac::untype_hotkey_monitor::{
    AppKitKeyEvent, AppKitKeyEventKind, ListenersOutcome, UntypeHotkeyMonitorNotice, deliver_to_model,
    handle_app_kit_event,
};
use untype_mac::untype_hotkey_shared_state::UntypeHotkeySharedState;
use untype_mac::untype_quartz_hotkey_event_tap::UntypeQuartzHotkeyEventTap;
use untype_mac::untype_return_escape_key_tap::UntypeReturnEscapeKeyTap;
use untype_mac::untype_ui_settings::UntypeUISettings;

static FIXTURE: LazyLock<Value> = LazyLock::new(|| {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hotkey_group.json");
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
});

fn rows(section: &str) -> &'static [Value] {
    let rows = FIXTURE[section].as_array().unwrap();
    assert!(rows.len() > 1);
    rows
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

type Log = Arc<Mutex<Vec<String>>>;

fn taken(log: &Log) -> Value {
    json!(std::mem::take(&mut *log.lock().unwrap()))
}

fn shown(event: &UntypeHotkeyEvent) -> String {
    match event {
        UntypeHotkeyEvent::Press { source } => format!("press|{source}"),
        UntypeHotkeyEvent::Release { source } => format!("release|{source}"),
        UntypeHotkeyEvent::ToggleOperator { key, source } => format!("toggle|{}|{source}", key.as_str()),
        UntypeHotkeyEvent::AskPress { source } => format!("ask|{source}"),
        UntypeHotkeyEvent::VoiceHotkey { source } => format!("voice|{source}"),
        UntypeHotkeyEvent::SelectionHotkey { source } => format!("selection|{source}"),
        UntypeHotkeyEvent::Warning(message) => format!("warning|{message}"),
        UntypeHotkeyEvent::Trace(message) => format!("trace|{message}"),
    }
}

/// `row`: key code, flags, repeat, synthetic.
fn cg_event(event_type: i64, row: &[Value], characters: Option<&str>) -> CFRetained<CGEvent> {
    let event = CGEvent::new_keyboard_event(None, row[0].as_u64().unwrap() as u16, event_type != 11).unwrap();
    CGEvent::set_flags(Some(&event), CGEventFlags(row[1].as_u64().unwrap()));
    let repeat = i64::from(row[2].as_bool().unwrap());
    CGEvent::set_integer_value_field(Some(&event), CGEventField::KeyboardEventAutorepeat, repeat);
    if row[3].as_bool().unwrap() {
        let marker = FIXTURE["constants"]["marker"].as_i64().unwrap();
        CGEvent::set_integer_value_field(Some(&event), CGEventField::EventSourceUserData, marker);
    }
    if let Some(characters) = characters {
        let units: Vec<u16> = characters.encode_utf16().collect();
        unsafe { CGEvent::keyboard_set_unicode_string(Some(&event), units.len() as _, units.as_ptr()) };
    }
    event
}

#[test]
fn descriptors_parse_as_in_swift() {
    let mut wrong = Vec::new();
    for row in rows("descriptors") {
        let port = match UntypeHotkeyDescriptor::new(text(&row[0])) {
            Ok(d) => json!([
                d.key,
                d.key_code,
                [d.command_or_control, d.control, d.command, d.option, d.shift],
                d.carbon_modifier_combinations()
            ]),
            Err(error) => json!(format!("{error}#{}", error.exit_code.raw_value())),
        };
        if port != row[1] {
            wrong.push(format!("{:?}: swift {} port {port}", row[0], row[1]));
        }
    }
    assert!(wrong.is_empty(), "{} differ:\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn operator_letters_are_those_of_swift() {
    for row in rows("operators") {
        let port = operator_key_for_hotkey_key(text(&row[0])).map(|key| key.as_str());
        assert_eq!(json!(port), row[1], "{:?}", row[0]);
    }
}

/// Streams of presses, releases, repeats, modifier changes, synthetic keys
/// and tap interruptions over the Quartz tap, the Carbon hotkey and the
/// AppKit monitors, which share one state.
#[test]
fn listeners_answer_event_streams_as_in_swift() {
    for (index, stream) in rows("streams").iter().enumerate() {
        let descriptor = UntypeHotkeyDescriptor::new(text(&stream[0])).unwrap();
        let selection = stream[1].as_str().map(|raw| UntypeHotkeyDescriptor::new(raw).unwrap());
        let state = Arc::new(UntypeHotkeySharedState::new());
        let log = Log::default();
        let emit: UntypeHotkeyEventHandler = {
            let log = Arc::clone(&log);
            Arc::new(move |event| log.lock().unwrap().push(shown(&event)))
        };
        let quartz = UntypeQuartzHotkeyEventTap::new(
            descriptor.clone(),
            selection.clone(),
            Arc::clone(&state),
            Arc::clone(&emit),
        );
        let carbon = UntypeCarbonHotkeyMonitor::new(descriptor.clone(), Arc::clone(&state), emit);
        for (number, step) in stream[2].as_array().unwrap().iter().enumerate() {
            let step = step.as_array().unwrap();
            // The last three of a listener's step: answer, output, pressed.
            let answer = match text(&step[0]) {
                "yield" => {
                    state.set_yielding(step[1].as_bool().unwrap());
                    continue;
                }
                "hook" => {
                    state.set_release_hook_available(step[1].as_bool().unwrap());
                    continue;
                }
                "reset" => {
                    state.reset();
                    continue;
                }
                "carbon" => json!(carbon.handle(Some(step[1].as_u64().unwrap() as u32))),
                "quartz" => {
                    let event_type = step[1].as_i64().unwrap();
                    let event = cg_event(event_type, &step[2..], None);
                    json!(quartz.handle(CGEventType(event_type as u32), &event))
                }
                "appkit" => {
                    let event = AppKitKeyEvent {
                        kind: match step[1].as_i64().unwrap() {
                            10 => Some(AppKitKeyEventKind::KeyDown),
                            11 => Some(AppKitKeyEventKind::KeyUp),
                            12 => Some(AppKitKeyEventKind::FlagsChanged),
                            _ => None,
                        },
                        key_code: step[2].as_u64().unwrap() as u16,
                        modifier_flags: NSEventModifierFlags(step[3].as_u64().unwrap() as usize),
                        is_a_repeat: step[4].as_bool().unwrap(),
                        characters: step[6].as_str().unwrap_or_default().to_string(),
                        is_synthetic: step[5].as_bool().unwrap(),
                    };
                    let on_event = |event: UntypeHotkeyEvent| {
                        // The model's methods get the operator only.
                        let line = match &event {
                            UntypeHotkeyEvent::ToggleOperator { key, .. } => format!("toggle|{}", key.as_str()),
                            _ => shown(&event),
                        };
                        log.lock().unwrap().push(line);
                    };
                    let on_notice = |notice| {
                        log.lock().unwrap().push(match notice {
                            UntypeHotkeyMonitorNotice::Status(line) => format!("status|{line}"),
                            UntypeHotkeyMonitorNotice::Event(line) => format!("event|{line}"),
                            UntypeHotkeyMonitorNotice::AppendEvent(line) => format!("append|{line}"),
                        });
                    };
                    json!(handle_app_kit_event(
                        &descriptor,
                        selection.as_ref(),
                        &state,
                        &event,
                        text(&step[7]),
                        &mut |event| deliver_to_model(event, &on_event, &on_notice),
                    ))
                }
                other => panic!("unknown step {other}"),
            };
            let expected = &step[step.len() - 3..];
            assert_eq!(
                [answer, taken(&log), json!(state.is_pressed())],
                expected,
                "stream {index} ({}), step {number}: {step:?}",
                stream[0]
            );
        }
    }
}

#[test]
fn a_missing_carbon_event_is_not_handled() {
    let descriptor = UntypeHotkeyDescriptor::new("Control+`").unwrap();
    let carbon =
        UntypeCarbonHotkeyMonitor::new(descriptor, Arc::new(UntypeHotkeySharedState::new()), Arc::new(|_| panic!()));
    assert_eq!(carbon.handle(None), -9874);
    assert!(carbon.is_suspended());
}

fn shown_keystroke(keystroke: Option<&UserKeystroke>) -> Value {
    match keystroke {
        None => Value::Null,
        Some(UserKeystroke::Text(text)) => json!(format!("text|{text}")),
        Some(UserKeystroke::Erase) => json!("erase"),
        Some(UserKeystroke::EraseWord) => json!("eraseWord"),
        Some(UserKeystroke::Move) => json!("move"),
    }
}

#[test]
fn keystrokes_change_the_text_before_the_caret_as_in_swift() {
    for row in rows("keystrokes") {
        let port = UntypeReturnEscapeKeyTap::keystroke(
            row[0].as_i64().unwrap(),
            CGEventFlags(row[1].as_u64().unwrap()),
            text(&row[2]),
        );
        assert_eq!(shown_keystroke(port.as_ref()), row[3], "{row}");
    }
}

#[test]
fn return_and_escape_are_swallowed_as_in_swift() {
    for (index, stream) in rows("answers").iter().enumerate() {
        let log = Log::default();
        let tap = {
            let log = Arc::clone(&log);
            UntypeReturnEscapeKeyTap::new(Arc::new(move |confirm| log.lock().unwrap().push(format!("key|{confirm}"))))
        };
        if stream[0].as_bool().unwrap() {
            let log = Arc::clone(&log);
            tap.set_on_user_keystroke(Some(Arc::new(move |keystroke| {
                let keystroke = shown_keystroke(Some(&keystroke));
                log.lock().unwrap().push(format!("keystroke|{}", text(&keystroke)));
            })));
        }
        tap.set_ignored_shortcut_key(stream[1].as_i64());
        for (number, step) in stream[2].as_array().unwrap().iter().enumerate() {
            let step = step.as_array().unwrap();
            let event_type = step[0].as_i64().unwrap();
            let event = cg_event(event_type, &step[1..], step[5].as_str());
            let swallowed = tap.handle(CGEventType(event_type as u32), &event);
            assert_eq!([json!(swallowed), taken(&log)], step[6..], "stream {index}, step {number}: {step:?}");
        }
    }
}

#[test]
fn ui_diagnostic_lines_are_those_of_swift() {
    let own = anyhow::Error::from(UntypeError::invalid_configuration("x"));
    assert_eq!(json!(ui_diagnostic_line(&own)), FIXTURE["uiDiagnostic"][0]);
    let other = anyhow::anyhow!("another");
    assert_eq!(ui_diagnostic_line(&other), format!("unknown: {}", swift_compat::localized_description(&other)));
}

/// The order of fallbacks of Swift's `configure`, with its texts.
#[test]
fn listeners_fall_back_as_in_swift() {
    let outcome = |carbon, tap| {
        let outcome = ListenersOutcome::new(carbon, tap);
        (outcome.release_hook_available, outcome.status, outcome.warning, outcome.needs_global_monitor)
    };
    assert_eq!(outcome(true, true), (true, "global event tap + carbon hotkey ready", None, false));
    assert_eq!(outcome(false, true), (true, "global event tap ready", None, false));
    assert_eq!(
        outcome(true, false),
        (
            true,
            "carbon global hotkey ready; event tap unavailable",
            Some("diagnostic.warning: Quartz hotkey event tap could not start. Using Carbon global hotkey press/release fallback.".to_string()),
            true
        )
    );
    assert_eq!(
        outcome(false, false),
        (
            false,
            "fallback monitor active; press again if release is blocked",
            Some("diagnostic.warning: Quartz hotkey event tap could not start. Falling back to NSEvent monitoring and press-to-toggle behavior if release is not detected.".to_string()),
            true
        )
    );
}

/// A tap interruption reaches the model as Swift's `.warning` does.
#[test]
fn a_disabled_tap_is_reported_to_the_model() {
    let notices = Mutex::new(Vec::new());
    deliver_to_model(
        UntypeHotkeyEvent::Warning("w".to_string()),
        &|_| panic!("not an action"),
        &|notice| notices.lock().unwrap().push(notice),
    );
    assert_eq!(
        *notices.lock().unwrap(),
        [
            UntypeHotkeyMonitorNotice::Status("event tap warning".to_string()),
            UntypeHotkeyMonitorNotice::Event("diagnostic.warning: w".to_string()),
        ]
    );
}

/// What is read off a real `NSEvent` (only keys of the table: the characters
/// of others need the main thread).
#[test]
fn app_kit_events_are_read_as_swift_reads_them() {
    let read = |event_type: i64, code: u16, repeat: bool, synthetic: bool| {
        let row = [json!(code), json!(0x40000), json!(repeat), json!(synthetic)];
        AppKitKeyEvent::new(&NSEvent::eventWithCGEvent(&cg_event(event_type, &row, None)).unwrap())
    };
    let down = read(10, 50, true, false);
    assert_eq!((down.kind, down.key_code), (Some(AppKitKeyEventKind::KeyDown), 50));
    assert!(down.is_a_repeat && !down.is_synthetic && down.characters.is_empty());
    assert!(down.modifier_flags.contains(NSEventModifierFlags::Control));
    let up = read(11, 50, false, true);
    assert_eq!(up.kind, Some(AppKitKeyEventKind::KeyUp));
    assert!(!up.is_a_repeat && up.is_synthetic);
    // The Control key itself: a modifier event, which must not be asked for
    // its characters or repeat flag.
    assert_eq!(read(10, 59, false, false).kind, Some(AppKitKeyEventKind::FlagsChanged));
}

/// Not in Swift: `LeftShift` of the Push-to-Act hotkey, through the event tap and the AppKit monitors.
#[test]
fn the_left_shift_calls_push_to_act_and_the_right_one_passes() {
    const CONTROL: u64 = 0x4_0000 | 0x1;
    const SHIFT: u64 = 0x2_0000;
    const LEFT: u64 = 0x2;
    const RIGHT: u64 = 0x4;
    let push_to_talk = UntypeHotkeyDescriptor::new("Control+`").unwrap();
    let push_to_act = UntypeHotkeyDescriptor::new("Control+LeftShift+`").unwrap();
    // Flags with the key `, and what they are.
    let cases = [
        (CONTROL, "push-to-talk"),
        (CONTROL | SHIFT | LEFT, "push-to-act"),
        (CONTROL | SHIFT | LEFT | RIGHT, "push-to-act"),
        (CONTROL | SHIFT | RIGHT, "nothing"),
        (SHIFT | LEFT, "nothing"),
    ];
    for (flags, expected) in cases {
        let named = |events: &[UntypeHotkeyEvent]| {
            events
                .iter()
                .find_map(|event| match event {
                    UntypeHotkeyEvent::Press { .. } => Some("push-to-talk"),
                    UntypeHotkeyEvent::SelectionHotkey { .. } => Some("push-to-act"),
                    _ => None,
                })
                .unwrap_or("nothing")
        };
        let event = CGEvent::new_keyboard_event(None, 50, true).unwrap();
        CGEvent::set_flags(Some(&event), CGEventFlags(flags));

        let told: Arc<Mutex<Vec<UntypeHotkeyEvent>>> = Arc::default();
        let tells = Arc::clone(&told);
        let emit: UntypeHotkeyEventHandler = Arc::new(move |event| tells.lock().unwrap().push(event));
        let tap = UntypeQuartzHotkeyEventTap::new(
            push_to_talk.clone(),
            Some(push_to_act.clone()),
            Arc::new(UntypeHotkeySharedState::new()),
            emit,
        );
        let swallowed = tap.handle(CGEventType::KeyDown, &event);
        assert_eq!((named(&told.lock().unwrap()), swallowed), (expected, expected != "nothing"), "tap, flags {flags:x}");

        let state = UntypeHotkeySharedState::new();
        state.set_release_hook_available(true);
        let mut seen = Vec::new();
        let key = AppKitKeyEvent::new(&NSEvent::eventWithCGEvent(&event).unwrap());
        handle_app_kit_event(&push_to_talk, Some(&push_to_act), &state, &key, "local-monitor", &mut |event| seen.push(event));
        assert_eq!(named(&seen), expected, "monitor, flags {flags:x}");
    }
}

/// Not in Swift: push-to-ask is held and let go like push-to-talk, and leaves push-to-talk as it was.
#[test]
fn push_to_ask_is_pressed_and_released_through_the_tap() {
    const CONTROL: u64 = 0x4_0000 | 0x1;
    const LEFT_SHIFT: u64 = 0x2_0000 | 0x2;
    const RIGHT_SHIFT: u64 = 0x2_0000 | 0x4;
    let descriptor = |hotkey: &str| UntypeHotkeyDescriptor::new(hotkey).unwrap();
    let told: Arc<Mutex<Vec<String>>> = Arc::default();
    let tells = Arc::clone(&told);
    let emit: UntypeHotkeyEventHandler = Arc::new(move |event| {
        let word = match event {
            UntypeHotkeyEvent::Press { .. } => "press",
            UntypeHotkeyEvent::AskPress { .. } => "ask",
            UntypeHotkeyEvent::Release { .. } => "release",
            UntypeHotkeyEvent::SelectionHotkey { .. } => "act",
            UntypeHotkeyEvent::ToggleOperator { .. } => "operator",
            UntypeHotkeyEvent::VoiceHotkey { .. } => "voice",
            UntypeHotkeyEvent::Warning(_) | UntypeHotkeyEvent::Trace(_) => return,
        };
        tells.lock().unwrap().push(word.to_string());
    });
    let state = Arc::new(UntypeHotkeySharedState::new());
    let tap = UntypeQuartzHotkeyEventTap::new(descriptor("Control+`"), Some(descriptor("Control+/")), state, emit)
        .with_ask(Some(descriptor("Control+LeftShift+`")))
        .with_voice(UntypeUISettings::default().voice_hotkey_keys().as_deref().map(descriptor));
    let send = |kind: CGEventType, key: u16, flags: u64, repeat: bool| {
        let event = CGEvent::new_keyboard_event(None, key, kind != CGEventType::KeyUp).unwrap();
        CGEvent::set_flags(Some(&event), CGEventFlags(flags));
        CGEvent::set_integer_value_field(Some(&event), CGEventField::KeyboardEventAutorepeat, i64::from(repeat));
        tap.handle(kind, &event)
    };
    let take = || std::mem::take(&mut *told.lock().unwrap());
    let (down, up, flags) = (CGEventType::KeyDown, CGEventType::KeyUp, CGEventType::FlagsChanged);
    let both = CONTROL | LEFT_SHIFT;

    // Held, with the key's repeats, and an operator meanwhile; the key goes up first.
    assert!(send(down, 50, both, false) && send(down, 50, both, true) && send(down, 15, both, false));
    assert!(send(up, 50, both, false));
    assert_eq!(take(), ["ask", "operator", "release"]);
    // Shift goes up first: that ends it; what is left of the keys starts no dictation.
    send(down, 50, both, false);
    assert!(!send(flags, 56, CONTROL, false));
    assert!(send(down, 50, CONTROL, true));
    send(up, 50, CONTROL, false);
    assert_eq!(take(), ["ask", "release"]);
    // Control goes up first.
    send(down, 50, both, false);
    send(flags, 59, LEFT_SHIFT, false);
    assert_eq!(take(), ["ask", "release"]);
    // The right Shift is not it.
    assert!(!send(down, 50, CONTROL | RIGHT_SHIFT, false));
    // Push-to-talk and Push-to-Act as before; Shift pressed during push-to-talk changes nothing.
    send(down, 50, CONTROL, false);
    send(flags, 56, both, false);
    assert_eq!(take(), ["press"]);
    send(up, 50, both, false);
    send(down, 44, CONTROL, false);
    assert_eq!(take(), ["release", "act"]);
    // The hotkey of Only my voice: once for a press, whether the hotkey is held or not, and only with all its keys.
    const OPTION: u64 = 0x8_0000 | 0x20;
    assert!(send(down, 47, CONTROL, false) && send(down, 47, CONTROL, true));
    assert!(!send(up, 47, CONTROL, false));
    send(down, 50, CONTROL, false);
    assert!(send(down, 47, CONTROL, false));
    send(up, 50, CONTROL, false);
    assert!(!send(down, 47, CONTROL | OPTION, false) && !send(down, 47, 0, false));
    assert_eq!(take(), ["voice", "press", "voice", "release"]);
}

/// Not in Swift: a shortcut the user chose for an operator switches it also when it is pressed before the hotkey is up;
/// the letters go on doing it.
#[test]
fn a_chosen_shortcut_works_while_the_hotkey_is_held() {
    use untype_core::protocol_state_machine::OperatorKey;
    let told: Arc<Mutex<Vec<OperatorKey>>> = Arc::default();
    let tells = Arc::clone(&told);
    let emit: UntypeHotkeyEventHandler = Arc::new(move |event| {
        if let UntypeHotkeyEvent::ToggleOperator { key, .. } = event {
            tells.lock().unwrap().push(key);
        }
    });
    let descriptor = |hotkey: &str| UntypeHotkeyDescriptor::new(hotkey).unwrap();
    let state = Arc::new(UntypeHotkeySharedState::new());
    let tap = UntypeQuartzHotkeyEventTap::new(descriptor("Control+`"), None, state, emit).with_operator_shortcuts(vec![
        (descriptor("Control+E"), OperatorKey::Refine),
        (descriptor("Option+T"), OperatorKey::Ask),
    ]);
    let send = |key: u16| {
        let event = CGEvent::new_keyboard_event(None, key, true).unwrap();
        CGEvent::set_flags(Some(&event), CGEventFlags(0x4_0000 | 0x1));
        tap.handle(CGEventType::KeyDown, &event)
    };
    // Before the hotkey Control+E is the app's in front.
    assert!(!send(14));
    // The hotkey, E, R, and T, which is not Option+T.
    assert!(send(50) && send(14) && send(15) && send(17));
    assert_eq!(*told.lock().unwrap(), [OperatorKey::Refine, OperatorKey::Refine, OperatorKey::Translate]);
}

/// Not in Swift: Control+A after a tap of Control+` is caught once with its repeats and its release, and is no key of
/// the user in the field; any other A is the app's in front.
#[test]
fn the_shortcut_after_the_hotkey_is_swallowed_and_told_once() {
    const CONTROL: u64 = 0x4_0000 | 0x1;
    const SHIFT: u64 = 0x2_0000 | 0x2;
    let log = Log::default();
    let tells = |line: &'static str| {
        let log = Arc::clone(&log);
        move || log.lock().unwrap().push(line.to_string())
    };
    let (answered, typed, asked) = (tells("answer"), tells("typed"), tells("ask"));
    let tap = UntypeReturnEscapeKeyTap::new(Arc::new(move |_| answered()));
    tap.set_on_user_keystroke(Some(Arc::new(move |_| typed())));
    let shortcut = UntypeHotkeyDescriptor::new("Control+A").unwrap();
    let send = |down: bool, flags: u64, repeat: bool| {
        let event = CGEvent::new_keyboard_event(None, 0, down).unwrap();
        CGEvent::set_flags(Some(&event), CGEventFlags(flags));
        CGEvent::set_integer_value_field(Some(&event), CGEventField::KeyboardEventAutorepeat, i64::from(repeat));
        tap.handle(if down { CGEventType::KeyDown } else { CGEventType::KeyUp }, &event)
    };
    let take = || std::mem::take(&mut *log.lock().unwrap());
    // Not set: the app's own.
    assert!(!send(true, CONTROL, false) && !send(false, CONTROL, false));
    assert_eq!(take(), ["typed"]);
    let settings = UntypeHotkeyDescriptor::new("Command+,").unwrap();
    tap.set_shortcuts(vec![(settings, Arc::new(tells("settings"))), (shortcut, Arc::new(asked))]);
    // Control may go up before A does.
    assert!(send(true, CONTROL, false) && send(true, CONTROL, true) && send(false, 0, false));
    assert_eq!(take(), ["ask"]);
    // A letter typed, and another shortcut.
    assert!(!send(true, 0, false) && !send(false, 0, false) && !send(true, CONTROL | SHIFT, false));
    assert!(!take().contains(&"ask".to_string()));
}
