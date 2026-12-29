//! Port of Sources/UntypeCore/AVFoundationAudioSource.swift (lives in untype-mac because it needs AVFoundation)

use std::cell::Cell;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex};

use block2::RcBlock;
use bytes::Bytes;
use objc2::AnyThread;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::Bool;
use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeAudio};
use objc2_avf_audio::{
    AVAudioBuffer, AVAudioCommonFormat, AVAudioConverter, AVAudioConverterInputStatus, AVAudioConverterOutputStatus,
    AVAudioEngine, AVAudioFormat, AVAudioPCMBuffer, AVAudioTime,
};
use objc2_foundation::NSProcessInfo;
use tokio::sync::mpsc;
use untype_core::resolved_config::ResolvedConfig;
use untype_core::transcription_session_types::{AudioSourceEventHandlers, RuntimeAudioSource};
use untype_core::untype_error::UntypeError;

/// `ProcessInfo.processInfo.systemUptime`, the clock of all capture times.
pub fn system_uptime() -> f64 {
    NSProcessInfo::processInfo().systemUptime()
}

/// Never with Apple's voice processing: it changes the microphone for the
/// whole Mac and silenced it for the call application (Teams, 2026-11-19).
/// The meeting removes the loudspeakers' sound in software instead
/// (`MeetingEchoCanceller`, plan-072).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AVFoundationAudioSourceOptions {
    pub sample_rate: i64,
    /// Swift `AVAudioFrameCount`.
    pub buffer_frame_count: u32,
}

impl AVFoundationAudioSourceOptions {
    pub fn new(sample_rate: i64) -> Self {
        Self { sample_rate, buffer_frame_count: 1_024 }
    }

    /// Swift `init(config:)`.
    pub fn from_config(config: &ResolvedConfig) -> Self {
        Self::new(config.sample_rate)
    }

    pub fn with_buffer_frame_count(mut self, buffer_frame_count: u32) -> Self {
        self.buffer_frame_count = buffer_frame_count;
        self
    }
}

/// An object of AVFAudio that is handed between threads.
struct Shared<T>(T);

// SAFETY: AVAudioEngine and AVAudioConverter are not bound to a thread. The
// converter is used only by the engine's tap, the engine as in the Swift
// class (`@unchecked Sendable`): one start or stop at a time.
unsafe impl<T> Send for Shared<T> {}
unsafe impl<T> Sync for Shared<T> {}

pub struct AVFoundationAudioSource {
    options: AVFoundationAudioSourceOptions,
    engine: Shared<Retained<AVAudioEngine>>,
    tap: Arc<Tap>,
    started: Mutex<bool>,
}

/// What the tap needs. It holds this weakly, as Swift's tap holds the source.
#[derive(Default)]
struct Tap {
    /// Swift `converter` and `handlers`, which are set and cleared together.
    receiver: Mutex<Option<Receiver>>,
}

#[derive(Clone)]
struct Receiver {
    converter: Arc<PCM16MonoConverter>,
    chunks: mpsc::UnboundedSender<Captured>,
}

/// What the tap heard: a chunk with the time of its first sample, or why
/// there is none.
#[doc(hidden)]
pub type Captured = Result<(Bytes, f64), UntypeError>;

/// Gives the chunks to the handlers one after the other, in the order in
/// which they were captured, until the sender is gone.
// PORT-NOTE: in Swift every chunk is a `Task` of its own; after a stall
// several start at once and can reach the provider in another order.
#[doc(hidden)]
pub async fn deliver_in_order(mut chunks: mpsc::UnboundedReceiver<Captured>, handlers: AudioSourceEventHandlers) {
    while let Some(captured) = chunks.recv().await {
        match (captured, &handlers.timed_audio) {
            (Ok((pcm, captured_at)), Some(timed_audio)) => timed_audio(pcm, captured_at).await,
            (Ok((pcm, _)), None) => (handlers.audio)(pcm).await,
            (Err(error), _) => (handlers.error)(error.into()).await,
        }
    }
}

impl AVFoundationAudioSource {
    pub fn new(options: AVFoundationAudioSourceOptions) -> Self {
        // SAFETY: a plain initializer.
        Self::with_engine(options, unsafe { AVAudioEngine::new() })
    }

    /// Swift `init(options:engine:)`.
    pub fn with_engine(options: AVFoundationAudioSourceOptions, engine: Retained<AVAudioEngine>) -> Self {
        Self { options, engine: Shared(engine), tap: Arc::default(), started: Mutex::new(false) }
    }

