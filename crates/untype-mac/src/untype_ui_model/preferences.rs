//! Settings the views change (Swift lines 1062–1141, 1609–1671).

use untype_core::untype_error::UntypeError;
use untype_core::voice_filter::VoiceFilterPreferences;

use super::UntypeUIModel;
use crate::hands_free_punctuation::HandsFreePreferences;
use crate::selection_hotkey::PushToActChoice;
use crate::untype_ui_settings::{MacSound, 
    MeetingPreferences, UntypeOverlayPosition, UntypeUISettings, UntypeUISettingsPatch, UntypeUISettingsStore,
};

/// The parameters of Swift's `updateLayout(…)`, all nil by default.
#[derive(Clone, Debug, Default)]
pub struct UntypeUILayoutPatch {
    pub window_width: Option<f64>,
    pub window_height: Option<f64>,
    pub monitor_sidebar_expanded: Option<bool>,
    pub settings_expanded: Option<bool>,
    pub selected_monitor_tab: Option<String>,
    pub selected_events_filter: Option<String>,
    pub compact_window: Option<bool>,
    pub appearance: Option<String>,
    pub overlay_always_visible: Option<bool>,
}

impl UntypeUIModel {
    /// `do { try change() } catch { appendEvent(…) }`.
    fn or_warn(&self, change: impl FnOnce() -> Result<(), UntypeError>) {
        if let Err(error) = change() {
            self.append_event(&format!("diagnostic.warning: {error}"));
        }
    }

    /// `settings = try settings.merged(patch)`, then
    /// `try UntypeUISettingsStore.save(settings)`.
    pub(super) fn merge_and_save(&self, patch: UntypeUISettingsPatch) -> Result<(), UntypeError> {
        let merged = self.settings().merged(&patch)?;
        self.publish(|state| state.settings = merged.clone());
        UntypeUISettingsStore::save(&merged)
    }

    pub fn update(&self, patch: UntypeUISettingsPatch) {
        self.or_warn(|| {
            let previous = self.settings();
            let next = previous.merged(&patch)?.refreshing_credential_status();
            self.publish(|state| state.settings = next.clone());
            UntypeUISettingsStore::save(&next)?;
            if UntypeUISettings::hotkey_monitor_configuration_changed(&previous, &next) {
                self.configure_hotkey_monitor();
            }
            self.apply_runtime_operator_changes(&previous, &next);
            self.reconcile_hotkey_warm_session(!is_protocol_switch_only_change(&previous, &next));
            self.with_overlay(|overlay| overlay.refresh_operators());
            self.append_event("config.saved: settings updated");
            Ok(())
        });
    }

    pub fn update_layout(&self, layout: UntypeUILayoutPatch) {
        self.or_warn(|| {
            let always_visible_changed = layout.overlay_always_visible.is_some();
            self.merge_and_save(UntypeUISettingsPatch {
                window_width: layout.window_width,
                window_height: layout.window_height,
                monitor_sidebar_expanded: layout.monitor_sidebar_expanded,
                settings_expanded: layout.settings_expanded,
                selected_monitor_tab: layout.selected_monitor_tab,
                selected_events_filter: layout.selected_events_filter,
                compact_window: layout.compact_window,
                appearance: layout.appearance,
                overlay_always_visible: layout.overlay_always_visible,
                ..UntypeUISettingsPatch::default()
            })?;
            self.with_overlay(|overlay| {
                overlay.refresh_theme();
                if always_visible_changed {
                    overlay.apply_always_visible();
                }
            });
            Ok(())
        });
    }

    /// The pin on an overlay chip: pinned chips are the ones the idle
    /// overlay shows at rest.
    pub fn toggle_pinned_operator(&self, letter: &str) {
        let mut pinned = self.read(|state| state.settings.pinned_operators.clone());
        match pinned.iter().position(|pinned| pinned == letter) {
            Some(index) => {
                pinned.remove(index);
            }
            None => pinned.push(letter.to_string()),
        }
        self.or_warn(|| {
            self.merge_and_save(UntypeUISettingsPatch { pinned_operators: Some(pinned), ..Default::default() })?;
            self.with_overlay(|overlay| overlay.refresh_operators());
            Ok(())
        });
    }

