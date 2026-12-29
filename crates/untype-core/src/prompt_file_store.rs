//! Port of Sources/UntypeCore/PromptFileStore.swift

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

use crate::prompt_config::UntypePromptDefaults;
use crate::swift_compat;
use crate::untype_error::UntypeError;

/// Swift `PromptFileDescriptor.Group`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PromptFileGroup {
    Refinement,
    Translation,
    Composite,
    Ask,
    Selection,
    Screenshot,
    WindowText,
    Transcription,
}

impl PromptFileGroup {
    /// Swift `allCases`.
    pub const ALL_CASES: [Self; 8] = [
        Self::Refinement,
        Self::Translation,
        Self::Composite,
        Self::Ask,
        Self::Selection,
        Self::Screenshot,
        Self::WindowText,
        Self::Transcription,
    ];

    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Refinement => "Refinement",
            Self::Translation => "Translation",
            Self::Composite => "Refine + translate (one call)",
            Self::Ask => "Ask (request to the model)",
            Self::Selection => "Selected text",
            Self::Screenshot => "Screenshot",
            Self::WindowText => "Window text",
            Self::Transcription => "Transcription context",
        }
    }

    /// Swift `Group(rawValue:)`.
    pub fn from_raw(raw_value: &str) -> Option<Self> {
        Self::ALL_CASES.into_iter().find(|group| group.as_str() == raw_value)
    }
}

/// One editable prompt file in `~/.tool-agents/untype/prompts/`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PromptFileDescriptor {
    pub name: &'static str,
    pub title: &'static str,
    pub group: PromptFileGroup,
    pub summary: &'static str,
    pub default_content: &'static str,
    pub required: bool,
    /// Placeholders the file must contain; the runtime substitutes them.
    pub placeholders: &'static [&'static str],
    /// Upper bound on characters (`max_characters`) or on non-empty lines
    /// (`max_lines`, each at most `max_line_characters`), set by the STT provider.
    pub max_characters: Option<i64>,
    pub max_lines: Option<i64>,
    pub max_line_characters: Option<i64>,
}

impl PromptFileDescriptor {
    /// Swift `Identifiable.id`.
    pub fn id(&self) -> &'static str {
        self.name
    }
}

/// Reads, validates and writes the prompt files. Validation mirrors
/// `ConfigResolver::resolve_prompt_config`, so a file saved here never makes a
/// session fail to start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptFileStore {
    pub directory: PathBuf,
}

