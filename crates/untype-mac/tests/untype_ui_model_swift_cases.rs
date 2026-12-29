//! Not in the Swift tests: `fixtures/ui_model.json` holds 655 scripted lives
//! of the real Swift `UntypeUIModel` (12,915 records: 395 written ones and 260
//! random walks), recorded by `test_scripts/swift-recorders/uimodel` with
//! the session, the audio, the overlay, the delivery, the apps, the clock
//! and the network replaced by logging stand-ins. After every step it has
//! the ordered list of all the model did (events and calls, with their
//! arguments) and every published value that changed. The port must do the
//! same, step by step.
//!
//! Two orders are not compared, because in Swift they are up to the thread
//! pool: a toggled operator's call of the runtime comes last in its step, and
//! the lines of a step that starts two sessions at once (`burst`) are sorted.
//!
//! The model reads its settings, keys and prompts from the home folder, so
//! the cases are played by child processes of this test, each with an empty
//! environment and a temporary home of its own.
#![cfg(feature = "app")]

mod ui_model_support;

use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::Value;
use ui_model_support::{Player, StepRecord};

const WORKERS: usize = 8;

fn fixture() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ui_model.json");
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn expected(strings: &[Value], step: &Value) -> StepRecord {
    let text = |index: &Value| strings[index.as_u64().unwrap() as usize].as_str().unwrap().to_string();
    StepRecord {
        log: step[0].as_array().unwrap().iter().map(text).filter_map(|line| without_video(&line)).collect(),
        state: step[1].as_object().unwrap().iter().map(|(key, value)| (key.clone(), text(value))).collect(),
    }
}

/// Swift's line without what this app no longer has: the video digest is told of every dictation,
/// and the last value of `getters` is its language model.
fn without_video(line: &str) -> Option<String> {
    if line.starts_with("video dictating ") {
        return None;
    }
    let shorter = line.strip_prefix("getters ").and_then(|values| values.rsplit_once(' '));
    Some(shorter.map_or_else(|| line.to_string(), |(kept, _)| format!("getters {kept}")))
}

/// The key of "expired key" expired on 2020-01-01: the days since then grow by one every day.
fn without_age(record: StepRecord) -> StepRecord {
    let age = |line: String| match line.split_once(" expired ").zip(line.split_once(" days ago (")) {
        Some(((before, _), (_, after))) => format!("{before} expired N days ago ({after}"),
        None => line,
    };
    StepRecord {
        log: record.log.into_iter().map(age).collect(),
        state: record.state.into_iter().map(|(key, value)| (key, age(value))).collect(),
    }
}

/// Plays the cases of one worker. Run by the test below only.
#[test]
#[ignore = "a child process of the_model_does_what_swift_did"]
fn worker() {
    let Ok(worker) = std::env::var("UI_MODEL_WORKER") else { return };
    let worker: usize = worker.parse().unwrap();
    let home = std::env::var("CFFIXED_USER_HOME").unwrap();
    assert!(home.contains("untype-ui-model"), "never the user's home");
    let fixture = fixture();
    let strings = fixture["strings"].as_array().unwrap();
    let steps = fixture["steps"].as_array().unwrap();
    let mut played = 0;
    let mut wrong = 0;
    for (index, case) in fixture["cases"].as_array().unwrap().iter().enumerate() {
        let name = case["name"].as_str().unwrap();
        if index % WORKERS != worker || std::env::var("UI_MODEL_CASE").is_ok_and(|only| only != name) {
            continue;
        }
        let mut player = Player::new(&home, case);
        let script = case["steps"].as_array().unwrap().iter().map(|step| Some(&steps[step.as_u64().unwrap() as usize]));
        for (at, step) in std::iter::once(None).chain(script).enumerate() {
            let expected = expected(strings, &fixture["results"][index][at]);
            let record = without_age(player.play(step, &expected));
            let expected = without_age(expected);
            played += 1;
            if record != expected {
                wrong += 1;
                println!("case {index} {name:?}, step {at} {}", step.unwrap_or(&Value::Null));
                for line in diff(&expected, &record) {
                    println!("    {line}");
                }
                break;
            }
        }
    }
    println!("played {played} steps, {wrong} cases differ");
    assert_eq!(wrong, 0);
}

fn diff(expected: &StepRecord, record: &StepRecord) -> Vec<String> {
    let mut lines = Vec::new();
    if expected.log != record.log {
        lines.extend(expected.log.iter().map(|line| format!("swift: {line}")));
        lines.extend(record.log.iter().map(|line| format!("rust:  {line}")));
    }
    let keys = expected.state.keys().chain(record.state.keys()).collect::<std::collections::BTreeSet<_>>();
    for key in keys {
        let (swift, rust) = (expected.state.get(key), record.state.get(key));
        if swift != rust {
            lines.push(format!("{key}: swift {swift:?}, rust {rust:?}"));
        }
    }
    lines
}

#[test]
fn the_model_does_what_swift_did() {
    let program = std::env::current_exe().unwrap();
    let children: Vec<_> = (0..WORKERS)
        .map(|worker| {
            let home = tempfile::Builder::new().prefix("untype-ui-model").tempdir().unwrap();
            let mut command = Command::new(&program);
            command
                .args(["worker", "--exact", "--ignored", "--nocapture"])
                .env_clear()
                .env("CFFIXED_USER_HOME", home.path())
                .env("HOME", home.path())
                .env("PATH", "/usr/bin:/bin")
                .env("TZ", "Europe/Athens")
                .env("UI_MODEL_WORKER", worker.to_string())
                .current_dir(home.path())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            if let Ok(case) = std::env::var("UI_MODEL_CASE") {
                command.env("UI_MODEL_CASE", case);
            }
            let child = command.spawn().unwrap();
            // The pipes are read by threads: a long report must not block a worker.
            (home, std::thread::spawn(move || child.wait_with_output().unwrap()))
        })
        .collect();
    let mut failures = String::new();
    let mut played = 0;
    for (home, output) in children {
        let output = output.join().unwrap();
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        if !output.status.success() {
            failures += &text;
            failures += &String::from_utf8_lossy(&output.stderr);
        }
        let summary = text.lines().find_map(|line| line.split_once("played ")).and_then(|(_, rest)| rest.split_once(' '));
        played += summary.map_or(0, |(steps, _)| steps.parse::<usize>().unwrap());
        drop(home);
    }
    assert!(failures.is_empty(), "{failures}");
    if std::env::var("UI_MODEL_CASE").is_err() {
        let steps: usize = fixture()["results"].as_array().unwrap().iter().map(|case| case.as_array().unwrap().len()).sum();
        assert_eq!(played, steps);
    }
}