    /// `start(handlers:)` after the permission. `runtime` runs the handlers:
    /// the tap is called on a thread of the audio engine's own.
    fn begin(&self, handlers: AudioSourceEventHandlers, runtime: tokio::runtime::Handle) -> Result<(), UntypeError> {
        let engine = &self.engine.0;
        // SAFETY: bus 0 of the input node exists, and the tap is given that
        // bus's own format.
        unsafe {
            let input_node = engine.inputNode();
            let input_format = input_node.outputFormatForBus(0);
            let converter = PCM16MonoConverter::new(&input_format, self.options.sample_rate)?;
            let (chunks, captured) = mpsc::unbounded_channel();
            *self.tap.receiver.lock().unwrap() = Some(Receiver { converter: Arc::new(converter), chunks });
            runtime.spawn(deliver_in_order(captured, handlers));

            let tap = Arc::downgrade(&self.tap);
            let block = RcBlock::new(move |buffer: NonNull<AVAudioPCMBuffer>, when: NonNull<AVAudioTime>| {
                if let Some(tap) = tap.upgrade() {
                    autoreleasepool(|_| tap.handle_input_buffer(buffer.as_ref(), when.as_ref()));
                }
            });
            input_node.installTapOnBus_bufferSize_format_block(
                0,
                self.options.buffer_frame_count,
                Some(&input_format),
                RcBlock::as_ptr(&block),
            );

            engine.prepare();
            if let Err(error) = engine.startAndReturnError() {
                input_node.removeTapOnBus(0);
                *self.tap.receiver.lock().unwrap() = None;
                return Err(UntypeError::microphone_capture(format!(
                    "Failed to start AVAudioEngine: {}",
                    error.localizedDescription()
                )));
            }
        }
        *self.started.lock().unwrap() = true;
        Ok(())
    }

    /// When the first sample of a tap buffer was captured, on the
    /// `ProcessInfo.systemUptime` clock: the buffer's host time (measured
    /// 2026-11-19: the same clock within microseconds; buffers arrive their
    /// own length plus a few ms after it), or, without a valid host time,
    /// the arrival time `now` minus the buffer's length.
    #[doc(hidden)]
    pub fn capture_time(when: &AVAudioTime, frames: u32, sample_rate: f64, now: f64) -> f64 {
        // SAFETY: plain properties of a time nobody else changes.
        unsafe {
            if when.isHostTimeValid() {
                return AVAudioTime::secondsForHostTime(when.hostTime());
            }
        }
        now - f64::from(frames) / sample_rate.max(1.0)
    }

    async fn ensure_microphone_permission() -> Result<(), UntypeError> {
        // SAFETY: the audio media type is one this takes.
        let status = unsafe {
            AVCaptureDevice::authorizationStatusForMediaType(AVMediaTypeAudio.expect("AVMediaTypeAudio"))
        };
        match status {
            AVAuthorizationStatus::Authorized => Ok(()),
            AVAuthorizationStatus::NotDetermined => {
                if request_access().await.unwrap_or(false) {
                    return Ok(());
                }
                Err(UntypeError::microphone_permission("Microphone permission was denied. Grant microphone access to the untype executable or app bundle in macOS Privacy & Security settings."))
            }
            AVAuthorizationStatus::Denied => Err(UntypeError::microphone_permission("Microphone permission is denied. Grant microphone access to the untype executable or app bundle in macOS Privacy & Security settings.")),
            AVAuthorizationStatus::Restricted => Err(UntypeError::microphone_permission("Microphone access is restricted by macOS policy.")),
            _ => Err(UntypeError::microphone_permission("Microphone permission is unavailable because macOS returned an unknown authorization status.")),
        }
    }
}

/// `AVCaptureDevice.requestAccess(for: .audio)`.
fn request_access() -> tokio::sync::oneshot::Receiver<bool> {
    let (answer, granted) = tokio::sync::oneshot::channel();
    let answer = Mutex::new(Some(answer));
    let handler = RcBlock::new(move |granted: Bool| {
        if let Some(answer) = answer.lock().unwrap().take() {
            let _ = answer.send(granted.as_bool());
        }
    });
    // SAFETY: the audio media type is one this takes; the block may be called on any thread.
    unsafe {
        AVCaptureDevice::requestAccessForMediaType_completionHandler(
            AVMediaTypeAudio.expect("AVMediaTypeAudio"),
            &handler,
        );
    }
    granted
}

#[async_trait::async_trait]
impl RuntimeAudioSource for AVFoundationAudioSource {
    async fn start(&self, handlers: AudioSourceEventHandlers) -> anyhow::Result<()> {
        if *self.started.lock().unwrap() {
            return Err(UntypeError::microphone_capture(
                "AVFoundation audio source start() called more than once.",
            )
            .into());
        }
        Self::ensure_microphone_permission().await?;
        let runtime = tokio::runtime::Handle::current();
        autoreleasepool(|_| self.begin(handlers, runtime))?;
        Ok(())
    }

    async fn stop(&self) -> anyhow::Result<()> {
        if !*self.started.lock().unwrap() {
            return Ok(());
        }
        autoreleasepool(|_| {
            // SAFETY: the tap was installed by `begin`.
            unsafe {
                self.engine.0.inputNode().removeTapOnBus(0);
                self.engine.0.stop();
            }
        });
        *self.tap.receiver.lock().unwrap() = None;
        *self.started.lock().unwrap() = false;
        Ok(())
    }
}

