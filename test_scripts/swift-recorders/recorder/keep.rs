//! Port of Sources/UntypeMac/MeetingRecorder.swift
//!
//! The error type is compiled with the feature `audio` (`meeting_audio`
//! throws it); everything else is in `recording`, with the feature
//! `recorder`, and re-exported here.

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum MeetingError {
    #[error(
        "untype needs Screen & System Audio Recording permission to hear the call. Allow it in System Settings → Privacy & Security → Screen & System Audio Recording, then start the meeting again."
    )]
    ScreenRecordingPermission,
    #[error(
        "Meeting recording uses Soniox, but the speech provider is {0}. Set the speech provider to Soniox (with SONIOX_API_KEY) in Settings."
    )]
    RequiresSoniox(String),
    #[error("Meeting audio capture failed: {0}")]
    Capture(String),
    #[error("Meeting transcription failed: {0}")]
    Soniox(String),
}

#[cfg(feature = "recorder")]
pub use recording::*;

#[cfg(feature = "recorder")]
mod recording {
    use std::collections::{HashMap, HashSet};
    use std::fs::File;
    use std::io::{Seek as _, SeekFrom, Write as _};
    use std::path::{Path, PathBuf};
    use std::ptr::NonNull;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
    use std::time::Duration;

    use block2::RcBlock;
    use bytes::Bytes;
    use dispatch2::{DispatchQueue, DispatchQueueAttr, DispatchRetained};
    use futures_util::future::BoxFuture;
    use jiff::Timestamp;
    use objc2::rc::{Retained, autoreleasepool};
    use objc2::runtime::ProtocolObject;
    use objc2::{AnyThread, DefinedClass as _, define_class, msg_send};
    use objc2_avf_audio::{AVAudioFormat, AVAudioPCMBuffer};
    use objc2_core_graphics::{CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};
    use objc2_core_media::{
        CMAudioFormatDescriptionGetStreamBasicDescription, CMSampleBuffer, CMTime, CMTimeFlags,
    };
    use objc2_foundation::{NSArray, NSError, NSObject, NSObjectProtocol};
    use objc2_screen_capture_kit::{
        SCContentFilter, SCShareableContent, SCStream, SCStreamConfiguration, SCStreamDelegate, SCStreamOutput,
        SCStreamOutputType,
    };
    use serde_json::{Value, json};
    use tokio::runtime::Handle;
    use tokio::sync::{mpsc, oneshot};
    use tokio::task::AbortHandle;
    use untype_core::llm_refiners::{LLMRefinerFactory, LLMTextRefining};
    use untype_core::meeting_transcript::{
        MeetingFileNames, MeetingLiveText, MeetingNaming, MeetingSegment, MeetingSide, MeetingSidecarLine,
        MeetingSilenceMonitor, MeetingToken, MeetingTokenAggregator, MeetingTranscriptFormat, MeetingTranscriptLanguage,
        MeetingTranslationChunks, MeetingUserVoiceFilter,
    };
    use untype_core::resolved_config::{LLMConfig, ResolvedConfig, STTProvider};
    use untype_core::soniox_transcriber::{
        RealtimeWebSocketClient, RealtimeWebSocketHandlers, URLSessionRealtimeWebSocketClient,
    };
    use untype_core::swift_compat::{self, CocoaError};
    use untype_core::swift_json::{self, Options};
    use untype_core::transcription_session_types::{AudioSourceEventHandlers, RuntimeAudioSource};
    use untype_core::untype_error::UntypeError;
    use untype_core::voice_filter::VoiceSample;

    use super::MeetingError;
    use crate::av_foundation_audio_source::{
        AVFoundationAudioSource, AVFoundationAudioSourceOptions, PCM16MonoConverter, system_uptime,
    };
    use crate::main_queue::{MainHop, main_hop};
    use crate::meeting_attachments::{MeetingAttachmentResult, MeetingAttachmentStore, MeetingClipboardContent};
    use crate::meeting_audio::{MeetingAudioRecorder, MeetingAudioSettings, MeetingAudioSources};
    use crate::meeting_echo_canceller::{MeetingEchoCanceller, MeetingEchoStatistics};
    use crate::untype_overlay_layout::UntypeWaveformBuffer;

    fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Why a meeting recording ended.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum MeetingStopReason {
        User,
        Silence { minutes: i64 },
        Failure(String),
    }

    /// Settings of one meeting recording.
    #[derive(Clone, Debug, PartialEq)]
    pub struct MeetingRecordingOptions {
        pub api_key: String,
        pub model: String,
        /// The URL as Swift's `absoluteString` gives it.
        pub endpoint: String,
        pub folder_root: PathBuf,
        pub silence_minutes: i64,
        pub language: MeetingTranscriptLanguage,
        pub llm: LLMConfig,
        /// Which audio is saved next to the transcript.
        pub audio: MeetingAudioSettings,
        /// The loudspeakers' sound is removed from the microphone, in software
        /// (`MeetingEchoCanceller`, the system audio as the reference); the
        /// microphone itself is opened as without it (plan-072).
        pub echo_cancellation: bool,
        /// The microphone's transcript keeps only the speaker of this voice
        /// sample (`None`: everything the microphone hears is transcribed).
        pub voice_sample: Option<VoiceSample>,
        /// The people the microphone hears are told apart ("You", "Person 2", …)
        /// instead of all being written as the user: `voice_sample` then only
        /// tells which of them is the user, and nobody is dropped. False: only
        /// the speaker of `voice_sample` is kept (Only my voice).
        pub room_speakers: bool,
    }

    impl MeetingRecordingOptions {
        /// The Swift initializer with its defaulted parameters left out (audio
        /// off, no echo cancellation, no voice sample, no room speakers); set
        /// them with the `with_…` functions.
        pub fn new(
            api_key: impl Into<String>,
            model: impl Into<String>,
            endpoint: impl Into<String>,
            folder_root: impl Into<PathBuf>,
            silence_minutes: i64,
            language: MeetingTranscriptLanguage,
            llm: LLMConfig,
        ) -> Self {
            Self {
                api_key: api_key.into(),
                model: model.into(),
                endpoint: endpoint.into(),
                folder_root: folder_root.into(),
                silence_minutes,
                language,
                llm,
                audio: MeetingAudioSettings::OFF,
                echo_cancellation: false,
                voice_sample: None,
                room_speakers: false,
            }
        }

        pub fn with_audio(mut self, audio: MeetingAudioSettings) -> Self {
            self.audio = audio;
            self
        }

        pub fn with_echo_cancellation(mut self, echo_cancellation: bool) -> Self {
            self.echo_cancellation = echo_cancellation;
            self
        }

        pub fn with_voice_sample(mut self, voice_sample: Option<VoiceSample>) -> Self {
            self.voice_sample = voice_sample;
            self
        }

        pub fn with_room_speakers(mut self, room_speakers: bool) -> Self {
            self.room_speakers = room_speakers;
            self
        }

        /// Soniox key, model and endpoint from untype's configuration, plus the
        /// meeting settings. Swift `init(config:folderRoot:…) throws`.
        #[allow(clippy::too_many_arguments)]
        pub fn from_config(
            config: &ResolvedConfig,
            folder_root: impl Into<PathBuf>,
            silence_minutes: i64,
            language: MeetingTranscriptLanguage,
            audio: MeetingAudioSettings,
            echo_cancellation: bool,
            voice_sample: Option<VoiceSample>,
            room_speakers: bool,
        ) -> Result<Self, MeetingError> {
            if let Some(sample) = &voice_sample
                && sample.sample_rate != MeetingRecorder::SAMPLE_RATE
            {
                return Err(MeetingError::Capture(format!(
                    "the saved voice sample is at {} Hz but meetings are recorded at {} Hz; learn your voice again (Settings → Speech → Learn)",
                    sample.sample_rate,
                    MeetingRecorder::SAMPLE_RATE
                )));
            }
            if config.stt_provider != STTProvider::Soniox {
                return Err(MeetingError::RequiresSoniox(config.stt_provider.as_str().to_string()));
            }
            let endpoint = swift_compat::url_string(&config.endpoint)
                .filter(|url| url.starts_with("wss:") || url.starts_with("ws:"))
                .ok_or_else(|| {
                    MeetingError::Soniox(format!(
                        "The Soniox endpoint must be a ws:// or wss:// URL. Got: '{}'.",
                        config.endpoint
                    ))
                })?;
            Ok(Self::new(
                config.api_key.clone(),
                config.model.clone(),
                endpoint,
                folder_root,
                silence_minutes,
                language,
                config.llm.clone(),
            )
            .with_audio(audio)
            .with_echo_cancellation(echo_cancellation)
            .with_voice_sample(voice_sample)
            .with_room_speakers(room_speakers))
        }
    }

    /// The gate on one side of the meeting's audio (the microphone, or the
    /// system audio). Muted (the user is dictating) or paused (the user paused
    /// that side), the meeting gets silence in place of what was captured. Set
    /// on the main thread, read on the audio thread.
    #[derive(Debug, Default)]
    pub struct MeetingMicrophoneGate {
        state: Mutex<GateState>,
    }

    #[derive(Debug, Default)]
    struct GateState {
        muted: bool,
        paused: bool,
    }

    impl MeetingMicrophoneGate {
        pub fn new() -> Self {
            Self::default()
        }

        /// The user paused this side of the recording (plan-074).
        pub fn is_paused(&self) -> bool {
            lock(&self.state).paused
        }

        pub fn set_paused(&self, paused: bool) {
            lock(&self.state).paused = paused;
        }

        pub fn is_muted(&self) -> bool {
            lock(&self.state).muted
        }

        pub fn set_muted(&self, muted: bool) {
            lock(&self.state).muted = muted;
        }

        /// The audio the meeting gets: `pcm`, or silence of the same length.
        pub fn filter(&self, pcm: Bytes) -> Bytes {
            let silent = {
                let state = lock(&self.state);
                state.muted || state.paused
            };
            if silent { Bytes::from(vec![0; pcm.len()]) } else { pcm }
        }
    }

    /// Audio of one side: PCM16 mono and the time its first sample was captured.
    #[doc(hidden)]
    pub type MeetingPCMHandler = Arc<dyn Fn(Bytes, f64) + Send + Sync>;
    #[doc(hidden)]
    pub type MeetingErrorHandler = Arc<dyn Fn(anyhow::Error) + Send + Sync>;

    /// What the recorder and the namer use of the Mac and of the network.
    ///
    /// PORT-NOTE: Swift names these directly (`DispatchQueue.main`,
    /// `ProcessInfo.systemUptime`, `AVFoundationAudioSource`, …). They are
    /// gathered here so that a whole meeting can be played in a test, against
    /// what the Swift code did with the same script; `Default` is what the app
    /// uses, and it is the same calls as in Swift.
    #[doc(hidden)]
    #[derive(Clone)]
    pub struct MeetingEnvironment {
        /// `DispatchQueue.main.async`.
        pub hop: MainHop,
        /// `ProcessInfo.processInfo.systemUptime`.
        pub uptime: Arc<dyn Fn() -> f64 + Send + Sync>,
        /// `Date()`.
        pub now: Arc<dyn Fn() -> Timestamp + Send + Sync>,
        /// `Task.sleep`, in seconds.
        pub sleep: Arc<dyn Fn(f64) -> BoxFuture<'static, ()> + Send + Sync>,
        /// `CGPreflightScreenCaptureAccess()`, asking for the access when it is
        /// not there.
        pub screen_access: Arc<dyn Fn() -> bool + Send + Sync>,
        pub microphone: Arc<dyn Fn() -> Arc<dyn RuntimeAudioSource> + Send + Sync>,
        pub system_audio:
            Arc<dyn Fn(MeetingPCMHandler, MeetingErrorHandler) -> Arc<dyn MeetingSystemAudio> + Send + Sync>,
        /// The live client of an endpoint.
        pub socket: Arc<dyn Fn(&str) -> Arc<dyn RealtimeWebSocketClient> + Send + Sync>,
        pub translator: Arc<MakeTranslator>,
    }

    /// `LLMRefinerFactory.makeTranslator(config:systemPrompt:)`.
    #[doc(hidden)]
    pub type MakeTranslator =
        dyn Fn(&LLMConfig, &str) -> Result<Option<Arc<dyn LLMTextRefining>>, UntypeError> + Send + Sync;

