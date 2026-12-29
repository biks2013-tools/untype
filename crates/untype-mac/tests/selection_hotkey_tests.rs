//! Port of Tests/UntypeMacTests/SelectionHotkeyTests.swift
//!
//! The tests of the protocol controller need the feature `runtime`.
#![cfg(feature = "data")]

mod data_support;
#[cfg(feature = "runtime")]
mod runtime_support;

use data_support::{merged, remove_setting, text};
use untype_core::resolved_config::TranslationPolicy;
use untype_core::protocol_state_machine::OperatorKey;
use untype_mac::selection_hotkey::{PushToActChoice, PushToActModel, SelectionHotkeyPlan};
use untype_mac::untype_turn_context::SelectionRole;
use untype_mac::untype_ui_settings::{UntypeUISettings, UntypeUISettingsPatch, UntypeUISettingsStore};

#[test]
fn selection_hotkey_needs_refine_translate_or_ask() {
    assert_eq!(SelectionHotkeyPlan::operators(&UntypeUISettings::default()), None);
    let clipboard_only =
        merged(UntypeUISettingsPatch { clipboard: Some(true), selection: Some(true), ..Default::default() });
    assert_eq!(SelectionHotkeyPlan::operators(&clipboard_only), None);
}

#[test]
fn selection_hotkey_operators_keep_the_active_ones_and_replace_the_selection() {
    let settings = merged(UntypeUISettingsPatch {
        refine: Some(true),
        translate: Some(true),
        focused_input: Some(false),
        alternative: Some(true),
        selection_role: text(SelectionRole::Context.as_str()),
        ..Default::default()
    });
    let operators = SelectionHotkeyPlan::operators(&settings).unwrap();

    assert!(operators.refine);
    assert!(operators.translate);
    assert!(operators.alternative);
    assert!(!operators.ask);
    assert!(operators.selection);
    assert!(operators.input);
    assert_eq!(SelectionHotkeyPlan::turn_context("x", None).selection_role(), SelectionRole::Material);
}

fn selection_hotkey(enabled: Option<bool>, hotkey: Option<&str>) -> UntypeUISettingsPatch {
    UntypeUISettingsPatch {
        selection_hotkey_enabled: enabled,
        selection_hotkey: hotkey.map(str::to_string),
        ..Default::default()
    }
}

#[test]
fn selection_hotkey_settings_default_on_and_round_trip() {
    assert!(UntypeUISettings::default().selection_hotkey_enabled);
    assert_eq!(UntypeUISettings::default().selection_hotkey, "Control+Option+`");

    let temp = tempfile::tempdir().unwrap();
    let changed = merged(selection_hotkey(Some(false), Some("ctrl+shift+space")));
    assert_eq!(changed.selection_hotkey, "Control+Shift+Space");
    UntypeUISettingsStore::save_with(&changed, temp.path()).unwrap();
    let loaded = UntypeUISettingsStore::load_with(temp.path()).unwrap();
    assert!(!loaded.selection_hotkey_enabled);
    assert_eq!(loaded.selection_hotkey, "Control+Shift+Space");

    remove_setting(temp.path(), "selectionHotkeyEnabled");
    remove_setting(temp.path(), "selectionHotkey");
    let older = UntypeUISettingsStore::load_with(temp.path()).unwrap();
    assert!(older.selection_hotkey_enabled);
    assert_eq!(older.selection_hotkey, UntypeUISettings::DEFAULT_SELECTION_HOTKEY);
}

#[test]
fn the_left_shift_is_a_modifier_of_the_selection_hotkey_alone() {
    let changed = merged(selection_hotkey(None, Some("ctrl+left shift+`")));
    assert_eq!(changed.selection_hotkey, "Control+LeftShift+`");
    let base = UntypeUISettings::default();
    let push_to_talk = |hotkey: &str| UntypeUISettingsPatch { hotkey: Some(hotkey.to_string()), ..Default::default() };
    assert!(base.merged(&push_to_talk("Control+LeftShift+Space")).is_err());
    // One Shift is enough, and either side of push-to-talk's Shift is push-to-talk's.
    assert!(base.merged(&selection_hotkey(None, Some("Shift+LeftShift+A"))).is_err());
    let with_shift = base.merged(&push_to_talk("Control+Shift+Space")).unwrap();
    assert!(with_shift.merged(&selection_hotkey(None, Some("Control+LeftShift+Space"))).is_err());
}

