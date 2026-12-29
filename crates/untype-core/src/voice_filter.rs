//! Port of Sources/UntypeCore/VoiceFilter.swift

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::swift_compat;
use crate::untype_error::UntypeError;
use crate::untype_home::untype_home_directory;
use crate::voice_judge::{VoiceJudge, VoiceSwitch};

/// Settings → Speech → Only my voice: dictation keeps the words of the
/// speaker whose voice matches the user's saved voice sample and drops
/// everyone else's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceFilterPreferences {
    /// The filter is wanted (nil: the default, off).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
}

impl VoiceFilterPreferences {
    pub fn new(enabled: Option<bool>) -> Self {
        Self { enabled }
    }

    pub fn is_on(&self) -> bool {
        self.enabled.unwrap_or(false)
    }
}

/// A few seconds of the user's voice (PCM16 little-endian mono). It is sent
/// at the start of every filtered stream, so the provider's speaker label of
/// the user is known: the label it gives the sample.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoiceSample {
    pub pcm: Vec<u8>,
    pub sample_rate: i64,
}

impl VoiceSample {
    /// How much of the user's speech is kept as the sample.
    pub const WANTED_SECONDS: f64 = 4.0;
    /// Less than this is not enough to name a speaker.
    pub const MINIMUM_SECONDS: f64 = 2.0;
    /// Silence sent after the sample, so its last word is not cut.
    pub const TRAILING_SILENCE_MS: i64 = 200;

    pub fn new(pcm: Vec<u8>, sample_rate: i64) -> Self {
        Self { pcm, sample_rate }
    }

    pub fn seconds(&self) -> f64 {
        (self.pcm.len() / 2) as f64 / self.sample_rate.max(1) as f64
    }

    /// The sample followed by the silence, as sent to the provider.
    pub fn lead(&self) -> Vec<u8> {
        let silence = self.sample_rate * Self::TRAILING_SILENCE_MS / 1000 * 2;
        let mut lead = self.pcm.clone();
        lead.resize(self.pcm.len() + silence as usize, 0);
        lead
    }

    /// Stream time at which the user's own audio starts.
    pub fn lead_ms(&self) -> i64 {
        self.lead().len() as i64 / 2 * 1000 / self.sample_rate.max(1)
    }
}

/// The saved voice sample: `~/.tool-agents/untype/voice-sample.wav`, readable
/// by the user only. It never leaves the Mac except as the start of a
/// filtered stream to the speech provider.
pub enum VoiceSampleStore {}

impl VoiceSampleStore {
    /// Swift `path()`.
    pub fn path() -> PathBuf {
        Self::path_with(&untype_home_directory())
    }

    /// Swift `path(home:)`.
    pub fn path_with(home: &Path) -> PathBuf {
        [".tool-agents", "untype", "voice-sample.wav"]
            .iter()
            .fold(home.to_path_buf(), |path, component| swift_compat::appending_path_component(&path, component))
    }

    /// Swift `load()`.
    pub fn load() -> anyhow::Result<Option<VoiceSample>> {
        Self::load_with(&Self::path())
    }

    /// Swift `load(from:)`. nil: no sample was learned yet.
    pub fn load_with(url: &Path) -> anyhow::Result<Option<VoiceSample>> {
        if !swift_compat::file_exists(url) {
            return Ok(None);
        }
        let data = swift_compat::read_data(url)?;
        let field16 = |offset: usize| u16::from_le_bytes([data[offset], data[offset + 1]]);
        let is_ours = data.len() > 44
            && &data[0..4] == b"RIFF"
            && &data[8..16] == b"WAVEfmt "
            && &data[36..40] == b"data"
            && field16(20) == 1
            && field16(22) == 1
            && field16(34) == 16;
        if !is_ours {
            return Err(UntypeError::invalid_configuration(format!(
                "The saved voice sample ({}) is not a file untype wrote. Learn your voice again (Settings → Speech → Learn).",
                swift_compat::path_string(url)
            ))
            .into());
        }
        let sample_rate = u32::from_le_bytes([data[24], data[25], data[26], data[27]]);
        Ok(Some(VoiceSample::new(data[44..].to_vec(), i64::from(sample_rate))))
    }

    /// Swift `save(_:)`.
    pub fn save(sample: &VoiceSample) -> anyhow::Result<()> {
        Self::save_with(sample, &Self::path())
    }