impl PromptFileStore {
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self { directory: directory.into() }
    }

    /// Swift `userDirectory(home:)`; the default `home` is `untype_home_directory()`.
    pub fn user_directory(home: &Path) -> PathBuf {
        swift_compat::appending_path_component(
            &swift_compat::appending_path_component(&swift_compat::appending_path_component(home, ".tool-agents"), "untype"),
            "prompts",
        )
    }

    pub const DESCRIPTORS: [PromptFileDescriptor; 19] = [
        PromptFileDescriptor {
            name: "001-refinement-system.txt",
            title: "Refinement — system prompt",
            group: PromptFileGroup::Refinement,
            summary: "Cleans the transcript when only Refine is on.",
            default_content: UntypePromptDefaults::REFINEMENT_SYSTEM_PROMPT,
            required: true,
            placeholders: &[],
            max_characters: None,
            max_lines: None,
            max_line_characters: None,
        },
        PromptFileDescriptor {
            name: "002-translation-system.txt",
            title: "Translation — system prompt",
            group: PromptFileGroup::Translation,
            summary: "Translates the transcript when only Translate is on.",
            default_content: UntypePromptDefaults::TRANSLATION_SYSTEM_PROMPT,
            required: true,
            placeholders: &[],
            max_characters: None,
            max_lines: None,
            max_line_characters: None,
        },
        PromptFileDescriptor {
            name: "003-translation-user-template.txt",
            title: "Translation — user message template",
            group: PromptFileGroup::Translation,
            summary: "The message sent with each translation request.",
            default_content: UntypePromptDefaults::TRANSLATION_USER_PROMPT_TEMPLATE,
            required: true,
            placeholders: &["{target_language}", "{text}"],
            max_characters: None,
            max_lines: None,
            max_line_characters: None,
        },
        PromptFileDescriptor {
            name: "007-composite-refine-translate-system.txt",
            title: "Refine + translate — system prompt",
            group: PromptFileGroup::Composite,
            summary: "Used when Refine and Translate are both on; must answer with the JSON shape it describes.",
            default_content: UntypePromptDefaults::COMPOSITE_SYSTEM_PROMPT,
            required: true,
            placeholders: &[],
            max_characters: None,
            max_lines: None,
            max_line_characters: None,
        },
        PromptFileDescriptor {
            name: "008-composite-refinement-template.txt",
            title: "Refine + translate — refinement instruction",
            group: PromptFileGroup::Composite,
            summary: "The refinement half of the combined request.",
            default_content: UntypePromptDefaults::COMPOSITE_REFINEMENT_PROMPT_TEMPLATE,
            required: true,
            placeholders: &["{text}"],
            max_characters: None,
            max_lines: None,
            max_line_characters: None,
        },
        PromptFileDescriptor {
            name: "009-composite-translation-template.txt",
            title: "Refine + translate — translation instruction",
            group: PromptFileGroup::Composite,
            summary: "The translation half of the combined request.",
            default_content: UntypePromptDefaults::COMPOSITE_TRANSLATION_PROMPT_TEMPLATE,
            required: true,
            placeholders: &["{target_language}"],
            max_characters: None,
            max_lines: None,
            max_line_characters: None,
        },
        PromptFileDescriptor {
            name: "010-ask-system.txt",
            title: "Ask — system prompt",
            group: PromptFileGroup::Ask,
            summary: "Used when Ask is on: the dictation is a request, and the model's answer replaces it.",
            default_content: UntypePromptDefaults::ASK_SYSTEM_PROMPT,
            required: true,
            placeholders: &[],
            max_characters: None,
            max_lines: None,
            max_line_characters: None,
        },
        PromptFileDescriptor {
            name: "011-ask-user-template.txt",
            title: "Ask — request template",
            group: PromptFileGroup::Ask,
            summary: "The message sent with each request when Translate is off.",
            default_content: UntypePromptDefaults::ASK_USER_PROMPT_TEMPLATE,
            required: true,
            placeholders: &["{text}"],
            max_characters: None,
            max_lines: None,
            max_line_characters: None,
        },
        PromptFileDescriptor {
            name: "012-ask-translated-user-template.txt",
            title: "Ask — request template (answer in the target language)",
            group: PromptFileGroup::Ask,
            summary: "The message sent with each request when Translate is also on; the answer is written in the translation target language.",
            default_content: UntypePromptDefaults::ASK_TRANSLATED_USER_PROMPT_TEMPLATE,
            required: true,
            placeholders: &["{target_language}", "{text}"],
            max_characters: None,
            max_lines: None,
            max_line_characters: None,
        },
        PromptFileDescriptor {
            name: "015-ask-conversation-template.txt",
            title: "Ask — conversation so far (Follow-up)",
            group: PromptFileGroup::Ask,
            summary: "Put before the request when Follow-up is on; {history} is the earlier requests and answers.",
            default_content: UntypePromptDefaults::ASK_CONVERSATION_TEMPLATE,
            required: true,
            placeholders: &["{history}"],
            max_characters: None,
            max_lines: None,
            max_line_characters: None,
        },
        PromptFileDescriptor {
            name: "014-ask-selection-template.txt",
            title: "Ask — selected text",
            group: PromptFileGroup::Selection,
            summary: "Put before an Ask request when Selection is on; {selection} is the selected text.",
            default_content: UntypePromptDefaults::ASK_SELECTION_TEMPLATE,
            required: true,
            placeholders: &["{selection}"],
            max_characters: None,
            max_lines: None,
            max_line_characters: None,
        },
        PromptFileDescriptor {
            name: "013-selection-context-template.txt",
            title: "Refine / translate — selection as context",
            group: PromptFileGroup::Selection,
            summary: "Appended to the refine or translate input when Selection is on and its role is Context.",
            default_content: UntypePromptDefaults::SELECTION_CONTEXT_TEMPLATE,
            required: true,
            placeholders: &["{selection}"],
            max_characters: None,
            max_lines: None,
            max_line_characters: None,
        },
        PromptFileDescriptor {
            name: "017-ask-screenshot-template.txt",
            title: "Ask — screenshot",
            group: PromptFileGroup::Screenshot,
            summary: "Put before an Ask request when Screenshot is on; {app} is the name of the app whose window is attached.",
            default_content: UntypePromptDefaults::ASK_SCREENSHOT_TEMPLATE,
            required: true,
            placeholders: &["{app}"],
            max_characters: None,
            max_lines: None,
            max_line_characters: None,
        },
        PromptFileDescriptor {
            name: "016-screenshot-context-template.txt",
            title: "Refine / translate — screenshot as context",
            group: PromptFileGroup::Screenshot,
            summary: "Appended to the refine or translate input when Screenshot is on; {app} is the name of the app whose window is attached.",
            default_content: UntypePromptDefaults::SCREENSHOT_CONTEXT_TEMPLATE,
            required: true,
            placeholders: &["{app}"],
            max_characters: None,
            max_lines: None,
            max_line_characters: None,
        },
        PromptFileDescriptor {
            name: "019-ask-window-text-template.txt",
            title: "Ask — window text",
            group: PromptFileGroup::WindowText,
            summary: "Put before an Ask request when Window text is on; {app} is the app's name and {text} the text of its window.",
            default_content: UntypePromptDefaults::ASK_WINDOW_TEXT_TEMPLATE,
            required: true,
            placeholders: &["{app}", "{text}"],
            max_characters: None,
            max_lines: None,
            max_line_characters: None,
        },
        PromptFileDescriptor {
            name: "018-window-text-context-template.txt",
            title: "Refine / translate — window text as context",
            group: PromptFileGroup::WindowText,
            summary: "Appended to the refine or translate input when Window text is on; {app} is the app's name and {text} the text of its window.",
            default_content: UntypePromptDefaults::WINDOW_TEXT_CONTEXT_TEMPLATE,
            required: true,
            placeholders: &["{app}", "{text}"],
            max_characters: None,
            max_lines: None,
            max_line_characters: None,
        },
        PromptFileDescriptor {
            name: "004-soniox-transcription-context.txt",
            title: "Soniox — transcription context",
            group: PromptFileGroup::Transcription,
            summary: "Optional domain context sent to Soniox (names, terms).",
            default_content: "",
            required: false,
            placeholders: &[],
            max_characters: Some(10_000),
            max_lines: None,
            max_line_characters: None,
        },
        PromptFileDescriptor {
            name: "005-elevenlabs-previous-text.txt",
            title: "ElevenLabs — previous text",
            group: PromptFileGroup::Transcription,
            summary: "Optional preceding text sent to ElevenLabs.",
            default_content: "",
            required: false,
            placeholders: &[],
            max_characters: Some(50),
            max_lines: None,
            max_line_characters: None,
        },
        PromptFileDescriptor {
            name: "006-elevenlabs-keyterms.txt",
            title: "ElevenLabs — keyterms",
            group: PromptFileGroup::Transcription,
            summary: "Optional keyterms for ElevenLabs, one per line.",
            default_content: "",
            required: false,
            placeholders: &[],
            max_characters: None,
            max_lines: Some(50),
            max_line_characters: Some(20),
        },
    ];

    pub fn descriptor(named: &str) -> Option<PromptFileDescriptor> {
        Self::DESCRIPTORS.into_iter().find(|descriptor| descriptor.name == named)
    }

    /// Swift `url(for:)`.
    pub fn url(&self, descriptor: &PromptFileDescriptor) -> PathBuf {
        swift_compat::appending_path_component(&self.directory, descriptor.name)
    }

    /// Writes the default of every missing file, as session start does.
    ///
    /// Swift `throws` untyped here: a failure to write a file is an
    /// `UntypeError`, a failure to create the folder is Foundation's own
    /// error ([`swift_compat::CocoaError`]). Hence `anyhow::Result`.
    pub fn provision_missing(&self) -> anyhow::Result<()> {
        self.ensure_directory()?;
        for descriptor in Self::DESCRIPTORS.iter().filter(|descriptor| !swift_compat::file_exists(&self.url(descriptor))) {
            self.write_file(descriptor.default_content, &self.url(descriptor))?;
        }
        Ok(())
    }

    pub fn read(&self, descriptor: &PromptFileDescriptor) -> Result<String, UntypeError> {
        let file_url = self.url(descriptor);
        swift_compat::read_string(&file_url).map_err(|error| {
            UntypeError::invalid_configuration(format!(
                "Unable to read prompt file {}: {}",
                swift_compat::path_string(&file_url),
                error
            ))
        })
    }

    /// Validates and writes the content (atomic, `0600`).
    ///
    /// The errors are those of [`PromptFileStore::provision_missing`], and an
    /// `UntypeError` when the content is not valid for the file.
    pub fn write(&self, content: &str, descriptor: &PromptFileDescriptor) -> anyhow::Result<()> {
        if let Some(problem) = Self::validation_error(content, descriptor) {
            return Err(UntypeError::invalid_configuration(problem).into());
        }
        self.ensure_directory()?;
        self.write_file(content, &self.url(descriptor))?;
        Ok(())
    }

    /// `None` when the content is valid for the file, else the reason it is not.
    pub fn validation_error(content: &str, descriptor: &PromptFileDescriptor) -> Option<String> {
        let trimmed = swift_compat::trim_whitespaces_and_newlines(content);
        if descriptor.required && trimmed.is_empty() {
            return Some(format!("{} must not be empty.", descriptor.name));
        }
        let missing: Vec<&str> = descriptor
            .placeholders
            .iter()
            .copied()
            .filter(|placeholder| !swift_compat::contains(content, placeholder))
            .collect();
        if !missing.is_empty() {
            return Some(format!("{} must contain {}.", descriptor.name, missing.join(" and ")));
        }
        // Counted untrimmed, as ConfigResolver does.
        let count = swift_compat::count(content) as i64;
        if let Some(max_characters) = descriptor.max_characters
            && !trimmed.is_empty()
            && count > max_characters
        {
            return Some(format!("{} must be {} characters or fewer (now {}).", descriptor.name, max_characters, count));
        }
        if descriptor.max_lines.is_some() || descriptor.max_line_characters.is_some() {
            let lines: Vec<&str> = swift_compat::split_newlines(content)
                .into_iter()
                .map(swift_compat::trim_whitespaces_and_newlines)
                .filter(|line| !line.is_empty())
                .collect();
            if let Some(max_lines) = descriptor.max_lines
                && lines.len() as i64 > max_lines
            {
                return Some(format!(
                    "{} must contain {} or fewer lines (now {}).",
                    descriptor.name,
                    max_lines,
                    lines.len()
                ));
            }
            if let Some(max_line_characters) = descriptor.max_line_characters
                && let Some(long) = lines.iter().find(|line| swift_compat::count(line) as i64 > max_line_characters)
            {
                return Some(format!(
                    "'{}' in {} must be {} characters or fewer.",
                    long, descriptor.name, max_line_characters
                ));
            }
        }
        None
    }

    /// Modification date and size of every prompt file; a change means a file
    /// was edited, added or removed.
    pub fn fingerprint(&self) -> HashMap<String, String> {
        let mut result: HashMap<String, String> = HashMap::new();
        for descriptor in Self::DESCRIPTORS {
            // `attributesOfItem` does not follow a link.
            let attributes = std::fs::symlink_metadata(self.url(&descriptor)).ok();
            let modified = attributes
                .as_ref()
                .map(swift_compat::modification_time_since_reference_date)
                .unwrap_or(-1.0);
            let size = attributes.as_ref().map(|attributes| attributes.len() as i64).unwrap_or(-1);
            result.insert(
                descriptor.name.to_string(),
                format!("{}/{}", swift_compat::double_description(modified), size),
            );
        }
        result
    }

    fn ensure_directory(&self) -> Result<(), swift_compat::CocoaError> {
        if !swift_compat::file_exists(&self.directory) {
            swift_compat::create_directory(&self.directory, true, Some(0o700))?;
        }
        Ok(())
    }

    fn write_file(&self, content: &str, url: &Path) -> Result<(), UntypeError> {
        let written = swift_compat::write_string_atomically(url, content)
            .and_then(|_| swift_compat::set_posix_permissions(url, 0o600));
        written.map_err(|error| {
            UntypeError::invalid_configuration(format!(
                "Unable to write prompt file {}: {}",
                swift_compat::path_string(url),
                error
            ))
        })
    }
}

