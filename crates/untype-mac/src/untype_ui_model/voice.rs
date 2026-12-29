//! Only my voice: learning the user's voice (Swift lines 1477–1607).

use std::sync::Arc;

use tokio::sync::oneshot;
use untype_core::resolved_config::STTProvider;
use untype_core::voice_filter::{SonioxVoiceFilterMode, VoiceFilterEvent, VoiceSample, VoiceSampleStore};
use untype_core::voice_judge::{self, VoiceJudge, VoiceProfile};

use super::UntypeUIModel;
use super::collaborators::UntypeUINotice;
use crate::hotkey_session_control::UntypeUISessionOwner;
use crate::voice_model::CoreMLVoiceModel;
use crate::voice_profile::{VoiceProfileStore, learned_status, make_judge, teach};

/// `work` on a thread of its own; its result can be awaited anywhere.
fn in_background<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> oneshot::Receiver<T> {
    let (done, result) = oneshot::channel();
    std::thread::spawn(move || drop(done.send(work())));
    result
}

impl UntypeUIModel {
    /// Seconds untype listens to learn the user's voice.
    pub const VOICE_LEARN_SECONDS: i64 = 8;
    /// The same for the judge on the Mac, which learns from more.
    pub const VOICE_TEACH_SECONDS: i64 = 30;

    pub fn voice_learn_seconds() -> i64 {
        if CoreMLVoiceModel::is_bundled() { Self::VOICE_TEACH_SECONDS } else { Self::VOICE_LEARN_SECONDS }
    }

    /// Makes the judge for the taught voices, away from the main thread; the
    /// warm session then restarts with it.
    pub(super) fn prepare_voice_judge(&self) {
        let path = VoiceProfileStore::path();
        if !CoreMLVoiceModel::is_bundled() || !path.exists() {
            return;
        }
        let made = in_background(move || {
            let profile = VoiceProfileStore::load(&path)?;
            Ok::<_, String>((make_judge(&profile)?, profile))
        });
        let model_box = self.model_box();
        self.main.task(async move {
            let made = made.await;
            if let Some(model) = model_box.model() {
                match made.unwrap_or_else(|_| Err("it ended unexpectedly".to_string())) {
                    Ok((judge, profile)) => model.use_voice_judge(judge, &profile),
                    Err(message) => {
                        model.append_event(&format!("diagnostic.warning: [untype] only my voice: {message}"));
                    }
                }
            }
        });
    }

    fn use_voice_judge(&self, judge: Option<Arc<VoiceJudge>>, profile: &VoiceProfile) {
        let taught = (profile.voices.len(), profile.voices.iter().map(|voice| voice.seconds).sum::<f64>());
        self.inner().voice_judge = judge;
        self.publish(|state| state.taught_voices = taught);
        self.append_event(&format!(
            "diagnostic.info: [untype] only my voice: {} taught, {:.0} s of speech",
            if taught.0 == 1 { "1 voice".to_string() } else { format!("{} voices", taught.0) },
            taught.1
        ));
        self.align_voice_filter(0);
    }

    /// The hotkey of "Only my voice": on, or off again. With a taught voice it
    /// counts from the next word on, also within a dictation.
    pub fn toggle_only_my_voice(&self, source: &str) {
        let (mut preferences, is_soniox, has_sample) = self.read(|state| {
            let is_soniox = state.settings.provider == STTProvider::Soniox.as_str();
            (state.settings.voice_filter, is_soniox, state.voice_sample.is_some())
        });
        let is_on = !preferences.is_on();
        let has_judge = self.inner().voice_judge.is_some();
        let problem = if !is_soniox {
            Some("Only my voice works with Soniox")
        } else if !has_judge && !has_sample {
            Some("Add your voice first: Settings → Speech")
        } else {
            None
        };
        if let Some(problem) = problem.filter(|_| is_on) {
            self.show_passing_notice(problem, 3.0);
            return;
        }
        self.append_event(&format!("diagnostic.info: [untype] only my voice hotkey ({source})"));
        preferences.enabled = Some(is_on);
        self.set_voice_filter_preferences(preferences);
        let is_in_turn = !has_judge && self.is_hotkey_pressed();
        self.show_passing_notice(
            match (is_on, is_in_turn) {
                (true, false) => "Only my voice: on",
                (false, false) => "Only my voice: off",
                (true, true) => "Only my voice: on from the next dictation",
                (false, true) => "Only my voice: off from the next dictation",
            },
            1.5,
        );
    }

    /// A notice that gives the overlay back to the dictation it interrupts.
    fn show_passing_notice(&self, text: &str, seconds: f64) {
        if !self.is_hotkey_pressed() {
            self.show_notice(UntypeUINotice::new(text).with_seconds(seconds));
            return;
        }
        // It would end by hiding the overlay: longer than it is needed.
        self.show_notice(UntypeUINotice::new(text).with_seconds(seconds + 5.0));
        let (system, model_box) = (self.system.clone(), self.model_box());
        self.main.task(async move {
            system.sleep(seconds).await;
            // A turn that ended meanwhile has shown its own phase.
            if let Some(model) = model_box.model().filter(|model| model.is_hotkey_pressed()) {
                model.with_overlay(|overlay| overlay.show("recording"));
            }
        });
    }

