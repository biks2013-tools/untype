//! Only my voice, decided on the Mac (plan-002; not in the Swift app).
//!
//! The provider's speaker labels alone are not trusted: they are given anew
//! in every stream, can be exchanged later in it, and nothing said whether
//! the voice under a label was the user's. Here each phrase is compared with
//! the voices the user has taught untype and with the voices of strangers.
//! A label only says which phrases belong together.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};

/// Audio of the only rate the voice model takes.
pub const SAMPLE_RATE: i64 = 16_000;
/// The model hears pieces of this length, this far apart.
const WINDOW: usize = 24_000;
const HOP: usize = 8_000;

/// Gives the print of a voice: a vector of length 1.
pub trait VoiceModel: Send + Sync {
    /// `samples`: `WINDOW` samples at `SAMPLE_RATE`.
    fn print(&self, samples: &[f32]) -> Result<Vec<f32>, String>;
}

/// One way the user speaks: by day, quietly, with a headset.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LearnedVoice {
    /// ISO 8601.
    pub learned_at: String,
    /// Of speech, without the pauses.
    pub seconds: f64,
    /// Of the speech, in dBFS.
    pub level_db: f64,
    /// Of its pieces, half a second apart.
    pub prints: Vec<Vec<f32>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VoiceProfile {
    /// The model the prints belong to: those of another cannot be compared.
    pub model: String,
    pub voices: Vec<LearnedVoice>,
}

/// Compares voices. Made for one profile: it has learned what tells this
/// user from the strangers. Shared by the sessions; it never changes.
pub struct VoiceJudge {
    model: Arc<dyn VoiceModel>,
    profile: VoiceProfile,
    weights: Vec<f64>,
    constant: f64,
}

/// Two are equal when they decide the same: a session is restarted when the
/// profile changed.
impl PartialEq for VoiceJudge {
    fn eq(&self, other: &Self) -> bool {
        self.profile == other.profile
    }
}

impl Eq for VoiceJudge {}

impl std::fmt::Debug for VoiceJudge {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "VoiceJudge({} voices)", self.profile.voices.len())
    }
}

