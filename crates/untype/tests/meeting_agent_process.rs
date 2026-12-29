//! `untype meeting-agent`, the assistant's helper process, from its first
//! line to its last, with a stand-in for the model's server.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use serde_json::{Value, json};

const LONG: Duration = Duration::from_secs(20);

/// A request the helper sent, and its connection to answer on.
struct Asked {
    body: Value,
    stream: TcpStream,
}

impl Asked {
    fn event(&mut self, event: Value) {
        self.stream.write_all(format!("event: {}\ndata: {event}\n\n", event["type"].as_str().unwrap()).as_bytes()).unwrap();
        self.stream.flush().unwrap();
    }

    fn text(&mut self, text: &str) {
        self.event(json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}}));
    }

    fn begin(&mut self, text: &str) {
        self.stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n").unwrap();
        self.event(json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}));
        self.text(text);
    }

    fn end(mut self, stop: &str) {
        self.event(json!({"type": "message_delta", "delta": {"stop_reason": stop}}));
        self.event(json!({"type": "message_stop"}));
    }

    fn call(&mut self, name: &str) {
        self.event(json!({"type": "content_block_start", "index": 1, "content_block": {"type": "tool_use", "id": "t1", "name": name, "input": {}}}));
    }

    /// The last message's text of each block, or its results.
    fn questions(&self) -> Vec<String> {
        let messages = self.body["messages"].as_array().unwrap().iter();
        messages
            .filter(|message| message["role"] == "user" && message["content"][0]["type"] == "text")
            .map(|message| message["content"][0]["text"].as_str().unwrap().split('\n').next().unwrap().to_string())
            .collect()
    }
}

fn accept(listener: &TcpListener, asked: &Sender<Asked>) {
    let mut stream = listener.accept().unwrap().0;
    let (mut request, mut buffer) = (Vec::new(), [0; 1 << 16]);
    loop {
        let count = stream.read(&mut buffer).unwrap();
        request.extend_from_slice(&buffer[..count]);
        let Some(end) = request.windows(4).position(|window| window == b"\r\n\r\n") else { continue };
        let head = String::from_utf8_lossy(&request[..end]).to_lowercase();
        assert!(head.starts_with("post /v1/messages ") && head.contains("x-api-key: secret"), "{head}");
        let length: usize = head.lines().find_map(|line| line.strip_prefix("content-length: ")?.parse().ok()).unwrap();
        if request.len() >= end + 4 + length {
            let body = serde_json::from_slice(&request[end + 4..]).unwrap();
            let _ = asked.send(Asked { body, stream });
            return;
        }
    }
}

struct Helper {
    child: Child,
    input: Option<ChildStdin>,
    events: Receiver<Value>,
    asked: Receiver<Asked>,
}

impl Helper {
    fn start(home: &Path) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let (send, asked) = channel();
        std::thread::spawn(move || {
            loop {
                accept(&listener, &send);
            }
        });
        let mut child = Command::new(env!("CARGO_BIN_EXE_untype"))
            .args(["meeting-agent", "serve"])
            .env_clear()
            .env("HOME", home)
            .env("UNTYPE_AGENT_HOME", home.join("agent"))
            .env("UNTYPE_AGENT_LLM_PROVIDER", "azure-anthropic")
            .env("UNTYPE_AGENT_LLM_MODEL", "claude-sonnet-5-5")
            .env("ANTHROPIC_FOUNDRY_API_KEY", "secret")
            .env("ANTHROPIC_FOUNDRY_BASE_URL", address)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let (send, events) = channel();
        std::thread::spawn(move || {
            for line in output.lines() {
                let _ = send.send(serde_json::from_str(&line.unwrap()).unwrap());
            }
        });
        let helper = Self { input: child.stdin.take(), child, events, asked };
        assert_eq!(helper.next(), json!({"type": "ready", "provider": "azure-anthropic", "model": "claude-sonnet-5-5"}));
        helper
    }

    fn send(&mut self, request: Value) {
        writeln!(self.input.as_mut().unwrap(), "{request}").unwrap();
    }

    fn open(&mut self, folder: &Path) -> Value {
        self.send(json!({"type": "open", "folder": folder, "key": "k", "recording": true}));
        let opened = self.next();
        assert_eq!(opened["type"], "opened");
        opened["history"].clone()
    }

    fn ask(&mut self, id: &str) {
        self.send(json!({"type": "ask", "id": id, "text": id}));
    }

    fn next(&self) -> Value {
        self.events.recv_timeout(LONG).expect("an event")
    }

    fn request(&self) -> Asked {
        self.asked.recv_timeout(LONG).expect("a request")
    }

    /// All text until the run ends, as the window shows it; and its failure.
    fn rest(&self) -> (String, Option<String>) {
        let mut text = String::new();
        loop {
            let event = self.next();
            match event["type"].as_str().unwrap() {
                "text" => {
                    if event["reset"] == true {
                        text.clear();
                    }
                    text.push_str(event["delta"].as_str().unwrap());
                }
                "run_end" => return (text, event["failure"].as_str().map(str::to_string)),
                _ => {}
            }
        }
    }

    fn close(mut self) {
        self.input.take();
        assert!(self.child.wait().unwrap().success());
    }
}

