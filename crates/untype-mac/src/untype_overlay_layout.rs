//! Port of Sources/UntypeMac/UntypeOverlayLayout.swift

use std::sync::{Mutex, MutexGuard, PoisonError};

use objc2_core_foundation::{CGFloat, CGPoint, CGRect, CGSize};
use untype_core::resolved_config::TranslationPolicy;
use untype_core::swift_compat;

/// Geometry of the push-to-talk overlay: fixed size, bottom-centred on the screen
/// under the mouse: the microphone trace with the R/T/A/C/I operator chips
/// under it. It carries no transcript text (dictated text goes straight to the
/// focused control), so its size never changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UntypeOverlayLayout {
    pub width: CGFloat,
    pub height: CGFloat,
    pub bottom_offset: CGFloat,
}

impl Default for UntypeOverlayLayout {
    /// The default arguments of the Swift initializer.
    fn default() -> Self {
        Self::new(274.0, 84.0, 46.0)
    }
}

impl UntypeOverlayLayout {
    pub const fn new(width: CGFloat, height: CGFloat, bottom_offset: CGFloat) -> Self {
        Self { width, height, bottom_offset }
    }

    /// Swift `panelFrame(in:)`. A screen's visible frame never has a
    /// negative size, which `midX` and `minY` would turn around.
    pub fn panel_frame(&self, visible_frame: CGRect) -> CGRect {
        let mid_x = visible_frame.origin.x + visible_frame.size.width / 2.0;
        CGRect::new(
            CGPoint::new(mid_x - self.width / 2.0, visible_frame.origin.y + self.bottom_offset),
            CGSize::new(self.width, self.height),
        )
    }
}

/// The operators [`UntypeOverlaySummary`] is made from (the labelled
/// arguments of the Swift initializer).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UntypeOverlayOperators<'a> {
    pub refine: bool,
    pub translate: bool,
    pub ask: bool,
    pub followup: bool,
    pub selection: bool,
    pub alternative: bool,
    pub screenshot: bool,
    pub clipboard: bool,
    pub focused_input: bool,
    pub translation_policy: &'a str,
}

/// What a dictation will do with the operators as they are now, in plain
/// words: shown in the overlay's tray so the letter chips need no decoding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UntypeOverlaySummary {
    /// What happens to the words ("Refines and translates to English").
    pub action: String,
    /// What goes in besides the voice, and where the result goes
    /// ("With selection → typed at cursor, copied").
    pub detail: String,
}

impl UntypeOverlaySummary {
    pub fn new(operators: &UntypeOverlayOperators<'_>) -> Self {
        let &UntypeOverlayOperators { refine, translate, ask, .. } = operators;
        let language = match TranslationPolicy::from_raw(operators.translation_policy) {
            Some(TranslationPolicy::ToEnglish) => "English",
            Some(TranslationPolicy::ToGreek) => "Greek",
            _ => "the other language",
        };
        let mut action = if ask {
            let mut action = "Answers your question".to_string();
            if translate {
                action.push_str(&format!(" in {language}"));
            }
            if operators.followup {
                action.push_str(", continuing the chat");
            }
            action
        } else if refine && translate {
            format!("Refines and translates to {language}")
        } else if refine {
            "Refines your words".to_string()
        } else if translate {
            format!("Translates to {language}")
        } else {
            "Types exactly what you say".to_string()
        };
        if operators.alternative && (ask || refine || translate) {
            action.push_str(" · alt model");
        }

        let mut inputs: Vec<&str> = Vec::new();
        if operators.selection {
            inputs.push("selection");
        }
        if operators.screenshot {
            inputs.push("screenshot");
        }
        let mut outputs: Vec<&str> = Vec::new();
        if operators.focused_input {
            outputs.push("typed at cursor");
        }
        if operators.clipboard {
            outputs.push("copied");
        }
        let output =
            if outputs.is_empty() { "shown in the untype window only".to_string() } else { outputs.join(", ") };
        let detail = if inputs.is_empty() {
            format!("{}{}", swift_compat::prefix(&output, 1).to_uppercase(), swift_compat::drop_first(&output, 1))
        } else {
            format!("With {} → {output}", inputs.join(" + "))
        };
        Self { action, detail }
    }
}

struct Ring {
    ring: Vec<f32>,
    total: i64,
    decimation: i64,
    pending: f32,
    pending_count: i64,
    last_append_time: f64,
    last_chunk_points: i64,
}

