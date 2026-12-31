//! Settings → Speech: the files of the speech model on this Mac (not in the
//! Swift app).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use untype_core::resolved_config::STTProvider;

use super::UntypeUIModel;
use crate::local_speech::LocalSpeechModel;

/// What Settings shows of the models on this Mac.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocalSpeechState {
    /// Those that are there, by their names in the settings.
    pub installed: Vec<&'static str>,
    /// The one that is downloaded, and the share of it that is there, 0 to 1.
    pub downloading: Option<(String, f64)>,
    /// Why the last download or removal failed.
    pub problem: Option<String>,
}

impl LocalSpeechState {
    pub(super) fn now() -> Self {
        let models = STTProvider::Local.models().iter().copied();
        Self { installed: models.filter(|model| LocalSpeechModel::is_installed(model)).collect(), ..Default::default() }
    }

    pub fn is_installed(&self, model: &str) -> bool {
        self.installed.contains(&model)
    }
}

impl UntypeUIModel {
    /// Another app (untype studio) may have brought or removed a model.
    pub fn refresh_local_speech(&self) {
        let installed = LocalSpeechState::now().installed;
        if self.read(|state| state.local_speech.installed != installed) {
            self.publish(|state| state.local_speech.installed = installed);
            self.refresh_credentials();
        }
    }

    /// Brings the model chosen in Settings → Speech.
    pub fn download_local_speech(&self) {
        let model = self.settings().model;
        if self.read(|state| state.local_speech.downloading.is_some() || state.local_speech.is_installed(&model)) {
            return;
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        self.inner().local_speech_download = Some(cancelled.clone());
        self.publish(|state| {
            state.local_speech.problem = None;
            state.local_speech.downloading = Some((model.clone(), 0.0));
        });
        self.append_event(&format!("diagnostic.info: [untype] speech model {model}: download started"));
        let (shares, mut share) = tokio::sync::watch::channel(0.0);
        let (done, download) = tokio::sync::oneshot::channel();
        let bringing = model.clone();
        self.main.detached(async move {
            // A hundredth at a time: each step is drawn.
            let result = LocalSpeechModel::download(&bringing, &cancelled, &|now| {
                shares.send_if_modified(|share| {
                    let is_step = now >= *share + 0.01 || now < *share;
                    if is_step {
                        *share = now;
                    }
                    is_step
                });
            })
            .await;
            let _ = done.send(result);
        });
        let model_box = self.model_box();
        self.main.task(async move {
            while share.changed().await.is_ok() {
                let now = *share.borrow_and_update();
                let Some(ui) = model_box.model() else { return };
                ui.publish(|state| state.local_speech.downloading = Some((model.clone(), now)));
            }
            let result = download.await.unwrap_or_else(|_| Err("the download ended unexpectedly".to_string()));
            if let Some(model) = model_box.model() {
                model.local_speech_downloaded(result);
            }
        });
    }

    fn local_speech_downloaded(&self, result: Result<(), String>) {
        let was_cancelled = self.inner().local_speech_download.take().is_some_and(|flag| flag.load(Ordering::SeqCst));
        self.append_event(&match &result {
            Ok(()) => "diagnostic.info: [untype] speech model: downloaded".to_string(),
            Err(error) => format!("diagnostic.warning: [untype] speech model: {error}"),
        });
        let is_ready = result.is_ok();
        self.publish(|state| {
            let problem = result.err().filter(|_| !was_cancelled);
            state.local_speech = LocalSpeechState { problem, ..LocalSpeechState::now() };
        });
        self.refresh_credentials();
        if is_ready && self.settings().provider == STTProvider::Local.as_str() {
            self.reconcile_hotkey_warm_session(true);
        }
    }

    /// What is there stays: the next download goes on from it.
    pub fn cancel_local_speech_download(&self) {
        if let Some(cancelled) = &self.inner().local_speech_download {
            cancelled.store(true, Ordering::SeqCst);
        }
    }

    /// Removes the model chosen in Settings → Speech.
    pub fn remove_local_speech(&self) {
        let problem = LocalSpeechModel::remove(&self.settings().model).err();
        self.append_event(&match &problem {
            None => "diagnostic.info: [untype] speech model: removed".to_string(),
            Some(error) => format!("diagnostic.warning: [untype] speech model: {error}"),
        });
        self.publish(|state| state.local_speech = LocalSpeechState { problem, ..LocalSpeechState::now() });
        self.refresh_credentials();
    }
}
