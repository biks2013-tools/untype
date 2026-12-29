//! The helper's work: takes untype's requests, lets the agent answer, says
//! what happens.

use std::collections::HashSet;
use std::io::{BufRead as _, Write as _};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use agent_rustlib::agent::{Agent, Live, Long, Question, Settings};
use agent_rustlib::entry::{Body, Entry};
use agent_rustlib::llm::Model;
use agent_rustlib::store::JsonlStore;
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::Instant;

use super::catalog::{Environment, Provider};
use super::conversation;
use super::meeting_files::meeting_now;
use super::tools::{Assistant, Meeting, tools};

/// How many minutes of transcript go along with every question.
const RECENT_MINUTES: i64 = 3;
/// The window is told of news at most this often.
const TELL_INTERVAL: Duration = Duration::from_millis(100);

/// Says something to untype: one JSON object on a line of its own.
pub fn emit(event: &Value) {
    let mut output = std::io::stdout().lock();
    // untype has gone when this fails; the end of the input says so too.
    let _ = writeln!(output, "{event}").and_then(|()| output.flush());
}

fn required(environment: Environment, name: &str) -> Result<String, String> {
    let value = environment(name).map(|value| value.trim().to_string());
    value.filter(|value| !value.is_empty()).ok_or_else(|| format!("{name} is not set"))
}

/// The provider and the model the settings name.
fn model(environment: Environment) -> Result<(Provider, Model), String> {
    let provider_id = required(environment, "UNTYPE_AGENT_LLM_PROVIDER")?;
    let model_id = required(environment, "UNTYPE_AGENT_LLM_MODEL")?;
    let (provider, profile) =
        Provider::from_id(&provider_id).and_then(|provider| Some((provider, provider.model(&model_id)?))).ok_or_else(
            || {
                format!(
                    "the assistant's model {provider_id}/{model_id} is not one the assistant knows (Settings → Assistant)"
                )
            },
        )?;
    let settings = provider.settings(profile, environment)?;
    Ok((provider, Model::new(settings).map_err(|error| error.to_string())?))
}

fn settings(model: Model) -> Settings {
    Settings {
        model: Ok(Arc::new(model)),
        // The user sees what it does and can stop it.
        max_turns: u32::MAX,
        // No memories, and the tools keep to their own lengths.
        memory_chars: 0,
        result_chars: usize::MAX,
        disabled: HashSet::new(),
        // The tools only read: what is left out can be read again.
        long: Long::LeaveOut,
        questions_wait: true,
        cut_answers_count: false,
        cache_prefix: "untype-meeting".to_string(),
    }
}

pub fn serve(environment: Environment) -> Result<(), String> {
    let home = PathBuf::from(required(environment, "UNTYPE_AGENT_HOME")?);
    let (provider, model) = model(environment)?;
    let ready = json!({"type": "ready", "provider": provider.id(), "model": model.settings.model});
    let store = Arc::new(conversation::store(&home).map_err(|error| error.to_string())?);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    let agent = Agent::new(store.clone(), Assistant::default(), settings(model), tools(), runtime.handle().clone());
    emit(&ready);
    runtime.block_on(async {
        let (sender, mut lines) = tokio::sync::mpsc::unbounded_channel();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().split(b'\n') {
                let Ok(line) = line else { return };
                if sender.send(line).is_err() {
                    return;
                }
            }
        });
        let mut helper = Helper { agent, store, open: None };
        while let Some(line) = lines.recv().await {
            if line.trim_ascii().is_empty() {
                continue;
            }
            let handled = match serde_json::from_slice(&line) {
                Ok(request) => helper.handle(&request).await,
                Err(error) => Err(format!("the request is not JSON: {error}")),
            };
            if let Err(message) = handled {
                emit(&json!({"type": "error", "message": message}));
            }
        }
        // untype closed the pipe: it quit, or restarts the assistant.
        helper.stop().await;
    });
    // A tool that still reads a document is not waited for.
    runtime.shutdown_background();
    Ok(())
}

struct Helper {
    agent: Arc<Agent<Assistant>>,
    store: Arc<JsonlStore>,
    open: Option<Open>,
}

/// The conversation that is open, and who tells the window about it.
struct Open {
    id: i64,
    close: oneshot::Sender<()>,
    teller: JoinHandle<()>,
}

impl Helper {
    async fn handle(&mut self, request: &Value) -> Result<(), String> {
        let string = |key: &str| request.get(key).and_then(Value::as_str);
        let is_recording = request.get("recording").and_then(Value::as_bool);
        match string("type") {
            Some("open") => {
                let (Some(folder), Some(key)) = (string("folder"), string("key")) else {
                    return Err("open needs folder and key".to_string());
                };
                self.stop().await;
                let folder = PathBuf::from(folder);
                let name = folder.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                *self.agent.app().meeting() = Meeting { folder, is_recording: is_recording.unwrap_or(false) };
                let id = conversation::open(&self.store, key).map_err(|error| error.to_string())?;
                let entries = self.agent.store().entries(id).map_err(|error| error.to_string())?;
                let last = entries.last().map_or(0, |entry| entry.id);
                let history: Vec<Value> = conversation::history(entries)
                    .into_iter()
                    .map(|(is_user, text)| json!({"role": if is_user { "user" } else { "assistant" }, "text": text}))
                    .collect();
                emit(&json!({"type": "opened", "key": key, "name": name, "history": history}));
                self.tell(id, last);
                Ok(())
            }
            // The folder was renamed, or the recording ended.
            Some("meeting") => {
                let mut meeting = self.agent.app().meeting();
                if let Some(folder) = string("folder") {
                    meeting.folder = PathBuf::from(folder);
                }
                if let Some(is_recording) = is_recording {
                    meeting.is_recording = is_recording;
                }
                Ok(())
            }
            Some("ask") => self.ask(string("id"), string("text").unwrap_or_default().trim()),
            Some("abort") => {
                if let Some((id, last)) = self.stop().await {
                    self.tell(id, last);
                }
                Ok(())
            }
            // The answer to an `extract` of the older helper; this one reads
            // every document itself.
            Some("extracted") => Ok(()),
            other => Err(format!("unknown request: {}", other.unwrap_or("undefined"))),
        }
    }