impl Tap {
    fn handle_input_buffer(&self, buffer: &AVAudioPCMBuffer, when: &AVAudioTime) {
        let Some(Receiver { converter, chunks }) = self.receiver.lock().unwrap().clone() else {
            return;
        };
        // SAFETY: the buffer is the tap's own during the call.
        let (frames, sample_rate) = unsafe { (buffer.frameLength(), buffer.format().sampleRate()) };
        let captured_at = AVFoundationAudioSource::capture_time(when, frames, sample_rate, system_uptime());
        match converter.convert(buffer) {
            Ok(pcm) if pcm.is_empty() => {}
            // Nobody listens any more once the source was stopped.
            captured => drop(chunks.send(captured.map(|pcm| (pcm, captured_at)))),
        }
    }
}

pub struct PCM16MonoConverter {
    /// The input and the output format's sample rates.
    input_sample_rate: f64,
    output_sample_rate: f64,
    output_format: Shared<Retained<AVAudioFormat>>,
    converter: Shared<Retained<AVAudioConverter>>,
}

impl PCM16MonoConverter {
    pub fn new(input_format: &AVAudioFormat, sample_rate: i64) -> Result<Self, UntypeError> {
        if sample_rate <= 0 {
            return Err(UntypeError::microphone_capture(format!(
                "Audio sample rate must be positive. Got: {sample_rate}."
            )));
        }
        // SAFETY: plain initializers, which give nil for what they do not take.
        unsafe {
            let output_format = AVAudioFormat::initWithCommonFormat_sampleRate_channels_interleaved(
                AVAudioFormat::alloc(),
                AVAudioCommonFormat::PCMFormatInt16,
                sample_rate as f64,
                1,
                true,
            )
            .ok_or_else(|| UntypeError::microphone_capture("Failed to create mono PCM16 output audio format."))?;
            let converter =
                AVAudioConverter::initFromFormat_toFormat(AVAudioConverter::alloc(), input_format, &output_format)
                    .ok_or_else(|| {
                        UntypeError::microphone_capture("Failed to create AVAudioConverter for microphone input.")
                    })?;
            Ok(Self {
                input_sample_rate: input_format.sampleRate(),
                output_sample_rate: output_format.sampleRate(),
                output_format: Shared(output_format),
                converter: Shared(converter),
            })
        }
    }

    pub fn convert(&self, input_buffer: &AVAudioPCMBuffer) -> Result<Bytes, UntypeError> {
        // SAFETY: the buffers live through the call, and the input block is
        // called only during the conversion.
        unsafe {
            let frame_length = input_buffer.frameLength();
            if frame_length == 0 {
                return Ok(Bytes::new());
            }

            let ratio = self.output_sample_rate / self.input_sample_rate;
            let output_capacity = (f64::from(frame_length) * ratio) as u32 + 1;
            let output_buffer = AVAudioPCMBuffer::initWithPCMFormat_frameCapacity(
                AVAudioPCMBuffer::alloc(),
                &self.output_format.0,
                output_capacity,
            )
            .ok_or_else(|| UntypeError::microphone_capture("Failed to allocate PCM16 output buffer."))?;

            let input: *const AVAudioBuffer = &**input_buffer;
            let did_provide_input = Cell::new(false);
            let provide = RcBlock::new(move |_packets: u32, out_status: NonNull<AVAudioConverterInputStatus>| {
                if did_provide_input.get() {
                    out_status.write(AVAudioConverterInputStatus::NoDataNow);
                    return std::ptr::null_mut();
                }
                did_provide_input.set(true);
                out_status.write(AVAudioConverterInputStatus::HaveData);
                input.cast_mut()
            });
            let mut conversion_error = None;
            let status = self.converter.0.convertToBuffer_error_withInputFromBlock(
                &output_buffer,
                Some(&mut conversion_error),
                RcBlock::as_ptr(&provide),
            );

            if let Some(error) = conversion_error {
                return Err(UntypeError::microphone_capture(format!(
                    "Failed to convert microphone audio to PCM16: {}",
                    error.localizedDescription()
                )));
            }
            if status == AVAudioConverterOutputStatus::Error {
                return Err(UntypeError::microphone_capture("Failed to convert microphone audio to PCM16."));
            }
            if output_buffer.frameLength() == 0 {
                return Ok(Bytes::new());
            }

            let audio_buffer = output_buffer.audioBufferList().as_ref().mBuffers[0];
            if audio_buffer.mData.is_null() || audio_buffer.mDataByteSize == 0 {
                return Ok(Bytes::new());
            }
            Ok(Bytes::copy_from_slice(std::slice::from_raw_parts(
                audio_buffer.mData.cast::<u8>(),
                audio_buffer.mDataByteSize as usize,
            )))
        }
    }
}
