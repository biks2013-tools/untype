//! Whole conversations with a stand-in for the assistant's helper (a shell
//! script), against what the real Swift model showed, logged and sent
//! (`fixtures/models_group.json`).
//!
//! One test, because it sets the home folder of the process.
#![cfg(feature = "models")]

mod models_support;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use models_support::{FIXTURE, clean, program};
use serde_json::{Value, json};
use untype_core::dotenv_editor::DotenvEditor;
use untype_core::swift_json;
use untype_mac::main_queue::immediate_hop;
use untype_mac::meeting_assistant::*;

fn sorted(mut values: Vec<Value>) -> Vec<Value> {
    values.sort_by_key(|value| swift_json::serialize(&json!([value]), swift_json::Options::SORTED_KEYS));
    values
}

/// The helper as the Swift app starts it, which the recordings hold.
fn node(program: PathBuf, script: PathBuf) -> MeetingAssistantInstallation {
    let arguments = vec!["--disable-warning=ExperimentalWarning".to_string(), script.to_str().unwrap().to_string()];
    MeetingAssistantInstallation::new(program, arguments, script.parent().unwrap())
}

fn conversation(index: usize, home: &Path) {
    let input = &FIXTURE["inputs"]["conversation"][index];
    let folder = tempfile::tempdir().unwrap();
    let (dir, app) = (folder.path(), folder.path().join("app"));
    let rec = dir.join("recording-2026-11-20-10-10");
    let rec2 = dir.join("Named-recording-2026-11-20-10-10");
    std::fs::create_dir_all(&rec).unwrap();
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(rec.join("note.rtf"), FIXTURE["inputs"]["rtf"].as_str().unwrap()).unwrap();
    program(&dir.join("node"), FIXTURE["inputs"]["node"].as_str().unwrap());
    for (name, text) in input["files"].as_object().unwrap() {
        std::fs::write(app.join(name), text.as_str().unwrap().replace("REC", rec.to_str().unwrap())).unwrap();
    }
    let installation = node(dir.join("node"), app.join("main.js"));
    let model = MeetingAssistantModel::new_with(Some(installation), immediate_hop());
    let events: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = events.clone();
    model.set_on_event(Arc::new(move |line| seen.lock().unwrap().push(line.to_string())));
    let seen = events.clone();
    model.set_before_ask(Arc::new(move || seen.lock().unwrap().push("before".to_string())));

    let read_log = || std::fs::read_to_string(app.join("log")).unwrap_or_default();
    let path = |value: &Value| -> Option<PathBuf> {
        value.as_str().map(|name| match name {
            "REC" => rec.clone(),
            "REC2" => rec2.clone(),
            other => other.into(),
        })
    };
    let names = [(rec2.to_str().unwrap(), "REC2"), (rec.to_str().unwrap(), "REC"), (dir.to_str().unwrap(), "DIR")];
    let steps = input["steps"].as_array().unwrap();
    let expected = &FIXTURE["outputs"]["conversation"][index];
    assert_eq!(steps.len(), expected["steps"].as_array().unwrap().len());
    for (number, step) in steps.iter().enumerate() {
        match step[0].as_str().unwrap() {
            "ask" => model.ask(step[1].as_str().unwrap()),
            "start" => model.start(),
            "stop" => model.stop(),
            "shutdown" => model.shut_down(),
            "meeting" => model.set_meeting(path(&step[1]).as_deref(), step[2].as_bool().unwrap()),
            "rename" => model.folder_renamed(&path(&step[1]).unwrap(), &path(&step[2]).unwrap()),
            "choose" => model.choose(step[1].as_str().unwrap(), step[2].as_str().unwrap()),
            other => panic!("{other}"),
        }
        let shown = || {
            let state = model.state();
            let events: Vec<Value> = events.lock().unwrap().iter().map(|line| json!(clean(line, &names))).collect();
            json!({
                "messages": state.messages.iter()
                    .map(|message| json!([message.id, message.role.as_str(), message.text])).collect::<Vec<_>>(),
                "streaming": state.streaming, "busy": state.is_busy, "activity": state.activity,
                "problem": state.problem, "name": state.meeting_name, "recording": state.is_recording,
                "hasMeeting": state.has_meeting, "label": state.model_label,
                "choice": state.choice.map(|choice| [choice.provider, choice.model]),
                "events": sorted(events),
            })
        };
        let mut wanted = expected["steps"][number].clone();
        wanted["events"] = json!(sorted(wanted["events"].as_array().unwrap().clone()));
        // Until it is as Swift had it; then nothing more may come.
        let start = Instant::now();
        while shown() != wanted && start.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(shown(), wanted, "conversation {index}, step {number}: {step}");
        events.lock().unwrap().clear();
    }

    let wanted = expected["log"].as_array().unwrap().clone();
    let mut asked = HashSet::new();
    let mut parsed = || -> Vec<Value> {
        read_log()
            .lines()
            .map(|line| {
                let Some(request) = line.strip_prefix("in ") else {
                    return json!(clean(line, &[(home.to_str().unwrap(), "HOME")]));
                };
                let mut request: Value = serde_json::from_str(request).unwrap();
                if request["type"] == "ask" {
                    asked.insert(request["id"].as_str().unwrap().to_string());
                    request["id"] = json!("Q");
                }
                for value in request.as_object_mut().unwrap().values_mut() {
                    if let Some(text) = value.as_str() {
                        *value = json!(clean(text, &names));
                    }
                }
                request
            })
            .collect()
    };
    // The documents are read side by side, so their answers have no order.
    let order = |log: Vec<Value>| if index == 5 { sorted(log) } else { log };
    let start = Instant::now();
    while parsed().len() < wanted.len() && start.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let log = parsed();
    let questions = log.iter().filter(|request| request["type"] == "ask").count();
    assert_eq!(order(log), order(wanted), "conversation {index}");
    assert_eq!(asked.len(), questions, "every question has an id of its own");
    model.shut_down();
}

