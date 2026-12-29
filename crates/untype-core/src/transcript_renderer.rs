//! Port of Sources/UntypeCore/TranscriptRenderer.swift

use std::sync::{Arc, Mutex, MutexGuard};

use crate::resolved_config::OutputMode;
use crate::stream_writer::TextOutput;
use crate::swift_compat;

pub trait TranscriptRendering: Send + Sync {
    fn partial(&self, text: &str);
    /// Swift `final`, a keyword in Rust.
    fn r#final(&self, text: &str);
    fn turn_boundary(&self);
    fn refined(&self, text: &str);
    fn dispose(&self);
}

pub struct TranscriptRenderer {
    output: Arc<dyn TextOutput>,
    is_tty: bool,
    terminal_columns: i64,
    effective_mode: OutputMode,
    state: Mutex<RendererState>,
}

#[derive(Default)]
struct RendererState {
    previous_length: i64,
    previous_rows: i64,
    last_partial_text: Option<String>,
    disposed: bool,
}

impl TranscriptRenderer {
    /// The Swift initializer with `terminalColumns` at its default, 80.
    pub fn new(output: Arc<dyn TextOutput>, mode: OutputMode, is_tty: bool) -> Self {
        Self {
            output,
            is_tty,
            terminal_columns: 80,
            effective_mode: if mode == OutputMode::Overwrite && !is_tty { OutputMode::Append } else { mode },
            state: Mutex::default(),
        }
    }

    pub fn with_terminal_columns(mut self, terminal_columns: i64) -> Self {
        self.terminal_columns = terminal_columns.max(1);
        self
    }

    pub fn effective_mode(&self) -> OutputMode {
        self.effective_mode
    }

    fn lock(&self) -> MutexGuard<'_, RendererState> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn rows(&self, text: &str) -> i64 {
        ((swift_compat::count(text) as f64 / self.terminal_columns as f64).ceil() as i64).max(1)
    }
}

impl TranscriptRendering for TranscriptRenderer {
    fn partial(&self, text: &str) {
        let mut state = self.lock();
        if state.disposed {
            return;
        }
        let filtered = filter_marker_tokens(text);
        if filtered.is_empty()
            || state.last_partial_text.as_deref().is_some_and(|last| swift_compat::strings_equal(last, &filtered))
        {
            return;
        }
        state.last_partial_text = Some(filtered.clone());

        match self.effective_mode {
            OutputMode::Overwrite => {
                let safe = sanitize_for_overwrite(&filtered);
                self.output.write(&state.painted(&safe));
                state.previous_length = swift_compat::count(&safe) as i64;
                state.previous_rows = self.rows(&safe);
            }
            OutputMode::Append => self.output.write(&(filtered + "\n")),
            OutputMode::FinalOnly => {}
        }
    }

    fn r#final(&self, text: &str) {
        let mut state = self.lock();
        if state.disposed {
            return;
        }
        state.last_partial_text = None;
        let filtered = filter_marker_tokens(text);

        match self.effective_mode {
            OutputMode::Overwrite => {
                let safe = sanitize_for_overwrite(&filtered);
                self.output.write(&(state.painted(&safe) + "\n"));
                state.previous_length = 0;
                state.previous_rows = 0;
            }
            OutputMode::Append | OutputMode::FinalOnly => self.output.write(&(filtered + "\n")),
        }
    }

    fn turn_boundary(&self) {
        let mut state = self.lock();
        if state.disposed {
            return;
        }
        state.last_partial_text = None;
        self.output.write("\n");
    }

    fn refined(&self, text: &str) {
        let mut state = self.lock();
        if state.disposed {
            return;
        }
        let filtered = filter_marker_tokens(text);
        if filtered.is_empty() {
            return;
        }
        state.last_partial_text = None;
        if self.effective_mode == OutputMode::Overwrite && state.previous_length > 0 {
            self.output.write("\n");
            state.previous_length = 0;
            state.previous_rows = 0;
        }
        self.output.write(&(filtered + "\n\n"));
    }

    fn dispose(&self) {
        let mut state = self.lock();
        if state.disposed {
            return;
        }
        state.disposed = true;
        state.last_partial_text = None;
        if self.effective_mode == OutputMode::Overwrite {
            if state.previous_length > 0 {
                self.output.write("\n");
                state.previous_length = 0;
                state.previous_rows = 0;
            }
            if self.is_tty {
                self.output.write("\u{1B}[2K\r");
            }
        }
    }
}

impl RendererState {
    /// `prefix + safe + padding`, as both `partial` and `final` write it.
    fn painted(&self, safe: &str) -> String {
        let padding =
            if self.previous_rows <= 1 { (self.previous_length - swift_compat::count(safe) as i64).max(0) } else { 0 };
        self.overwrite_prefix() + safe + &" ".repeat(padding as usize)
    }

    fn overwrite_prefix(&self) -> String {
        if self.previous_rows <= 1 {
            return "\r".to_string();
        }

        let lines_up = self.previous_rows - 1;
        let mut sequence = format!("\u{1B}[{lines_up}A\r");
        for row in 0..self.previous_rows {
            sequence.push_str("\u{1B}[2K");
            if row < self.previous_rows - 1 {
                sequence.push_str("\u{1B}[1B\r");
            }
        }
        sequence + &format!("\u{1B}[{lines_up}A\r")
    }
}

/// Swift: the regular expression `\r\n|\r|\n` replaced by a space.
fn sanitize_for_overwrite(text: &str) -> String {
    text.replace("\r\n", " ").replace(['\r', '\n'], " ")
}

fn filter_marker_tokens(text: &str) -> String {
    let text = swift_compat::replacing_occurrences(text, "<end>", "");
    let text = swift_compat::replacing_occurrences(&text, "<fin>", "");
    swift_compat::trim_whitespaces_and_newlines(&text).to_string()
}
