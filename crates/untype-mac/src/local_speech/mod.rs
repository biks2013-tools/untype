//! Speech recognition on this Mac: Cohere Transcribe 2 through transcribe.cpp
//! (not in the Swift app; `docs/plans/plan-003-a-speech-model-on-this-mac.md`).
//! The engine, the files and the handling of a change of language come from
//! untype studio, whose folder of models is used too.

mod engine;
mod language_runs;
mod model_files;
mod transcriber;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use untype_core::resolved_config::STTProvider;

use engine::CohereEngine;
pub use transcriber::{Hearing, LocalTranscriber, LocalTranscriberOptions};

/// The languages of the model.
pub(crate) const LANGUAGES: [&str; 14] = STTProvider::LOCAL_LANGUAGES;

/// How long the model stays loaded after the last session that used it. A
/// warm session is replaced often; loading takes seconds.
const KEPT_FOR: Duration = Duration::from_secs(120);

type Shared = Arc<Mutex<CohereEngine>>;

/// The one engine of the process.
static ENGINE: Mutex<Option<Shared>> = Mutex::new(None);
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
    fn get() -> Result<Self, String> {
        // Held while loading: a second session waits for the first one's.
        let mut engine = ENGINE.lock().unwrap_or_else(PoisonError::into_inner);
        let shared = match &*engine {
            Some(shared) => shared.clone(),
            None => {
                let folder = model_files::folder();
                if !model_files::is_installed(&folder) {
                    return Err("the speech model is not on this Mac yet: Settings → Speech → Download".to_string());
                }
                let shared = Arc::new(Mutex::new(CohereEngine::load(&folder)?));
                *engine = Some(shared.clone());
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

/// The model's files on this Mac, for Settings.
pub struct LocalSpeechModel;

impl LocalSpeechModel {
    /// Whether it can be used.
    pub fn is_installed() -> bool {
        model_files::is_installed(&model_files::folder())
    }

    pub fn folder() -> PathBuf {
        model_files::folder()
    }

    /// Downloads what is missing (2.4 GB).
    pub async fn download(cancelled: &AtomicBool, report: &(dyn Fn(f64) + Send + Sync)) -> Result<(), String> {
        model_files::download(&model_files::ALL, &model_files::folder(), cancelled, report).await
    }

    /// Removes the files, also for untype studio.
    pub fn remove() -> Result<(), String> {
        model_files::remove(&model_files::ALL, &model_files::folder())?;
        unload();
        Ok(())
    }
}