fn likeness(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

/// To length 1; `None` for a vector of nothing.
fn unit(mut vector: Vec<f32>) -> Option<Vec<f32>> {
    let length = likeness(&vector, &vector).sqrt();
    if !length.is_finite() || length <= f32::EPSILON {
        return None;
    }
    vector.iter_mut().for_each(|value| *value /= length);
    Some(vector)
}

/// The pieces of a phrase the model hears; a short phrase is repeated.
fn windows(samples: &[f32]) -> Vec<Vec<f32>> {
    if samples.is_empty() {
        return Vec::new();
    }
    if samples.len() < WINDOW {
        return vec![samples.iter().copied().cycle().take(WINDOW).collect()];
    }
    let room = samples.len() - WINDOW;
    let count = ((room as f64 / HOP as f64).round() as usize + 1).max(1);
    (0..count)
        .map(|index| {
            let from = if count == 1 { 0 } else { room * index / (count - 1) };
            samples[from..from + WINDOW].to_vec()
        })
        .collect()
}

pub fn samples(pcm: &[u8]) -> Vec<f32> {
    pcm.chunks_exact(2).map(|pair| f32::from(i16::from_le_bytes([pair[0], pair[1]])) / 32768.0).collect()
}

fn decibels(samples: &[f32]) -> f64 {
    let sum: f64 = samples.iter().map(|sample| f64::from(*sample).powi(2)).sum();
    10.0 * (sum / samples.len().max(1) as f64 + 1e-12).log10()
}

/// How closely the judge follows what it was taught (scikit-learn's `C`).
const TRUST: f64 = 30.0;

/// Logistic regression by Newton's method, both sides weighing the same
/// however many they are. The weights, and the constant at the end.
#[doc(hidden)]
pub fn fit(mine: &[&[f32]], strangers: &[&[f32]]) -> Option<Vec<f64>> {
    let size = mine.first()?.len();
    let total = (mine.len() + strangers.len()) as f64;
    let rows: Vec<(&[f32], f64, f64)> = [(mine, 1.0), (strangers, 0.0)]
        .into_iter()
        .flat_map(|(side, is_mine)| {
            let weight = TRUST * total / (2.0 * side.len() as f64);
            side.iter().map(move |row| (*row, is_mine, weight))
        })
        .collect();
    if strangers.is_empty() || rows.iter().any(|(row, ..)| row.len() != size) {
        return None;
    }
    let value = |row: &[f32], at: usize| row.get(at).map_or(1.0, |value| f64::from(*value));
    let sum = |row: &[f32], weights: &[f64]| (0..=size).map(|at| value(row, at) * weights[at]).sum::<f64>();
    let loss = |weights: &[f64]| {
        let spread = weights[..size].iter().map(|weight| weight * weight).sum::<f64>() / 2.0;
        let errors = rows.iter().map(|(row, is_mine, weight)| {
            let sum = sum(row, weights);
            weight * (sum.max(0.0) - sum * is_mine + (-sum.abs()).exp().ln_1p())
        });
        spread + errors.sum::<f64>()
    };
    let mut weights = vec![0.0; size + 1];
    let mut best = loss(&weights);
    for _ in 0..100 {
        let mut slope: Vec<f64> = weights.clone();
        slope[size] = 0.0;
        // The lower half of the second derivative.
        let mut bend = vec![0.0; (size + 1) * (size + 1)];
        for at in 0..size {
            bend[at * (size + 1) + at] = 1.0;
        }
        bend[size * (size + 1) + size] = 1e-9;
        for (row, is_mine, weight) in &rows {
            let share = 1.0 / (1.0 + (-sum(row, &weights)).exp());
            let (error, curve) = (weight * (share - is_mine), weight * share * (1.0 - share));
            for at in 0..=size {
                let here = value(row, at);
                slope[at] += error * here;
                let scaled = curve * here;
                let line = &mut bend[at * (size + 1)..at * (size + 1) + at + 1];
                line.iter_mut().enumerate().for_each(|(to, bend)| *bend += scaled * value(row, to));
            }
        }
        if slope.iter().map(|slope| slope.abs()).fold(0.0, f64::max) < 1e-7 {
            break;
        }
        let step = solve(bend, slope, size + 1)?;
        // Shorter steps when the whole one leads too far.
        let mut length = 1.0;
        let next = loop {
            let next: Vec<f64> = weights.iter().zip(&step).map(|(weight, step)| weight - length * step).collect();
            let now = loss(&next);
            if now <= best {
                let gain = best - now;
                best = now;
                break (gain > best.abs() * 1e-13).then_some(next);
            }
            length /= 2.0;
            if length < 1e-6 {
                break None;
            }
        };
        match next {
            Some(next) => weights = next,
            None => break,
        }
    }
    weights.iter().all(|weight| weight.is_finite()).then_some(weights)
}

/// `matrix · x = side` for a symmetric matrix, by Cholesky.
fn solve(mut matrix: Vec<f64>, mut side: Vec<f64>, size: usize) -> Option<Vec<f64>> {
    for row in 0..size {
        for column in 0..=row {
            let (above, line) = matrix.split_at(row * size);
            let known: f64 = if row == column {
                line[..column].iter().map(|value| value * value).sum()
            } else {
                line[..column].iter().zip(&above[column * size..]).map(|(a, b)| a * b).sum()
            };
            let rest = matrix[row * size + column] - known;
            matrix[row * size + column] = if row == column {
                if rest <= 0.0 {
                    return None;
                }
                rest.sqrt()
            } else {
                rest / matrix[column * size + column]
            };
        }
    }
    for row in 0..size {
        let known: f64 = (0..row).map(|column| matrix[row * size + column] * side[column]).sum();
        side[row] = (side[row] - known) / matrix[row * size + row];
    }
    for row in (0..size).rev() {
        let known: f64 = (row + 1..size).map(|below| matrix[below * size + row] * side[below]).sum();
        side[row] = (side[row] - known) / matrix[row * size + row];
    }
    Some(side)
}

impl VoiceJudge {
    /// `None` when the profile has no voice, or one of another model. Takes
    /// a moment: it learns.
    pub fn new(model: Arc<dyn VoiceModel>, profile: VoiceProfile, strangers: &[Vec<f32>]) -> Option<Self> {
        let mine: Vec<&[f32]> = profile.voices.iter().flat_map(|voice| &voice.prints).map(Vec::as_slice).collect();
        let strangers: Vec<&[f32]> = strangers.iter().map(Vec::as_slice).collect();
        let mut weights = fit(&mine, &strangers)?;
        let constant = weights.pop()?;
        Some(Self { model, profile, weights, constant })
    }

    /// How much a phrase sounds like the user, about 0 when it could be
    /// either. The phrase is `samples` at `SAMPLE_RATE`.
    pub fn evidence(&self, samples: &[f32]) -> Result<f32, String> {
        let windows = windows(samples);
        if windows.is_empty() {
            return Err("no audio".to_string());
        }
        let count = windows.len() as f64;
        let mut sum = 0.0;
        for window in windows {
            let print = self.model.print(&window)?;
            let pairs = self.weights.iter().zip(&print);
            sum += self.constant + pairs.map(|(weight, value)| weight * f64::from(*value)).sum::<f64>();
        }
        Ok((sum / count) as f32)
    }
}

// MARK: - Learning

/// Why what was heard is not learned from.
#[derive(Clone, Debug, PartialEq)]
pub enum LearningProblem {
    TooLittleSpeech { seconds: f64 },
    TooQuiet { level_db: f64 },
    TooNoisy,
    /// Its pieces do not sound like one person.
    SeveralVoices,
    Model(String),
}

pub const SECONDS_TO_LEARN: f64 = 10.0;
/// Below this the microphone hears almost nothing.
const QUIETEST_DB: f64 = -58.0;
/// How far speech must stand above the room.
const LEAST_CONTRAST_DB: f64 = 12.0;
/// The least likeness of the pieces of one voice to their middle.
const LEAST_UNITY: f32 = 0.55;

/// The parts of `samples` where someone speaks, and how loud these are over
/// the rest.
fn speech(samples: &[f32]) -> (Vec<f32>, f64) {
    const FRAME: usize = 320;
    let levels: Vec<f64> = samples.chunks_exact(FRAME).map(decibels).collect();
    let mut sorted = levels.clone();
    sorted.sort_by(f64::total_cmp);
    let at = |share: f64| sorted.get((sorted.len() as f64 * share) as usize).copied().unwrap_or(-120.0);
    let (loud, room) = (at(0.9), at(0.1));
    // Pauses within words stay: a frame counts with its neighbours.
    let limit = (loud - 22.0).max(room + 6.0);
    let speaks: Vec<bool> = levels.iter().map(|level| *level > limit).collect();
    let mut found = Vec::new();
    for (index, frame) in samples.chunks_exact(FRAME).enumerate() {
        if speaks[index.saturating_sub(5)..(index + 6).min(speaks.len())].iter().any(|speaks| *speaks) {
            found.extend_from_slice(frame);
        }
    }
    (found, loud - room)
}

/// A voice from what the user read aloud.
pub fn learn(model: &dyn VoiceModel, heard: &[f32], learned_at: String) -> Result<LearnedVoice, LearningProblem> {
    let (speech, contrast) = speech(heard);
    let seconds = speech.len() as f64 / SAMPLE_RATE as f64;
    let level_db = decibels(&speech);
    let heard_db = decibels(heard);
    if heard_db < QUIETEST_DB || (!speech.is_empty() && level_db < QUIETEST_DB) {
        return Err(LearningProblem::TooQuiet { level_db: heard_db });
    }
    if contrast < LEAST_CONTRAST_DB {
        return Err(LearningProblem::TooNoisy);
    }
    if seconds < SECONDS_TO_LEARN {
        return Err(LearningProblem::TooLittleSpeech { seconds });
    }
    let prints: Vec<Vec<f32>> = windows(&speech)
        .iter()
        .map(|window| model.print(window))
        .collect::<Result<_, _>>()
        .map_err(LearningProblem::Model)?;
    let mut middle = vec![0.0; prints[0].len()];
    for print in &prints {
        middle.iter_mut().zip(print).for_each(|(sum, value)| *sum += value);
    }
    let print = unit(middle).ok_or_else(|| LearningProblem::Model("the voice model gave no print".to_string()))?;
    let unlike = prints.iter().filter(|piece| likeness(piece, &print) < LEAST_UNITY).count();
    if unlike * 4 > prints.len() {
        return Err(LearningProblem::SeveralVoices);
    }
    Ok(LearnedVoice { learned_at, seconds, level_db, prints })
}

// MARK: - Phrases

/// A piece of recognised text with its place in the stream.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub text: String,
    pub speaker: Option<String>,
    /// Start and end in ms; `None` for punctuation without a time.
    pub time: Option<(i64, i64)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Mine,
    /// Kept: it could not be told. Counted in the event log.
    Doubtful,
    NotMine,
    /// Still being said, too short to tell.
    Open,
}