fn shown(items: &[(&str, &str)]) -> Value {
    items.iter().map(|(role, text)| json!({"role": role, "text": text})).collect()
}

#[test]
fn a_whole_conversation() {
    let home = tempfile::tempdir().unwrap();
    let mut helper = Helper::start(home.path());
    helper.ask("early");
    assert_eq!(helper.next(), json!({"type": "error", "message": "no meeting is open"}));
    assert_eq!(helper.open(home.path()), json!([]));

    // A tool, and a question asked while it answers.
    helper.ask("Q1");
    assert_eq!(helper.next(), json!({"type": "run_start"}));
    let mut asked = helper.request();
    assert_eq!(asked.questions(), ["Q1"]);
    asked.begin("Let me look.");
    assert_eq!(helper.next(), json!({"type": "text", "delta": "Let me look."}));
    helper.ask("Q2");
    helper.ask("Q2");
    helper.send(json!({"type": "zzz"}));
    assert_eq!(helper.next()["type"], "error", "the questions were taken before this");
    asked.call("meeting_overview");
    asked.end("tool_use");
    assert_eq!(helper.next(), json!({"type": "tool", "name": "meeting_overview"}));
    let mut asked = helper.request();
    assert_eq!(asked.questions(), ["Q1", "Q2"]);
    let messages = asked.body["messages"].as_array().unwrap();
    assert_eq!(messages[2]["content"][0]["type"], "tool_result", "the result follows its call");
    assert_eq!(messages.len(), 4);
    asked.begin("Done.");
    asked.end("end_turn");
    assert_eq!(helper.rest(), ("\n\nDone.".to_string(), None));

    // Stopped in the middle: kept for the window, not for the model.
    helper.ask("Q3");
    let mut asked = helper.request();
    asked.begin("half");
    while helper.next()["type"] != "text" {}
    helper.send(json!({"type": "abort"}));
    assert_eq!(helper.rest(), (String::new(), Some("aborted".to_string())));
    helper.ask("Q4");
    let mut asked = helper.request();
    assert_eq!(asked.questions(), ["Q1", "Q2", "Q3", "Q4"]);
    assert!(!asked.body.to_string().contains("half"));
    asked.begin("four");
    asked.end("end_turn");
    assert_eq!(helper.rest(), ("four".to_string(), None));
    helper.close();

    let mut helper = Helper::start(home.path());
    let history = shown(&[
        ("user", "Q1"), ("assistant", "Let me look."), ("user", "Q2"), ("assistant", "Done."),
        ("user", "Q3"), ("assistant", "half"), ("user", "Q4"), ("assistant", "four"),
    ]);
    assert_eq!(helper.open(home.path()), history);
    helper.close();
}

#[test]
fn a_broken_connection_is_tried_again_and_a_refusal_is_told() {
    let home = tempfile::tempdir().unwrap();
    let mut helper = Helper::start(home.path());
    helper.open(home.path());
    helper.ask("Q1");
    let mut asked = helper.request();
    asked.begin("half");
    drop(asked);
    let mut asked = helper.request();
    asked.begin("whole");
    asked.end("end_turn");
    assert_eq!(helper.rest(), ("whole".to_string(), None), "the first beginning is taken away");

    helper.ask("Q2");
    let mut asked = helper.request();
    asked.stream.write_all(b"HTTP/1.1 400 Bad\r\nconnection: close\r\n\r\nno").unwrap();
    drop(asked);
    let failure = helper.rest().1.unwrap();
    assert!(failure.starts_with("model error: 400 no"), "{failure}");

    // untype quits while the model still answers.
    helper.ask("Q3");
    let _asked = helper.request();
    helper.close();
}

#[test]
fn what_is_missing_is_said() {
    let run = |arguments: &[&str], settings: &[(&str, &str)]| {
        let output = Command::new(env!("CARGO_BIN_EXE_untype")).arg("meeting-agent").args(arguments)
            .env_clear().envs(settings.iter().copied()).stdin(Stdio::null()).output().unwrap();
        (output.status.success(), serde_json::from_slice::<Value>(&output.stdout).unwrap())
    };
    let fatal = |settings: &[(&str, &str)]| {
        let (is_success, event) = run(&["serve"], settings);
        assert!(!is_success && event["type"] == "fatal");
        event["message"].as_str().unwrap().to_string()
    };
    let home = ("UNTYPE_AGENT_HOME", "/nonexistent");
    let provider = ("UNTYPE_AGENT_LLM_PROVIDER", "openai");
    assert_eq!(fatal(&[]), "UNTYPE_AGENT_HOME is not set");
    assert_eq!(fatal(&[home, provider]), "UNTYPE_AGENT_LLM_MODEL is not set");
    assert!(fatal(&[home, provider, ("UNTYPE_AGENT_LLM_MODEL", "x")]).contains("openai/x is not one the assistant knows"));
    assert!(fatal(&[home, provider, ("UNTYPE_AGENT_LLM_MODEL", "gpt-5.1")]).contains("no API key"));
    let (is_success, catalog) = run(&["catalog"], &[]);
    assert!(is_success);
    assert_eq!(catalog["providers"].as_array().unwrap().len(), 5);
}
