//! The three models, loaded with transcribe.cpp (from untype studio).

use std::path::Path;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use transcribe_cpp::{
    Error, LangIdOptions, LangIdSession, Model, RunOptions, Session, TimestampKind, Transcript, VadOptions, VadSession,
};

use super::language_runs::{Heard, Span, SpeechEngine, TimedWord};
use super::model_files::{LANGUAGE, ModelFile, SPEECH, TRANSCRIBE};

/// Engines that exist or are being loaded.
static LIVE: AtomicUsize = AtomicUsize::new(0);
/// The process is ending: nothing is loaded or transcribed any more.
static ENDING: AtomicBool = AtomicBool::new(false);

unsafe extern "C" {
    fn atexit(handler: extern "C" fn()) -> std::ffi::c_int;
}

/// transcribe.cpp aborts the process at its end when a model is still
/// loaded (`GGML_ASSERT([rsets->data count] == 0)`), which macOS reports as
/// a crash. Runs before the library's own clean-up, being registered after.
extern "C" fn unload_before_the_end() {
    ENDING.store(true, Ordering::SeqCst);
    let started = Instant::now();
    while LIVE.load(Ordering::SeqCst) > 0 && started.elapsed() < Duration::from_secs(5) {
        super::unload();
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn not_ending() -> Result<(), String> {
    if ENDING.load(Ordering::SeqCst) { Err("the application is closing".to_string()) } else { Ok(()) }
}

/// Counts an engine from the start of its loading to its end.
struct Counted;

impl Counted {
    fn new() -> Self {
        LIVE.fetch_add(1, Ordering::SeqCst);
        Counted
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        LIVE.fetch_sub(1, Ordering::SeqCst);
    }
}

// The models go before `counted`: fields are dropped in this order.
pub(super) struct CohereEngine {
    speech: VadSession,
    language: LangIdSession,
    transcribe: Session,
    _counted: Counted,
}

impl CohereEngine {
    /// From the files of the folder; downloads nothing.
    pub(super) fn load(folder: &Path) -> Result<Self, String> {
        // It writes hundreds of lines to standard error otherwise.
        static QUIET: Once = Once::new();
        QUIET.call_once(transcribe_cpp::disable_logging);

        let counted = Counted::new();
        not_ending()?;
        let load = |file: &ModelFile| {
            Model::load(&folder.join(file.name)).map_err(|e| format!("{}: {e}", file.name))
        };
        let engine = CohereEngine {
            speech: load(&SPEECH)?.vad_session().map_err(text)?,
            language: load(&LANGUAGE)?.langid_session().map_err(text)?,
            transcribe: load(&TRANSCRIBE)?.session().map_err(text)?,
            _counted: counted,
        };
        static AT_THE_END: Once = Once::new();
        // SAFETY: the handler is a plain function that lives for ever.
        AT_THE_END.call_once(|| unsafe {
            atexit(unload_before_the_end);
        });
        Ok(engine)
    }
}

fn text(error: Error) -> String {
    error.to_string()
}

fn samples(ms: i64) -> usize {
    usize::try_from(ms).unwrap_or(0) * 16
}

impl SpeechEngine for CohereEngine {
    fn speech(&mut self, audio: &[f32]) -> Result<Vec<Span>, String> {
        if audio.is_empty() {
            return Ok(Vec::new());
        }
        let options = VadOptions { min_silence_ms: 150, ..VadOptions::default() };
        let found = self.speech.run(audio, &options).map_err(text)?;
        let at = |sample: i64| usize::try_from(sample).unwrap_or(0).min(audio.len());
        Ok(found.segments.iter().map(|s| (at(s.start_sample), at(s.end_sample))).collect())
    }

    fn language(&mut self, audio: &[f32], allowed: &[String]) -> Result<Option<(String, f32)>, String> {
        let allowed = if allowed.is_empty() {
            super::LANGUAGES.map(str::to_string).to_vec()
        } else {
            allowed.to_vec()
        };
        match self.language.run(audio, &LangIdOptions { allowed: Some(allowed) }) {
            Ok(result) => Ok(result.candidates.into_iter().next().map(|best| (best.code, best.p))),
            Err(Error::InputTooShort(_)) => Ok(None),
            Err(error) => Err(text(error)),
        }
    }

    fn transcribe(&mut self, audio: &[f32], language: Option<&str>) -> Result<Heard, String> {
        not_ending()?;
        // Under 20 ms the library refuses.
        if audio.len() < 320 {
            return Ok(Heard { text: String::new(), words: Vec::new() });
        }
        let options =
            RunOptions { language: language.map(str::to_string), timestamps: TimestampKind::Word, ..RunOptions::default() };
        let transcript: Transcript = match self.transcribe.run(audio, &options) {
            Ok(transcript) => transcript,
            // The model went round in circles: what came before is kept.
            Err(Error::OutputTruncated { partial: Some(partial), .. } | Error::OutputRepetition { partial: Some(partial), .. }) => {
                *partial
            }
            Err(error) => return Err(text(error)),
        };
        Ok(Heard {
            text: transcript.text,
            words: transcript
                .words
                .into_iter()
                .map(|w| TimedWord { span: (samples(w.t0_ms), samples(w.t1_ms)), text: w.text })
                .collect(),
        })
    }
}