    /// Swift `save(_:to:)`.
    pub fn save_with(sample: &VoiceSample, url: &Path) -> anyhow::Result<()> {
        let mut data: Vec<u8> = Vec::with_capacity(44 + sample.pcm.len());
        data.extend_from_slice(b"RIFF");
        data.extend_from_slice(&((36 + sample.pcm.len()) as u32).to_le_bytes());
        data.extend_from_slice(b"WAVEfmt ");
        data.extend_from_slice(&16u32.to_le_bytes());
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&(sample.sample_rate as u32).to_le_bytes());
        data.extend_from_slice(&((sample.sample_rate * 2) as u32).to_le_bytes());
        data.extend_from_slice(&2u16.to_le_bytes());
        data.extend_from_slice(&16u16.to_le_bytes());
        data.extend_from_slice(b"data");
        data.extend_from_slice(&(sample.pcm.len() as u32).to_le_bytes());
        data.extend_from_slice(&sample.pcm);
        swift_compat::create_directory(&swift_compat::deleting_last_path_component(url), true, None)?;
        swift_compat::write_atomically(url, &data)?;
        swift_compat::set_posix_permissions(url, 0o600)?;
        Ok(())
    }
}

/// How the Soniox stream treats other people's voices.
#[derive(Clone, Debug)]
pub enum SonioxVoiceFilterMode {
    /// Keep the speaker of this voice sample, drop the others.
    Filter { sample: VoiceSample },
    /// Each phrase is judged on the Mac against the voices the user taught
    /// (`voice_judge.rs`; not in the Swift app). No sample is sent.
    /// `labels`: the provider is asked who speaks, which it is only when the
    /// filter is on as the stream begins; `switch` turns it on and off later.
    Judge { judge: Arc<VoiceJudge>, labels: bool, switch: VoiceSwitch },
    /// Learning the user's voice: the speaker who says the most is taken as
    /// the user and a sample of their speech is reported when the stream stops.
    Learn,
}

/// Two are equal when a stream made for one serves the other: the switch
/// can be turned in both.
impl PartialEq for SonioxVoiceFilterMode {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Filter { sample }, Self::Filter { sample: other }) => sample == other,
            (Self::Learn, Self::Learn) => true,
            (Self::Judge { judge, labels, .. }, Self::Judge { judge: other, labels: asked, .. }) => {
                judge == other && labels == asked
            }
            _ => false,
        }
    }
}

impl Eq for SonioxVoiceFilterMode {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VoiceFilterEvent {
    /// For the event log (no dictated text).
    Summary(String),
    /// A sample of the user's voice, cut from speech of `words` pieces of words.
    Learned { sample: VoiceSample, words: i64 },
    /// Everything heard while learning (PCM16), before `Learned` or
    /// `NotLearned` (not in the Swift app).
    LearnAudio { pcm: Vec<u8>, sample_rate: i64 },
    /// All that is heard and not known to be a stranger's, with what is not
    /// judged yet: for the eyes only, never delivered (`Judge` only).
    Preview(String),
    /// What the judge did with one utterance, in words (`Judge` only).
    Judged { mine: usize, doubtful: usize, dropped: usize },
    /// The judge failed; what it could not judge is kept (`Judge` only).
    JudgeFailed(String),
    /// Too little speech to learn from.
    NotLearned { words: i64 },
}

/// The loudness of the audio sent to the provider, by stream time, so a
/// recognised word can be measured from its start and end times.
#[derive(Clone, Debug)]
pub struct StreamLevelMeter {
    samples_per_frame: i64,
    /// Mean square of each frame (1.0 = full scale).
    frames: Vec<f32>,
    /// Index of `frames[0]` in the stream.
    first_frame: i64,
    pending_sum: f64,
    pending_samples: i64,
}

impl StreamLevelMeter {
    const FRAME_MS: i64 = 10;
    /// Five minutes: far longer than any word waits to be recognised.
    const KEPT_FRAMES: usize = 30_000;

    pub fn new(sample_rate: i64) -> Self {
        Self {
            samples_per_frame: (sample_rate * Self::FRAME_MS / 1000).max(1),
            frames: Vec::new(),
            first_frame: 0,
            pending_sum: 0.0,
            pending_samples: 0,
        }
    }