    /// Settings → Speech → Forget: the taught voices are deleted.
    pub fn forget_taught_voices(&self) {
        if let Err(error) = std::fs::remove_file(VoiceProfileStore::path())
            && error.kind() != std::io::ErrorKind::NotFound
        {
            self.set_voice_learn_status(format!("The taught voices could not be deleted: {error}"));
            return;
        }
        self.set_voice_learn_status("The taught voices are deleted.");
        self.use_voice_judge(None, &VoiceProfileStore::empty());
    }

    /// Adds the voice just heard to the taught ones.
    fn teach_voice(&self, samples: Vec<f32>) {
        self.set_voice_learn_status("Learning your voice…");
        let path = VoiceProfileStore::path();
        let made = in_background(move || {
            let (profile, voice) = teach(&samples, jiff::Timestamp::now().to_string(), &path)?;
            Ok::<_, String>((make_judge(&profile)?, profile, voice))
        });
        let model_box = self.model_box();
        self.main.task(async move {
            let made = made.await;
            let Some(model) = model_box.model() else {
                return;
            };
            match made.unwrap_or_else(|_| Err("Learning ended unexpectedly. Try again.".to_string())) {
                Ok((judge, profile, voice)) => {
                    model.use_voice_judge(judge, &profile);
                    model.show_notice(UntypeUINotice::new("Voice learned").with_seconds(2.0));
                    model.finish_voice_learning(&learned_status(&voice));
                }
                Err(message) => model.finish_voice_learning(&message),
            }
        });
    }

    /// The voice sample on disk; a file that cannot be read counts as not
    /// learned (the session start says so in the event log).
    pub(super) fn saved_voice_sample() -> Option<VoiceSample> {
        VoiceSampleStore::load().ok().flatten()
    }

    fn set_voice_learn_status(&self, status: impl Into<String>) {
        let status = status.into();
        self.publish(|state| state.voice_learn_status = status);
    }

    fn is_voice_learn_pending(&self) -> bool {
        self.read(|state| state.voice_learn_pending)
    }

    /// Listens now, for a few seconds, to take a sample of the user's
    /// voice: a push-to-talk turn untype starts and ends itself, whose text is
    /// not delivered anywhere.
    pub fn learn_voice_level(&self) {
        if self.is_voice_learn_pending() {
            return;
        }
        let hotkey_enabled = self.read(|state| state.settings.hotkey_enabled);
        if !hotkey_enabled || self.session_owner() == Some(UntypeUISessionOwner::Manual) || self.is_hotkey_pressed() {
            self.set_voice_learn_status(if hotkey_enabled {
                "Finish the current dictation or session first, then press Learn."
            } else {
                "Enable push-to-talk first (Settings → Push-to-Talk)."
            });
            return;
        }
        self.publish(|state| state.voice_learn_pending = true);
        self.set_voice_learn_status("Preparing…");
        self.append_event("diagnostic.info: [untype] only my voice: learning your voice");
        self.align_voice_filter(0);
        let (system, model_box) = (self.system.clone(), self.model_box());
        self.main.task(async move {
            // The warm session restarts in learning mode first.
            let mut ready = false;
            for _ in 0..40 {
                system.sleep(0.25).await;
                let Some(model) = model_box.model().filter(|model| model.is_voice_learn_pending()) else {
                    return;
                };
                let inner = model.inner();
                if inner.session_voice_filter == Some(SonioxVoiceFilterMode::Learn)
                    && inner.published.capture_state == "warm"
                    && inner.runtime.is_some()
                    && !inner.published.hotkey_pressed
                {
                    ready = true;
                    break;
                }
            }
            let Some(model) = model_box.model() else {
                return;
            };
            if !ready {
                model.finish_voice_learning("Could not start listening. Try again.");
                return;
            }
            model.start_hotkey_session("voice-learn");
            let what = if CoreMLVoiceModel::is_bundled() { "speak or read aloud, without stopping" } else { "read a sentence aloud now" };
            for left in (1..=Self::voice_learn_seconds()).rev() {
                model.set_voice_learn_status(format!("Listening: {what}… {left}"));
                system.sleep(1.0).await;
            }
            model.set_voice_learn_status("Measuring…");
            if model.is_hotkey_pressed() {
                model.discard_hotkey_session("voice-learn");
            }
            // The sample arrives when the stream has stopped.
            system.sleep(5.0).await;
            if model.is_voice_learn_pending() && !model.read(|state| state.voice_learn_status.starts_with("Learning")) {
                model.finish_voice_learning("No speech was heard. Try again.");
            }
        });
    }

    fn finish_voice_learning(&self, status: &str) {
        self.publish(|state| state.voice_learn_pending = false);
        self.set_voice_learn_status(status);
        self.append_event(&format!("diagnostic.info: [untype] only my voice: {status}"));
        self.align_voice_filter(0);
    }