    /// Settings → Speech → Only my voice. The warm push-to-talk session is
    /// restarted so the next turn uses the new values.
    pub fn set_voice_filter_preferences(&self, voice_filter: VoiceFilterPreferences) {
        self.or_warn(|| {
            let is_on = voice_filter.is_on();
            self.merge_and_save(UntypeUISettingsPatch { voice_filter: Some(voice_filter), ..Default::default() })?;
            self.append_event(&format!("config.saved: only my voice {}", if is_on { "on" } else { "off" }));
            self.align_voice_filter(0);
            Ok(())
        });
    }

    /// Settings → Push-to-Talk → Hands-free. Nothing is reconfigured; the
    /// next hands-free turn uses the new values.
    pub fn set_hands_free_preferences(&self, hands_free: HandsFreePreferences) {
        self.or_warn(|| {
            self.merge_and_save(UntypeUISettingsPatch { hands_free: Some(hands_free), ..Default::default() })?;
            self.append_event("config.saved: hands-free settings");
            Ok(())
        });
    }

    /// Settings → Meetings. Nothing else is
    /// reconfigured; the next meeting uses the new values.
    pub fn set_meeting_preferences(&self, meeting: MeetingPreferences) {
        self.or_warn(|| {
            self.merge_and_save(UntypeUISettingsPatch { meeting: Some(meeting), ..Default::default() })?;
            self.with_overlay(|overlay| overlay.refresh_operators());
            self.update_meeting_microphone_mute();
            self.append_event("config.saved: meeting recording settings");
            Ok(())
        });
    }

    /// Saves where the user dragged the overlay (nil: back to the default
    /// place). Layout only: nothing is reconfigured.
    pub fn set_overlay_position(&self, position: Option<UntypeOverlayPosition>) {
        self.or_warn(|| {
            let line = match &position {
                Some(position) => format!("set to {},{}", position.x as i64, position.y as i64),
                None => "reset".to_string(),
            };
            self.merge_and_save(UntypeUISettingsPatch {
                reset_overlay_position: Some(position.is_none()),
                overlay_position: position,
                ..Default::default()
            })?;
            self.append_event(&format!("config.saved: overlay position {line}"));
            Ok(())
        });
    }

    /// Settings → General → Reset: the overlay goes back to the bottom
    /// centre.
    pub fn reset_overlay_position(&self) {
        self.with_overlay(|overlay| overlay.reset_position());
    }

    /// Saves the Push-to-Act choices so the pop-up opens with them next
    /// time. They are Push-to-Act's own and never touch the push-to-talk
    /// operators, so nothing is reconfigured and the warm session stays.
    pub(super) fn remember_push_to_act_choice(&self, choice: &PushToActChoice) {
        let preferences = choice.preferences();
        if self.read(|state| state.settings.push_to_act.as_ref() == Some(&preferences)) {
            return;
        }
        self.or_warn(|| {
            self.merge_and_save(UntypeUISettingsPatch { push_to_act: Some(preferences), ..Default::default() })?;
            self.append_event("config.saved: push-to-act choices remembered");
            Ok(())
        });
    }
}

/// Swift lines 3646–3665.
fn is_protocol_switch_only_change(previous: &UntypeUISettings, next: &UntypeUISettings) -> bool {
    previous.provider == next.provider
        && previous.model == next.model
        && previous.languages == next.languages
        && previous.sample_rate == next.sample_rate
        && previous.endpoint_detection == next.endpoint_detection
        && previous.quick_close == next.quick_close
        && previous.protocol_mode == next.protocol_mode
        && previous.translation_policy == next.translation_policy
        && previous.llm_enabled == next.llm_enabled
        && previous.llm_provider == next.llm_provider
        && previous.llm_model == next.llm_model
        && previous.voice_commands == next.voice_commands
        && previous.alt_llm_provider == next.alt_llm_provider
        && previous.alt_llm_model == next.alt_llm_model
        && previous.alt2_llm_provider == next.alt2_llm_provider
        && previous.alt2_llm_model == next.alt2_llm_model
        && previous.hotkey_enabled == next.hotkey_enabled
        && previous.hotkey == next.hotkey
        // The microphone of a session is made with or without the remover.
        && removes_mac_sound(previous) == removes_mac_sound(next)
}

fn removes_mac_sound(settings: &UntypeUISettings) -> bool {
    settings.sound_while_dictating() == MacSound::Remove
}