#[test]
fn conversations_go_as_in_swift() {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: the only test of this program; no other thread runs yet.
    unsafe { std::env::set_var("CFFIXED_USER_HOME", home.path()) };
    let azure = MeetingAssistantChoice::new("azure", "gpt-5.1");
    MeetingAssistantSettings::save(&azure).unwrap();
    // The first one changes the model in the shared settings.
    let count = FIXTURE["inputs"]["conversation"].as_array().unwrap().len();
    std::thread::scope(|scope| {
        for index in 1..count {
            let home = home.path();
            scope.spawn(move || conversation(index, home));
        }
    });
    conversation(0, home.path());
    let saved = std::fs::read_to_string(DotenvEditor::user_env_url(home.path())).unwrap();
    assert!(saved.contains("UNTYPE_AGENT_LLM_PROVIDER=google\n"));

    // The list of models, asked of the helper.
    let folder = tempfile::tempdir().unwrap();
    program(&folder.path().join("node"), FIXTURE["inputs"]["node"].as_str().unwrap());
    let installation = node(folder.path().join("node"), folder.path().join("main.js"));
    let model = MeetingAssistantModel::new_with(Some(installation), immediate_hop());
    let wait = |done: &dyn Fn(&MeetingAssistantState) -> bool| {
        let start = Instant::now();
        while !done(&model.state()) && start.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(20));
        }
        model.state()
    };
    model.load_catalog();
    assert_eq!(
        wait(&|state| state.catalog_problem.is_some()).catalog_problem.as_deref(),
        Some("The list of models could not be read: The data couldn’t be read because it isn’t in the correct format.")
    );
    let catalog = r#"{"providers":[{"id":"xai","name":"xAI","configured":false,"models":[]}]}"#;
    std::fs::write(folder.path().join("catalog"), catalog).unwrap();
    model.load_catalog();
    let state = wait(&|state| state.catalog.is_some());
    assert_eq!(state.catalog.unwrap().providers[0].id, "xai");
    assert_eq!(state.catalog_problem, None);

    // A helper that is not there.
    let installation = node(folder.path().join("none"), folder.path().join("main.js"));
    let model = MeetingAssistantModel::new_with(Some(installation), immediate_hop());
    model.start();
    assert_eq!(
        model.state().problem.as_deref(),
        Some("The assistant could not be started: The file “none” doesn’t exist.")
    );
}
