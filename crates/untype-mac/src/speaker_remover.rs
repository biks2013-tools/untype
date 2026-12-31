//! The microphone of a dictation without what the Mac plays: "Remove it from
//! the microphone" in Settings → Push-to-Talk (not in the Swift app). The
//! means are the meetings': the system audio through ScreenCaptureKit as the
//! reference of WebRTC's echo canceller.
//!
//! The canceller learns the room, and loses the first words while it does. A
//! push-to-talk session ends with every turn, so the canceller and the
//! capture outlive the sessions: one for the process, let go some time after
//! the last session that used it.
//!
//! The cleaned audio comes about 0.1 s after it was captured. The runtime
//! asks for `settle()` at the release, and the gate goes by the time of
//! capture, so that the last word is not cut off.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use bytes::Bytes;
use tokio::sync::mpsc;
use untype_core::swift_compat;
use untype_core::transcription_session_types::{AudioSourceEventHandlers, RuntimeAudioSource};
use untype_core::untype_error::UntypeError;

use crate::av_foundation_audio_source::{Captured, deliver_in_order, system_uptime};
use crate::meeting_audio::MeetingAudioRecorder;
use crate::meeting_echo_canceller::{
    MeetingEchoAlignerSettings, MeetingEchoCanceller, MeetingEchoStatistics, WebRTCEchoCanceller,
};
use crate::meeting_recorder::{MeetingErrorHandler, MeetingPCMHandler, MeetingSystemAudio, MeetingSystemAudioCapture};

/// How long the capture goes on after the last session.
const KEPT_FOR: Duration = Duration::from_secs(20);
/// The longest a release waits for the audio that is still being cleaned.
const LONGEST_SETTLE: Duration = Duration::from_millis(600);

type MakeSystemAudio = Arc<dyn Fn(MeetingPCMHandler, MeetingErrorHandler) -> Arc<dyn MeetingSystemAudio> + Send + Sync>;
/// Lines for the event log.
pub type SpeakerRemoverLog = Arc<dyn Fn(String) + Send + Sync>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Where the cleaned audio goes, and how far it has come.
#[derive(Default)]
struct Outlet {
    listener: Mutex<Option<mpsc::UnboundedSender<Captured>>>,
    /// The end of the audio last handed on, on the capture clock.
    handed_on_until: Mutex<f64>,
    /// The capture of the Mac's sound ended: the microphone goes on as it is.
    failed: AtomicBool,
}

impl Outlet {
    fn hand_on(&self, pcm: Bytes, captured_at: f64, sample_rate: i64) {
        let until = captured_at + MeetingAudioRecorder::seconds(&pcm, sample_rate);
        if let Some(listener) = &*lock(&self.listener) {
            let _ = listener.send(Ok((pcm, captured_at)));
        }
        let mut handed_on = lock(&self.handed_on_until);
        *handed_on = handed_on.max(until);
    }
}

/// The canceller and the capture of the Mac's sound.
struct Remover {
    sample_rate: i64,
    canceller: Arc<MeetingEchoCanceller>,
    system_audio: Arc<dyn MeetingSystemAudio>,
    outlet: Arc<Outlet>,
}

impl Remover {
    async fn start(sample_rate: i64, make: &MakeSystemAudio) -> Result<Self, String> {
        let outlet = Arc::new(Outlet::default());
        let out = outlet.clone();
        let library = WebRTCEchoCanceller::new(sample_rate)
            .ok_or_else(|| format!("the echo canceller does not take a sample rate of {sample_rate} Hz"))?;
        // A dictation waits less for the Mac's sound than a recording may,
        // and is given its audio in smaller pieces.
        let settings = MeetingEchoAlignerSettings { maximum_hold: 0.4, output_chunk: 0.02, ..Default::default() };
        let canceller = Arc::new(MeetingEchoCanceller::with_settings(
            sample_rate,
            Arc::new(library),
            settings,
            Arc::new(move |pcm, captured_at| out.hand_on(pcm, captured_at, sample_rate)),
        ));
        let (reference, failing) = (canceller.clone(), outlet.clone());
        let system_audio = make(
            Arc::new(move |pcm, captured_at| reference.push_reference(pcm, captured_at)),
            Arc::new(move |_| failing.failed.store(true, Ordering::SeqCst)),
        );
        system_audio.start().await.map_err(|error| swift_compat::localized_description(&error.into()))?;
        Ok(Self { sample_rate, canceller, system_audio, outlet })
    }