/// Polls the prompt files once a second and reports the names of the files
/// that changed (saved from the Settings window or from any editor).
///
/// PORT-NOTE: Swift's class is bound to the main actor and its timer runs on
/// the main run loop, so `onChange` is always called on the main thread.
/// Here the state is behind a lock, the timer is a tokio task (`start` must
/// be called inside a tokio runtime) and `on_change` is called from that
/// task, or from the caller of `check`. A UI that needs the main thread has
/// to hop to it in `on_change`. The value is shared as it is (`clone` gives
/// another handle to the same watcher).
#[derive(Clone)]
pub struct PromptFileWatcher {
    inner: Arc<WatcherInner>,
}

struct WatcherInner {
    store: PromptFileStore,
    on_change: Arc<dyn Fn(Vec<String>) + Send + Sync>,
    state: Mutex<WatcherState>,
}

struct WatcherState {
    last: HashMap<String, String>,
    timer: Option<tokio::task::JoinHandle<()>>,
    is_checking: bool,
}

impl PromptFileWatcher {
    pub fn new(store: PromptFileStore, on_change: Arc<dyn Fn(Vec<String>) + Send + Sync>) -> Self {
        let last = store.fingerprint();
        Self {
            inner: Arc::new(WatcherInner {
                store,
                on_change,
                state: Mutex::new(WatcherState { last, timer: None, is_checking: false }),
            }),
        }
    }