    /// How the next session treats other voices; nil: all are transcribed.
    pub(super) fn wanted_voice_filter(&self) -> Option<SonioxVoiceFilterMode> {
        let (judge, switch) = {
            let inner = self.inner();
            (inner.voice_judge.clone(), inner.voice_switch.clone())
        };
        switch.set(self.read(|state| state.settings.voice_filter.is_on()));
        self.read(|state| {
            if state.settings.provider != STTProvider::Soniox.as_str() {
                return None;
            }
            if state.voice_learn_pending {
                return Some(SonioxVoiceFilterMode::Learn);
            }
            let is_on = state.settings.voice_filter.is_on();
            // Also while it is off, so that it can be switched on in the
            // middle of a dictation; the provider then hears of nothing.
            if let Some(judge) = &judge
                && (is_on || state.settings.sample_rate == voice_judge::SAMPLE_RATE)
            {
                return Some(SonioxVoiceFilterMode::Judge { judge: judge.clone(), labels: is_on, switch: switch.clone() });
            }
            if !is_on {
                return None;
            }
            state.voice_sample.clone().map(|sample| SonioxVoiceFilterMode::Filter { sample })
        })
    }

    /// Restarts the warm push-to-talk session when it was built for another
    /// voice-filter mode; never during a turn.
    pub(super) fn align_voice_filter(&self, attempt: i64) {
        let wanted = self.wanted_voice_filter();
        let (due, idle) = {
            let inner = self.inner();
            (
                inner.session_owner == Some(UntypeUISessionOwner::Hotkey)
                    && inner.runtime.is_some()
                    && inner.session_voice_filter != wanted,
                !inner.published.hotkey_pressed
                    && !inner.runtime_stop_in_flight
                    && inner.published.capture_state == "warm",
            )
        };
        if !due {
            return;
        }
        if idle {
            self.recycle_warm_session();
            return;
        }
        if attempt >= 120 {
            return;
        }
        let (system, model_box) = (self.system.clone(), self.model_box());
        self.main.task(async move {
            system.sleep(0.5).await;
            if let Some(model) = model_box.model() {
                model.align_voice_filter(attempt + 1);
            }
        });
    }

    pub(super) fn handle_voice_filter_event(&self, event: VoiceFilterEvent) {
        match event {
            VoiceFilterEvent::Summary(text) => self.append_event(&format!("diagnostic.info: [untype] {text}")),
            VoiceFilterEvent::LearnAudio { pcm, sample_rate } => {
                if self.is_voice_learn_pending() && CoreMLVoiceModel::is_bundled() && sample_rate == voice_judge::SAMPLE_RATE {
                    self.inner().learn_audio = Some(voice_judge::samples(&pcm));
                }
            }
            VoiceFilterEvent::Preview(text) => {
                self.inner().voice_preview.clone_from(&text);
                if !text.is_empty() && self.is_hotkey_pressed() {
                    self.publish(|state| {
                        state.latest_transcript.clone_from(&text);
                        state.timeline.update_partial(&text);
                    });
                }
            }
            VoiceFilterEvent::Judged { mine, doubtful, dropped } => {
                self.append_event(&format!(
                    "diagnostic.info: [untype] only my voice: {mine} words yours, {doubtful} kept in doubt, {dropped} of others dropped"
                ));
                if dropped > 0 && mine + doubtful == 0 {
                    self.show_passing_notice("Another voice: not written", 1.5);
                }
            }
            VoiceFilterEvent::JudgeFailed(message) => {
                self.append_event(&format!("diagnostic.warning: [untype] only my voice: {message}; the words are kept"));
            }
            VoiceFilterEvent::Learned { sample, words } => {
                if !self.is_voice_learn_pending() {
                    return;
                }
                if let Err(error) = VoiceSampleStore::save(&sample) {
                    self.finish_voice_learning(&format!("The voice sample could not be saved: {error}"));
                    return;
                }
                let heard = self.inner().learn_audio.take();
                let seconds = format!("{:.1}", sample.seconds());
                self.publish(|state| state.voice_sample = Some(sample));
                self.append_event(&format!(
                    "diagnostic.info: [untype] only my voice: a {seconds} s sample of your voice was saved (from {words} pieces of words)"
                ));
                if let Some(heard) = heard {
                    self.teach_voice(heard);
                    return;
                }
                self.show_notice(UntypeUINotice::new("Voice learned").with_seconds(2.0));
                self.finish_voice_learning(&format!("Learned: a {seconds} s sample of your voice is saved."));
            }
            VoiceFilterEvent::NotLearned { words } => {
                if !self.is_voice_learn_pending() {
                    return;
                }
                self.finish_voice_learning(&if words > 0 {
                    format!("Too little speech was heard ({words} pieces). Read a full sentence and try again.")
                } else {
                    "No speech was heard. Check the microphone and try again.".to_string()
                });
            }
        }
    }
}