    fn has_failed(&self) -> bool {
        self.outlet.failed.load(Ordering::SeqCst)
    }

    fn push_microphone(&self, pcm: Bytes, captured_at: f64) {
        if self.has_failed() {
            self.outlet.hand_on(pcm, captured_at, self.sample_rate);
        } else {
            self.canceller.push_microphone(pcm, captured_at);
        }
    }
}

/// The remover of the process, and the sessions that use it.
#[derive(Default)]
pub struct SpeakerRemoverPlace {
    remover: tokio::sync::Mutex<Option<Arc<Remover>>>,
    sessions: AtomicU64,
    started: AtomicU64,
}

impl SpeakerRemoverPlace {
    /// The one of the app.
    pub fn of_the_process() -> Arc<Self> {
        static PLACE: std::sync::OnceLock<Arc<SpeakerRemoverPlace>> = std::sync::OnceLock::new();
        PLACE.get_or_init(Arc::default).clone()
    }

    /// The remover that runs, or a new one where there is none that serves.
    async fn enter(&self, sample_rate: i64, make: &MakeSystemAudio) -> Result<Arc<Remover>, String> {
        let mut place = self.remover.lock().await;
        let serves = place.as_ref().is_some_and(|remover| remover.sample_rate == sample_rate && !remover.has_failed());
        if !serves {
            if let Some(old) = place.take() {
                old.system_audio.stop().await;
            }
            *place = Some(Arc::new(Remover::start(sample_rate, make).await?));
        }
        self.sessions.fetch_add(1, Ordering::SeqCst);
        self.started.fetch_add(1, Ordering::SeqCst);
        Ok(place.as_ref().expect("put there above").clone())
    }

    fn leave(self: &Arc<Self>, kept_for: Duration) {
        if self.sessions.fetch_sub(1, Ordering::SeqCst) != 1 {
            return;
        }
        let (this, started) = (self.clone(), self.started.load(Ordering::SeqCst));
        tokio::spawn(async move {
            tokio::time::sleep(kept_for).await;
            let mut place = this.remover.lock().await;
            if this.sessions.load(Ordering::SeqCst) == 0 && this.started.load(Ordering::SeqCst) == started
                && let Some(remover) = place.take()
            {
                remover.system_audio.stop().await;
            }
        });
    }
}

/// A microphone whose audio goes through the remover. When the Mac's sound
/// cannot be captured it is the microphone as it is, and the log says why.
pub struct SpeakerFreeAudioSource {
    microphone: Arc<dyn RuntimeAudioSource>,
    sample_rate: i64,
    place: Arc<SpeakerRemoverPlace>,
    make: MakeSystemAudio,
    kept_for: Duration,
    log: SpeakerRemoverLog,
    remover: Mutex<Option<Arc<Remover>>>,
    /// The canceller's count when this session began.
    before: Mutex<MeetingEchoStatistics>,
    /// The end of the microphone's audio that came last.
    heard_until: Arc<Mutex<f64>>,
}

impl SpeakerFreeAudioSource {
    pub fn new(microphone: Arc<dyn RuntimeAudioSource>, sample_rate: i64, log: SpeakerRemoverLog) -> Self {
        let make: MakeSystemAudio =
            Arc::new(move |on_pcm, on_error| Arc::new(MeetingSystemAudioCapture::new(sample_rate, on_pcm, on_error)));
        Self::with_system_audio(microphone, sample_rate, log, SpeakerRemoverPlace::of_the_process(), make, KEPT_FOR)
    }

    /// For tests: with a capture and a place of their own.
    #[doc(hidden)]
    pub fn with_system_audio(
        microphone: Arc<dyn RuntimeAudioSource>,
        sample_rate: i64,
        log: SpeakerRemoverLog,
        place: Arc<SpeakerRemoverPlace>,
        make: MakeSystemAudio,
        kept_for: Duration,
    ) -> Self {
        Self {
            microphone,
            sample_rate,
            place,
            make,
            kept_for,
            log,
            remover: Mutex::default(),
            before: Mutex::default(),
            heard_until: Arc::default(),
        }
    }

    fn give_up_remover(&self) {
        if let Some(remover) = lock(&self.remover).take() {
            *lock(&remover.outlet.listener) = None;
            (self.log)(describe(&lock(&self.before), &remover.canceller.statistics(), remover.has_failed()));
            self.place.leave(self.kept_for);
        }
    }
}