    /// PCM16 little-endian mono, as sent to the provider.
    pub fn append(&mut self, pcm: &[u8]) {
        for sample in pcm.chunks_exact(2) {
            let value = f64::from(i16::from_le_bytes([sample[0], sample[1]])) / 32768.0;
            self.pending_sum += value * value;
            self.pending_samples += 1;
            if self.pending_samples == self.samples_per_frame {
                self.frames.push((self.pending_sum / self.samples_per_frame as f64) as f32);
                self.pending_sum = 0.0;
                self.pending_samples = 0;
            }
        }
        if self.frames.len() > Self::KEPT_FRAMES + 3_000 {
            let drop = self.frames.len() - Self::KEPT_FRAMES;
            self.frames.drain(..drop);
            self.first_frame += drop as i64;
        }
    }

    /// The level between two stream times, in dBFS; nil when that audio is
    /// not (or no longer) known.
    pub fn level_db(&self, from_ms: i64, to_ms: i64) -> Option<f64> {
        let from = (from_ms / Self::FRAME_MS).max(self.first_frame) - self.first_frame;
        let to = ((to_ms + Self::FRAME_MS - 1) / Self::FRAME_MS - self.first_frame).min(self.frames.len() as i64);
        if to_ms <= from_ms || from >= to {
            return None;
        }
        let sum: f64 = self.frames[from as usize..to as usize].iter().fold(0.0, |sum, frame| sum + f64::from(*frame));
        Some(10.0 * (sum / (to - from) as f64 + 1e-12).log10())
    }
}

/// One piece of a recognised word with who said it and how loud it was.
#[derive(Clone, Debug, PartialEq)]
pub struct VoiceFilterToken {
    pub text: String,
    /// The provider's speaker label; nil when it gave none.
    pub speaker: Option<String>,
    /// nil: not measured (punctuation, or a piece without duration). Only
    /// reported in the event log; nothing is decided by loudness.
    pub level_db: Option<f64>,
    /// Where the piece starts in the stream; nil when the provider gave no time.
    pub start_ms: Option<i64>,
    /// The piece belongs to the voice sample sent ahead of the user's audio.
    pub from_sample: bool,
}

impl VoiceFilterToken {
    /// The Swift initializer with its defaulted parameters left out
    /// (`levelDb: nil`, `startMs: nil`, `fromSample: false`). All fields are
    /// public; set the others with struct update syntax.
    pub fn new(text: impl Into<String>, speaker: Option<String>) -> Self {
        Self { text: text.into(), speaker, level_db: None, start_ms: None, from_sample: false }
    }

    #[doc(hidden)]
    pub fn starts_word(&self) -> bool {
        swift_compat::first(&self.text).is_some_and(swift_compat::is_whitespace_character)
    }

    #[doc(hidden)]
    pub fn is_spoken(&self) -> bool {
        swift_compat::contains_letter_or_number(&self.text)
    }
}

/// Decides whose words are the user's: those of the speaker the provider
/// heard in the voice sample. Measured: two people at the same loudness are
/// told apart by the provider's speaker labels, not by level.
#[derive(Clone, Debug, PartialEq)]
pub struct UserSpeakerFilter {
    pub mode: SonioxVoiceFilterMode,
    /// Finished pieces of the voice sample, per speaker label.
    sample_speakers: HashMap<String, i64>,
    /// Loudness of the finished pieces of each speaker (for the log).
    levels: HashMap<String, Vec<f64>>,
    /// Finished spoken pieces per speaker, and where each speaker started.
    pieces: HashMap<String, i64>,
    first_start_ms: HashMap<String, i64>,
}

/// Swift `counts.max { ($0.value, $1.key) < ($1.value, $0.key) }?.key`: the
/// highest count, and of equal counts the label that sorts first.
fn most_frequent(counts: &HashMap<String, i64>) -> Option<String> {
    counts
        .iter()
        .max_by(|left, right| left.1.cmp(right.1).then_with(|| swift_compat::compare_strings(right.0, left.0)))
        .map(|(speaker, _)| speaker.clone())
}

impl UserSpeakerFilter {
    /// Pieces of words needed before a learned sample is trusted.
    pub const WORDS_TO_LEARN: i64 = 5;
    const KEPT_LEVELS: usize = 200;

    pub fn new(mode: SonioxVoiceFilterMode) -> Self {
        Self {
            mode,
            sample_speakers: HashMap::new(),
            levels: HashMap::new(),
            pieces: HashMap::new(),
            first_start_ms: HashMap::new(),
        }
    }

