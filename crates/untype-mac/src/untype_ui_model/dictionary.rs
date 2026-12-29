//! The user's dictionary (Swift lines 1313–1475).

use untype_core::swift_compat;
use untype_core::user_dictionary::{HeardResult, UserDictionary, UserDictionaryStore};

use super::UntypeUIModel;
use crate::hotkey_session_control::UntypeUISessionOwner;
use crate::live_focused_input_typer::LiveTranscriptText;

impl UntypeUIModel {
    /// Seconds untype listens to one dictionary word (Teach).
    pub const DICTIONARY_TEACH_SECONDS: i64 = 4;

    pub(super) fn dictionary_file_problem() -> Option<String> {
        UserDictionaryStore::load(&UserDictionaryStore::path()).err().map(|error| error.to_string())
    }

    fn set_dictionary_status(&self, status: impl Into<String>) {
        let status = status.into();
        self.publish(|state| state.dictionary_status = status);
    }

    fn dictionary(&self) -> UserDictionary {
        self.read(|state| state.dictionary.clone())
    }

    /// Stores a changed dictionary and has the next dictation use it.
    /// Words are never logged, only how many there are.
    fn save_dictionary(&self, changed: UserDictionary, status: &str) {
        if self.inner().dictionary_file_unreadable {
            self.set_dictionary_status(
                Self::dictionary_file_problem()
                    .unwrap_or_else(|| "The dictionary file cannot be read.".to_string()),
            );
            return;
        }
        match UserDictionaryStore::save(&changed, &UserDictionaryStore::path()) {
            Ok(()) => {
                let words = changed.entries().len();
                let heard: usize = changed.entries().iter().map(|entry| entry.heard_as.len()).sum();
                self.publish(|state| state.dictionary = changed);
                self.set_dictionary_status(status);
                self.append_event(&format!("config.saved: dictionary ({words} words, {heard} heard forms)"));
                self.align_dictionary(0);
            }
            Err(error) => {
                self.set_dictionary_status(format!("The dictionary could not be saved: {error}"));
                self.append_event(&format!("diagnostic.warning: [untype] dictionary: {error}"));
            }
        }
    }

    pub fn add_dictionary_word(&self, raw: &str) -> bool {
        let mut changed = self.dictionary();
        if let Err(error) = changed.add(raw) {
            self.set_dictionary_status(error.to_string());
            return false;
        }
        self.save_dictionary(
            changed.clone(),
            "Added. Press Teach and say it, so untype also learns how it is heard.",
        );
        self.dictionary() == changed
    }

    pub fn remove_dictionary_word(&self, term: &str) {
        let mut changed = self.dictionary();
        changed.remove(term);
        self.save_dictionary(changed, "");
    }

    pub fn remove_dictionary_heard_form(&self, heard: &str, term: &str) {
        let mut changed = self.dictionary();
        changed.remove_heard(heard, term);
        self.save_dictionary(changed, "");
    }

    /// Restarts the warm push-to-talk session when it was built with an
    /// older dictionary; never during a turn.
    fn align_dictionary(&self, attempt: i64) {
        let (due, idle) = {
            let inner = self.inner();
            (
                inner.session_owner == Some(UntypeUISessionOwner::Hotkey)
                    && inner.runtime.is_some()
                    && inner.session_dictionary != inner.published.dictionary,
                !inner.published.hotkey_pressed
                    && !inner.runtime_stop_in_flight
                    && inner.published.capture_state == "warm",
            )
        };
        if !due {
            return;
        }
        if idle {
            self.recycle_warm_session();
            return;
        }
        if attempt >= 120 {
            return;
        }
        let (system, model_box) = (self.system.clone(), self.model_box());
        self.main.task(async move {
            system.sleep(0.5).await;
            if let Some(model) = model_box.model() {
                model.align_dictionary(attempt + 1);
            }
        });
    }

