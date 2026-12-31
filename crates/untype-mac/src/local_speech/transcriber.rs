//! `RuntimeTranscriber` over a model that hears whole pieces of sound.
//!
//! The model has no stream, but hears a phrase in a tenth of a second. So the
//! sound of the phrase is kept and heard again while it grows (the partials),
//! and once more when it is over: after a pause (endpoint detection), at
//! `commit()`, or before it gets longer than the model can hear.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use bytes::Bytes;
use tokio::sync::Notify;
use untype_core::resolved_config::ResolvedConfig;
use untype_core::transcription_session_types::{RuntimeTranscriber, TranscriberEventHandlers};
use untype_core::exit_code::ExitCode;
use untype_core::untype_error::UntypeError;

use super::language_runs::{self, Span, SpeechEngine};
use super::LoadedModel;

const MS: usize = 16;
/// A pause that ends a phrase.
const PAUSE: usize = 800 * MS;
/// Kept of a sound without speech: the beginning of a word may be in it.
const LEAD: usize = 400 * MS;
/// The model hears at most 35 s.
const LONGEST: usize = 28_000 * MS;
/// New sound between two hearings of a growing phrase.
const STEP: usize = 300 * MS;

/// What hears: the model, or a stand-in in the tests. Both calls block.
pub trait Hearing: Send + 'static {
    /// Where there is speech, as ranges of samples.
    fn speech(&mut self, samples: &[f32]) -> Result<Vec<(usize, usize)>, String>;
    fn text(&mut self, samples: &[f32], languages: &[String]) -> Result<String, String>;
}

impl Hearing for LoadedModel {
    fn speech(&mut self, samples: &[f32]) -> Result<Vec<Span>, String> {
        let mut engine = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        engine.speech(&language_runs::even_loudness(samples))
    }

    fn text(&mut self, samples: &[f32], languages: &[String]) -> Result<String, String> {
        let mut engine = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        language_runs::transcribe(&mut *engine, samples, languages)
    }
}

type Load = Arc<dyn Fn() -> Result<Box<dyn Hearing>, String> + Send + Sync>;

#[derive(Clone, Debug, PartialEq)]
pub struct LocalTranscriberOptions {
    /// One of `STTProvider::Local.models()`.
    pub model: String,
    /// The languages expected, the main one first; empty: any of the model's.
    pub languages: Vec<String>,
    pub enable_endpoint_detection: bool,
}

impl LocalTranscriberOptions {
    pub fn from_config(config: &ResolvedConfig) -> Self {
        let languages = config.languages.iter().filter(|language| *language != "auto").cloned().collect();
        Self { model: config.model.clone(), languages, enable_endpoint_detection: config.enable_endpoint_detection }
    }
}

pub struct LocalTranscriber {
    inner: Arc<Inner>,
}

struct Inner {
    options: LocalTranscriberOptions,
    load: Load,
    sound: Mutex<Sound>,
    handlers: Mutex<Option<TranscriberEventHandlers>>,
    /// The model. Held from taking the sound to handing on its text, so that
    /// texts come in the order of the speech.
    hearing: Arc<tokio::sync::Mutex<Option<Box<dyn Hearing>>>>,
    more: Notify,
    stopped: AtomicBool,
}

#[derive(Default)]
struct Sound {
    samples: Vec<f32>,
    /// The samples there were when the phrase was last heard.
    heard: usize,
}