    impl Default for MeetingEnvironment {
        fn default() -> Self {
            Self {
                hop: main_hop(),
                uptime: Arc::new(system_uptime),
                now: Arc::new(Timestamp::now),
                sleep: Arc::new(|seconds| Box::pin(tokio::time::sleep(Duration::from_secs_f64(seconds)))),
                screen_access: Arc::new(|| {
                    if CGPreflightScreenCaptureAccess() {
                        return true;
                    }
                    CGRequestScreenCaptureAccess();
                    false
                }),
                microphone: Arc::new(|| {
                    Arc::new(AVFoundationAudioSource::new(AVFoundationAudioSourceOptions::new(
                        MeetingRecorder::SAMPLE_RATE,
                    )))
                }),
                system_audio: Arc::new(|on_pcm, on_error| {
                    Arc::new(MeetingSystemAudioCapture::new(MeetingRecorder::SAMPLE_RATE, on_pcm, on_error))
                }),
                socket: Arc::new(|endpoint| Arc::new(URLSessionRealtimeWebSocketClient::with_url(endpoint))),
                translator: Arc::new(LLMRefinerFactory::make_translator_with),
            }
        }
    }

    impl MeetingEnvironment {
        /// Swift's `Task { @MainActor in … }.value`: runs `work` on the main
        /// thread, after what was sent there before, and gives its result.
        async fn on_main<T: Send + 'static>(&self, work: impl FnOnce() -> T + Send + 'static) -> T {
            let (answer, result) = oneshot::channel();
            (self.hop)(Box::new(move || {
                let _ = answer.send(work());
            }));
            result.await.expect("the main thread runs what it is given")
        }
    }

    type EventHandler = Arc<dyn Fn(String) + Send + Sync>;
    type FinishedHandler = Arc<dyn Fn(MeetingStopReason, Option<PathBuf>) + Send + Sync>;
    type SegmentHandler = Arc<dyn Fn(MeetingSegment) + Send + Sync>;
    type InProgressHandler = Arc<dyn Fn(MeetingSide, String) + Send + Sync>;
    type LostHandler = Arc<dyn Fn(MeetingSide, bool) + Send + Sync>;

    #[derive(Clone)]
    struct RecorderHandlers {
        on_event: EventHandler,
        on_finished: FinishedHandler,
        on_segment: SegmentHandler,
        on_in_progress: InProgressHandler,
        on_transcription_lost: LostHandler,
    }

    /// Records a meeting: the microphone ("You") and the call's sound (system
    /// audio of every other app, speakers told apart by Soniox) go to two Soniox
    /// streams; segments are written live to `<stem>.transcript.original.txt` in
    /// the meeting folder, and at the end the transcript is ordered, translated
    /// to English when asked, and saved under the names of `MeetingFileNames`
    /// (the ntakker convention). Separate from push-to-talk: its own microphone
    /// capture and its own Soniox sessions.
    ///
    /// PORT-NOTE: a `@MainActor` class in Swift. The functions that are not
    /// `async` are for the main thread. The `async` ones are awaited in the tokio
    /// runtime (their sockets and tasks live there); every step that Swift takes
    /// on the main actor between two `await`s hops to the main thread, so all
    /// handlers are called there and in Swift's order.
    pub struct MeetingRecorder {
        /// Closed while the user dictates and the meeting must not hear it.
        pub microphone_gate: Arc<MeetingMicrophoneGate>,
        /// Closed while the user has paused the system audio.
        pub system_gate: Arc<MeetingMicrophoneGate>,
        pub mic_waveform: Arc<UntypeWaveformBuffer>,
        pub call_waveform: Arc<UntypeWaveformBuffer>,
        environment: MeetingEnvironment,
        handlers: Mutex<RecorderHandlers>,
        state: Mutex<RecorderState>,
        /// Each side's live transcription: the stream in use changes when a
        /// connection is lost and another is made.
        mic_slot: Arc<MeetingStreamSlot>,
        call_slot: Arc<MeetingStreamSlot>,
    }

    /// Touched on the main thread only (the getters aside); the lock is never
    /// held while a handler runs.
    struct RecorderState {
        is_recording: bool,
        start_date: Option<Timestamp>,
        folder: Option<PathBuf>,
        options: Option<MeetingRecordingOptions>,
        segments: Vec<MeetingSegment>,
        live_files: Option<MeetingLiveFiles>,
        attachment_store: Option<Arc<MeetingAttachmentStore>>,
        start_uptime: f64,
        silence: MeetingSilenceMonitor,
        silence_timer: Option<AbortHandle>,
        microphone: Option<Arc<dyn RuntimeAudioSource>>,
        system_audio: Option<Arc<dyn MeetingSystemAudio>>,
        /// Which stream of a side is the one in use (a lost one's late errors are not heard).
        stream_generation: HashMap<MeetingSide, i64>,
        /// The sides whose live transcription is being connected again.
        reconnecting: HashSet<MeetingSide>,
        /// How long to wait before each side's next try, and since when its stream is up.
        reconnect_waits: HashMap<MeetingSide, MeetingReconnectWait>,
        stream_up_since: HashMap<MeetingSide, f64>,
        audio_recorder: Option<Arc<MeetingAudioRecorder>>,
        /// Removes the call's sound from the microphone (echo cancellation on).
        echo_canceller: Option<Arc<MeetingEchoCanceller>>,
        names: MeetingFileNames,
        stopping: bool,
        /// The runtime `start` was awaited in: where the tasks that the main
        /// thread begins (Swift `Task { … }`) run.
        runtime: Option<Handle>,
    }

    /// What `start` made before the capture begins.
    struct Prepared {
        mic_stream: Arc<MeetingSonioxStream>,
        call_stream: Arc<MeetingSonioxStream>,
        system_audio: Arc<dyn MeetingSystemAudio>,
    }

    /// What a try to connect a side again has to do next.
    enum Reconnect {
        Over,
        Wait(i64),
        Connect(Arc<MeetingSonioxStream>),
    }

    impl MeetingRecorder {
        pub const SAMPLE_RATE: i64 = 16_000;

        pub fn new() -> Arc<Self> {
            Self::with_environment(MeetingEnvironment::default())
        }

        #[doc(hidden)]
        pub fn with_environment(environment: MeetingEnvironment) -> Arc<Self> {
            let mic_waveform = Arc::new(UntypeWaveformBuffer::default());
            let call_waveform = Arc::new(UntypeWaveformBuffer::default());
            mic_waveform.configure(Self::SAMPLE_RATE);
            call_waveform.configure(Self::SAMPLE_RATE);
            Arc::new(Self {
                microphone_gate: Arc::new(MeetingMicrophoneGate::new()),
                system_gate: Arc::new(MeetingMicrophoneGate::new()),
                mic_waveform,
                call_waveform,
                environment,
                handlers: Mutex::new(RecorderHandlers {
                    on_event: Arc::new(|_| {}),
                    on_finished: Arc::new(|_, _| {}),
                    on_segment: Arc::new(|_| {}),
                    on_in_progress: Arc::new(|_, _| {}),
                    on_transcription_lost: Arc::new(|_, _| {}),
                }),
                state: Mutex::new(RecorderState {
                    is_recording: false,
                    start_date: None,
                    folder: None,
                    options: None,
                    segments: Vec::new(),
                    live_files: None,
                    attachment_store: None,
                    start_uptime: 0.0,
                    silence: MeetingSilenceMonitor::new(0.0, 0.0),
                    silence_timer: None,
                    microphone: None,
                    system_audio: None,
                    stream_generation: HashMap::new(),
                    reconnecting: HashSet::new(),
                    reconnect_waits: HashMap::new(),
                    stream_up_since: HashMap::new(),
                    audio_recorder: None,
                    echo_canceller: None,
                    names: MeetingFileNames::new(MeetingFileNames::STEM_PREFIX),
                    stopping: false,
                    runtime: None,
                }),
                mic_slot: Arc::default(),
                call_slot: Arc::default(),
            })
        }

        pub fn is_recording(&self) -> bool {
            lock(&self.state).is_recording
        }

        pub fn start_date(&self) -> Option<Timestamp> {
            lock(&self.state).start_date
        }

        pub fn folder(&self) -> Option<PathBuf> {
            lock(&self.state).folder.clone()
        }

        /// Log lines (`diagnostic.info: …` / `diagnostic.warning: …`).
        pub fn set_on_event(&self, handler: impl Fn(String) + Send + Sync + 'static) {
            lock(&self.handlers).on_event = Arc::new(handler);
        }

        /// The recording ended (or failed to start); the folder holds the saved
        /// transcript, or is `None` when nothing was saved.
        pub fn set_on_finished(&self, handler: impl Fn(MeetingStopReason, Option<PathBuf>) + Send + Sync + 'static) {
            lock(&self.handlers).on_finished = Arc::new(handler);
        }

        /// A finished segment, the moment it is written (transcription window).
        pub fn set_on_segment(&self, handler: impl Fn(MeetingSegment) + Send + Sync + 'static) {
            lock(&self.handlers).on_segment = Arc::new(handler);
        }

        /// The words of the sentence being spoken on one side, as they change.
        pub fn set_on_in_progress(&self, handler: impl Fn(MeetingSide, String) + Send + Sync + 'static) {
            lock(&self.handlers).on_in_progress = Arc::new(handler);
        }

        /// Told when the live transcription of a side is lost (true) and when it is back (false).
        pub fn set_on_transcription_lost(&self, handler: impl Fn(MeetingSide, bool) + Send + Sync + 'static) {
            lock(&self.handlers).on_transcription_lost = Arc::new(handler);
        }

        fn handlers(&self) -> RecorderHandlers {
            lock(&self.handlers).clone()
        }

        fn event(&self, line: String) {
            (self.handlers().on_event)(line);
        }

        fn uptime(&self) -> f64 {
            (self.environment.uptime)()
        }

        fn slot(&self, side: MeetingSide) -> &Arc<MeetingStreamSlot> {
            match side {
                MeetingSide::You => &self.mic_slot,
                MeetingSide::Call => &self.call_slot,
            }
        }

        fn gate(&self, side: MeetingSide) -> &Arc<MeetingMicrophoneGate> {
            match side {
                MeetingSide::You => &self.microphone_gate,
                MeetingSide::Call => &self.system_gate,
            }
        }

        async fn on_main<T: Send + 'static>(
            self: &Arc<Self>,
            work: impl FnOnce(&Arc<Self>) -> T + Send + 'static,
        ) -> T {
            let this = self.clone();
            self.environment.on_main(move || work(&this)).await
        }

        /// Swift `dispatchMeeting { self?.… }`.
        fn dispatch(self: &Arc<Self>) -> impl Fn(Box<dyn FnOnce(&Arc<Self>) + Send>) + Send + Sync + Clone + 'static {
            let this = Arc::downgrade(self);
            let hop = self.environment.hop.clone();
            move |work| {
                let this = this.clone();
                hop(Box::new(move || {
                    if let Some(this) = this.upgrade() {
                        work(&this);
                    }
                }));
            }
        }

        /// Await it in the tokio runtime.
        pub async fn start(self: &Arc<Self>, options: MeetingRecordingOptions) -> anyhow::Result<()> {
            let runtime = Handle::current();
            let Some(prepared) = self.on_main(move |this| this.begin(options, runtime)).await? else {
                return Ok(());
            };
            let started = match prepared {
                Ok(prepared) => self.begin_capture(prepared).await,
                Err(error) => Err(error),
            };
            if let Err(error) = started {
                self.tear_down().await;
                self.on_main(|this| {
                    let mut state = lock(&this.state);
                    if let Some(mut live_files) = state.live_files.take() {
                        live_files.close();
                    }
                    state.attachment_store = None;
                    if let Some(folder) = state.folder.take() {
                        let _ = std::fs::remove_dir_all(folder);
                    }
                    state.start_date = None;
                })
                .await;
                return Err(error);
            }
            self.on_main(Self::recording_started).await;
            Ok(())
        }

        /// The first part of Swift's `start`, up to the first `await`. The outer
        /// error leaves nothing to undo; the inner one goes the way of Swift's
        /// `catch`. `None`: a recording is already going on.
        #[allow(clippy::type_complexity)]
        fn begin(
            self: &Arc<Self>,
            options: MeetingRecordingOptions,
            runtime: Handle,
        ) -> anyhow::Result<Option<anyhow::Result<Prepared>>> {
            {
                let state = lock(&self.state);
                if state.is_recording || state.stopping {
                    return Ok(None);
                }
            }
            if !(self.environment.screen_access)() {
                return Err(MeetingError::ScreenRecordingPermission.into());
            }
            let now = (self.environment.now)();
            let folder = Self::make_folder(&options.folder_root, now)?;
            let names = MeetingFileNames::from_start(now);
            let live_files = MeetingLiveFiles::new(&folder, &names, now, options.language)?;

            let start_uptime = self.uptime();
            {
                let mut state = lock(&self.state);
                state.runtime = Some(runtime);
                state.options = Some(options.clone());
                state.folder = Some(folder.clone());
                state.names = names.clone();
                state.live_files = Some(live_files);
                state.attachment_store = Some(Arc::new(MeetingAttachmentStore::new(folder.clone(), &names, now)));
                state.segments = Vec::new();
                state.start_date = Some(now);
                state.start_uptime = start_uptime;
                state.silence = MeetingSilenceMonitor::new((options.silence_minutes * 60) as f64, start_uptime);
            }
            // A pause never carries over to the next recording.
            self.microphone_gate.set_paused(false);
            self.system_gate.set_paused(false);
            self.mic_waveform.clear();
            self.call_waveform.clear();

            Ok(Some(self.prepare(&options, &folder, &names, start_uptime)))
        }

        fn prepare(
            self: &Arc<Self>,
            options: &MeetingRecordingOptions,
            folder: &Path,
            names: &MeetingFileNames,
            start_uptime: f64,
        ) -> anyhow::Result<Prepared> {
            // Audio starts first (the overlay's red trace moves at once);
            // chunks wait in each stream's queue until Soniox is connected.
            {
                let mut state = lock(&self.state);
                state.stream_generation.clear();
                state.reconnecting.clear();
                state.reconnect_waits.clear();
                state.stream_up_since =
                    HashMap::from([(MeetingSide::You, start_uptime), (MeetingSide::Call, start_uptime)]);
            }
            let mic_stream = self.make_stream(MeetingSide::You, options);
            let call_stream = self.make_stream(MeetingSide::Call, options);
            self.mic_slot.replace(Some(mic_stream.clone()));
            self.call_slot.replace(Some(call_stream.clone()));

            let mut audio_recorder = None;
            if options.audio.sources != MeetingAudioSources::None {
                let dispatch = self.dispatch();
                let recorder = MeetingAudioRecorder::new(
                    folder,
                    names,
                    options.audio,
                    Self::SAMPLE_RATE,
                    start_uptime,
                    Arc::new(move |message| {
                        dispatch(Box::new(move |this| {
                            this.event(format!("diagnostic.warning: [untype] meeting audio stopped being saved (the transcript continues): {message}"));
                        }));
                    }),
                )
                .map_err(|error| {
                    MeetingError::Capture(format!(
                        "the audio file could not be created: {}",
                        swift_compat::localized_description(&error)
                    ))
                })?;
                audio_recorder = Some(Arc::new(recorder));
            }
            lock(&self.state).audio_recorder = audio_recorder.clone();

            // Echo cancellation: the microphone goes through the canceller,
            // with the system audio as the reference, before its stream and
            // its file. Without a canceller the microphone goes on as it is.
            let mut echo_canceller = None;
            if options.echo_cancellation {
                let mic_slot = self.mic_slot.clone();
                let saved_audio = audio_recorder.clone();
                echo_canceller = MeetingEchoCanceller::make(
                    Self::SAMPLE_RATE,
                    Arc::new(move |pcm, captured_at| {
                        mic_slot.push(pcm.clone());
                        if let Some(saved_audio) = &saved_audio {
                            saved_audio.push(pcm, MeetingSide::You, captured_at);
                        }
                    }),
                )
                .map(Arc::new);
                if echo_canceller.is_none() {
                    self.event("diagnostic.warning: [untype] meeting echo cancellation could not be started; the microphone is recorded as it is".to_string());
                }
            }
            lock(&self.state).echo_canceller = echo_canceller.clone();

            let on_pcm: MeetingPCMHandler = {
                let echo = echo_canceller;
                let call_waveform = self.call_waveform.clone();
                let system_gate = self.system_gate.clone();
                let call_slot = self.call_slot.clone();
                let uptime = self.environment.uptime.clone();
                Arc::new(move |captured, captured_at| {
                    // The loudspeakers go on playing while the system audio is
                    // paused: the canceller keeps the sound as it is.
                    if let Some(echo) = &echo {
                        echo.push_reference(captured.clone(), captured_at);
                    }
                    // Silence of the same length while paused: the times of the
                    // transcript and of the audio file stay aligned.
                    let pcm = system_gate.filter(captured);
                    call_waveform.append(&pcm, uptime());
                    call_slot.push(pcm.clone());
                    if let Some(saved_audio) = &audio_recorder {
                        saved_audio.push(pcm, MeetingSide::Call, captured_at);
                    }
                })
            };
            let dispatch = self.dispatch();
            let on_error: MeetingErrorHandler = Arc::new(move |error| {
                dispatch(Box::new(move |this| {
                    this.fail(format!("system audio: {}", swift_compat::localized_description(&error)));
                }));
            });
            let system_audio = (self.environment.system_audio)(on_pcm, on_error);
            lock(&self.state).system_audio = Some(system_audio.clone());
            Ok(Prepared { mic_stream, call_stream, system_audio })
        }

        async fn begin_capture(self: &Arc<Self>, prepared: Prepared) -> anyhow::Result<()> {
            prepared.system_audio.start().await?;

            // Never Apple voice processing: it silences the microphone for
            // the call application (2026-11-19, Teams; plan-072).
            let (microphone, audio, echo) = self
                .on_main(|this| {
                    let microphone = (this.environment.microphone)();
                    let mut state = lock(&this.state);
                    state.microphone = Some(microphone.clone());
                    (microphone, state.audio_recorder.clone(), state.echo_canceller.clone())
                })
                .await;
            let dispatch = self.dispatch();
            Self::start_microphone(
                microphone.as_ref(),
                MicrophonePath {
                    waveform: self.mic_waveform.clone(),
                    stream: self.mic_slot.clone(),
                    audio,
                    echo,
                    gate: self.microphone_gate.clone(),
                    sample_rate: Self::SAMPLE_RATE,
                    uptime: self.environment.uptime.clone(),
                },
                Arc::new(move |error| {
                    dispatch(Box::new(move |this| {
                        this.fail(format!("microphone: {}", swift_compat::localized_description(&error)));
                    }));
                }),
            )
            .await?;
            Self::connect(&prepared.mic_stream, &prepared.call_stream).await?;
            Ok(())
        }

        fn recording_started(self: &Arc<Self>) {
            let line = {
                let mut state = lock(&self.state);
                state.is_recording = true;
                // Swift's `Timer(timeInterval: 5, repeats: true)`.
                let dispatch = self.dispatch();
                let sleep = self.environment.sleep.clone();
                state.silence_timer = state.runtime.as_ref().map(|runtime| {
                    runtime
                        .spawn(async move {
                            loop {
                                sleep(5.0).await;
                                dispatch(Box::new(|this| this.check_silence()));
                            }
                        })
                        .abort_handle()
                });
                let (Some(folder), Some(options)) = (&state.folder, &state.options) else {
                    return;
                };
                format!(
                    "diagnostic.info: [untype] meeting recording started ({}; auto-stop after {} min of silence; audio: {}; echo cancellation: {}; only my voice at the microphone: {})",
                    last_path_component(folder),
                    options.silence_minutes,
                    options.audio.summary(),
                    if options.echo_cancellation { "on" } else { "off" },
                    if options.voice_sample.is_none() { "off" } else { "on" }
                )
            };
            self.event(line);
        }

        /// Stops the recording and saves the transcript. Swift's default reason
        /// is `MeetingStopReason::User`. Await it in the tokio runtime.
        pub async fn stop(self: &Arc<Self>, reason: MeetingStopReason) {
            let description = Self::describe(&reason);
            let stopping = self
                .on_main(move |this| {
                    {
                        let mut state = lock(&this.state);
                        if !state.is_recording || state.stopping {
                            return false;
                        }
                        state.stopping = true;
                        state.is_recording = false;
                        state.attachment_store = None;
                        if let Some(timer) = state.silence_timer.take() {
                            timer.abort();
                        }
                    }
                    this.event(format!("diagnostic.info: [untype] meeting recording stopping ({description})"));
                    true
                })
                .await;
            if !stopping {
                return;
            }
            self.tear_down().await;
            let (folder, options) = self
                .on_main(|this| {
                    let mut state = lock(&this.state);
                    if let Some(mut live_files) = state.live_files.take() {
                        live_files.close();
                    }
                    (state.folder.clone(), state.options.clone())
                })
                .await;
            if let (Some(folder), Some(options)) = (&folder, options) {
                self.save(folder.clone(), options).await;
            }
            self.on_main(move |this| {
                {
                    let mut state = lock(&this.state);
                    state.stopping = false;
                    state.start_date = None;
                }
                (this.handlers().on_finished)(reason, folder);
            })
            .await;
        }

        /// Attaches what the clipboard held to this moment of the recording
        /// (plan-077): saved in the meeting folder, listed in
        /// `<stem>.attachments.json`. `None` when no meeting is being recorded.
        pub async fn attach(&self, content: MeetingClipboardContent) -> Option<MeetingAttachmentResult> {
            let (store, offset_ms) = {
                let state = lock(&self.state);
                if !state.is_recording {
                    return None;
                }
                (state.attachment_store.clone()?, milliseconds(self.uptime() - state.start_uptime))
            };
            let now = (self.environment.now)();
            tokio::task::spawn_blocking(move || store.add_at(&content, offset_ms, now)).await.ok()
        }

        /// Puts what was said so far into the transcript (plan-078): on each
        /// side, the line being spoken ends at its last full stop and is
        /// written at once; the words after it stay in progress. Returns how
        /// many lines were written. Main thread.
        pub fn cut_at_last_sentence_end(&self) -> i64 {
            if !self.is_recording() {
                return 0;
            }
            let cut: Vec<MeetingSegment> = [&self.mic_slot, &self.call_slot]
                .into_iter()
                .filter_map(|slot| slot.current()?.cut_at_last_sentence_end())
                .collect();
            let count = cut.len() as i64;
            cut.into_iter().for_each(|segment| self.add(segment));
            count
        }

        /// Takes a line out of the transcript of the meeting being recorded
        /// (plan-078): it leaves the files written so far and the files saved
        /// at the end. The audio is not changed. False when the line is not
        /// (or no longer) in the recording. Main thread.
        pub fn remove(&self, segment: &MeetingSegment) -> bool {
            let mut guard = lock(&self.state);
            let state = &mut *guard;
            if !state.is_recording {
                return false;
            }
            let Some(position) = state.segments.iter().position(|kept| kept == segment) else {
                return false;
            };
            state.segments.remove(position);
            if let Some(live_files) = &mut state.live_files {
                live_files.rewrite(&state.segments);
            }
            true
        }

        /// Takes an attachment out of the meeting being recorded: its file in
        /// the meeting folder and its entry in the index.
        pub async fn remove_attachment(&self, id: i64) -> anyhow::Result<bool> {
            let store = {
                let state = lock(&self.state);
                match &state.attachment_store {
                    Some(store) if state.is_recording => store.clone(),
                    _ => return Ok(false),
                }
            };
            tokio::task::spawn_blocking(move || store.remove(id)).await?
        }

        // MARK: - Internals

        /// Both are connected at once; the first one's error counts first.
        async fn connect(first: &Arc<MeetingSonioxStream>, second: &Arc<MeetingSonioxStream>) -> Result<(), MeetingError> {
            let (first, second) = tokio::join!(first.start(), second.start());
            first?;
            second
        }

        /// Mutes or unmutes the meeting's microphone (a dictation turn starts
        /// or ends). The system audio is not affected. Main thread.
        pub fn set_microphone_muted(&self, muted: bool) {
            if self.microphone_gate.is_muted() == muted {
                return;
            }
            self.microphone_gate.set_muted(muted);
            if self.is_recording() {
                self.event(format!(
                    "diagnostic.info: [untype] meeting microphone {}",
                    if muted { "muted for a dictation turn" } else { "unmuted" }
                ));
            }
        }

        /// Whether the user has paused `side` of the recording.
        pub fn is_paused(&self, side: MeetingSide) -> bool {
            self.gate(side).is_paused()
        }

        /// Pauses or resumes one side of the recording (plan-074). Paused, that
        /// side gets silence: nothing of it is transcribed or saved, the other
        /// side goes on, and the times stay aligned. Only while recording.
        /// Returns whether the side is paused now. Main thread.
        pub fn set_paused(&self, paused: bool, side: MeetingSide) -> bool {
            let gate = self.gate(side);
            if !self.is_recording() {
                return gate.is_paused();
            }
            if gate.is_paused() == paused {
                return paused;
            }
            gate.set_paused(paused);
            if !paused {
                // The stop after silence counts from the resume.
                lock(&self.state).silence.speech_heard(self.uptime());
            }
            let seconds = (self.uptime() - lock(&self.state).start_uptime) as i64;
            self.event(format!(
                "diagnostic.info: [untype] meeting {} {} by the user (at {seconds} s)",
                if side == MeetingSide::You { "microphone" } else { "system audio" },
                if paused { "paused" } else { "resumed" }
            ));
            paused
        }

        async fn start_microphone(
            microphone: &dyn RuntimeAudioSource,
            path: MicrophonePath,
            on_error: MeetingErrorHandler,
        ) -> anyhow::Result<()> {
            let path = Arc::new(path);
            let untimed = path.clone();
            let mut handlers = AudioSourceEventHandlers::new(
                Arc::new(move |captured| {
                    // Only without a capture time: it ended when it arrived.
                    let captured_at =
                        (untimed.uptime)() - MeetingAudioRecorder::seconds(&captured, untimed.sample_rate);
                    untimed.deliver(captured, captured_at);
                    Box::pin(async {})
                }),
                Arc::new(move |error| {
                    on_error(error);
                    Box::pin(async {})
                }),
                Arc::new(|| Box::pin(async {})),
            );
            handlers.timed_audio = Some(Arc::new(move |captured, captured_at| {
                path.deliver(captured, captured_at);
                Box::pin(async {})
            }));
            microphone.start(handlers).await
        }

        /// The log line of the echo cancellation at the end of a recording.
        /// Swift `describe(_: MeetingEchoStatistics)`.
        #[doc(hidden)]
        pub fn describe_echo(statistics: &MeetingEchoStatistics) -> String {
            let mut parts = vec![format!("meeting echo cancellation: {:.0} s of microphone", statistics.frames as f64 / 100.0)];
            if let Some(reduction) = statistics.reduction() {
                parts.push(format!(
                    "{reduction:.0} dB quieter while the call had sound ({:.0} s)",
                    statistics.frames_with_call as f64 / 100.0
                ));
            } else {
                parts.push("the call had no sound (nothing to remove)".to_string());
            }
            parts.push(format!(
                "held {:.0} ms on average, {:.0} ms at most",
                statistics.average_hold() * 1000.0,
                statistics.longest_hold * 1000.0
            ));
            if statistics.frames_without_reference > 0 {
                parts.push(format!("{:.1} s without the call's audio", statistics.frames_without_reference as f64 / 100.0));
            }
            if statistics.filled_samples > 0 {
                parts.push(format!(
                    "{:.1} s of silence put in",
                    statistics.filled_samples as f64 / Self::SAMPLE_RATE as f64
                ));
            }
            if statistics.late_chunks > 0 {
                parts.push(format!("{} microphone chunks too late", statistics.late_chunks));
            }
            parts.join("; ")
        }

        fn make_stream(self: &Arc<Self>, side: MeetingSide, options: &MeetingRecordingOptions) -> Arc<MeetingSonioxStream> {
            let (generation, start_uptime) = {
                let mut state = lock(&self.state);
                let generation = state.stream_generation.entry(side).or_insert(0);
                *generation += 1;
                (*generation, state.start_uptime)
            };
            let is_you = side == MeetingSide::You;
            let (on_segment, on_speech, on_error, on_in_progress) =
                (self.dispatch(), self.dispatch(), self.dispatch(), self.dispatch());
            MeetingSonioxStream::with_environment(
                MeetingSonioxStreamSetup {
                    diarize: side == MeetingSide::Call || options.voice_sample.is_some() || options.room_speakers,
                    voice_sample: if is_you { options.voice_sample.clone() } else { None },
                    room_speakers: is_you && options.room_speakers,
                    offset_ms: milliseconds(self.uptime() - start_uptime),
                    on_in_progress: Some(Arc::new(move |text| {
                        on_in_progress(Box::new(move |this| (this.handlers().on_in_progress)(side, text)));
                    })),
                    ..MeetingSonioxStreamSetup::new(
                        side,
                        Arc::new(move |segment| on_segment(Box::new(move |this| this.add(segment)))),
                        Arc::new(move || {
                            on_speech(Box::new(|this| {
                                let now = this.uptime();
                                lock(&this.state).silence.speech_heard(now);
                            }));
                        }),
                        Arc::new(move |message| {
                            on_error(Box::new(move |this| this.transcription_lost(side, generation, &message)));
                        }),
                    )
                },
                options,
                &self.environment,
            )
        }

        fn add(&self, segment: MeetingSegment) {
            {
                let mut guard = lock(&self.state);
                let state = &mut *guard;
                state.segments.push(segment.clone());
                if let Some(live_files) = &mut state.live_files {
                    live_files.append(&segment);
                }
            }
            (self.handlers().on_segment)(segment);
        }

        fn check_silence(self: &Arc<Self>) {
            // While the user has a side paused, silence is not the end of the
            // meeting.
            // Nor while a side's live transcription is not connected: nothing can be heard.
            let now = self.uptime();
            let state = lock(&self.state);
            let Some(options) = &state.options else {
                return;
            };
            if !state.is_recording
                || self.microphone_gate.is_paused()
                || self.system_gate.is_paused()
                || !state.reconnecting.is_empty()
                || !state.silence.should_stop(now)
            {
                return;
            }
            let reason = MeetingStopReason::Silence { minutes: options.silence_minutes };
            self.stop_soon(&state, reason);
        }

        /// Swift `Task { await stop(reason: …) }`.
        fn stop_soon(self: &Arc<Self>, state: &RecorderState, reason: MeetingStopReason) {
            let this = self.clone();
            if let Some(runtime) = &state.runtime {
                runtime.spawn(async move { this.stop(reason).await });
            }
        }

        /// A side's live transcription lost its connection (the network, or the
        /// service closed, ended or refused the stream). The recording goes on:
        /// the audio is still saved, and the transcription is connected again,
        /// as often as it takes, while the meeting is recorded. What was said in
        /// between is in the audio only; the transcript gets one line that says so.
        fn transcription_lost(self: &Arc<Self>, side: MeetingSide, generation: i64, message: &str) {
            {
                let mut state = lock(&self.state);
                if !state.is_recording
                    || state.options.is_none()
                    || state.stream_generation.get(&side) != Some(&generation)
                    || state.reconnecting.contains(&side)
                {
                    return;
                }
                state.reconnecting.insert(side);
            }
            // What the lost stream had heard of the line being spoken is kept.
            if let Some(pending) = self.slot(side).replace(None).and_then(|stream| stream.abandon()) {
                self.add(pending);
            }
            let lost_at = self.uptime();
            let (up_for, start_uptime, runtime) = {
                let state = lock(&self.state);
                (state.stream_up_since.get(&side).map(|since| lost_at - since), state.start_uptime, state.runtime.clone())
            };
            self.event(format!(
                "diagnostic.warning: [untype] meeting live transcription ({}) lost its connection at {} s ({message}); the recording goes on and the audio is still saved; connecting again",
                side.as_str(),
                (lost_at - start_uptime) as i64
            ));
            let handlers = self.handlers();
            (handlers.on_transcription_lost)(side, true);
            (handlers.on_in_progress)(side, String::new());
            if let Some(runtime) = runtime {
                runtime.spawn(Self::connect_again(Arc::downgrade(self), side, lost_at, up_for));
            }
        }

        async fn connect_again(this: Weak<Self>, side: MeetingSide, lost_at: f64, mut up_for: Option<f64>) {
            let mut tries: i64 = 0;
            loop {
                let Some(this) = this.upgrade() else {
                    return;
                };
                let was_up_for = up_for.take();
                let mut next = this
                    .on_main(move |this| {
                        if !this.is_connecting_again(side) {
                            return Reconnect::Over;
                        }
                        let seconds =
                            lock(&this.state).reconnect_waits.entry(side).or_default().next(was_up_for);
                        if seconds > 0 { Reconnect::Wait(seconds) } else { this.next_stream(side) }
                    })
                    .await;
                if let Reconnect::Wait(seconds) = next {
                    (this.environment.sleep)(seconds as f64).await;
                    next = this.on_main(move |this| this.next_stream(side)).await;
                }
                let Reconnect::Connect(stream) = next else {
                    return;
                };
                tries += 1;
                let mut problem = None;
                match stream.start().await {
                    Ok(()) => {
                        // The service refuses a stream (the key, the balance, a limit) just
                        // after it took the connection: connected is a stream that stays.
                        (this.environment.sleep)(MeetingReconnectWait::SETTLE_SECONDS).await;
                        if stream.is_lost() {
                            problem = Some("the service gave the stream up at once".to_string());
                        }
                    }
                    Err(error) => problem = Some(error.to_string()),
                }
                let again = this.on_main(move |this| this.connected_again(side, &stream, problem, tries, lost_at)).await;
                if !again {
                    return;
                }
            }
        }

        fn is_connecting_again(&self, side: MeetingSide) -> bool {
            let state = lock(&self.state);
            state.is_recording && state.reconnecting.contains(&side)
        }

        /// The new stream counts its times from now, and takes the audio from now.
        fn next_stream(self: &Arc<Self>, side: MeetingSide) -> Reconnect {
            if !self.is_connecting_again(side) {
                return Reconnect::Over;
            }
            let Some(options) = lock(&self.state).options.clone() else {
                return Reconnect::Over;
            };
            let stream = self.make_stream(side, &options);
            self.slot(side).replace(Some(stream.clone()));
            Reconnect::Connect(stream)
        }

        /// The end of one try to connect a side again: true when another is needed.
        fn connected_again(
            &self,
            side: MeetingSide,
            stream: &Arc<MeetingSonioxStream>,
            problem: Option<String>,
            tries: i64,
            lost_at: f64,
        ) -> bool {
            if !self.is_connecting_again(side) {
                // The meeting ended meanwhile: the stream is finished with the others.
                return false;
            }
            let slot = self.slot(side);
            if let Some(problem) = problem {
                if slot.current().is_some_and(|current| Arc::ptr_eq(&current, stream))
                    && let Some(refused) = slot.replace(None)
                {
                    let _ = refused.abandon();
                }
                if tries == 1 || tries % 10 == 0 {
                    self.event(format!(
                        "diagnostic.warning: [untype] meeting live transcription ({}) could not be connected again (try {tries}): {problem}",
                        side.as_str()
                    ));
                }
                return true;
            }
            let now = self.uptime();
            let start_uptime = {
                let mut state = lock(&self.state);
                state.reconnecting.remove(&side);
                state.stream_up_since.insert(side, now);
                // The stop after silence counts from here: nothing was heard meanwhile.
                state.silence.speech_heard(now);
                state.start_uptime
            };
            let gap = (now - lost_at).round() as i64;
            self.add(MeetingSegment::new(
                milliseconds(lost_at - start_uptime),
                milliseconds(now - start_uptime),
                side,
                None,
                None,
                format!(
                    "[The live transcription lost its connection here for {gap} s. What was said meanwhile is in the audio only{}.]",
                    if side == MeetingSide::Call { "; the speakers' numbers may differ from here on" } else { "" }
                ),
            ));
            self.event(format!(
                "diagnostic.info: [untype] meeting live transcription ({}) is connected again after {gap} s ({tries} {})",
                side.as_str(),
                if tries == 1 { "try" } else { "tries" }
            ));
            (self.handlers().on_transcription_lost)(side, false);
            false
        }

        fn fail(self: &Arc<Self>, message: String) {
            if !self.is_recording() {
                return;
            }
            self.event(format!("diagnostic.warning: [untype] meeting recording: {message}"));
            self.stop_soon(&lock(&self.state), MeetingStopReason::Failure(message));
        }

        async fn tear_down(self: &Arc<Self>) {
            let microphone = self.on_main(|this| lock(&this.state).microphone.clone()).await;
            if let Some(microphone) = microphone {
                let _ = microphone.stop().await;
            }
            let system_audio = self
                .on_main(|this| {
                    let mut state = lock(&this.state);
                    state.microphone = None;
                    state.system_audio.clone()
                })
                .await;
            if let Some(system_audio) = system_audio {
                system_audio.stop().await;
            }
            let streams = self.on_main(Self::end_audio).await;
            for stream in streams {
                let rest = stream.finish().await;
                self.on_main(move |this| {
                    rest.into_iter().for_each(|segment| this.add(segment));
                    if let Some(summary) = stream.voice_summary() {
                        this.event(format!("diagnostic.info: [untype] {summary}"));
                    }
                })
                .await;
            }
        }

        /// The part of Swift's `tearDown` between the capture and the streams,
        /// which it gives.
        fn end_audio(self: &Arc<Self>) -> Vec<Arc<MeetingSonioxStream>> {
            let echo_canceller = {
                let mut state = lock(&self.state);
                state.system_audio = None;
                state.echo_canceller.take()
            };
            // The canceller gives back what it still holds before the stream
            // and the files end.
            if let Some(echo_canceller) = echo_canceller {
                let statistics = echo_canceller.finish();
                if statistics.frames > 0 {
                    self.event(format!("diagnostic.info: [untype] {}", Self::describe_echo(&statistics)));
                }
            }
            let audio_recorder = lock(&self.state).audio_recorder.take();
            if let Some(audio_recorder) = audio_recorder {
                for url in audio_recorder.finish() {
                    let bytes = std::fs::symlink_metadata(&url).map_or(0, |metadata| metadata.len());
                    self.event(format!(
                        "diagnostic.info: [untype] meeting audio saved: {} ({} KB)",
                        last_path_component(&url),
                        bytes / 1024
                    ));
                }
            }
            let streams = [&self.mic_slot, &self.call_slot].into_iter().filter_map(|slot| slot.replace(None)).collect();
            lock(&self.state).reconnecting.clear();
            streams
        }

        async fn save(self: &Arc<Self>, folder: PathBuf, options: MeetingRecordingOptions) {
            let mut ordered =
                self.on_main(|this| MeetingTranscriptFormat::ordered(&lock(&this.state).segments)).await;
            if options.language == MeetingTranscriptLanguage::English {
                ordered = self.translate_to_english(ordered, &options.llm).await;
            }
            self.on_main(move |this| {
                let lines = |line: fn(&MeetingSegment) -> String| ordered.iter().map(line).collect::<Vec<_>>().join("\n");
                let original = lines(MeetingTranscriptFormat::original_line);
                let main = if options.language == MeetingTranscriptLanguage::English {
                    lines(MeetingTranscriptFormat::english_line)
                } else {
                    original.clone()
                };
                let jsonl = ordered
                    .iter()
                    .filter_map(|segment| swift_json::encode(segment, Options::SORTED_KEYS_WITHOUT_ESCAPING_SLASHES).ok())
                    .collect::<Vec<_>>()
                    .join("\n");
                let (start_date, names) = {
                    let state = lock(&this.state);
                    (state.start_date, state.names.clone())
                };
                let start = start_date.unwrap_or_else(|| (this.environment.now)());
                let write = |name: String, text: String| {
                    swift_compat::write_string_atomically(&swift_compat::appending_path_component(&folder, &name), &text)
                };
                let saved = (|| -> Result<(), CocoaError> {
                    write(names.original_transcript(), original + "\n")?;
                    write(names.main_transcript(), main + "\n")?;
                    write(names.segments(), jsonl + "\n")?;
                    // Per side, in the format ntakker-studio reads.
                    write(names.microphone_transcript(), MeetingSidecarLine::file(&ordered, MeetingSide::You, start))?;
                    write(names.system_transcript(), MeetingSidecarLine::file(&ordered, MeetingSide::Call, start))
                })();
                this.event(match saved {
                    Ok(()) => format!(
                        "diagnostic.info: [untype] meeting transcript saved ({} lines) in {}",
                        ordered.len(),
                        swift_compat::path_string(&folder)
                    ),
                    Err(error) => {
                        format!("diagnostic.warning: [untype] meeting transcript could not be saved: {error}")
                    }
                });
            })
            .await;
        }

        async fn event_on_main(self: &Arc<Self>, line: String) {
            self.on_main(move |this| this.event(line)).await;
        }

        /// Fills `english` for every segment not already in English, chunk by
        /// chunk; a chunk the model fails on keeps the text as spoken.
        async fn translate_to_english(
            self: &Arc<Self>,
            segments: Vec<MeetingSegment>,
            llm: &LLMConfig,
        ) -> Vec<MeetingSegment> {
            let mut result = segments;
            let indices: Vec<usize> =
                (0..result.len()).filter(|index| result[*index].language.as_deref() != Some("en")).collect();
            if indices.is_empty() {
                return result;
            }
            let translator = match (self.environment.translator)(llm, MeetingTranslationChunks::SYSTEM_PROMPT) {
                Ok(Some(translator)) => translator,
                Ok(None) => {
                    self.event_on_main("diagnostic.warning: [untype] meeting transcript kept as spoken: no LLM is configured for translation".to_string()).await;
                    return result;
                }
                Err(error) => {
                    self.event_on_main(format!("diagnostic.warning: [untype] meeting transcript kept as spoken: {error}"))
                        .await;
                    return result;
                }
            };
            let texts: Vec<String> = indices.iter().map(|index| result[*index].text.clone()).collect();
            let mut position = 0;
            for chunk in MeetingTranslationChunks::chunks_with(&texts, 1_500, 25) {
                let chunk_indices = &indices[position..position + chunk.len()];
                position += chunk.len();
                match translator.refine(&MeetingTranslationChunks::request(&chunk)).await {
                    Ok(answer) => {
                        if let Some(english) = MeetingTranslationChunks::parse(&answer, chunk.len()) {
                            for (index, text) in chunk_indices.iter().zip(english) {
                                result[*index].english = Some(text);
                            }
                        } else {
                            self.event_on_main(format!("diagnostic.warning: [untype] meeting translation: the model's answer did not match {} lines; those lines are kept as spoken", chunk.len())).await;
                        }
                    }
                    Err(error) => {
                        self.event_on_main(format!(
                            "diagnostic.warning: [untype] meeting translation failed for {} lines (kept as spoken): {}",
                            chunk.len(),
                            swift_compat::localized_description(&error)
                        ))
                        .await;
                    }
                }
            }
            translator.dispose();
            result
        }

        fn make_folder(root: &Path, date: Timestamp) -> Result<PathBuf, CocoaError> {
            let base = MeetingTranscriptFormat::folder_name(date);
            let mut folder = swift_compat::appending_path_component(root, &base);
            let mut counter = 2;
            while swift_compat::file_exists(&folder) {
                folder = swift_compat::appending_path_component(root, &format!("{base} ({counter})"));
                counter += 1;
            }
            swift_compat::create_directory(&folder, true, None)?;
            Ok(folder)
        }

        pub fn describe(reason: &MeetingStopReason) -> String {
            match reason {
                MeetingStopReason::User => "stopped by the user".to_string(),
                MeetingStopReason::Silence { minutes } => format!("{minutes} min of silence"),
                MeetingStopReason::Failure(message) => format!("error: {message}"),
            }
        }
    }

    /// Swift `Int(seconds * 1000)`.
    fn milliseconds(seconds: f64) -> i64 {
        (seconds * 1000.0) as i64
    }

    /// `url.lastPathComponent`.
    fn last_path_component(path: &Path) -> String {
        path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
    }

    /// Where the microphone's audio goes (what Swift's `deliver` captures).
    struct MicrophonePath {
        waveform: Arc<UntypeWaveformBuffer>,
        stream: Arc<MeetingStreamSlot>,
        audio: Option<Arc<MeetingAudioRecorder>>,
        echo: Option<Arc<MeetingEchoCanceller>>,
        gate: Arc<MeetingMicrophoneGate>,
        sample_rate: i64,
        uptime: Arc<dyn Fn() -> f64 + Send + Sync>,
    }

    impl MicrophonePath {
        fn deliver(&self, captured: Bytes, captured_at: f64) {
            // Silence of the same length while muted: the times of the
            // transcript and of the audio file stay aligned.
            let pcm = self.gate.filter(captured);
            // The trace shows the microphone as it is, at once.
            self.waveform.append(&pcm, (self.uptime)());
            if let Some(echo) = &self.echo {
                // Its stream and file get it from the canceller.
                echo.push_microphone(pcm, captured_at);
            } else {
                self.stream.push(pcm.clone());
                if let Some(audio) = &self.audio {
                    audio.push(pcm, MeetingSide::You, captured_at);
                }
            }
        }
    }

    /// The text files of a meeting while it is being recorded: every segment is
    /// appended to each of them the moment Soniox finishes it, so the transcript
    /// is on disk during the meeting and survives a crash. Lines are in the
    /// order the segments arrive (the two sides can be a little out of step);
    /// at the end the files are rewritten in time order, the main transcript
    /// translated when asked.
    #[doc(hidden)]
    pub struct MeetingLiveFiles {
        start: Timestamp,
        language: MeetingTranscriptLanguage,
        /// `None` once closed.
        files: Option<LiveFileHandles>,
    }

    struct LiveFileHandles {
        original: File,
        main: File,
        microphone: File,
        system: File,
        segments: File,
    }

    impl LiveFileHandles {
        fn all(&mut self) -> [&mut File; 5] {
            [&mut self.original, &mut self.main, &mut self.microphone, &mut self.system, &mut self.segments]
        }
    }

    impl MeetingLiveFiles {
        pub fn new(
            folder: &Path,
            names: &MeetingFileNames,
            start: Timestamp,
            language: MeetingTranscriptLanguage,
        ) -> Result<Self, CocoaError> {
            let open = |name: String| {
                let url = swift_compat::appending_path_component(folder, &name);
                swift_compat::create_file(&url, &[], None);
                swift_compat::open_for_writing(&url)
            };
            Ok(Self {
                start,
                language,
                files: Some(LiveFileHandles {
                    original: open(names.original_transcript())?,
                    main: open(names.main_transcript())?,
                    microphone: open(names.microphone_transcript())?,
                    system: open(names.system_transcript())?,
                    segments: open(names.segments())?,
                }),
            })
        }

        pub fn append(&mut self, segment: &MeetingSegment) {
            let Some(files) = &mut self.files else {
                return;
            };
            Self::write(MeetingTranscriptFormat::original_line(segment), &mut files.original);
            // Not translated yet: as spoken until the meeting ends.
            let main = match self.language {
                MeetingTranscriptLanguage::English => MeetingTranscriptFormat::english_line(segment),
                MeetingTranscriptLanguage::Original => MeetingTranscriptFormat::original_line(segment),
            };
            Self::write(main, &mut files.main);
            let options = Options::SORTED_KEYS_WITHOUT_ESCAPING_SLASHES;
            if let Ok(line) = swift_json::encode(&MeetingSidecarLine::new(segment, self.start), options) {
                let file = if segment.side == MeetingSide::You { &mut files.microphone } else { &mut files.system };
                Self::write(line, file);
            }
            if let Ok(line) = swift_json::encode(segment, options) {
                Self::write(line, &mut files.segments);
            }
        }

        /// Writes the files again from `all` (a segment was removed).
        pub fn rewrite(&mut self, all: &[MeetingSegment]) {
            if let Some(files) = &mut self.files {
                for file in files.all() {
                    let _ = file.set_len(0);
                    let _ = file.seek(SeekFrom::Start(0));
                }
            }
            for segment in all {
                self.append(segment);
            }
        }

        pub fn close(&mut self) {
            self.files = None;
        }

        fn write(line: String, file: &mut File) {
            let _ = file.write_all((line + "\n").as_bytes());
        }
    }

    /// How long to wait before the next try to connect a side's live
    /// transcription again. The first try after a stream that held is at once;
    /// each try after a failure, or after a stream that did not hold, waits
    /// twice as long as the one before, up to `LIMIT`. So a service that keeps
    /// refusing is asked every half minute, not every second.
    #[doc(hidden)]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct MeetingReconnectWait {
        seconds: i64,
    }

    impl MeetingReconnectWait {
        /// The longest wait, in seconds.
        pub const LIMIT: i64 = 30;
        /// A stream that was up this long held: the waits start again.
        pub const HELD_SECONDS: f64 = 60.0;
        /// How long a new stream must stay before it counts as connected.
        pub const SETTLE_SECONDS: f64 = 3.0;

        /// `stream_was_up_for`: how long the stream just lost had been up;
        /// `None` when the last try did not connect at all.
        pub fn next(&mut self, stream_was_up_for: Option<f64>) -> i64 {
            if stream_was_up_for.is_some_and(|up| up >= Self::HELD_SECONDS) {
                self.seconds = 0;
            }
            let wait = self.seconds;
            self.seconds = (self.seconds * 2).max(1).min(Self::LIMIT);
            wait
        }
    }

    /// One side's live transcription through a meeting: the Soniox stream in
    /// use, which is replaced when its connection is lost. Without a stream
    /// (between two connections) the audio pushed is not transcribed.
    #[doc(hidden)]
    #[derive(Default)]
    pub struct MeetingStreamSlot {
        stream: Mutex<Option<Arc<MeetingSonioxStream>>>,
    }

    impl MeetingStreamSlot {
        pub fn current(&self) -> Option<Arc<MeetingSonioxStream>> {
            lock(&self.stream).clone()
        }

        /// Puts `new` in use; gives the stream that was.
        pub fn replace(&self, new: Option<Arc<MeetingSonioxStream>>) -> Option<Arc<MeetingSonioxStream>> {
            std::mem::replace(&mut *lock(&self.stream), new)
        }

        pub fn push(&self, pcm: Bytes) {
            if let Some(stream) = self.current() {
                stream.push(pcm);
            }
        }
    }

    type TextHandler = Arc<dyn Fn(String) + Send + Sync>;

    /// The parameters of Swift's `MeetingSonioxStream.init` besides the options
    /// and the socket: `new` leaves the defaulted ones out.
    #[doc(hidden)]
    pub struct MeetingSonioxStreamSetup {
        pub side: MeetingSide,
        pub diarize: bool,
        /// Only my voice: the sample sent ahead of the audio (`None`: everything
        /// is transcribed).
        pub voice_sample: Option<VoiceSample>,
        pub room_speakers: bool,
        pub offset_ms: i64,
        pub on_segment: SegmentHandler,
        pub on_speech: Arc<dyn Fn() + Send + Sync>,
        pub on_error: TextHandler,
        /// The words heard so far, final or not, after every result frame
        /// (`None`: nobody shows them).
        pub on_live_text: Option<TextHandler>,
        /// The words of the segment being spoken, after every result frame
        /// (`None`: nobody shows them).
        pub on_in_progress: Option<TextHandler>,
    }

    impl MeetingSonioxStreamSetup {
        /// Not diarized, at offset 0.
        pub fn new(
            side: MeetingSide,
            on_segment: SegmentHandler,
            on_speech: Arc<dyn Fn() + Send + Sync>,
            on_error: TextHandler,
        ) -> Self {
            Self {
                side,
                diarize: false,
                voice_sample: None,
                room_speakers: false,
                offset_ms: 0,
                on_segment,
                on_speech,
                on_error,
                on_live_text: None,
                on_in_progress: None,
            }
        }
    }

    /// One Soniox real-time session of a meeting (one side of the call).
    /// Audio is sent in order through a single consumer task.
    #[doc(hidden)]
    pub struct MeetingSonioxStream {
        socket: Arc<dyn RealtimeWebSocketClient>,
        config_frame: String,
        setup: MeetingSonioxStreamSetup,
        sleep: Arc<dyn Fn(f64) -> BoxFuture<'static, ()> + Send + Sync>,
        state: Mutex<StreamState>,
        /// `None` once the audio has ended.
        audio: Mutex<Option<mpsc::UnboundedSender<Bytes>>>,
        /// Taken by `start`.
        audio_queue: Mutex<Option<mpsc::UnboundedReceiver<Bytes>>>,
        /// Ends the keepalive.
        keepalive: Mutex<Option<oneshot::Sender<()>>>,
    }

    struct StreamState {
        aggregator: MeetingTokenAggregator,
        /// Keeps the speaker of the voice sample.
        voice_filter: Option<MeetingUserVoiceFilter>,
        live_text: MeetingLiveText,
        finished: bool,
        /// The stream is being ended on purpose: its closing is not a loss.
        ending: bool,
        /// The connection was lost, or the service refused or ended the stream.
        lost: bool,
        finish_waiter: Option<oneshot::Sender<()>>,
    }

    impl MeetingSonioxStream {
        /// The live client is used when there is no `socket`.
        pub fn new(
            setup: MeetingSonioxStreamSetup,
            options: &MeetingRecordingOptions,
            socket: Option<Arc<dyn RealtimeWebSocketClient>>,
        ) -> Arc<Self> {
            let mut environment = MeetingEnvironment::default();
            if let Some(socket) = socket {
                environment.socket = Arc::new(move |_| socket.clone());
            }
            Self::with_environment(setup, options, &environment)
        }

        fn with_environment(
            setup: MeetingSonioxStreamSetup,
            options: &MeetingRecordingOptions,
            environment: &MeetingEnvironment,
        ) -> Arc<Self> {
            let (audio, audio_queue) = mpsc::unbounded_channel();
            Arc::new(Self {
                socket: (environment.socket)(&options.endpoint),
                config_frame: Self::config_frame(options, setup.side, setup.diarize),
                sleep: environment.sleep.clone(),
                state: Mutex::new(StreamState {
                    aggregator: MeetingTokenAggregator::new(setup.side)
                        .with_offset_ms(setup.offset_ms)
                        .with_room_speakers(setup.room_speakers),
                    voice_filter: setup
                        .voice_sample
                        .as_ref()
                        .map(|sample| MeetingUserVoiceFilter::new(sample.lead_ms()).with_keeps_others(setup.room_speakers)),
                    live_text: MeetingLiveText::new(),
                    finished: false,
                    ending: false,
                    lost: false,
                    finish_waiter: None,
                }),
                audio: Mutex::new(Some(audio)),
                audio_queue: Mutex::new(Some(audio_queue)),
                keepalive: Mutex::new(None),
                setup,
            })
        }

        /// Whether the stream's connection was lost (told once through `on_error`).
        pub fn is_lost(&self) -> bool {
            lock(&self.state).lost
        }

        pub fn config_frame(options: &MeetingRecordingOptions, side: MeetingSide, diarize: bool) -> String {
            let frame = json!({
                "api_key": options.api_key,
                "model": options.model,
                "audio_format": "pcm_s16le",
                "sample_rate": MeetingRecorder::SAMPLE_RATE,
                "num_channels": 1,
                "language_hints": ["el", "en"],
                "enable_language_identification": true,
                "enable_endpoint_detection": true,
                "enable_speaker_diarization": diarize,
                "client_reference_id": format!("untype-meeting-{}", side.as_str()),
            });
            swift_json::serialize(&frame, Options::SORTED_KEYS)
        }

        pub async fn start(self: &Arc<Self>) -> Result<(), MeetingError> {
            let weak = Arc::downgrade(self);
            let (on_text, on_error, on_closed) = (weak.clone(), weak.clone(), weak);
            self.socket.set_handlers(RealtimeWebSocketHandlers::new(
                Arc::new(move |text: String| {
                    if let Some(stream) = on_text.upgrade() {
                        stream.handle(&text);
                    }
                    Box::pin(async {})
                }),
                Arc::new(move |error: anyhow::Error| {
                    if let Some(stream) = on_error.upgrade() {
                        stream.report_error(swift_compat::localized_description(&error));
                    }
                    Box::pin(async {})
                }),
                Arc::new(move || {
                    // Closed by the other end while the meeting goes on: a loss, like an error.
                    if let Some(stream) = on_closed.upgrade() {
                        stream.report_error("the connection was closed".to_string());
                        stream.mark_finished();
                    }
                    Box::pin(async {})
                }),
            ));
            self.open().await.map_err(|error| MeetingError::Soniox(swift_compat::localized_description(&error)))?;

            // PORT-NOTE: `abandon` cancels this task in Swift, which stops
            // nothing: an `AsyncStream` still gives what it holds, and every send
            // on the closed socket fails unheard. So it is left to run out here.
            if let Some(mut audio) = lock(&self.audio_queue).take() {
                let socket = self.socket.clone();
                tokio::spawn(async move {
                    while let Some(chunk) = audio.recv().await {
                        let _ = socket.send_binary(chunk).await;
                    }
                    // End of audio: Soniox finishes the stream and answers `finished`.
                    let _ = socket.send_text("").await;
                });
            }
            let (stop, mut stopped) = oneshot::channel();
            *lock(&self.keepalive) = Some(stop);
            let socket = self.socket.clone();
            let sleep = self.sleep.clone();
            tokio::spawn(async move {
                loop {
                    tokio::select! {
                        biased;
                        _ = &mut stopped => return,
                        () = sleep(10.0) => {}
                    }
                    let _ = socket.send_text(r#"{"type":"keepalive"}"#).await;
                }
            });
            Ok(())
        }

        async fn open(&self) -> anyhow::Result<()> {
            self.socket.connect().await?;
            self.socket.send_text(&self.config_frame).await?;
            if let Some(voice_sample) = &self.setup.voice_sample {
                // The sample is finished at once, so its speaker label is
                // known before the microphone's audio is recognised.
                self.socket.send_binary(voice_sample.lead().into()).await?;
                self.socket.send_text(r#"{"type":"finalize"}"#).await?;
            }
            Ok(())
        }

        pub fn push(&self, pcm: Bytes) {
            if let Some(audio) = &*lock(&self.audio) {
                let _ = audio.send(pcm);
            }
        }

        fn end_audio(&self) {
            lock(&self.state).ending = true;
            lock(&self.keepalive).take();
            lock(&self.audio).take();
        }

        /// Ends the audio, waits (up to 8 s) for Soniox to finish, and returns
        /// the segments still pending.
        pub async fn finish(&self) -> Vec<MeetingSegment> {
            self.end_audio();
            let waiter = {
                let mut state = lock(&self.state);
                if state.finished {
                    None
                } else {
                    let (waiter, finished) = oneshot::channel();
                    state.finish_waiter = Some(waiter);
                    Some(finished)
                }
            };
            if let Some(finished) = waiter {
                tokio::select! {
                    _ = finished => {}
                    () = (self.sleep)(8.0) => self.mark_finished(),
                }
            }
            self.socket.close();
            self.flush_pending().into_iter().collect()
        }

        /// Gives up a stream whose connection is lost: nothing more is sent or
        /// heard on it. Returns the line that was being spoken, if any.
        pub fn abandon(&self) -> Option<MeetingSegment> {
            self.end_audio();
            self.socket.close();
            self.mark_finished();
            self.flush_pending()
        }

        fn flush_pending(&self) -> Option<MeetingSegment> {
            lock(&self.state).aggregator.flush()
        }

        /// Ends the line being spoken at its last full stop; the words after
        /// it stay in progress. `None` when no sentence has ended yet.
        pub fn cut_at_last_sentence_end(&self) -> Option<MeetingSegment> {
            let (segment, speaking) = {
                let mut state = lock(&self.state);
                let segment = state.aggregator.flush_through_last_sentence_end();
                let speaking = (segment.is_some() && self.setup.on_in_progress.is_some())
                    .then(|| state.aggregator.in_progress_text(&[]));
                (segment, speaking)
            };
            if let (Some(on_in_progress), Some(speaking)) = (&self.setup.on_in_progress, speaking) {
                on_in_progress(speaking);
            }
            segment
        }

        fn handle(&self, text: &str) {
            let Some(Value::Object(object)) = swift_compat::json_object(text.as_bytes()) else {
                return;
            };
            // PORT-NOTE: as in Swift, a key that is there with `null` is an error too.
            if let Some(code) = object.get("error_code") {
                let message = match object.get("error_message") {
                    Some(Value::String(message)) => message.clone(),
                    _ => format!("error {}", any_description(code)),
                };
                self.report_error(message);
                return;
            }
            if let Some(Value::Array(tokens)) = object.get("tokens")
                && tokens.iter().all(Value::is_object)
            {
                let setup = &self.setup;
                let (parsed, segments, heard, speaking) = {
                    let mut guard = lock(&self.state);
                    let state = &mut *guard;
                    let all = MeetingToken::parse(tokens);
                    let parsed = match &mut state.voice_filter {
                        Some(voice_filter) => voice_filter.filter(&all),
                        None => all,
                    };
                    let segments = state.aggregator.add(&parsed);
                    let heard = setup.on_live_text.is_some().then(|| state.live_text.add(&parsed));
                    let speaking = setup.on_in_progress.is_some().then(|| state.aggregator.in_progress_text(&parsed));
                    (parsed, segments, heard, speaking)
                };
                if let (Some(on_live_text), Some(heard)) = (&setup.on_live_text, heard) {
                    on_live_text(heard);
                }
                if let (Some(on_in_progress), Some(speaking)) = (&setup.on_in_progress, speaking) {
                    on_in_progress(speaking);
                }
                if parsed.iter().any(|token| !token.is_marker() && !swift_compat::trim_whitespaces(&token.text).is_empty())
                {
                    (setup.on_speech)();
                }
                segments.into_iter().for_each(|segment| (setup.on_segment)(segment));
            }
            if swift_compat::json_as_bool(object.get("finished")) == Some(true) {
                // The service ended the stream itself (its own limit) while the meeting goes on.
                self.report_error("the service ended the stream".to_string());
                self.mark_finished();
            }
        }

        /// Only my voice: what was kept and dropped, for the event log (numbers
        /// only); `None` when the filter is not used.
        pub fn voice_summary(&self) -> Option<String> {
            let state = lock(&self.state);
            let voice_filter = state.voice_filter.as_ref()?;
            let user_speaker = voice_filter.user_speaker();
            if voice_filter.keeps_others() {
                if user_speaker.is_none() {
                    return Some("meeting, room speakers: your voice sample was not recognised, so nobody in the room is marked as you".to_string());
                }
                let count = voice_filter.room_speaker_count();
                return Some(format!(
                    "meeting, room speakers: you and {count} other {} told apart in the microphone's transcript",
                    if count == 1 { "person" } else { "people" }
                ));
            }
            if user_speaker.is_none() {
                return Some("meeting, only my voice: your voice sample was not recognised, nothing was dropped from the microphone's transcript".to_string());
            }
            Some(format!(
                "meeting, only my voice: about {} words kept in the microphone's transcript, {} dropped",
                voice_filter.kept_words(),
                voice_filter.dropped_words()
            ))
        }

        fn report_error(&self, message: String) {
            let tell = {
                let mut state = lock(&self.state);
                // Once: an error is often followed by the closing.
                let tell = !state.finished && !state.ending && !state.lost;
                if !state.ending {
                    state.lost = true;
                }
                tell
            };
            if tell {
                (self.setup.on_error)(message);
            }
        }

        fn mark_finished(&self) {
            let waiter = {
                let mut state = lock(&self.state);
                state.finished = true;
                state.finish_waiter.take()
            };
            if let Some(waiter) = waiter {
                let _ = waiter.send(());
            }
        }
    }

    /// `"\(value)"` of a value `JSONSerialization` read.
    ///
    /// PORT-NOTE: an array or an object prints as JSON here, in Swift in the
    /// property-list style of `NSArray` and `NSDictionary`. Soniox sends a number.
    fn any_description(value: &Value) -> String {
        match value {
            Value::String(text) => text.clone(),
            Value::Null => "<null>".to_string(),
            Value::Bool(flag) => if *flag { "1" } else { "0" }.to_string(),
            Value::Number(number) => match number.as_f64() {
                Some(whole) if number.is_f64() && whole.fract() == 0.0 && whole.abs() < 1e15 => {
                    (whole as i64).to_string()
                }
                _ => number.to_string(),
            },
            value => value.to_string(),
        }
    }

    /// The capture of the system audio, as the recorder uses it.
    #[doc(hidden)]
    #[async_trait::async_trait]
    pub trait MeetingSystemAudio: Send + Sync {
        async fn start(&self) -> Result<(), MeetingError>;
        async fn stop(&self);
    }

    /// An object of ScreenCaptureKit that is handed between threads.
    struct Shared<T>(T);

    // SAFETY: the objects of ScreenCaptureKit are not bound to a thread; its own
    // completion handlers hand them from one to another.
    unsafe impl<T> Send for Shared<T> {}
    unsafe impl<T> Sync for Shared<T> {}

    /// System audio of every app except untype, through ScreenCaptureKit
    /// (audio only; the tiny video frames are discarded), converted to PCM16
    /// mono at `sample_rate`, each chunk with the time its first sample was
    /// captured (`ProcessInfo.systemUptime` clock).
    #[doc(hidden)]
    pub struct MeetingSystemAudioCapture {
        /// The stream's output and delegate (in Swift the capture itself).
        output: Shared<Retained<SystemAudioOutput>>,
        queue: DispatchRetained<DispatchQueue>,
        stream: Mutex<Option<Shared<Retained<SCStream>>>>,
    }

    struct SystemAudioOutputState {
        sample_rate: i64,
        on_pcm: MeetingPCMHandler,
        on_error: MeetingErrorHandler,
        /// Swift `converter` and `converterFormat`, which are set together.
        /// Touched only on the capture's queue.
        converter: Mutex<Option<(PCM16MonoConverter, Shared<Retained<AVAudioFormat>>)>>,
    }

    define_class!(
        // SAFETY: NSObject has no subclassing requirements, and the class has no `Drop`.
        #[unsafe(super(NSObject))]
        #[thread_kind = AnyThread]
        #[name = "UntypeMeetingSystemAudioOutput"]
        #[ivars = SystemAudioOutputState]
        struct SystemAudioOutput;

        unsafe impl NSObjectProtocol for SystemAudioOutput {}

        unsafe impl SCStreamOutput for SystemAudioOutput {
            #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
            fn did_output(&self, _stream: &SCStream, sample_buffer: &CMSampleBuffer, r#type: SCStreamOutputType) {
                autoreleasepool(|_| self.handle(sample_buffer, r#type));
            }
        }

        unsafe impl SCStreamDelegate for SystemAudioOutput {
            #[unsafe(method(stream:didStopWithError:))]
            fn did_stop(&self, _stream: &SCStream, error: &NSError) {
                (self.ivars().on_error)(foundation_error(error).into());
            }
        }
    );

    impl SystemAudioOutput {
        fn new(state: SystemAudioOutputState) -> Retained<Self> {
            let this = Self::alloc().set_ivars(state);
            // SAFETY: NSObject's plain initializer.
            unsafe { msg_send![super(this), init] }
        }

        fn handle(&self, sample_buffer: &CMSampleBuffer, r#type: SCStreamOutputType) {
            // SAFETY: the sample buffer lives through the call.
            if r#type != SCStreamOutputType::Audio || !unsafe { sample_buffer.is_valid() } {
                return;
            }
            let Some(buffer) = MeetingSystemAudioCapture::pcm_buffer(sample_buffer) else {
                return;
            };
            let state = self.ivars();
            // SAFETY: plain properties of a buffer nobody else has.
            let (format, frames, presentation) =
                unsafe { (buffer.format(), buffer.frameLength(), sample_buffer.presentation_time_stamp()) };
            let captured_at = MeetingSystemAudioCapture::capture_time(
                presentation,
                i64::from(frames),
                unsafe { format.sampleRate() },
                system_uptime(),
            );
            let converted = (|| -> Result<Bytes, UntypeError> {
                let mut converter = lock(&state.converter);
                if converter.as_ref().is_none_or(|(_, known)| *known.0 != *format) {
                    *converter = Some((PCM16MonoConverter::new(&format, state.sample_rate)?, Shared(format)));
                }
                match &*converter {
                    Some((converter, _)) => converter.convert(&buffer),
                    None => Ok(Bytes::new()),
                }
            })();
            match converted {
                Ok(pcm) if pcm.is_empty() => {}
                Ok(pcm) => (state.on_pcm)(pcm, captured_at),
                Err(error) => (state.on_error)(error.into()),
            }
        }
    }

    /// An `NSError` as `any Error`: its `localizedDescription`.
    fn foundation_error(error: &NSError) -> CocoaError {
        CocoaError { description: error.localizedDescription().to_string(), source: None }
    }

    /// The completion handler of a capture's start or stop, and its answer:
    /// the error's description, if there was one.
    #[allow(clippy::type_complexity)]
    fn completion() -> (RcBlock<dyn Fn(*mut NSError)>, oneshot::Receiver<Option<String>>) {
        let (answer, done) = oneshot::channel();
        let answer = Mutex::new(Some(answer));
        let block = RcBlock::new(move |error: *mut NSError| {
            if let Some(answer) = lock(&answer).take() {
                // SAFETY: null or an error that lives through the call.
                let error = unsafe { error.as_ref() }.map(|error| foundation_error(error).description);
                let _ = answer.send(error);
            }
        });
        (block, done)
    }

    /// `SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)`;
    /// no answer when it fails.
    fn shareable_content() -> oneshot::Receiver<Shared<Retained<SCShareableContent>>> {
        let (answer, content) = oneshot::channel();
        let answer = Mutex::new(Some(answer));
        let block = RcBlock::new(move |content: *mut SCShareableContent, _error: *mut NSError| {
            let answer = lock(&answer).take();
            // SAFETY: null or an object that lives through the call.
            if let (Some(answer), Some(content)) = (answer, unsafe { Retained::retain(content) }) {
                let _ = answer.send(Shared(content));
            }
        });
        // SAFETY: the block may be called on any thread.
        unsafe {
            SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(
                false, true, &block,
            );
        }
        content
    }

    impl MeetingSystemAudioCapture {
        pub fn new(sample_rate: i64, on_pcm: MeetingPCMHandler, on_error: MeetingErrorHandler) -> Self {
            Self {
                output: Shared(SystemAudioOutput::new(SystemAudioOutputState {
                    sample_rate,
                    on_pcm,
                    on_error,
                    converter: Mutex::new(None),
                })),
                queue: DispatchQueue::new("untype.meeting.system-audio", DispatchQueueAttr::SERIAL),
                stream: Mutex::new(None),
            }
        }

        fn make_stream(&self, content: &SCShareableContent) -> Result<Shared<Retained<SCStream>>, MeetingError> {
            // SAFETY: plain initializers and properties; the output is kept by
            // `self` for as long as the stream.
            unsafe {
                let Some(display) = content.displays().firstObject() else {
                    return Err(MeetingError::Capture("no display is available for system audio capture".to_string()));
                };
                let filter = SCContentFilter::initWithDisplay_excludingApplications_exceptingWindows(
                    SCContentFilter::alloc(),
                    &display,
                    &NSArray::new(),
                    &NSArray::new(),
                );
                let configuration = SCStreamConfiguration::new();
                configuration.setCapturesAudio(true);
                configuration.setExcludesCurrentProcessAudio(true);
                configuration.setSampleRate(48_000);
                configuration.setChannelCount(2);
                configuration.setWidth(2);
                configuration.setHeight(2);
                configuration.setMinimumFrameInterval(CMTime::new(1, 1));
                configuration.setQueueDepth(5);
                configuration.setShowsCursor(false);
                let stream = SCStream::initWithFilter_configuration_delegate(
                    SCStream::alloc(),
                    &filter,
                    &configuration,
                    Some(ProtocolObject::from_ref(&*self.output.0)),
                );
                stream
                    .addStreamOutput_type_sampleHandlerQueue_error(
                        ProtocolObject::from_ref(&*self.output.0),
                        SCStreamOutputType::Audio,
                        Some(&self.queue),
                    )
                    .map_err(|error| MeetingError::Capture(foundation_error(&error).description))?;
                Ok(Shared(stream))
            }
        }

        /// When the first sample of a buffer was captured: its presentation
        /// time, which ScreenCaptureKit gives on the `systemUptime` clock and
        /// keeps right when delivery is late (measured 2026-11-19: buffers held
        /// back 2 s arrived with the times of their audio); without a usable
        /// presentation time, the arrival time `now` minus the buffer's length.
        pub fn capture_time(presentation: CMTime, frames: i64, sample_rate: f64, now: f64) -> f64 {
            // `isValid`, `isNumeric`.
            let flags = presentation.flags;
            if flags.contains(CMTimeFlags::Valid) && !flags.intersects(CMTimeFlags::ImpliedValueFlagsMask) {
                // SAFETY: arithmetic on a value.
                return unsafe { presentation.seconds() };
            }
            now - frames as f64 / sample_rate.max(1.0)
        }

        /// Swift `stream(_:didOutputSampleBuffer:of:)`.
        pub fn handle_sample_buffer(&self, sample_buffer: &CMSampleBuffer, r#type: SCStreamOutputType) {
            self.output.0.handle(sample_buffer, r#type);
        }

        fn pcm_buffer(sample_buffer: &CMSampleBuffer) -> Option<Retained<AVAudioPCMBuffer>> {
            // SAFETY: the description is read while the sample buffer holds it;
            // the PCM buffer has room for the frames that are copied.
            unsafe {
                let description = sample_buffer.format_description()?;
                let basic = CMAudioFormatDescriptionGetStreamBasicDescription(&description).as_ref()?;
                let mut stream_description = *basic;
                let format =
                    AVAudioFormat::initWithStreamDescription(AVAudioFormat::alloc(), NonNull::from(&mut stream_description))?;
                let frames = u32::try_from(sample_buffer.num_samples()).ok()?;
                if frames == 0 {
                    return None;
                }
                let buffer =
                    AVAudioPCMBuffer::initWithPCMFormat_frameCapacity(AVAudioPCMBuffer::alloc(), &format, frames)?;
                buffer.setFrameLength(frames);
                let status =
                    sample_buffer.copy_pcm_data_into_audio_buffer_list(0, frames as i32, buffer.mutableAudioBufferList());
                (status == 0).then_some(buffer)
            }
        }
    }

    #[async_trait::async_trait]
    impl MeetingSystemAudio for MeetingSystemAudioCapture {
        async fn start(&self) -> Result<(), MeetingError> {
            let content = shareable_content().await.map_err(|_| MeetingError::ScreenRecordingPermission)?;
            let stream = autoreleasepool(|_| self.make_stream(&content.0))?;
            let started = {
                let (block, done) = completion();
                // SAFETY: the block may be called on any thread.
                unsafe { stream.0.startCaptureWithCompletionHandler(Some(&block)) };
                done
            };
            if let Ok(Some(error)) = started.await {
                return Err(MeetingError::Capture(error));
            }
            *lock(&self.stream) = Some(stream);
            Ok(())
        }

        async fn stop(&self) {
            let Some(stream) = lock(&self.stream).take() else {
                return;
            };
            let stopped = {
                let (block, done) = completion();
                // SAFETY: the block may be called on any thread.
                unsafe { stream.0.stopCaptureWithCompletionHandler(Some(&block)) };
                done
            };
            let _ = stopped.await;
        }
    }

    type SpokenHandler = Arc<dyn Fn(Option<String>) + Send + Sync>;

    /// Listens to one short description of a saved meeting ("budget review with
    /// Maria…") on its own microphone capture and Soniox session, separate from
    /// push-to-talk. Ends after `PAUSE` seconds without speech once something
    /// was said, at `finish()`, or after 60 s; `on_done` gets the words (`None`
    /// when cancelled or nothing was heard).
    ///
    /// PORT-NOTE: a `@MainActor` class in Swift; see [`MeetingRecorder`].
    pub struct MeetingNamer {
        pub waveform: Arc<UntypeWaveformBuffer>,
        environment: MeetingEnvironment,
        on_done: Mutex<SpokenHandler>,
        on_heard: Mutex<TextHandler>,
        state: Mutex<NamerState>,
    }

    #[derive(Default)]
    struct NamerState {
        is_listening: bool,
        microphone: Option<Arc<dyn RuntimeAudioSource>>,
        stream: Option<Arc<MeetingSonioxStream>>,
        heard: Vec<String>,
        /// Set to cancel the timeout. PORT-NOTE: a flag, as Swift's cancelling
        /// is: the timeout itself may be the one that is ending the listening.
        timeout: Option<Arc<AtomicBool>>,
        ending: bool,
        last_speech: Option<f64>,
    }

    impl MeetingNamer {
        /// Seconds of quiet that end the description (a breath is shorter).
        pub const PAUSE: f64 = 4.0;

        pub fn new() -> Arc<Self> {
            Self::with_environment(MeetingEnvironment::default())
        }

        #[doc(hidden)]
        pub fn with_environment(environment: MeetingEnvironment) -> Arc<Self> {
            let waveform = Arc::new(UntypeWaveformBuffer::default());
            waveform.configure(MeetingRecorder::SAMPLE_RATE);
            Arc::new(Self {
                waveform,
                environment,
                on_done: Mutex::new(Arc::new(|_| {})),
                on_heard: Mutex::new(Arc::new(|_| {})),
                state: Mutex::default(),
            })
        }

        pub fn is_listening(&self) -> bool {
            lock(&self.state).is_listening
        }

        pub fn set_on_done(&self, handler: impl Fn(Option<String>) + Send + Sync + 'static) {
            *lock(&self.on_done) = Arc::new(handler);
        }

        /// The words heard so far, as they are recognized.
        pub fn set_on_heard(&self, handler: impl Fn(String) + Send + Sync + 'static) {
            *lock(&self.on_heard) = Arc::new(handler);
        }

        async fn on_main<T: Send + 'static>(
            self: &Arc<Self>,
            work: impl FnOnce(&Arc<Self>) -> T + Send + 'static,
        ) -> T {
            let this = self.clone();
            self.environment.on_main(move || work(&this)).await
        }

        fn dispatch(self: &Arc<Self>) -> impl Fn(Box<dyn FnOnce(&Arc<Self>) + Send>) + Send + Sync + Clone + 'static {
            let this = Arc::downgrade(self);
            let hop = self.environment.hop.clone();
            move |work| {
                let this = this.clone();
                hop(Box::new(move || {
                    if let Some(this) = this.upgrade() {
                        work(&this);
                    }
                }));
            }
        }

        /// Await it in the tokio runtime.
        pub async fn start(self: &Arc<Self>, options: MeetingRecordingOptions) -> anyhow::Result<()> {
            let runtime = Handle::current();
            let Some((stream, microphone)) = self.on_main(move |this| this.begin(&options, runtime)).await else {
                return Ok(());
            };
            let started = match stream.start().await {
                Ok(()) => {
                    Self::start_microphone(
                        microphone.as_ref(),
                        self.waveform.clone(),
                        stream.clone(),
                        self.environment.uptime.clone(),
                    )
                    .await
                }
                Err(error) => Err(error.into()),
            };
            if let Err(error) = started {
                let _ = microphone.stop().await;
                let _ = stream.finish().await;
                self.on_main(|this| {
                    let mut state = lock(&this.state);
                    state.microphone = None;
                    state.stream = None;
                })
                .await;
                return Err(error);
            }
            let (listening_since, cancelled) = self
                .on_main(|this| {
                    let cancelled = Arc::new(AtomicBool::new(false));
                    let mut state = lock(&this.state);
                    state.is_listening = true;
                    state.timeout = Some(cancelled.clone());
                    ((this.environment.uptime)(), cancelled)
                })
                .await;
            let this = Arc::downgrade(self);
            let sleep = self.environment.sleep.clone();
            tokio::spawn(async move {
                loop {
                    sleep(0.25).await;
                    if cancelled.load(Ordering::SeqCst) {
                        return;
                    }
                    let Some(this) = this.upgrade() else {
                        return;
                    };
                    let over = this
                        .on_main(move |this| {
                            let now = (this.environment.uptime)();
                            let last_speech = lock(&this.state).last_speech;
                            last_speech.is_some_and(|heard| now - heard >= Self::PAUSE) || now - listening_since >= 60.0
                        })
                        .await;
                    if over {
                        this.finish().await;
                        return;
                    }
                }
            });
            Ok(())
        }

        #[allow(clippy::type_complexity)]
        fn begin(
            self: &Arc<Self>,
            options: &MeetingRecordingOptions,
            runtime: Handle,
        ) -> Option<(Arc<MeetingSonioxStream>, Arc<dyn RuntimeAudioSource>)> {
            {
                let mut state = lock(&self.state);
                if state.is_listening {
                    return None;
                }
                state.heard = Vec::new();
                state.ending = false;
                state.last_speech = None;
            }
            self.waveform.clear();
            let (on_segment, on_speech, on_error, on_live_text) =
                (self.dispatch(), self.dispatch(), self.dispatch(), self.dispatch());
            let stream = MeetingSonioxStream::with_environment(
                MeetingSonioxStreamSetup {
                    on_live_text: Some(Arc::new(move |text| {
                        on_live_text(Box::new(move |this| {
                            {
                                let state = lock(&this.state);
                                if !state.is_listening || state.ending {
                                    return;
                                }
                            }
                            let on_heard = lock(&this.on_heard).clone();
                            on_heard(text);
                        }));
                    })),
                    ..MeetingSonioxStreamSetup::new(
                        MeetingSide::You,
                        Arc::new(move |segment| {
                            on_segment(Box::new(move |this| lock(&this.state).heard.push(segment.text)));
                        }),
                        Arc::new(move || {
                            on_speech(Box::new(|this| {
                                let now = (this.environment.uptime)();
                                lock(&this.state).last_speech = Some(now);
                            }));
                        }),
                        Arc::new(move |_| {
                            let runtime = runtime.clone();
                            on_error(Box::new(move |this| {
                                let this = this.clone();
                                runtime.spawn(async move { this.finish().await });
                            }));
                        }),
                    )
                },
                options,
                &self.environment,
            );
            let microphone = (self.environment.microphone)();
            let mut state = lock(&self.state);
            state.stream = Some(stream.clone());
            state.microphone = Some(microphone.clone());
            Some((stream, microphone))
        }

        /// Stops listening and reports what was said.
        pub async fn finish(self: &Arc<Self>) {
            self.end(true).await;
        }

        /// Stops listening without naming.
        pub async fn cancel(self: &Arc<Self>) {
            self.end(false).await;
        }

        async fn end(self: &Arc<Self>, report: bool) {
            let ending = self
                .on_main(|this| {
                    let mut state = lock(&this.state);
                    if !state.is_listening || state.ending {
                        return None;
                    }
                    state.ending = true;
                    if let Some(timeout) = state.timeout.take() {
                        timeout.store(true, Ordering::SeqCst);
                    }
                    Some(state.microphone.clone())
                })
                .await;
            let Some(microphone) = ending else {
                return;
            };
            if let Some(microphone) = microphone {
                let _ = microphone.stop().await;
            }
            let stream = self
                .on_main(|this| {
                    let mut state = lock(&this.state);
                    state.microphone = None;
                    state.stream.take()
                })
                .await;
            let rest = match stream {
                Some(stream) => stream.finish().await,
                None => Vec::new(),
            };
            self.on_main(move |this| {
                let text = {
                    let mut state = lock(&this.state);
                    state.heard.extend(rest.into_iter().map(|segment| segment.text));
                    state.is_listening = false;
                    swift_compat::trim_whitespaces_and_newlines(&state.heard.join(" ")).to_string()
                };
                let on_done = lock(&this.on_done).clone();
                on_done((report && !text.is_empty()).then_some(text));
            })
            .await;
        }

        async fn start_microphone(
            microphone: &dyn RuntimeAudioSource,
            waveform: Arc<UntypeWaveformBuffer>,
            stream: Arc<MeetingSonioxStream>,
            uptime: Arc<dyn Fn() -> f64 + Send + Sync>,
        ) -> anyhow::Result<()> {
            microphone
                .start(AudioSourceEventHandlers::new(
                    Arc::new(move |pcm| {
                        waveform.append(&pcm, uptime());
                        stream.push(pcm);
                        Box::pin(async {})
                    }),
                    Arc::new(|_| Box::pin(async {})),
                    Arc::new(|| Box::pin(async {})),
                ))
                .await
        }

        /// A short English title from the spoken description, through the
        /// primary LLM (the description itself, cleaned, when no LLM is set up
        /// or the call fails). Swift `title(from:llm:)`.
        pub async fn title(spoken: &str, llm: &LLMConfig) -> String {
            Self::title_with(spoken, llm, &LLMRefinerFactory::make_translator_with).await
        }

        #[doc(hidden)]
        pub async fn title_with(spoken: &str, llm: &LLMConfig, make_translator: &MakeTranslator) -> String {
            let Ok(Some(model)) = make_translator(llm, MeetingNaming::TITLE_PROMPT) else {
                return MeetingNaming::sanitize(spoken);
            };
            let answer = model.refine(spoken).await;
            model.dispose();
            let Ok(answer) = answer else {
                return MeetingNaming::sanitize(spoken);
            };
            let first = swift_compat::split_character(&answer, "\n").first().copied().unwrap_or(&answer);
            let title = MeetingNaming::sanitize(first);
            if title.is_empty() { MeetingNaming::sanitize(spoken) } else { title }
        }
    }
}
