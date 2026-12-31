//! Port of Sources/UntypeCore/TranscriptionSessionTypes.swift

use std::sync::Arc;

use bytes::Bytes;
use futures_util::future::BoxFuture;

use crate::llm_failure_notice::LLMOperatorFailure;

/// A Swift `async` closure that returns nothing: called, then awaited.
pub type AsyncHandler<T> = Arc<dyn Fn(T) -> BoxFuture<'static, ()> + Send + Sync>;

/// Swift `(_ pcm: Data, _ capturedAt: TimeInterval) async -> Void`.
pub type TimedAudioHandler = Arc<dyn Fn(Bytes, f64) -> BoxFuture<'static, ()> + Send + Sync>;

/// Swift `() async -> Void`.
pub type AsyncAction = Arc<dyn Fn() -> BoxFuture<'static, ()> + Send + Sync>;

/// The handlers an audio source reports to. PCM chunks are `Bytes`
/// (Swift `Data`), errors `anyhow::Error` (Swift `any Error`).
#[derive(Clone)]
pub struct AudioSourceEventHandlers {
    pub audio: AsyncHandler<Bytes>,
    /// The same audio with the time its first sample was captured (seconds
    /// on the `ProcessInfo.systemUptime` clock). When set, a source that
    /// knows the capture time calls this instead of `audio`; a source that
    /// does not know it always calls `audio`.
    pub timed_audio: Option<TimedAudioHandler>,
    pub error: AsyncHandler<anyhow::Error>,
    pub end: AsyncAction,
}

impl AudioSourceEventHandlers {
    /// The Swift initializer with `timedAudio` at its default, nil.
    pub fn new(
        audio: AsyncHandler<Bytes>,
        error: AsyncHandler<anyhow::Error>,
        end: AsyncAction,
    ) -> Self {
        Self { audio, timed_audio: None, error, end }
    }
}

#[async_trait::async_trait]
pub trait RuntimeAudioSource: Send + Sync {
    async fn start(&self, handlers: AudioSourceEventHandlers) -> anyhow::Result<()>;
    async fn stop(&self) -> anyhow::Result<()>;
    /// Whether the audio comes noticeably later than it was captured. The
    /// gate then goes by the time of capture (not in the Swift app).
    fn is_delayed(&self) -> bool {
        false
    }
    /// Returns when the audio captured until now was handed on.
    async fn settle(&self) {}
}

#[derive(Clone)]
pub struct TranscriberEventHandlers {
    pub partial: Arc<dyn Fn(String) + Send + Sync>,
    /// Swift `final`, a keyword in Rust.
    pub r#final: AsyncHandler<String>,
    pub error: AsyncHandler<anyhow::Error>,
}

impl TranscriberEventHandlers {
    pub fn new(
        partial: Arc<dyn Fn(String) + Send + Sync>,
        r#final: AsyncHandler<String>,
        error: AsyncHandler<anyhow::Error>,
    ) -> Self {
        Self { partial, r#final, error }
    }
}

#[async_trait::async_trait]
pub trait RuntimeTranscriber: Send + Sync {
    fn set_handlers(&self, handlers: TranscriberEventHandlers);
    async fn start(&self) -> anyhow::Result<()>;
    async fn push_audio(&self, pcm: Bytes) -> anyhow::Result<()>;
    async fn commit(&self) -> anyhow::Result<()>;
    async fn stop(&self) -> anyhow::Result<()>;
}

pub trait RuntimeAudioGate: Send + Sync {
    fn is_open(&self) -> bool;
    /// Whether it was open for audio captured at this time
    /// (`ProcessInfo.systemUptime`), for a source whose audio comes later.
    fn was_open_at(&self, _captured_at: f64) -> bool {
        self.is_open()
    }
    /// Every captured PCM16 mono chunk, before gating. Called on the audio
    /// path for each chunk, so implementations must be cheap.
    fn observe_audio_samples(&self, _pcm: &[u8]) {}
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UITranscriptEvent {
    Partial(String),
    Final(String),
    TurnBoundary,
    Processed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TranscriptionSessionState {
    Initialized,
    Starting,
    Listening,
    Stopping,
    Stopped,
}

impl TranscriptionSessionState {
    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Initialized => "initialized",
            Self::Starting => "starting",
            Self::Listening => "listening",
            Self::Stopping => "stopping",
            Self::Stopped => "stopped",
        }
    }

    /// Swift `TranscriptionSessionState(rawValue:)`.
    pub fn from_raw(raw_value: &str) -> Option<Self> {
        match raw_value {
            "initialized" => Some(Self::Initialized),
            "starting" => Some(Self::Starting),
            "listening" => Some(Self::Listening),
            "stopping" => Some(Self::Stopping),
            "stopped" => Some(Self::Stopped),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TranscriptionSessionEvent {
    /// Swift `.stateChanged(TranscriptionSessionState, reason: String?)`:
    /// the second value is the reason.
    StateChanged(TranscriptionSessionState, Option<String>),
    Ready { message: String },
    Diagnostic { message: String, warning: bool },
    AudioActivity(AudioActivitySnapshot),
    /// A language model step of a turn did not run (plan-085).
    LlmFailure(LLMOperatorFailure),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AudioActivitySnapshot {
    pub peak: f64,
    pub byte_count: i64,
    pub muted_by_gate: bool,
}

impl AudioActivitySnapshot {
    pub fn new(peak: f64, byte_count: i64, muted_by_gate: bool) -> Self {
        Self { peak, byte_count, muted_by_gate }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    struct OpenGate;

    impl RuntimeAudioGate for OpenGate {
        fn is_open(&self) -> bool {
            true
        }
    }

    #[tokio::test]
    async fn handlers_are_called_and_awaited() {
        let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let record = |label: &'static str| {
            let seen = seen.clone();
            move |detail: String| {
                seen.lock().unwrap().push(format!("{label}:{detail}"));
            }
        };
        let on_audio = record("audio");
        let on_error = record("error");
        let on_end = record("end");
        let handlers = AudioSourceEventHandlers::new(
            Arc::new(move |pcm: Bytes| {
                let on_audio = on_audio.clone();
                Box::pin(async move { on_audio(pcm.len().to_string()) })
            }),
            Arc::new(move |error: anyhow::Error| {
                let on_error = on_error.clone();
                Box::pin(async move { on_error(error.to_string()) })
            }),
            Arc::new(move || {
                let on_end = on_end.clone();
                Box::pin(async move { on_end(String::new()) })
            }),
        );
        (handlers.audio)(Bytes::from_static(&[0, 1, 2, 3])).await;
        (handlers.error)(anyhow::anyhow!("lost")).await;
        (handlers.end)().await;
        assert!(handlers.timed_audio.is_none());
        assert_eq!(*seen.lock().unwrap(), vec!["audio:4", "error:lost", "end:"]);

        let gate: Arc<dyn RuntimeAudioGate> = Arc::new(OpenGate);
        assert!(gate.is_open());
        gate.observe_audio_samples(&[0, 0]);
        assert_eq!(TranscriptionSessionState::Listening.as_str(), "listening");
        assert_eq!(
            TranscriptionSessionEvent::StateChanged(TranscriptionSessionState::Stopped, Some("ui-quit".to_string())),
            TranscriptionSessionEvent::StateChanged(TranscriptionSessionState::Stopped, Some("ui-quit".to_string()))
        );
    }
}