#[test]
fn push_to_ask_is_off_until_it_has_a_hotkey_and_is_kept() {
    let ask = |hotkey: &str| UntypeUISettingsPatch { ask_hotkey: Some(hotkey.to_string()), ..Default::default() };
    let base = UntypeUISettings::default();
    assert_eq!(base.ask_hotkey, None);
    let temp = tempfile::tempdir().unwrap();
    UntypeUISettingsStore::save_with(&base, temp.path()).unwrap();
    let file = std::fs::read_to_string(UntypeUISettingsStore::path_with(temp.path())).unwrap();
    assert!(!file.contains("askHotkey"), "a file as the Swift app writes it");

    let with_ask = base.merged(&ask("ctrl+lshift+`")).unwrap();
    assert_eq!(with_ask.ask_hotkey.as_deref(), Some(UntypeUISettings::DEFAULT_ASK_HOTKEY));
    assert!(UntypeUISettings::hotkey_monitor_configuration_changed(&base, &with_ask));
    UntypeUISettingsStore::save_with(&with_ask, temp.path()).unwrap();
    assert_eq!(UntypeUISettingsStore::load_with(temp.path()).unwrap(), with_ask);
    assert_eq!(with_ask.merged(&ask("")).unwrap(), base);

    // Neither push-to-talk's keys nor Push-to-Act's.
    assert!(base.merged(&ask(" ")).is_err());
    assert!(base.merged(&ask(&base.hotkey)).is_err());
    assert!(base.merged(&ask(&base.selection_hotkey)).is_err());
}

#[test]
fn selection_hotkey_must_differ_from_the_push_to_talk_hotkey() {
    let base = UntypeUISettings::default();
    assert!(base.merged(&selection_hotkey(None, Some("Control+`"))).is_err());
    let hotkey = UntypeUISettingsPatch { hotkey: text("Option+Control+`"), ..Default::default() };
    assert!(base.merged(&hotkey).is_err());
    assert!(base.merged(&selection_hotkey(None, Some("Control+Option"))).is_err());
    let disabled = merged(selection_hotkey(Some(false), Some("Control+`")));
    assert!(!disabled.selection_hotkey_enabled);
}

#[test]
fn selection_hotkey_changes_reconfigure_the_hotkey_monitor() {
    let base = UntypeUISettings::default();
    let toggled = merged(selection_hotkey(Some(false), None));
    let rebound = merged(selection_hotkey(None, Some("Control+Shift+`")));
    assert!(UntypeUISettings::hotkey_monitor_configuration_changed(&base, &toggled));
    assert!(UntypeUISettings::hotkey_monitor_configuration_changed(&base, &rebound));
}

#[test]
fn push_to_act_choice_starts_from_the_settings_and_changes_only_the_run() {
    let settings = merged(UntypeUISettingsPatch {
        refine: Some(true),
        alternative: Some(true),
        translation_policy: text(TranslationPolicy::ToEnglish.as_str()),
        ..Default::default()
    });
    let mut choice = PushToActChoice::new(&settings, true, false);
    assert!(choice.refine && !choice.translate && !choice.ask);
    assert!(choice.alternative());
    assert_eq!(choice.translation_policy, TranslationPolicy::ToEnglish);

    let toggled = ["T", "l", "r", "x"].map(|key| choice.toggle(key));
    assert_eq!(toggled, [true, true, true, false]);
    choice.cycle_translation_policy();
    let operators = choice.operators().unwrap();
    assert!(!operators.refine && operators.translate && !operators.alternative);
    assert!(operators.selection && operators.input);
    assert_eq!(choice.translation_policy, TranslationPolicy::ToGreek);
    // The saved settings are untouched.
    assert!(settings.refine && !settings.translate && settings.alternative);

    assert!(choice.toggle("t"));
    assert!(!choice.can_run());
    assert_eq!(choice.operators(), None);

    // Picking a language turns Translate on.
    choice.select_translation(TranslationPolicy::ToGreek);
    assert!(choice.translate && choice.can_run());
    assert!(choice.operators().unwrap().translate);
}

