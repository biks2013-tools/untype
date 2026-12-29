//! The text group against what the real Swift code gave for the same inputs
//! (`fixtures/text_group.json`, written by a Swift program that calls
//! `UntypeMac` of untype-s; macOS 27).
#![cfg(feature = "text")]

use std::path::Path;
use std::sync::LazyLock;

use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use serde_json::{Value, json};
use untype_mac::caret_indicator::{CaretIndicatorLayout, CaretLocator};
use untype_mac::focused_input_delivery::{FocusedInputDelivery, FocusedInputDeliveryError};
use untype_mac::focused_input_helper::FocusedInputHelperMain;
use untype_mac::hands_free_punctuation::{
    HandsFreeTextFlow, LiveCaretContext, LiveUtteranceShaper, UserKeystroke, UserTypingTrail,
};
use untype_mac::live_focused_input_typer::{
    LiveFocusedInputTyper, LiveInputEdit, LiveKeyboardPoster, LiveTranscriptText,
};
use untype_mac::sentence_context::SentenceSpan;
use untype_mac::terminal_prompt::TerminalPromptParser;
use untype_mac::turn_field_text::{TurnFieldRegion, TypedTailModel};
use untype_mac::window_text_capture::{WindowTextCollector, WindowTextNode};

static FIXTURE: LazyLock<Value> = LazyLock::new(|| {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/text_group.json");
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
});

/// Every input of a section with what Swift made of it; all differences are
/// reported together.
fn check(name: &str, port: impl Fn(&Value) -> Value) {
    let inputs = list(&FIXTURE["inputs"][name]);
    let outputs = list(&FIXTURE["outputs"][name]);
    assert_eq!(inputs.len(), outputs.len());
    assert!(!inputs.is_empty());
    let mut wrong = Vec::new();
    for (index, (input, expected)) in inputs.iter().zip(outputs).enumerate() {
        let actual = port(input);
        if actual != *expected {
            wrong.push(format!("#{index} {input}\n  swift {expected}\n  rust  {actual}"));
        }
    }
    let count = wrong.len();
    wrong.truncate(8);
    assert!(wrong.is_empty(), "{count} of {} differ in {name}:\n{}", inputs.len(), wrong.join("\n"));
}