    /// A finished piece: it counts toward its speaker from now on.
    pub fn record(&mut self, token: &VoiceFilterToken) {
        let Some(speaker) = token.speaker.as_ref().filter(|_| token.is_spoken()) else {
            return;
        };
        if token.from_sample {
            *self.sample_speakers.entry(speaker.clone()).or_default() += 1;
            return;
        }
        *self.pieces.entry(speaker.clone()).or_default() += 1;
        if let Some(start) = token.start_ms {
            self.first_start_ms.entry(speaker.clone()).or_insert(start);
        }
        if let Some(level) = token.level_db {
            let levels = self.levels.entry(speaker.clone()).or_default();
            levels.push(level);
            if levels.len() > Self::KEPT_LEVELS {
                levels.drain(..levels.len() - Self::KEPT_LEVELS);
            }
        }
    }

    /// The user's speaker label, counting `pending` pieces (still being
    /// recognised) too; nil while it is not known.
    pub fn user_speaker(&self, pending: &[VoiceFilterToken]) -> Option<String> {
        let mut counts = match self.mode {
            SonioxVoiceFilterMode::Filter { .. } => self.sample_speakers.clone(),
            SonioxVoiceFilterMode::Learn | SonioxVoiceFilterMode::Judge { .. } => self.pieces.clone(),
        };
        let count_pending = match self.mode {
            // Until the sample is finished, its pieces in progress name the speaker.
            SonioxVoiceFilterMode::Filter { .. } => counts.is_empty(),
            SonioxVoiceFilterMode::Learn | SonioxVoiceFilterMode::Judge { .. } => true,
        };
        let only_sample = matches!(self.mode, SonioxVoiceFilterMode::Filter { .. });
        if count_pending {
            for token in pending.iter().filter(|token| (token.from_sample || !only_sample) && token.is_spoken()) {
                if let Some(speaker) = &token.speaker {
                    *counts.entry(speaker.clone()).or_default() += 1;
                }
            }
        }
        most_frequent(&counts)
    }

    /// `finished` and `pending` without the voice sample and without the
    /// pieces of other speakers. While the user's speaker is not known, or a
    /// piece has no speaker label, the piece is kept.
    pub fn kept(&self, finished: &[VoiceFilterToken], pending: &[VoiceFilterToken]) -> Vec<VoiceFilterToken> {
        let user = self.user_speaker(pending);
        finished
            .iter()
            .chain(pending)
            .filter(|token| {
                if token.from_sample {
                    return false;
                }
                match (&user, &token.speaker) {
                    (Some(user), Some(speaker)) => speaker == user,
                    _ => true,
                }
            })
            .cloned()
            .collect()
    }

    /// Learning: how many pieces the user said and where they started
    /// (Swift `(words: Int, firstStartMs: Int)?`).
    pub fn learned(&self) -> Option<(i64, i64)> {
        let user = self.user_speaker(&[])?;
        let start = *self.first_start_ms.get(&user)?;
        Some((self.pieces.get(&user).copied().unwrap_or(0), start))
    }

    /// What was kept and dropped, for the event log: numbers only. nil when
    /// nothing was said.
    pub fn summary(&self, finished: &[VoiceFilterToken]) -> Option<String> {
        fn words<'a>(tokens: impl Iterator<Item = &'a VoiceFilterToken>) -> usize {
            tokens.filter(|token| token.starts_word() && token.is_spoken()).count()
        }
        let spoken = || finished.iter().filter(|token| !token.from_sample);
        let spoken_words = words(spoken());
        if spoken_words == 0 {
            return None;
        }
        let user = self.user_speaker(&[]);
        let mut labels: Vec<&String> = self.pieces.keys().collect();
        labels.sort_by(|left, right| swift_compat::compare_strings(left, right));
        let speakers: Vec<String> = labels
            .into_iter()
            .map(|speaker| {
                let mut sorted = self.levels.get(speaker).cloned().unwrap_or_default();
                sorted.sort_by(f64::total_cmp);
                let level = match sorted.get(sorted.len() / 2) {
                    Some(median) => format!(" at {} dB", median.round() as i64),
                    None => String::new(),
                };
                match &user {
                    None => format!("speaker {speaker}{level}"),
                    Some(user) if speaker == user => format!("speaker {speaker} (you){level} kept"),
                    Some(_) => format!("speaker {speaker}{level} dropped"),
                }
            })
            .collect();
        let speakers = speakers.join("; ");
        let Some(user) = user else {
            return Some(format!(
                "only my voice: your voice sample was not recognised in this stream, nothing was dropped ({speakers})"
            ));
        };
        let dropped = words(spoken().filter(|token| token.speaker.as_ref().is_some_and(|speaker| *speaker != user)));
        Some(format!(
            "only my voice: about {} words kept, {dropped} dropped ({speakers})",
            spoken_words - dropped
        ))
    }
}