    /// Swift `start(interval:)`; the default interval is 1 second.
    pub fn start(&self, interval: f64) {
        self.stop();
        let weak: Weak<WatcherInner> = Arc::downgrade(&self.inner);
        let period = std::time::Duration::from_secs_f64(interval.max(0.0001));
        let timer = tokio::spawn(async move {
            loop {
                // A repeating Timer fires first after one interval.
                tokio::time::sleep(period).await;
                let Some(inner) = weak.upgrade() else { return };
                inner.check_off_main_thread();
            }
        });
        self.inner.lock().timer = Some(timer);
    }

    pub fn stop(&self) {
        let mut state = self.inner.lock();
        if let Some(timer) = state.timer.take() {
            timer.abort();
        }
        state.is_checking = false;
    }

    /// Compares against the previous fingerprint; exposed for tests, and the
    /// one synchronous path.
    pub fn check(&self) {
        self.inner.report(self.inner.store.fingerprint());
    }
}

impl WatcherInner {
    fn lock(&self) -> std::sync::MutexGuard<'_, WatcherState> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The timer's check, with the file system work off the timer's task.
    ///
    /// `fingerprint()` stats every prompt file. Once a second on the main
    /// thread that is enough to be felt while the Settings window is scrolled,
    /// and only the comparison and the callback need the main actor.
    fn check_off_main_thread(self: &Arc<Self>) {
        // A slow disk must not let checks pile up behind each other.
        {
            let mut state = self.lock();
            if state.is_checking {
                return;
            }
            state.is_checking = true;
        }
        let store = self.store.clone();
        let weak = Arc::downgrade(self);
        tokio::spawn(async move {
            let Ok(next) = tokio::task::spawn_blocking(move || store.fingerprint()).await else { return };
            let Some(inner) = weak.upgrade() else { return };
            inner.lock().is_checking = false;
            inner.report(next);
        });
    }

    fn report(&self, next: HashMap<String, String>) {
        let changed: Vec<String> = {
            let mut state = self.lock();
            let mut changed: Vec<String> =
                next.keys().filter(|name| next.get(*name) != state.last.get(*name)).cloned().collect();
            changed.sort_by(|left, right| swift_compat::compare_strings(left, right));
            state.last = next;
            changed
        };
        if !changed.is_empty() {
            (self.on_change)(changed);
        }
    }
}

impl Drop for WatcherInner {
    fn drop(&mut self) {
        // A Swift Timer that holds the watcher weakly goes on firing into
        // nothing; here the task ends with the watcher.
        if let Some(timer) = self.lock().timer.take() {
            timer.abort();
        }
    }
}
