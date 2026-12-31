//! Port of Sources/UntypeMac/NativeUntypeUILauncher.swift — UntypeUISessionOwner, HotkeySessionControl (lines 341–378)

use std::sync::{Arc, Mutex, PoisonError};
use std::sync::atomic::{AtomicBool, Ordering};

use untype_core::transcription_session_types::RuntimeAudioGate;

use crate::av_foundation_audio_source::system_uptime;
use crate::untype_overlay_layout::UntypeWaveformBuffer;

/// Who runs the session of the UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UntypeUISessionOwner {
    Manual,
    Hotkey,
}

/// The audio gate of push-to-talk: open from the press to the release. The
/// microphone of a warm session runs all the time; only what passes while
/// the gate is open reaches the speech provider.
///
/// PORT-NOTE: `NSLock` in Swift; the one flag it guards is an atomic here,
/// read on the audio thread.
#[derive(Default)]
pub struct HotkeySessionControl {
    gate_open: AtomicBool,
    /// When it was opened and closed last.
    turn: Mutex<(f64, f64)>,
    /// Recent microphone samples while the gate is open, for the overlay trace
    /// (`UntypeOverlayModel::microphone_waveform` hands this buffer on).
    pub waveform: Arc<UntypeWaveformBuffer>,
}

impl HotkeySessionControl {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn open(&self) {
        self.waveform.clear();
        *self.turn.lock().unwrap_or_else(PoisonError::into_inner) = (system_uptime(), f64::INFINITY);
        self.gate_open.store(true, Ordering::SeqCst);
    }

    pub fn close(&self) {
        if self.gate_open.swap(false, Ordering::SeqCst) {
            self.turn.lock().unwrap_or_else(PoisonError::into_inner).1 = system_uptime();
        }
    }
}

impl RuntimeAudioGate for HotkeySessionControl {
    fn is_open(&self) -> bool {
        self.gate_open.load(Ordering::SeqCst)
    }

    fn was_open_at(&self, captured_at: f64) -> bool {
        let (opened, closed) = *self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        self.is_open() || (opened < closed && (opened..closed).contains(&captured_at))
    }

    fn observe_audio_samples(&self, pcm: &[u8]) {
        if !self.is_open() {
            return;
        }
        self.waveform.append(pcm, system_uptime());
    }
}