    /// Listens now, for a few seconds, to the user saying one dictionary
    /// word: a push-to-talk turn untype starts and discards itself. What
    /// speech recognition writes for it, when it is not the word, is stored
    /// as a way the word is heard.
    pub fn teach_dictionary_word(&self, term: &str) {
        if self.read(|state| state.dictionary_teaching.is_some() || state.voice_learn_pending) {
            return;
        }
        let hotkey_enabled = self.read(|state| state.settings.hotkey_enabled);
        if !hotkey_enabled || self.session_owner() == Some(UntypeUISessionOwner::Manual) || self.is_hotkey_pressed() {
            self.set_dictionary_status(if hotkey_enabled {
                "Finish the current dictation or session first, then press Teach."
            } else {
                "Enable push-to-talk first (Settings → Push-to-Talk)."
            });
            return;
        }
        self.publish(|state| state.dictionary_teaching = Some(term.to_string()));
        self.set_dictionary_status("Preparing…");
        self.append_event("diagnostic.info: [untype] dictionary: listening to a word");
        self.align_dictionary(0);
        let (system, model_box, term) = (self.system.clone(), self.model_box(), term.to_string());
        self.main.task(async move {
            // The warm session must know the current dictionary first.
            let mut ready = false;
            for _ in 0..40 {
                system.sleep(0.25).await;
                let Some(model) = model_box
                    .model()
                    .filter(|model| model.read(|state| state.dictionary_teaching.as_deref() == Some(&*term)))
                else {
                    return;
                };
                let inner = model.inner();
                if inner.session_dictionary == inner.published.dictionary
                    && inner.published.capture_state == "warm"
                    && inner.runtime.is_some()
                    && !inner.published.hotkey_pressed
                {
                    ready = true;
                    break;
                }
            }
            let Some(model) = model_box.model() else {
                return;
            };
            if !ready {
                model.finish_dictionary_teaching("Could not start listening. Try again.");
                return;
            }
            model.inner().teach_transcript = LiveTranscriptText::new();
            model.start_hotkey_session("word-teach");
            for left in (1..=Self::DICTIONARY_TEACH_SECONDS).rev() {
                model.set_dictionary_status(format!("Listening: say “{term}” now… {left}"));
                system.sleep(1.0).await;
            }
            // The last words may still be on their way.
            system.sleep(0.7).await;
            let heard = model.inner().teach_transcript.text();
            if model.is_hotkey_pressed() {
                model.discard_hotkey_session("word-teach");
            }
            model.note_dictionary_heard(&heard, &term);
        });
    }

    fn finish_dictionary_teaching(&self, status: &str) {
        self.publish(|state| state.dictionary_teaching = None);
        self.set_dictionary_status(status);
    }

    fn note_dictionary_heard(&self, heard: &str, term: &str) {
        let cleaned = UserDictionary::cleaned_heard(heard);
        let words = swift_compat::split_character(&cleaned, " ").len();
        if cleaned.is_empty() {
            self.append_event("diagnostic.info: [untype] dictionary: nothing was heard");
            self.finish_dictionary_teaching("Nothing was heard. Press Teach and say the word.");
            return;
        }
        if words > 4.max(swift_compat::split_character(term, " ").len() + 3) {
            self.append_event(&format!(
                "diagnostic.info: [untype] dictionary: more than a word was heard ({words} words)"
            ));
            self.finish_dictionary_teaching(&format!(
                "More than the word was heard. Press Teach and say only “{term}”."
            ));
            return;
        }
        let mut changed = self.dictionary();
        let result = changed.note_heard(&cleaned, term);
        self.publish(|state| state.dictionary_teaching = None);
        match result {
            HeardResult::Correct => {
                self.append_event("diagnostic.info: [untype] dictionary: the word was heard correctly");
                self.set_dictionary_status(format!("“{term}” was heard correctly."));
            }
            HeardResult::Added(form) => self.save_dictionary(
                changed,
                &format!("Heard as “{form}”. From now on untype writes “{term}” for it."),
            ),
            HeardResult::Known(form) => {
                self.set_dictionary_status(format!("Heard as “{form}”, which untype already writes as “{term}”."));
            }
            HeardResult::TakenBy(other) => {
                self.set_dictionary_status(format!("Heard as “{cleaned}”, which already stands for “{other}”."));
            }
        }
    }
}
