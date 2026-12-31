//! Speech recognition on this Mac: Cohere Transcribe 2 or Whisper Large v3 Turbo, through transcribe.cpp
//! (not in the Swift app; `docs/plans/plan-003-a-speech-model-on-this-mac.md`).
//! The engine, the files and the handling of a change of language come from
//! untype studio, whose folder of models is used too.

mod engine;
mod language_runs;
mod model_files;
mod transcriber;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use untype_core::resolved_config::STTProvider;

use engine::LocalEngine;
pub use transcriber::{Hearing, LocalTranscriber, LocalTranscriberOptions};

/// How long the model stays loaded after the last session that used it. A
/// warm session is replaced often; loading takes seconds.
const KEPT_FOR: Duration = Duration::from_secs(120);

type Shared = Arc<Mutex<LocalEngine>>;

/// The name in the settings, one of `STTProvider::Local.models()`.
fn known(model: &str) -> &'static str {
    if model == STTProvider::WHISPER { STTProvider::WHISPER } else { STTProvider::COHERE_TRANSCRIBE }
}

/// The one engine of the process, and its model.
static ENGINE: Mutex<Option<(&'static str, Shared)>> = Mutex::new(None);
/// Sessions that use it, and how many there have been.
static SESSIONS: AtomicU64 = AtomicU64::new(0);
static STARTED: AtomicU64 = AtomicU64::new(0);

/// Lets go of the engine; it is unloaded once nobody uses it.
fn unload() {
    let engine = ENGINE.lock().unwrap_or_else(PoisonError::into_inner).take();
    drop(engine);
}

/// A session's hold on the loaded model.
pub(crate) struct LoadedModel(Shared);

impl LoadedModel {
    /// Loads the model, or takes the loaded one. Blocks.
    fn get(model: &str) -> Result<Self, String> {
        let model = known(model);
        // Held while loading: a second session waits for the first one's.
        let mut engine = ENGINE.lock().unwrap_or_else(PoisonError::into_inner);
        let loaded = engine.as_ref().filter(|(name, _)| *name == model).map(|(_, shared)| shared.clone());
        let shared = match loaded {
            Some(shared) => shared,
            None => {
                let folder = model_files::folder();
                if !model_files::is_installed(model, &folder) {
                    return Err(format!("the speech model {model} is not on this Mac yet: Settings → Speech → Model files"));
                }
                // Another model goes first: the two together take 4 GB.
                *engine = None;
                let shared = Arc::new(Mutex::new(LocalEngine::load(model, &folder)?));
                *engine = Some((model, shared.clone()));
                shared
            }
        };
        SESSIONS.fetch_add(1, Ordering::SeqCst);
        STARTED.fetch_add(1, Ordering::SeqCst);
        Ok(Self(shared))
    }
}

impl Drop for LoadedModel {
    fn drop(&mut self) {
        if SESSIONS.fetch_sub(1, Ordering::SeqCst) != 1 {
            return;
        }
        let started = STARTED.load(Ordering::SeqCst);
        std::thread::spawn(move || {
            std::thread::sleep(KEPT_FOR);
            if SESSIONS.load(Ordering::SeqCst) == 0 && STARTED.load(Ordering::SeqCst) == started {
                unload();
            }
        });
    }
}

/// The files of the models on this Mac, for Settings. `model` is a name of
/// `STTProvider::Local.models()`.
pub struct LocalSpeechModel;

impl LocalSpeechModel {
    /// Whether it can be used.
    pub fn is_installed(model: &str) -> bool {
        model_files::is_installed(model, &model_files::folder())
    }

    /// Whether whisper.cpp's file is on this Mac already, so that nothing large is downloaded.
    pub fn is_elsewhere(model: &str) -> bool {
        model_files::writer(model).is_in(&model_files::elsewhere())
    }

    /// In GB, for the texts.
    pub fn gigabytes(model: &str) -> f64 {
        model_files::size(model) as f64 / 1e9
    }

    pub async fn download(model: &str, cancelled: &AtomicBool, report: &(dyn Fn(f64) + Send + Sync)) -> Result<(), String> {
        let (folder, elsewhere) = (model_files::folder(), model_files::elsewhere());
        model_files::download(&model_files::files(model), &folder, &elsewhere, cancelled, report).await
    }

    /// Removes the files, also for untype studio.
    pub fn remove(model: &str) -> Result<(), String> {
        model_files::remove_model(model, &model_files::folder())?;
        unload();
        Ok(())
    }
}