/// Pieces that were said in one breath by one label.
#[derive(Clone, Debug, PartialEq)]
struct Phrase {
    pieces: std::ops::Range<usize>,
    speaker: Option<String>,
    time: Option<(i64, i64)>,
}

/// How a stream is cut into phrases and these are weighed. The usual values
/// are the ones measured (`voice_replay_tests.rs`).
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuning {
    /// Between two pieces of one phrase, at most. The provider gives each
    /// piece a moment of 60 ms, not its length: in fluent speech these
    /// moments are up to half a second apart.
    pub pause_ms: i64,
    pub longest_ms: i64,
    /// A phrase still being said is judged from this length on.
    pub enough_ms: i64,
    /// Sound taken along before the first moment and after the last one,
    /// never beyond the neighbours'.
    pub before_ms: i64,
    pub after_ms: i64,
    /// Evidence from here on speaks for the user.
    pub limit: f32,
    /// What was heard under the label before counts so much of its seconds,
    /// up to so many.
    pub memory: f32,
    pub memory_most: f32,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            pause_ms: 900,
            longest_ms: 4_000,
            enough_ms: 1_000,
            before_ms: 150,
            after_ms: 450,
            limit: 0.0,
            memory: 0.5,
            memory_most: 4.0,
        }
    }
}