    fn ask(&self, id: Option<&str>, text: &str) -> Result<(), String> {
        let open = self.open.as_ref().ok_or("no meeting is open")?;
        if text.is_empty() {
            return Err("the question is empty".to_string());
        }
        let meeting = self.agent.app().meeting().clone();
        let now = meeting_now(&meeting.folder, meeting.is_recording, RECENT_MINUTES);
        let question = Question {
            sent: Some(format!("{text}\n\n<meeting-now>\n{now}\n</meeting-now>")),
            key: id.map(str::to_string),
            ..Question::new(text)
        };
        self.agent.ask(open.id, question).map_err(|error| error.to_string())
    }

    /// Tells the window what happens in a conversation behind the entry `last`.
    fn tell(&mut self, id: i64, last: i64) {
        let (close, closed) = oneshot::channel();
        let teller = Teller { agent: self.agent.clone(), id, last, run: None };
        self.open = Some(Open { id, close, teller: tokio::spawn(teller.work(closed)) });
    }

    /// Stops the answer being written, if there is one, and closes the
    /// conversation. Its number and its last entry.
    async fn stop(&mut self) -> Option<(i64, i64)> {
        let Open { id, close, teller } = self.open.take()?;
        self.agent.stop(id).await;
        let _ = close.send(());
        let _ = teller.await;
        let entries = self.agent.store().entries(id).unwrap_or_default();
        Some((id, entries.last().map_or(0, |entry| entry.id)))
    }
}

struct Teller {
    agent: Arc<Agent<Assistant>>,
    id: i64,
    /// The last entry that was seen.
    last: i64,
    run: Option<Run>,
}

/// An answer under way, as the window shows it.
#[derive(Default)]
struct Run {
    /// The text of the turns that are done.
    done: String,
    shown: String,
    /// How the last turn ended: none before the first has.
    end: Option<Result<(), String>>,
}

impl Run {
    /// Shows the text of a turn behind those before it. A turn that began
    /// again after a failure takes the place of its first beginning.
    fn show(&mut self, turn: &str) {
        if turn.is_empty() {
            return;
        }
        let parted = if self.done.is_empty() { "" } else { "\n\n" };
        let text = format!("{}{parted}{turn}", self.done);
        if text != self.shown {
            match text.strip_prefix(self.shown.as_str()) {
                Some(delta) => emit(&json!({"type": "text", "delta": delta})),
                None => emit(&json!({"type": "text", "reset": true, "delta": text})),
            }
            self.shown = text;
        }
    }
}

/// What the window is told of the end of a turn that was the last.
fn ending(stop_reason: &str, text: &str, error: Option<String>) -> Result<(), String> {
    let failure = match stop_reason {
        "aborted" => return Err("aborted".to_string()),
        "refusal" => error.unwrap_or_else(|| "The model refused to complete the request".to_string()),
        "length" if text.trim().is_empty() => "the answer reached its length limit before any text".to_string(),
        "error" => error.unwrap_or_else(|| "unknown".to_string()),
        _ => return Ok(()),
    };
    Err(format!("model error: {failure}"))
}

impl Teller {
    async fn work(mut self, mut closed: oneshot::Receiver<()>) {
        let mut changed = self.agent.changed(self.id);
        loop {
            self.look();
            let next = Instant::now() + TELL_INTERVAL;
            let news = async {
                let _ = changed.changed().await;
                tokio::time::sleep_until(next).await;
            };
            tokio::select! {
                () = news => {}
                _ = &mut closed => return self.look(),
            }
            changed.borrow_and_update();
        }
    }

    fn look(&mut self) {
        match self.agent.look(self.id, self.last) {
            Ok((entries, live)) => self.tell(entries, &live),
            Err(error) => eprintln!("{error}"),
        }
    }

    fn run(&mut self) -> &mut Run {
        self.run.get_or_insert_with(|| {
            emit(&json!({"type": "run_start"}));
            Run::default()
        })
    }

    fn tell(&mut self, entries: Vec<Entry>, live: &Live) {
        for entry in entries {
            self.last = entry.id;
            let Body::Assistant { text, tool_calls, stop_reason, error, .. } = entry.body else { continue };
            let run = self.run();
            if !text.trim().is_empty() {
                run.show(&text);
                run.done.clone_from(&run.shown);
            }
            for call in tool_calls {
                emit(&json!({"type": "tool", "name": call.name}));
            }
            run.end = Some(ending(&stop_reason, &text, error));
        }
        if live.busy {
            self.run().show(&live.partial_text);
        } else if let Some(run) = self.run.take() {
            match run.end {
                Some(Ok(())) => emit(&json!({"type": "run_end"})),
                Some(Err(failure)) => emit(&json!({"type": "run_end", "failure": failure})),
                None => emit(&json!({"type": "run_end", "failure": "the conversation cannot be saved"})),
            }
        }
    }
}