#[test]
fn push_to_act_choice_keeps_the_alternative_off_when_none_is_configured() {
    let settings =
        merged(UntypeUISettingsPatch { refine: Some(true), alternative: Some(true), ..Default::default() });
    let mut choice = PushToActChoice::new(&settings, false, false);
    assert!(!choice.alternative());
    assert!(!choice.toggle("l"));
    assert!(!choice.operators().unwrap().alternative);
}

#[test]
fn push_to_act_choice_picks_among_the_configured_models() {
    let settings = merged(UntypeUISettingsPatch { refine: Some(true), ..Default::default() });
    let mut choice = PushToActChoice::new(&settings, true, true);
    assert_eq!(choice.model(), PushToActModel::Primary);
    assert_eq!(
        choice.available_models(),
        [PushToActModel::Primary, PushToActModel::Alternative, PushToActModel::Alternative2]
    );

    // L cycles primary → alternative → alternative 2 → primary.
    let seen = [(); 3].map(|()| {
        choice.toggle("l");
        choice.model()
    });
    assert_eq!(seen, [PushToActModel::Alternative, PushToActModel::Alternative2, PushToActModel::Primary]);

    assert!(choice.select(PushToActModel::Alternative2));
    assert!(choice.operators().unwrap().alternative);

    // Only the second alternative configured: L goes straight to it.
    let mut only_second = PushToActChoice::new(&settings, false, true);
    assert!(only_second.toggle("l"));
    assert_eq!(only_second.model(), PushToActModel::Alternative2);
    assert!(!only_second.select(PushToActModel::Alternative));
}

#[test]
fn push_to_act_remembers_its_own_choices_separately_from_push_to_talk() {
    let temp = tempfile::tempdir().unwrap();
    // Push-to-talk: refine on, opposite translation.
    let settings = merged(UntypeUISettingsPatch { refine: Some(true), ..Default::default() });
    let mut choice = PushToActChoice::new(&settings, true, true);
    assert!(choice.refine && !choice.translate);

    // The user picks translate → Greek with the second alternative.
    choice.toggle("r");
    choice.select_translation(TranslationPolicy::ToGreek);
    choice.select(PushToActModel::Alternative2);
    let remembered = settings
        .merged(&UntypeUISettingsPatch { push_to_act: Some(choice.preferences()), ..Default::default() })
        .unwrap();
    UntypeUISettingsStore::save_with(&remembered, temp.path()).unwrap();
    let loaded = UntypeUISettingsStore::load_with(temp.path()).unwrap();

    // Next time the pop-up opens with those choices…
    let next = PushToActChoice::new(&loaded, true, true);
    assert!(!next.refine && next.translate);
    assert_eq!(next.translation_policy, TranslationPolicy::ToGreek);
    assert_eq!(next.model(), PushToActModel::Alternative2);
    // …while the push-to-talk operators are untouched.
    assert!(loaded.refine && !loaded.translate);
    assert_eq!(loaded.translation_policy, TranslationPolicy::Opposite.as_str());

    // A remembered model that is no longer configured opens as the primary.
    let without_second = PushToActChoice::new(&loaded, true, false);
    assert_eq!(without_second.model(), PushToActModel::Primary);
    assert!(without_second.translate && without_second.translation_policy == TranslationPolicy::ToGreek);
}

#[cfg(feature = "runtime")]
mod protocol_controller {
    use std::sync::Arc;

    use untype_core::resolved_config::{InteractionMode, OperatorState, TranslationPolicy};
    use untype_mac::focused_input_delivery::FocusedInputDeliveryResult;
    use untype_mac::selection_hotkey::SelectionHotkeyPlan;
    use untype_mac::untype_ui_settings::UntypeUISettingsPatch;
    use untype_mac::voice_agent_protocol_controller::{ProtocolLLMClients, VoiceAgentProtocolController};

    use super::data_support::merged;
    use super::runtime_support::{Collected, MockRefiner, markers, no_renderer, output, ready, writer};