/// So many of the last seconds under a label are remembered.
const MEMORY_SECONDS: f32 = 20.0;
const MOST_EVIDENCE: f32 = 6.0;
/// Audio kept to judge from: longer than any phrase waits for its text.
const KEPT_SECONDS: i64 = 120;

fn phrases(pieces: &[Piece], tuning: &Tuning) -> Vec<Phrase> {
    let mut phrases: Vec<Phrase> = Vec::new();
    for (index, piece) in pieces.iter().enumerate() {
        let Some((start, end)) = piece.time else {
            // Punctuation belongs to the words before it.
            match phrases.last_mut() {
                Some(phrase) => phrase.pieces.end = index + 1,
                None => phrases.push(Phrase { pieces: index..index + 1, speaker: piece.speaker.clone(), time: None }),
            }
            continue;
        };
        if let Some(phrase) = phrases.last_mut() {
            match phrase.time {
                None => {
                    phrase.pieces.end = index + 1;
                    phrase.time = Some((start, end));
                    phrase.speaker.clone_from(&piece.speaker);
                    continue;
                }
                Some((first, last))
                    if phrase.speaker == piece.speaker && start - last < tuning.pause_ms && end - first < tuning.longest_ms =>
                {
                    phrase.pieces.end = index + 1;
                    phrase.time = Some((first, end.max(last)));
                    continue;
                }
                Some(_) => {}
            }
        }
        phrases.push(Phrase { pieces: index..index + 1, speaker: piece.speaker.clone(), time: Some((start, end)) });
    }
    phrases
}

