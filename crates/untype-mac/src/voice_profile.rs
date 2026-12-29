//! The voices the user taught untype: `~/.tool-agents/untype/voice-profile.json`,
//! readable by the user only (plan-002; not in the Swift app). It holds
//! numbers from which the speech cannot be heard again, and never leaves the
//! Mac.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use untype_core::swift_compat;
use untype_core::untype_home::untype_home_directory;
use untype_core::voice_judge::{LearnedVoice, LearningProblem, SECONDS_TO_LEARN, VoiceJudge, VoiceModel, VoiceProfile};

use crate::voice_model::{CoreMLVoiceModel, MODEL_NAME, strangers};

/// More would not tell more; the oldest one goes first.
pub const MOST_VOICES: usize = 8;
/// Below this the microphone is better turned up.
const QUIET_DB: f64 = -42.0;

pub enum VoiceProfileStore {}

impl VoiceProfileStore {
    pub fn path() -> PathBuf {
        untype_home_directory().join(".tool-agents/untype/voice-profile.json")
    }

    /// The saved profile; an empty one when nothing was taught.
    pub fn load(path: &Path) -> Result<VoiceProfile, String> {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Self::empty()),
            Err(error) => return Err(format!("the taught voices cannot be read: {error}")),
        };
        let profile: VoiceProfile =
            serde_json::from_slice(&bytes).map_err(|error| format!("the taught voices cannot be read: {error}"))?;
        if profile.model != MODEL_NAME {
            return Err("the taught voices belong to another voice model: teach them again".to_string());
        }
        Ok(profile)
    }

    pub fn empty() -> VoiceProfile {
        VoiceProfile { model: MODEL_NAME.to_string(), voices: Vec::new() }
    }

    pub fn save(profile: &VoiceProfile, path: &Path) -> Result<(), String> {
        let text = serde_json::to_vec(profile).map_err(|error| error.to_string())?;
        let write = || -> anyhow::Result<()> {
            swift_compat::create_directory(&swift_compat::deleting_last_path_component(path), true, None)?;
            // Never readable by others, not even for a moment.
            let part = path.with_extension("json.part");
            let _ = std::fs::remove_file(&part);
            {
                use std::io::Write as _;
                use std::os::unix::fs::OpenOptionsExt as _;
                let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&part)?;
                file.write_all(&text)?;
                file.sync_all()?;
            }
            Ok(std::fs::rename(&part, path)?)
        };
        write().map_err(|error| format!("the taught voices cannot be saved: {error}"))
    }
}

/// A judge for the profile, ready to answer; `None` when nothing was taught.
/// Takes a second or two: the model is loaded and tried once.
pub fn make_judge(profile: &VoiceProfile) -> Result<Option<Arc<VoiceJudge>>, String> {
    if profile.voices.is_empty() {
        return Ok(None);
    }
    let model = CoreMLVoiceModel::shared()?;
    let judge = VoiceJudge::new(model, profile.clone(), strangers()).ok_or("the taught voices cannot be used")?;
    let hum: Vec<f32> = (0..24_000).map(|at| (at as f32 * 0.05).sin() * 0.1).collect();
    judge.evidence(&hum)?;
    Ok(Some(Arc::new(judge)))
}

/// Adds the voice heard in `samples` to the profile on disk.
pub fn teach(samples: &[f32], learned_at: String, path: &Path) -> Result<(VoiceProfile, LearnedVoice), String> {
    let model = CoreMLVoiceModel::shared()?;
    teach_with(&*model, samples, learned_at, path)
}

#[doc(hidden)]
pub fn teach_with(
    model: &dyn VoiceModel,
    samples: &[f32],
    learned_at: String,
    path: &Path,
) -> Result<(VoiceProfile, LearnedVoice), String> {
    let voice = untype_core::voice_judge::learn(model, samples, learned_at).map_err(|problem| explain(&problem))?;
    let mut profile = VoiceProfileStore::load(path)?;
    profile.voices.push(voice.clone());
    let extra = profile.voices.len().saturating_sub(MOST_VOICES);
    profile.voices.drain(..extra);
    VoiceProfileStore::save(&profile, path)?;
    Ok((profile, voice))
}

fn explain(problem: &LearningProblem) -> String {
    match problem {
        LearningProblem::TooLittleSpeech { seconds } => format!(
            "Only {seconds:.0} s of speech were heard; at least {SECONDS_TO_LEARN:.0} are needed. Keep reading until the end."
        ),
        LearningProblem::TooQuiet { .. } => {
            "Almost nothing was heard. Turn up the microphone (System Settings → Sound → Input) and try again.".to_string()
        }
        LearningProblem::TooNoisy => "There was too much noise around you. Try again in a quieter moment.".to_string(),
        LearningProblem::SeveralVoices => {
            "More than one voice was heard. Try again when nobody else is speaking.".to_string()
        }
        LearningProblem::Model(message) => format!("The voice could not be learned: {message}"),
    }
}

/// What Settings say once a voice was learned.
pub fn learned_status(voice: &LearnedVoice) -> String {
    let quiet = if voice.level_db < QUIET_DB {
        " It was very quiet: turn up the microphone (System Settings → Sound → Input) and add your voice again."
    } else {
        " Add it again as you speak at other times (quietly, late at night, with a headset): a voice sounds different then."
    };
    format!("Learned from {:.0} s of speech.{quiet}", voice.seconds)
}