/// Recent microphone samples for the push-to-talk oscilloscope. PCM16 mono
/// chunks are averaged down to `POINTS_PER_SECOND` points (a gentle low-pass that
/// keeps voice fundamentals) and kept in a ring of `duration` seconds.
/// Thread-safe: chunks arrive on the audio path, the overlay reads at 60 fps.
pub struct UntypeWaveformBuffer {
    state: Mutex<Ring>,
}

impl Default for UntypeWaveformBuffer {
    /// Swift `UntypeWaveformBuffer()`: one second.
    fn default() -> Self {
        Self::new(1.0)
    }
}

impl UntypeWaveformBuffer {
    pub const POINTS_PER_SECOND: f64 = 2_000.0;

    pub fn new(duration: f64) -> Self {
        let points = ((duration * Self::POINTS_PER_SECOND) as i64).max(64) as usize;
        Self {
            state: Mutex::new(Ring {
                ring: vec![0.0; points],
                total: 0,
                decimation: 8,
                pending: 0.0,
                pending_count: 0,
                last_append_time: 0.0,
                last_chunk_points: 0,
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Ring> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn configure(&self, sample_rate: i64) {
        self.lock().decimation = ((sample_rate as f64 / Self::POINTS_PER_SECOND).round() as i64).max(1);
    }

    pub fn clear(&self) {
        let mut state = self.lock();
        state.ring.fill(0.0);
        state.total = 0;
        state.pending = 0.0;
        state.pending_count = 0;
        state.last_chunk_points = 0;
    }

    /// Swift `append(pcm:at:)`.
    pub fn append(&self, pcm: &[u8], time: f64) {
        let mut guard = self.lock();
        let state = &mut *guard;
        let before = state.total;
        for sample in pcm.chunks_exact(2) {
            state.pending += f32::from(i16::from_le_bytes([sample[0], sample[1]])) / 32_768.0;
            state.pending_count += 1;
            // PORT-NOTE: as in Swift, a decimation lowered below the count
            // already pending is not reached again until `clear`.
            if state.pending_count == state.decimation {
                let place = (state.total % state.ring.len() as i64) as usize;
                state.ring[place] = state.pending / state.decimation as f32;
                state.total += 1;
                state.pending = 0.0;
                state.pending_count = 0;
            }
        }
        state.last_chunk_points = state.total - before;
        state.last_append_time = time;
    }

    /// The `count` most recent points, delayed by one chunk and advanced by
    /// the time since that chunk arrived, so the trace scrolls continuously
    /// instead of jumping once per audio buffer.
    ///
    /// Swift `window(count:at:)`.
    pub fn window(&self, count: i64, time: f64) -> Vec<f32> {
        let state = self.lock();
        let capacity = state.ring.len() as i64;
        let count = count.min(capacity - state.last_chunk_points - 1);
        if count <= 0 {
            return Vec::new();
        }
        let advance = (state.last_chunk_points as f64)
            .min((time - state.last_append_time).max(0.0) * Self::POINTS_PER_SECOND);
        let end = state.total - state.last_chunk_points + advance as i64;
        (0..count)
            .map(|offset| {
                let position = end - count + offset;
                if position < 0 { 0.0 } else { state.ring[(position % capacity) as usize] }
            })
            .collect()
    }
}

/// Oscilloscope scaling for the push-to-talk pill.
pub enum UntypeWaveform {}

impl UntypeWaveform {
    /// Swift `gain(forPeak:)` with the default target (0.92) and maximum
    /// gain (14).
    pub fn gain(peak: f32) -> f32 {
        Self::gain_with(peak, 0.92, 14.0)
    }

    /// Gain that brings the window's peak to `target` height, capped so
    /// silence stays a small ripple instead of amplified noise.
    pub fn gain_with(peak: f32, target: f32, max_gain: f32) -> f32 {
        max_gain.min(target / peak.max(target / max_gain))
    }

    /// Exponential smoothing per frame: quick to lower the gain when the
    /// voice gets louder (no clipping), slower to raise it again.
    pub fn smoothed(previous: f32, target: f32, elapsed: f64) -> f32 {
        let dt = elapsed.clamp(0.0, 0.1) as f32;
        let rate: f32 = if target < previous { 25.0 } else { 4.0 };
        previous + (target - previous) * (1.0 - (-rate * dt).exp())
    }
}
