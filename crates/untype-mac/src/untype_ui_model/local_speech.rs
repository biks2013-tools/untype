//! Settings → Speech: the files of the speech model on this Mac (not in the
//! Swift app).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use untype_core::resolved_config::STTProvider;

use super::UntypeUIModel;
use crate::local_speech::LocalSpeechModel;

/// What Settings shows of the model.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocalSpeechState {
    pub is_installed: bool,
    /// The share that is there, 0 to 1, while it is downloaded.
    pub downloading: Option<f64>,
    /// Why the last download or removal failed.
    pub problem: Option<String>,
}

impl LocalSpeechState {
    pub(super) fn now() -> Self {
        Self { is_installed: LocalSpeechModel::is_installed(), ..Default::default() }
    }
}

impl UntypeUIModel {
    /// Another app (untype studio) may have brought or removed the model.
    pub fn refresh_local_speech(&self) {
        let is_installed = LocalSpeechModel::is_installed();
        if self.read(|state| state.local_speech.is_installed) != is_installed {
            self.publish(|state| state.local_speech.is_installed = is_installed);
            self.refresh_credentials();
        }
    }

    pub fn download_local_speech(&self) {
        if self.read(|state| state.local_speech.downloading.is_some() || state.local_speech.is_installed) {
            return;
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        self.inner().local_speech_download = Some(cancelled.clone());
        self.publish(|state| {
            state.local_speech.problem = None;
            state.local_speech.downloading = Some(0.0);
        });
        self.append_event("diagnostic.info: [untype] speech model: download started");
        let (shares, mut share) = tokio::sync::watch::channel(0.0);
        let (done, download) = tokio::sync::oneshot::channel();
        self.main.detached(async move {
            // A hundredth at a time: each step is drawn.
            let result = LocalSpeechModel::download(&cancelled, &|now| {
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
                let Some(model) = model_box.model() else { return };
                model.publish(|state| state.local_speech.downloading = Some(now));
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
            state.local_speech = LocalSpeechState {
                is_installed: LocalSpeechModel::is_installed(),
                downloading: None,
                problem: result.err().filter(|_| !was_cancelled),
            };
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

    pub fn remove_local_speech(&self) {
        let problem = LocalSpeechModel::remove().err();
        self.append_event(&match &problem {
            None => "diagnostic.info: [untype] speech model: removed".to_string(),
            Some(error) => format!("diagnostic.warning: [untype] speech model: {error}"),
        });
        self.publish(|state| state.local_speech = LocalSpeechState { problem, ..LocalSpeechState::now() });
        self.refresh_credentials();
    }
}