    fn selection_controller(
        operators: OperatorState,
        selected_text: &str,
        primary: ProtocolLLMClients,
        alternative: Option<ProtocolLLMClients>,
        delivered: &Collected<String>,
    ) -> VoiceAgentProtocolController {
        let delivered = delivered.clone();
        VoiceAgentProtocolController::new(
            InteractionMode::Hybrid,
            no_renderer(),
            &markers(&[]),
            operators,
            TranslationPolicy::Opposite,
        )
        .with_writer(writer(&output()))
        .with_refiner(primary.refiner)
        .with_translator(primary.translator)
        .with_composite_refine_translator(primary.composite_refine_translator)
        .with_asker(primary.asker)
        .with_alternative_llm(alternative)
        .with_ask_user_prompt_template("Request: {text}")
        .with_turn_context(Some(Arc::new(SelectionHotkeyPlan::turn_context(selected_text, None))))
        .with_ask_selection_template("Selected: {selection}")
        .with_focused_input_writer(Some(Arc::new(move |text| {
            delivered.append(text);
            ready(Ok(FocusedInputDeliveryResult::success("test")))
        })))
    }

    #[tokio::test]
    async fn selection_hotkey_refines_the_selection_and_delivers_the_result() {
        let settings = merged(UntypeUISettingsPatch { refine: Some(true), ..Default::default() });
        let refiner = MockRefiner::reply("Polished text.");
        let delivered = Collected::new();
        let controller = selection_controller(
            SelectionHotkeyPlan::operators(&settings).unwrap(),
            "ehm the the polished text",
            ProtocolLLMClients { refiner: Some(refiner.clone()), ..Default::default() },
            None,
            &delivered,
        );

        controller.start_session().unwrap();
        let summary = controller.submit_without_dictation().await.unwrap().unwrap();

        assert_eq!(refiner.calls(), ["ehm the the polished text"]);
        assert_eq!(delivered.values(), ["Polished text."]);
        assert_eq!(summary.focused_input.unwrap().ok, Some(true));
    }

    #[tokio::test]
    async fn selection_hotkey_asks_about_the_selection_with_the_alternative_llm() {
        let settings =
            merged(UntypeUISettingsPatch { ask: Some(true), alternative: Some(true), ..Default::default() });
        let primary = MockRefiner::reply("primary");
        let alternative = MockRefiner::reply("alternative answer");
        let delivered = Collected::new();
        let controller = selection_controller(
            SelectionHotkeyPlan::operators(&settings).unwrap(),
            "summarise me",
            ProtocolLLMClients { asker: Some(primary.clone()), ..Default::default() },
            Some(ProtocolLLMClients { asker: Some(alternative.clone()), ..Default::default() }),
            &delivered,
        );

        controller.start_session().unwrap();
        controller.submit_without_dictation().await.unwrap();

        assert!(primary.calls().is_empty());
        assert_eq!(alternative.calls().len(), 1);
        assert!(alternative.calls()[0].contains("Selected: summarise me"));
        assert_eq!(delivered.values(), ["alternative answer"]);
    }
}