impl Sound {
    /// Takes the first `count` samples away.
    fn drop_first(&mut self, count: usize) {
        self.samples.drain(..count.min(self.samples.len()));
        self.heard = 0;
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn failed(why: String) -> anyhow::Error {
    UntypeError::new("local_speech", format!("Speech recognition on this Mac: {why}"), ExitCode::ProviderProtocol).into()
}

/// What is to be done with the sound so far.
#[derive(Debug, PartialEq)]
enum Step {
    /// No speech: all but the last part goes.
    Forget(usize),
    /// The phrase goes on.
    Partial,
    /// The phrase ends at this sample.
    Final(usize),
}

fn step(length: usize, speech: &[Span], ends_at_pauses: bool) -> Step {
    let Some(last) = speech.last() else {
        return Step::Forget(length.saturating_sub(LEAD));
    };
    if ends_at_pauses && length >= last.1 + PAUSE {
        return Step::Final(last.1 + PAUSE / 2);
    }
    if length >= LONGEST {
        // In the longest pause of the second half; without one, here.
        let pauses = speech.windows(2).map(|pair| (pair[1].0 - pair[0].1, (pair[0].1 + pair[1].0) / 2));
        let best = pauses.filter(|(_, middle)| *middle >= length / 2).max_by_key(|(pause, _)| *pause);
        return Step::Final(best.map_or(length, |(_, middle)| middle));
    }
    Step::Partial
}

impl LocalTranscriber {
    pub fn new(options: LocalTranscriberOptions) -> Self {
        let model = options.model.clone();
        Self::with_hearing(options, Arc::new(move || LoadedModel::get(&model).map(|model| Box::new(model) as Box<dyn Hearing>)))
    }

    /// For tests: `load` gives what hears.
    #[doc(hidden)]
    pub fn with_hearing(options: LocalTranscriberOptions, load: Load) -> Self {
        Self {
            inner: Arc::new(Inner {
                options,
                load,
                sound: Mutex::default(),
                handlers: Mutex::default(),
                hearing: Arc::default(),
                more: Notify::new(),
                stopped: AtomicBool::new(false),
            }),
        }
    }
}

impl Inner {
    /// Runs `work` with the model on a thread where it may block.
    async fn hear<T: Send + 'static>(
        hearing: &mut tokio::sync::OwnedMutexGuard<Option<Box<dyn Hearing>>>,
        work: impl FnOnce(&mut dyn Hearing) -> Result<T, String> + Send + 'static,
    ) -> anyhow::Result<Option<T>> {
        let Some(mut model) = hearing.take() else {
            return Ok(None);
        };
        let (model, result) = tokio::task::spawn_blocking(move || {
            let result = work(&mut *model);
            (model, result)
        })
        .await?;
        **hearing = Some(model);
        result.map(Some).map_err(failed)
    }

    /// Hears the sound so far once and hands on what is to be handed on.
    async fn listen(&self) -> anyhow::Result<()> {
        let mut hearing = self.hearing.clone().lock_owned().await;
        let samples = {
            let mut sound = lock(&self.sound);
            sound.heard = sound.samples.len();
            sound.samples.clone()
        };
        if samples.is_empty() {
            return Ok(());
        }
        let (languages, ends_at_pauses) = (self.options.languages.clone(), self.options.enable_endpoint_detection);
        let heard = Self::hear(&mut hearing, move |model| {
            let step = step(samples.len(), &model.speech(&samples)?, ends_at_pauses);
            let text = match step {
                Step::Forget(_) => String::new(),
                Step::Partial => model.text(&samples, &languages)?,
                Step::Final(end) => model.text(&samples[..end], &languages)?,
            };
            Ok((step, text))
        })
        .await?;
        let Some((step, text)) = heard else { return Ok(()) };
        if self.stopped.load(Ordering::SeqCst) {
            return Ok(());
        }
        match step {
            Step::Forget(count) => {
                let mut sound = lock(&self.sound);
                sound.drop_first(count);
                // Nothing but a warm session's zeros: nothing to hear again.
                if sound.samples.iter().all(|sample| *sample == 0.0) {
                    sound.samples.clear();
                }
            }
            Step::Partial => self.hand_on_partial(text),
            Step::Final(end) => {
                lock(&self.sound).drop_first(end);
                self.hand_on_final(text).await;
            }
        }
        Ok(())
    }

    fn hand_on_partial(&self, text: String) {
        // The model ends whatever it hears with a period, also in the middle
        // of a sentence: typed and taken back at every step otherwise.
        let text = text.trim_end_matches('.').to_string();
        let handlers = lock(&self.handlers).clone();
        if let Some(handlers) = handlers.filter(|_| !text.is_empty()) {
            (handlers.partial)(text);
        }
    }

    async fn hand_on_final(&self, text: String) {
        let handlers = lock(&self.handlers).clone();
        if let Some(handlers) = handlers.filter(|_| !text.is_empty()) {
            (handlers.r#final)(text).await;
        }
    }

    /// Hears again whenever there is enough new sound, but never more than
    /// about a third of the time.
    async fn keep_listening(this: Weak<Self>) {
        loop {
            let Some(inner) = this.upgrade() else { return };
            // The timeout lets go of a transcriber nobody holds any more.
            let _ = tokio::time::timeout(Duration::from_secs(5), inner.more.notified()).await;
            if inner.stopped.load(Ordering::SeqCst) {
                return;
            }
            let is_due = {
                let sound = lock(&inner.sound);
                sound.samples.len() >= sound.heard + STEP
            };
            if !is_due {
                continue;
            }
            let started = Instant::now();
            if let Err(error) = inner.listen().await {
                let handlers = lock(&inner.handlers).clone();
                if let Some(handlers) = handlers {
                    (handlers.error)(error).await;
                }
                return;
            }
            tokio::time::sleep(started.elapsed() * 2).await;
        }
    }
}

#[async_trait::async_trait]
impl RuntimeTranscriber for LocalTranscriber {
    fn set_handlers(&self, handlers: TranscriberEventHandlers) {
        *lock(&self.inner.handlers) = Some(handlers);
    }

    /// Returns when the model is loaded.
    async fn start(&self) -> anyhow::Result<()> {
        let load = self.inner.load.clone();
        let model = tokio::task::spawn_blocking(move || load())
            .await?
            // The user's to put right: not tried again and again.
            .map_err(|why| UntypeError::new("local_speech", why, ExitCode::Configuration))?;
        *self.inner.hearing.lock().await = Some(model);
        if self.inner.stopped.load(Ordering::SeqCst) {
            self.inner.hearing.lock().await.take();
            return Ok(());
        }
        tokio::spawn(Inner::keep_listening(Arc::downgrade(&self.inner)));
        Ok(())
    }

    async fn push_audio(&self, pcm: Bytes) -> anyhow::Result<()> {
        // A warm session sends zeros for hours. They count only as the pause
        // after a phrase.
        let is_silent = pcm.iter().all(|byte| *byte == 0);
        let is_due = {
            let mut sound = lock(&self.inner.sound);
            if is_silent && (sound.samples.is_empty() || !self.inner.options.enable_endpoint_detection) {
                return Ok(());
            }
            sound.samples.extend(pcm.chunks_exact(2).map(|pair| f32::from(i16::from_le_bytes([pair[0], pair[1]])) / 32_768.0));
            sound.samples.len() >= sound.heard + STEP
        };
        if is_due {
            self.inner.more.notify_one();
        }
        Ok(())
    }

    /// Returns when the text of everything heard so far was handed on.
    async fn commit(&self) -> anyhow::Result<()> {
        let inner = &self.inner;
        let mut hearing = inner.hearing.clone().lock_owned().await;
        let samples = {
            let mut sound = lock(&inner.sound);
            sound.heard = 0;
            std::mem::take(&mut sound.samples)
        };
        if samples.is_empty() {
            return Ok(());
        }
        let languages = inner.options.languages.clone();
        let text = Inner::hear(&mut hearing, move |model| {
            // The model makes up words for a sound without speech.
            if model.speech(&samples)?.is_empty() { Ok(String::new()) } else { model.text(&samples, &languages) }
        })
        .await?;
        inner.hand_on_final(text.unwrap_or_default()).await;
        Ok(())
    }

    async fn stop(&self) -> anyhow::Result<()> {
        if self.inner.stopped.load(Ordering::SeqCst) {
            return Ok(());
        }
        // The last text is best-effort, as with the other providers. Not
        // waited for without end: a final's own handler may stop the session.
        let patience = Duration::from_secs(1);
        let _ = tokio::time::timeout(patience, self.commit()).await;
        self.inner.stopped.store(true, Ordering::SeqCst);
        self.inner.more.notify_one();
        if let Ok(mut hearing) = tokio::time::timeout(patience, self.inner.hearing.lock()).await {
            hearing.take();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phrase_ends_at_a_pause_or_before_it_is_too_long() {
        let s = 1_000 * MS;
        assert_eq!(step(3 * s, &[], true), Step::Forget(3 * s - LEAD));
        assert_eq!(step(100, &[], true), Step::Forget(0));
        assert_eq!(step(3 * s, &[(0, 2 * s + 500 * MS)], true), Step::Partial);
        assert_eq!(step(3 * s, &[(0, 2 * s)], true), Step::Final(2 * s + PAUSE / 2));
        // Without endpoint detection a pause ends nothing.
        assert_eq!(step(9 * s, &[(0, 2 * s)], false), Step::Partial);
        // Too long: in the longest pause of the second half.
        let speech = [(0, 5 * s), (8 * s, 15 * s), (16 * s, 20 * s), (20 * s + 400 * MS, 28 * s)];
        assert_eq!(step(28 * s, &speech, true), Step::Final(15 * s + 500 * MS));
        assert_eq!(step(28 * s, &[(0, 28 * s)], true), Step::Final(28 * s));
    }
}