fn list(value: &Value) -> &Vec<Value> {
    value.as_array().unwrap()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn number(value: &Value) -> f64 {
    value.as_f64().unwrap()
}

/// Each step of a sequence with what it left.
fn steps(input: &Value, step: impl FnMut(&Value) -> Value) -> Value {
    list(input).iter().map(step).collect()
}

fn keystroke(value: &Value) -> Option<UserKeystroke> {
    Some(match value["key"].as_str()? {
        "text" => UserKeystroke::Text(text(&value["text"]).to_string()),
        "erase" => UserKeystroke::Erase,
        "eraseWord" => UserKeystroke::EraseWord,
        "move" => UserKeystroke::Move,
        other => panic!("{other}"),
    })
}

fn context(value: &Value) -> Option<LiveCaretContext> {
    Some(LiveCaretContext::new(value.get("before")?.as_str().unwrap(), value["endsLine"].as_bool()))
}

fn rect(value: &Value) -> CGRect {
    CGRect {
        origin: CGPoint { x: number(&value[0]), y: number(&value[1]) },
        size: CGSize { width: number(&value[2]), height: number(&value[3]) },
    }
}

fn delivery_error(error: &FocusedInputDeliveryError) -> Value {
    json!({
        "error": error.message,
        "code": error.code,
        "exit": error.helper_exit_code,
        "diagnostics": error.diagnostics,
    })
}

#[test]
fn the_sentence_around_the_caret() {
    check("around", |input| {
        SentenceSpan::around(input["caret"].as_i64().unwrap(), text(&input["text"])).map_or(Value::Null, |span| {
            json!({
                "location": span.location,
                "before": span.before,
                "after": span.after,
                "length": span.length(),
            })
        })
    });
    let span = |input: &Value| SentenceSpan::new(0, text(&input["before"]), text(&input["after"]));
    check("compose", |input| span(input).compose(text(&input["text"])).into());
    check("dictation_only", |input| span(input).dictation_only(text(&input["text"])).into());
}

#[test]
fn the_turns_text_in_the_field() {
    check("in_field", |input| {
        TurnFieldRegion::in_field(text(&input["value"]), text(&input["before"]), text(&input["after"]))
            .map_or(Value::Null, |range| json!([range.location, range.length]))
    });
    check("in_prompt", |input| {
        let (kept, rest) = TurnFieldRegion::in_prompt(text(&input["now"]), text(&input["press"]));
        json!([kept, rest])
    });
    check("tail", |input| {
        let mut tail = TypedTailModel::new(text(&input["text"]));
        steps(&input["ops"], |step| {
            match keystroke(step) {
                Some(keystroke) => tail.note(&keystroke),
                None => tail.typed(&LiveInputEdit::new(
                    step["delete"].as_u64().unwrap() as usize,
                    text(&step["insert"]),
                )),
            }
            json!([tail.text(), tail.touched()])
        })
    });
}

#[test]
fn the_terminal_prompt() {
    check("terminal", |input| {
        let screen = text(input);
        json!([
            TerminalPromptParser::box_text(screen),
            TerminalPromptParser::prompt(screen),
            TerminalPromptParser::spaces_for_empty_cells(screen),
        ])
    });
}

#[test]
fn the_live_text() {
    check("edit", |input| {
        let edit = LiveInputEdit::between(text(&input["typed"]), text(&input["target"]));
        json!([edit.delete_count, edit.insert, edit.is_empty()])
    });
    check("chunks", |input| json!(LiveKeyboardPoster::unicode_chunks(text(input))));
    check("transcript", |input| {
        let mut transcript = LiveTranscriptText::new();
        steps(input, |step| {
            if step[0].as_bool().unwrap() {
                transcript.commit_final(text(&step[1]));
            } else {
                transcript.update_partial(text(&step[1]));
            }
            json!([transcript.committed(), transcript.partial(), transcript.text()])
        })
    });
    check("same_words", |input| LiveFocusedInputTyper::same_words(text(&input["a"]), text(&input["b"])).into());
}

#[test]
fn hands_free_utterances() {
    check("shape", |input| {
        let context = context(&input["context"]);
        LiveUtteranceShaper::shape(text(&input["text"]), context.as_ref(), input["period"].as_bool().unwrap()).into()
    });
    check("period", |input| LiveUtteranceShaper::without_closing_period(text(input)).into());
    check("erase_word", |input| UserTypingTrail::erasing_word(text(input)).into());
    check("trail", |input| {
        let mut trail = UserTypingTrail::new();
        steps(&input["ops"], |step| {
            trail.note(&keystroke(step).unwrap());
            json!([trail.typed(), trail.moved(), trail.before(text(&input["written"]))])
        })
    });
    check("flow", |input| {
        let mut flow = HandsFreeTextFlow::new(input["pause"].as_f64());
        steps(&input["ops"], |step| {
            let mut reads = 0;
            let read = || {
                reads += 1;
                context(&step["context"])
            };
            if let Some(keystroke) = keystroke(step) {
                flow.note(&keystroke);
            } else if step["final"].as_bool().unwrap() {
                flow.commit_final(text(&step["text"]), number(&step["now"]), read);
            } else {
                flow.update_partial(text(&step["text"]), number(&step["now"]), read);
            }
            json!([flow.committed(), flow.text(), reads])
        })
    });
}

#[test]
fn window_text() {
    fn node(value: &Value) -> WindowTextNode {
        WindowTextNode {
            role: text(&value["role"]).to_string(),
            subrole: value["subrole"].as_str().map(str::to_string),
            value: value["value"].as_str().map(str::to_string),
            children: list(&value["children"]).iter().map(node).collect(),
        }
    }
    check("window", |input| {
        json!(WindowTextCollector::text_with(&node(&input["root"]), input["max"].as_u64().unwrap() as usize))
    });
    check("own_text", |input| {
        let (role, subrole) = (text(&input["role"]), input["subrole"].as_str());
        let own = WindowTextCollector::own_text(role, subrole, input["value"].as_str());
        let descends = WindowTextCollector::descends(role, subrole, own.is_some());
        json!([own, descends])
    });
}

#[test]
fn the_caret_indicator() {
    // Numbers are compared as numbers: `1.0` is written `1` in the fixture.
    check("frame", |input| {
        let screens: Vec<CGRect> = list(&input["screens"]).iter().map(rect).collect();
        CaretIndicatorLayout::frame(rect(&input["caret"]), number(&input["height"]), &screens).map_or(
            Value::Null,
            |frame| {
                let as_written = |value: f64| {
                    if value.fract() == 0.0 { json!(value as i64) } else { json!(value) }
                };
                Value::from([frame.origin.x, frame.origin.y, frame.size.width, frame.size.height].map(as_written).to_vec())
            },
        )
    });
    check("usable", |input| CaretLocator::is_usable(rect(input)).into());
}

#[test]
fn the_helper_and_its_output() {
    check("parse_result", |input| match FocusedInputDelivery::parse_helper_result(text(input)) {
        Ok(result) => FocusedInputHelperMain::encode_result(&result).into(),
        Err(error) => error.downcast_ref().map_or(json!({ "other": true }), delivery_error),
    });
    check("diagnostics", |input| FocusedInputDelivery::trim_for_diagnostics(text(input)).into());
    check("bundled", |input| {
        FocusedInputDelivery::is_bundled_app(input["bundle"].as_str().map(Path::new), input["executable"].as_str())
            .into()
    });
    check("command", |input| {
        let arguments: Vec<String> = list(input).iter().map(|argument| text(argument).to_string()).collect();
        match FocusedInputHelperMain::parse_command(&arguments) {
            Ok(command) => json!([command.command, command.method.as_str()]),
            Err(error) => delivery_error(&error),
        }
    });
    check("helper_path", |input| match FocusedInputDelivery::resolve_helper_path(input.as_str()) {
        Ok(path) => path.into(),
        Err(error) => delivery_error(&error),
    });
    check("browser", |input| FocusedInputHelperMain::is_browser_bundle_identifier(text(input)).into());
}