/// Not in Swift: the shortcuts after a tap of the hotkey.
#[test]
fn the_shortcuts_after_the_hotkey_are_its_modifiers_with_the_letters_until_others_are_chosen() {
    use untype_mac::turn_shortcuts::{TurnShortcut, TurnShortcutChoices};
    use untype_mac::untype_hotkey_descriptor::operator_key_for_hotkey_key;
    let [refine, ask, translate] =
        [OperatorKey::Refine, OperatorKey::Ask, OperatorKey::Translate].map(TurnShortcut::Operator);
    let base = UntypeUISettings::default();
    let choose = |settings: &UntypeUISettings, shortcut, keys: &str| {
        let choices = settings.choosing_turn_shortcut(shortcut, keys);
        settings.merged(&UntypeUISettingsPatch { turn_shortcuts: Some(choices), ..Default::default() })
    };
    let with_hotkey = |hotkey: &str| base.merged(&UntypeUISettingsPatch { hotkey: text(hotkey), ..Default::default() }).unwrap();
    let all: Vec<String> = TurnShortcut::ALL.into_iter().map(|shortcut| base.turn_shortcut(shortcut)).collect();
    assert_eq!(all.join(" "), "Control+R Control+T Control+A Control+F Control+S Control+L Control+W Control+X Control+C Control+I Command+,");
    // The letters are those of the held hotkey.
    for shortcut in TurnShortcut::ALL {
        let TurnShortcut::Operator(key) = shortcut else { continue };
        assert_eq!(operator_key_for_hotkey_key(shortcut.letter().unwrap()), Some(key));
    }
    // They follow the hotkey, and give way to it.
    assert_eq!(with_hotkey("Command+Option+J").turn_shortcut(refine), "Command+Option+R");
    assert_eq!(with_hotkey("F5").turn_shortcut(refine), "");
    assert_eq!(with_hotkey("Control+A").turn_shortcut(ask), "");

    // Chosen, written as every hotkey, and off.
    let chosen = choose(&choose(&base, refine, " ctrl + e ").unwrap(), translate, "").unwrap();
    assert_eq!((chosen.turn_shortcut(refine).as_str(), chosen.turn_shortcut(translate).as_str()), ("Control+E", ""));
    assert_eq!(chosen.held_operator_keys(), [("Control+E".to_string(), OperatorKey::Refine)]);
    assert!(UntypeUISettings::hotkey_monitor_configuration_changed(&base, &chosen));
    // One operator takes the usual keys of another.
    let taken = choose(&base, refine, "Control+T").unwrap();
    assert_eq!((taken.turn_shortcut(refine).as_str(), taken.turn_shortcut(translate).as_str()), ("Control+T", ""));
    // The usual keys are no choice: they go on following the hotkey.
    assert_eq!(choose(&chosen, refine, "Control+R").unwrap().turn_shortcuts.unwrap().0.len(), 1);
    assert_eq!(choose(&base, refine, "Control+R").unwrap(), base);
    // All back.
    let usual = UntypeUISettingsPatch { turn_shortcuts: Some(TurnShortcutChoices::default()), ..Default::default() };
    assert_eq!(chosen.merged(&usual).unwrap(), base);

    // Refused: a letter that would be typed, the hotkeys, the same twice, an unknown name.
    for keys in ["E", "Shift+E", "Control+", "Control+`", base.selection_hotkey.as_str()] {
        assert!(choose(&base, refine, keys).is_err(), "{keys}");
    }
    assert!(choose(&chosen, ask, "Control+E").is_err());
    let unknown = TurnShortcutChoices([("nope".to_string(), "Control+E".to_string())].into());
    assert!(base.merged(&UntypeUISettingsPatch { turn_shortcuts: Some(unknown), ..Default::default() }).is_err());

    // In the file: nothing until something is chosen.
    let temp = tempfile::tempdir().unwrap();
    for (settings, is_written) in [(&base, false), (&chosen, true)] {
        UntypeUISettingsStore::save_with(settings, temp.path()).unwrap();
        let file = std::fs::read_to_string(UntypeUISettingsStore::path_with(temp.path())).unwrap();
        assert_eq!(file.contains("turnShortcuts"), is_written);
        assert_eq!(UntypeUISettingsStore::load_with(temp.path()).unwrap(), *settings);
    }
}

/// Not in Swift: the hotkey of "Only my voice".
#[test]
fn the_voice_hotkey_has_usual_keys_that_give_way_and_can_be_none() {
    let base = UntypeUISettings::default();
    let voice = |settings: &UntypeUISettings, keys: &str| {
        settings.merged(&UntypeUISettingsPatch { voice_hotkey: text(keys), ..Default::default() })
    };
    assert_eq!(base.voice_hotkey_keys().as_deref(), Some("Control+."));
    let written = |settings: &UntypeUISettings| serde_json::to_value(settings).unwrap().get("voiceHotkey").cloned();
    assert_eq!(written(&base), None, "the file is as the Swift app writes it");
    let chosen = voice(&base, "control+shift+m").unwrap();
    assert_eq!(chosen.voice_hotkey_keys().as_deref(), Some("Control+Shift+M"));
    assert_eq!(written(&chosen), Some("Control+Shift+M".into()));
    assert!(UntypeUISettings::hotkey_monitor_configuration_changed(&base, &chosen));
    let none = voice(&base, " ").unwrap();
    assert_eq!((none.voice_hotkey_keys(), none.voice_hotkey.as_deref()), (None, Some("")));
    // Another hotkey is not taken over, and one that took the usual keys keeps them.
    assert!(voice(&base, &base.hotkey).unwrap_err().to_string().contains("must differ from the push-to-talk hotkey"));
    let taken = base.merged(&UntypeUISettingsPatch { selection_hotkey: text("Control+."), ..Default::default() });
    assert_eq!(taken.unwrap().voice_hotkey_keys(), None);
    assert!(voice(&base, "Control+Nonsense").is_err());
}