struct Heard {
    speaker: String,
    evidence: f32,
    seconds: f32,
}

/// "Only my voice" on or off, heard by a running stream at once.
#[derive(Clone, Debug, Default)]
pub struct VoiceSwitch(Arc<AtomicBool>);

impl VoiceSwitch {
    pub fn new(is_on: bool) -> Self {
        Self(Arc::new(AtomicBool::new(is_on)))
    }

    pub fn set(&self, is_on: bool) {
        self.0.store(is_on, Ordering::SeqCst);
    }

    pub fn is_on(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// Judges the phrases of one stream.
pub struct PhraseJudge {
    switch: VoiceSwitch,
    /// When it was switched: from which moment of the stream, and to what.
    switched: Mutex<Vec<(i64, bool)>>,
    judge: Arc<VoiceJudge>,
    tuning: Tuning,
    /// The audio of the stream from sample `first` on.
    audio: Mutex<(usize, Vec<i16>)>,
    state: Mutex<Memory>,
}

#[derive(Default)]
struct Memory {
    /// Phrases of the utterances that are done.
    heard: Vec<Heard>,
    /// The evidence of this utterance's phrases, by their times.
    known: Vec<((i64, i64), Option<f32>)>,
    /// The first failure of the model, to be told once.
    failure: Option<String>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl PhraseJudge {
    pub fn new(judge: Arc<VoiceJudge>) -> Self {
        Self::with_tuning(judge, Tuning::default())
    }

    /// Follows `switch`: what is said while it is off is everyone's.
    pub fn with_switch(mut self, switch: VoiceSwitch) -> Self {
        self.switched = Mutex::new(vec![(0, switch.is_on())]);
        self.switch = switch;
        self
    }

    /// Whether phrases said around `ms` are judged.
    fn is_on_at(&self, ms: i64) -> bool {
        let switched = lock(&self.switched);
        switched.iter().rev().find(|(from, _)| *from <= ms).is_none_or(|(_, is_on)| *is_on)
    }

    #[doc(hidden)]
    pub fn with_tuning(judge: Arc<VoiceJudge>, tuning: Tuning) -> Self {
        Self {
            switch: VoiceSwitch::new(true),
            switched: Mutex::new(vec![(0, true)]),
            judge,
            tuning,
            audio: Mutex::default(),
            state: Mutex::default(),
        }
    }

    /// PCM16 little-endian mono, as sent to the provider.
    pub fn append(&self, pcm: &[u8]) {
        let is_on = self.switch.is_on();
        let now = self.heard_ms();
        {
            let mut switched = lock(&self.switched);
            if switched.last().is_none_or(|(_, was_on)| *was_on != is_on) {
                switched.push((now, is_on));
            }
        }
        let mut audio = lock(&self.audio);
        let (first, kept) = &mut *audio;
        kept.extend(pcm.chunks_exact(2).map(|pair| i16::from_le_bytes([pair[0], pair[1]])));
        let most = (KEPT_SECONDS * SAMPLE_RATE) as usize;
        if kept.len() > most + most / 4 {
            let gone = kept.len() - most;
            kept.drain(..gone);
            *first += gone;
        }
    }

    fn heard_ms(&self) -> i64 {
        let audio = lock(&self.audio);
        (audio.0 + audio.1.len()) as i64 * 1000 / SAMPLE_RATE
    }

    fn sound(&self, (start, end): (i64, i64)) -> Vec<f32> {
        let audio = lock(&self.audio);
        let at = |ms: i64| ((ms.max(0) * SAMPLE_RATE / 1000) as usize).saturating_sub(audio.0).min(audio.1.len());
        let range = at(start)..at(end);
        audio.1.get(range).unwrap_or_default().iter().map(|sample| f32::from(*sample) / 32768.0).collect()
    }

    /// The evidence of one phrase alone; `None` when it cannot be judged.
    fn evidence(&self, time: (i64, i64)) -> Option<f32> {
        if let Some((_, known)) = lock(&self.state).known.iter().find(|(known, _)| *known == time) {
            return *known;
        }
        let evidence = match self.judge.evidence(&self.sound(time)) {
            Ok(evidence) => Some((evidence - self.tuning.limit).clamp(-MOST_EVIDENCE, MOST_EVIDENCE)),
            Err(message) => {
                lock(&self.state).failure.get_or_insert(message);
                None
            }
        };
        lock(&self.state).known.push((time, evidence));
        evidence
    }

    /// Whose each piece is. `is_over`: nothing more is said in this
    /// utterance. Takes the model's time: not for the main thread.
    pub fn verdicts(&self, pieces: &[Piece], is_over: bool) -> Vec<Verdict> {
        let heard_ms = self.heard_ms();
        let tuning = &self.tuning;
        let phrases = phrases(pieces, tuning);
        let mut verdicts = vec![Verdict::Open; pieces.len()];
        let mut now: Vec<Heard> = Vec::new();
        for (index, phrase) in phrases.iter().enumerate() {
            let Some(time) = phrase.time else {
                verdicts[phrase.pieces.clone()].fill(Verdict::Doubtful);
                continue;
            };
            if !self.is_on_at((time.0 + time.1) / 2) {
                verdicts[phrase.pieces.clone()].fill(Verdict::Mine);
                continue;
            }
            let is_closed = is_over || index + 1 < phrases.len() || heard_ms - time.1 >= tuning.pause_ms;
            if !is_closed && time.1 - time.0 < tuning.enough_ms {
                continue;
            }
            // Its sound, up to the neighbours'.
            let previous = index.checked_sub(1).and_then(|index| phrases[index].time);
            let next = phrases.get(index + 1).and_then(|phrase| phrase.time);
            let from = (time.0 - tuning.before_ms).max(previous.map_or(0, |time| time.1)).min(time.0);
            let to = (time.1 + tuning.after_ms).min(next.map_or(i64::MAX, |time| time.0)).max(time.1);
            let seconds = ((to - from) as f32 / 1000.0).clamp(0.3, 3.0);
            let verdict = match self.evidence((from, to)) {
                None => Verdict::Doubtful,
                Some(evidence) => {
                    let (memory, weight) = self.memory(&now, phrase.speaker.as_deref());
                    let all = (evidence * seconds + memory * weight) / (seconds + weight);
                    if let Some(speaker) = &phrase.speaker {
                        now.push(Heard { speaker: speaker.clone(), evidence, seconds });
                    }
                    if all > 0.0 { Verdict::Mine } else { Verdict::NotMine }
                }
            };
            verdicts[phrase.pieces.clone()].fill(verdict);
        }
        if is_over {
            let mut state = lock(&self.state);
            state.heard.append(&mut now);
            state.known.clear();
            // Only the last seconds of each label are looked at.
            let extra = state.heard.len().saturating_sub(400);
            state.heard.drain(..extra);
        }
        verdicts
    }

    /// What was heard under `speaker` lately, and how much it weighs.
    fn memory(&self, now: &[Heard], speaker: Option<&str>) -> (f32, f32) {
        let Some(speaker) = speaker else {
            return (0.0, 0.0);
        };
        let state = lock(&self.state);
        let (mut sum, mut seconds) = (0.0, 0.0);
        for heard in now.iter().rev().chain(state.heard.iter().rev()).filter(|heard| heard.speaker == speaker) {
            if seconds >= MEMORY_SECONDS {
                break;
            }
            sum += heard.evidence * heard.seconds;
            seconds += heard.seconds;
        }
        if seconds == 0.0 { (0.0, 0.0) } else { (sum / seconds, (seconds * self.tuning.memory).min(self.tuning.memory_most)) }
    }

    /// Why the model failed, once.
    pub fn take_failure(&self) -> Option<String> {
        lock(&self.state).failure.take()
    }
}
