//! What the panes read and write: the model, the view's own `@State`, and what only a window can
//! do (sheets, the folder panel, opening System Settings).

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use untype_core::llm_failure_notice::LLMSlot;
use untype_core::untype_app_version::UntypeAppVersion;
use untype_mac::meeting_assistant::MeetingAssistantState;
use untype_mac::untype_ui_model::{LanguageModelCheck, UntypeUIModel, UntypeUIState};
use untype_mac::untype_ui_settings::{MeetingPreferences, UntypeUISettings, UntypeUISettingsPatch};
use untype_mac::untype_updater::UntypeUpdateState;

/// The calls the view makes to the Mac by itself.
pub trait SettingsHost {
    /// `CGPreflightScreenCaptureAccess()`: off the main thread (about 10 ms, 688-698).
    fn screen_recording_granted(&self) -> Arc<dyn Fn() -> bool + Send + Sync>;
    /// `NSWorkspace.shared.open(url)` (1247-1249).
    fn open_url(&self, url: &str);
    /// `NSWorkspace.shared.activateFileViewerSelecting([url])` (UntypePromptSettingsView.swift 94).
    fn reveal(&self, path: &Path);
}

/// What the panes show, read once per drawing.
#[derive(Clone)]
pub struct Snapshot {
    pub state: UntypeUIState,
    pub can_reshape_session: bool,
    /// The check of each slot, unless the slot changed since (`languageModelCheck(_:)`).
    pub checks: [Option<LanguageModelCheck>; 3],
    pub assistant: MeetingAssistantState,
    pub assistant_available: bool,
    pub update: UntypeUpdateState,
    pub can_update: bool,
    pub is_update_available: bool,
    pub version_label: String,
    /// `screenRecordingGranted` (245).
    pub screen_recording_granted: bool,
}

/// The slots in the order of `Snapshot::checks`.
pub const SLOTS: [LLMSlot; 3] = [LLMSlot::Primary, LLMSlot::Alternative, LLMSlot::Alternative2];

impl Snapshot {
    pub fn read(model: &UntypeUIModel, screen_recording_granted: bool) -> Self {
        Snapshot {
            state: model.state(),
            can_reshape_session: model.can_reshape_session(),
            checks: SLOTS.map(|slot| model.language_model_check(slot)),
            assistant: model.assistant.state(),
            assistant_available: model.assistant.is_available(),
            update: model.updater.state(),
            can_update: model.updater.can_update(),
            is_update_available: model.updater.is_update_available(),
            version_label: UntypeAppVersion::current().label(),
            screen_recording_granted,
        }
    }

    pub fn settings(&self) -> &UntypeUISettings {
        &self.state.settings
    }

    pub fn check(&self, slot: LLMSlot) -> Option<&LanguageModelCheck> {
        self.checks[SLOTS.iter().position(|candidate| *candidate == slot)?].as_ref()
    }
}

/// The `@State` the panes edit (232-233, MeetingAssistant.swift 738-739).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drafts {
    pub new_dictionary_word: String,
    pub calendar_command: String,
    pub assistant_provider: String,
    pub assistant_model: String,
    /// The model pop-ups (by key) where "Other…" was chosen: the name is typed.
    pub typed_models: BTreeSet<&'static str>,
}

/// What a control asks of the window.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// `showCredentialsEditor = true`.
    ShowCredentials,
    /// `showOnboarding = true`.
    ShowOnboarding,
    /// `chooseMeetingFolder()` (399-413).
    ChooseMeetingFolder,
    OpenUrl(String),
}

/// Given to the pane builders; what their controls do is written against it.
#[derive(Clone)]
pub struct PaneContext {
    pub model: Arc<UntypeUIModel>,
    pub drafts: Rc<RefCell<Drafts>>,
    pub requests: Rc<RefCell<Vec<Request>>>,
}

impl PaneContext {
    pub fn new(model: Arc<UntypeUIModel>) -> Self {
        PaneContext { model, drafts: Rc::default(), requests: Rc::default() }
    }

    pub fn request(&self, request: Request) {
        self.requests.borrow_mut().push(request);
    }

    /// `binding(\.x)` (1340-1347): the change goes to `model.update(_:)`.
    pub fn update<T>(&self, patch: impl Fn(T) -> UntypeUISettingsPatch + 'static) -> impl Fn(T) + 'static {
        let model = self.model.clone();
        move |value| model.update(patch(value))
    }

    /// `var meeting = model.settings.meeting; …; model.setMeetingPreferences(meeting)`.
    pub fn meeting<T>(&self, change: impl Fn(&mut MeetingPreferences, T) + 'static) -> impl Fn(T) + 'static {
        let model = self.model.clone();
        move |value| {
            let mut meeting = model.settings().meeting;
            change(&mut meeting, value);
            model.set_meeting_preferences(meeting);
        }
    }

    /// The folder panel's answer (407-412).
    pub fn meeting_folder_chosen(&self, folder: PathBuf) {
        let mut meeting = self.model.settings().meeting;
        meeting.folder = Some(untype_core::swift_compat::path_string(&folder));
        self.model.set_meeting_preferences(meeting);
    }

    /// `addDictionaryWord()` (789-793).
    pub fn add_dictionary_word(&self) {
        let word = self.drafts.borrow().new_dictionary_word.clone();
        if self.model.add_dictionary_word(&word) {
            self.drafts.borrow_mut().new_dictionary_word.clear();
        }
    }

    /// `syncFromChoice()` of the assistant's picker (MeetingAssistant.swift 799-804).
    pub fn sync_assistant_from_choice(&self) {
        if let Some(choice) = self.model.assistant.state().choice {
            self.set_assistant_draft(choice.provider, Some(choice.model));
        }
    }

    /// The Provider picker of the assistant.
    pub fn pick_assistant_provider(&self, provider: String) {
        self.set_assistant_draft(provider, None);
    }

    /// Sets the drafts, then does what `onChange(of: provider)` does (788-792): the model is kept
    /// only when the new provider has it.
    // PORT-NOTE: as in Swift this also runs while the list of models is not read yet, and then
    // empties the model that was just taken from the choice: the first visit to the pane shows
    // "Choose…" although a model is chosen.
    fn set_assistant_draft(&self, provider: String, model: Option<String>) {
        let catalog = self.model.assistant.state().catalog;
        let mut drafts = self.drafts.borrow_mut();
        if let Some(model) = model {
            drafts.assistant_model = model;
        }
        if drafts.assistant_provider == provider {
            return;
        }
        let has_model = catalog.is_some_and(|catalog| {
            catalog
                .providers
                .iter()
                .find(|candidate| candidate.id == provider)
                .is_some_and(|provider| provider.models.iter().any(|model| model.id == drafts.assistant_model))
        });
        drafts.assistant_provider = provider;
        if !has_model {
            drafts.assistant_model.clear();
        }
    }
}
