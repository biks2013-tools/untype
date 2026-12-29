//! The conversation about one meeting: one file of JSON lines
//! (`UNTYPE_AGENT_HOME/conversations/<key>.jsonl`), kept by Agent-RustLib.
//! Files of the first version (build 124 and 125) are taken over here.

use std::path::Path;

use agent_rustlib::Error;
use agent_rustlib::entry::{Body, Entry, Picture, Raw, ToolCall};
use agent_rustlib::store::{JsonlOptions, JsonlStore, Store as _, Words};
use serde::Deserialize;
use serde_json::{Value, json};

use super::catalog::Provider;

pub fn store(home: &Path) -> Result<JsonlStore, Error> {
    let options = JsonlOptions { one_for_each_subject: true, categories: &[], words: Words::ENGLISH };
    JsonlStore::open(&home.join("conversations"), options)
}

/// The meeting's conversation, a new one when it has none.
pub fn open(store: &JsonlStore, key: &str) -> Result<i64, Error> {
    if let Some(conversation) = store.conversations(Some(key))?.first() {
        // An answer cut off when untype quit is not taken up again.
        store.set_running(conversation.id, false)?;
        return Ok(conversation.id);
    }
    let path = store.file_of(key);
    match first_version(&path)? {
        Some(entries) => take_over(store, key, &path, entries),
        None => store.create(Some(key), key),
    }
}

/// What the window shows: (is it the user's, text).
pub fn history(entries: Vec<Entry>) -> Vec<(bool, String)> {
    let shown = entries.into_iter().filter_map(|entry| match entry.body {
        Body::User { text, .. } => Some((true, text)),
        Body::Assistant { text, .. } if !text.trim().is_empty() => Some((false, text)),
        _ => None,
    });
    shown.collect()
}

// MARK: - The first version

#[derive(Deserialize)]
struct OldCall {
    id: String,
    name: String,
    /// JSON text.
    arguments: String,
}

#[derive(Deserialize)]
struct OldResult {
    call: String,
    name: String,
    text: String,
    picture: Option<Picture>,
    #[serde(default)]
    is_error: bool,
}

/// A line of a file of the first version.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum OldLine {
    Conversation {},
    Question {
        id: String,
        text: String,
        content: String,
    },
    Answer {
        provider: String,
        model: String,
        text: String,
        #[serde(default)]
        calls: Vec<OldCall>,
        native: Vec<Value>,
    },
    ToolResults {
        results: Vec<OldResult>,
    },
    Stopped {
        text: String,
    },
    /// The library shortens it anew when it has to.
    Shortened {},
}

fn answer(text: String, model: String, tool_calls: Vec<ToolCall>, stop_reason: &str, raw: Option<Raw>) -> Body {
    Body::Assistant {
        text,
        thinking: String::new(),
        tool_calls,
        model,
        usage: None,
        stop_reason: stop_reason.to_string(),
        error: None,
        duration_ms: None,
        raw,
    }
}

fn entries(line: OldLine) -> Vec<Body> {
    match line {
        OldLine::Conversation {} | OldLine::Shortened {} => Vec::new(),
        OldLine::Question { id, text, content } => vec![Body::User { text, sent: Some(content), key: Some(id) }],
        OldLine::Stopped { text } => vec![answer(text, String::new(), Vec::new(), "aborted", None)],
        OldLine::Answer { provider, model, text, calls, native } => {
            // Its own blocks still go back to the model that made them.
            let provider = Provider::from_id(&provider).map_or(provider, |known| known.library_id().to_string());
            let model = format!("{provider}/{model}");
            let calls: Vec<ToolCall> = calls
                .into_iter()
                .map(|call| ToolCall {
                    arguments: match call.arguments.trim() {
                        "" => json!({}),
                        text => serde_json::from_str(text).unwrap_or_else(|_| json!(text)),
                    },
                    id: call.id,
                    name: call.name,
                })
                .collect();
            let stop = if calls.is_empty() { "stop" } else { "toolUse" };
            let raw = Raw { of: model.clone(), content: Value::Array(native) };
            vec![answer(text, model, calls, stop, Some(raw))]
        }
        OldLine::ToolResults { results } => results
            .into_iter()
            .map(|result| Body::Tool {
                call_id: result.call,
                name: result.name,
                is_error: result.is_error,
                text: result.text,
                details: Value::Null,
                duration_ms: None,
                picture: result.picture,
            })
            .collect(),
    }
}

/// What a file of the first version holds; none when there is no such file.
fn first_version(path: &Path) -> Result<Option<Vec<Body>>, Error> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(failure(path, &error)),
    };
    let mut lines = bytes.split(|byte| *byte == b'\n').map(serde_json::from_slice::<OldLine>);
    if !matches!(lines.next(), Some(Ok(OldLine::Conversation {}))) {
        return Ok(None);
    }
    Ok(Some(lines.filter_map(Result::ok).flat_map(entries).collect()))
}

fn failure(path: &Path, error: &std::io::Error) -> Error {
    Error::Other(format!("the conversation cannot be read: {}: {error}", path.display()))
}

/// Writes the conversation anew. The old file stays beside it, as `….jsonl.v1`.
fn take_over(store: &JsonlStore, key: &str, path: &Path, entries: Vec<Body>) -> Result<i64, Error> {
    // The first version kept no times: that of its last line stands for all.
    let modified = path.metadata().and_then(|about| about.modified()).map_err(|error| failure(path, &error))?;
    let since = modified.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let at = i64::try_from(since.as_millis()).unwrap_or_default();
    let mut old = path.as_os_str().to_owned();
    old.push(".v1");
    std::fs::rename(path, &old).map_err(|error| failure(path, &error))?;
    let write = || {
        let id = store.create(Some(key), key)?;
        for body in entries {
            if let Err(error) = store.append_at(id, at, body) {
                store.delete(id)?;
                return Err(error);
            }
        }
        Ok(id)
    };
    let written = write();
    if written.is_err() {
        std::fs::rename(&old, path).map_err(|error| failure(path, &error))?;
    }
    written
}