/// The log line at the end of a session: whether it helped.
fn describe(before: &MeetingEchoStatistics, now: &MeetingEchoStatistics, has_failed: bool) -> String {
    let session = MeetingEchoStatistics {
        frames: now.frames - before.frames,
        frames_without_reference: now.frames_without_reference - before.frames_without_reference,
        frames_with_call: now.frames_with_call - before.frames_with_call,
        power_before: now.power_before - before.power_before,
        power_after: now.power_after - before.power_after,
        ..Default::default()
    };
    let seconds = |frames: i64| frames as f64 / 100.0;
    let what = match session.reduction() {
        Some(reduction) => {
            format!("{reduction:.0} dB quieter while the Mac had sound ({:.0} s)", seconds(session.frames_with_call))
        }
        None => "the Mac had no sound (nothing to remove)".to_string(),
    };
    let mut line = format!("diagnostic.info: [untype] microphone without the Mac's sound: {:.0} s; {what}", seconds(session.frames));
    if session.frames_without_reference > 0 {
        line += &format!("; {:.1} s without the Mac's sound to compare", seconds(session.frames_without_reference));
    }
    if has_failed {
        line += "; the capture of the Mac's sound ended";
    }
    line
}

#[async_trait::async_trait]
impl RuntimeAudioSource for SpeakerFreeAudioSource {
    async fn start(&self, handlers: AudioSourceEventHandlers) -> anyhow::Result<()> {
        let remover = match self.place.enter(self.sample_rate, &self.make).await {
            Ok(remover) => remover,
            Err(why) => {
                (self.log)(format!(
                    "diagnostic.warning: [untype] the Mac's sound cannot be removed from the microphone, which is used as it is: {why}"
                ));
                return self.microphone.start(handlers).await;
            }
        };
        let (listener, cleaned) = mpsc::unbounded_channel();
        *lock(&remover.outlet.listener) = Some(listener.clone());
        *lock(&self.before) = remover.canceller.statistics();
        *lock(&self.remover) = Some(remover.clone());
        (self.log)("diagnostic.info: [untype] the Mac's sound is removed from the microphone".to_string());
        let end = handlers.end.clone();
        tokio::spawn(deliver_in_order(cleaned, handlers));

        let (weak, heard_until, rate): (Weak<Remover>, _, _) =
            (Arc::downgrade(&remover), self.heard_until.clone(), self.sample_rate);
        let push = move |pcm: Bytes, captured_at: f64| {
            *lock(&heard_until) = captured_at + MeetingAudioRecorder::seconds(&pcm, rate);
            if let Some(remover) = weak.upgrade() {
                remover.push_microphone(pcm, captured_at);
            }
        };
        let (timed, untimed) = (Arc::new(push.clone()), push);
        let failed = move |error: anyhow::Error| {
            let error = match error.downcast::<UntypeError>() {
                Ok(error) => error,
                Err(error) => UntypeError::microphone_capture(swift_compat::localized_description(&error)),
            };
            let _ = listener.send(Err(error));
        };
        let mut inner = AudioSourceEventHandlers::new(
            Arc::new(move |pcm: Bytes| {
                let captured_at = system_uptime() - MeetingAudioRecorder::seconds(&pcm, rate);
                untimed(pcm, captured_at);
                Box::pin(async {})
            }),
            Arc::new(move |error| {
                failed(error);
                Box::pin(async {})
            }),
            end,
        );
        inner.timed_audio = Some(Arc::new(move |pcm, captured_at| {
            timed(pcm, captured_at);
            Box::pin(async {})
        }));
        let started = self.microphone.start(inner).await;
        if started.is_err() {
            self.give_up_remover();
        }
        started
    }

    async fn stop(&self) -> anyhow::Result<()> {
        let stopped = self.microphone.stop().await;
        self.give_up_remover();
        stopped
    }

    fn is_delayed(&self) -> bool {
        true
    }

    /// Returns when what the microphone had heard by now was handed on.
    async fn settle(&self) {
        let Some(outlet) = lock(&self.remover).as_ref().map(|remover| remover.outlet.clone()) else {
            return;
        };
        // One frame of the canceller may stay behind.
        let wanted = *lock(&self.heard_until) - 0.021;
        let _ = tokio::time::timeout(LONGEST_SETTLE, async {
            while *lock(&outlet.handed_on_until) < wanted {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await;
        // The runtime's own task still has to take it from the channel.
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}
