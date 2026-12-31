//! Port of `pushToTalkPane` and `pushToActPane` (UntypeSettingsWindow.swift 700-770).

use untype_core::settings_deep_links::{UntypeSettingsDeepLink, UntypeSettingsDeepLinkPane};
use untype_mac::hands_free_punctuation::HandsFreePreferences;
use untype_mac::pane_scroll_memory::UntypeSettingsView;
use untype_mac::turn_shortcuts::TurnShortcut;
use untype_mac::untype_ui_settings::{MacSound, UntypeUISettings, UntypeUISettingsPatch};

use super::super::context::{PaneContext, Snapshot};
use super::super::form::{Field, FieldStyle, Item, Row, Section, button, field, labeled, picker, toggle};
use super::{permission_row, tone};

/// The hotkey as text beside its keys (706-715, 756-765). There is no key recorder: it is typed.
fn hotkey_row(key: &str, hotkey: &str, enabled: bool, changed: impl Fn(String) + 'static) -> Row {
    labeled(
        "Hotkey",
        vec![
            Item::Field(Field { style: FieldStyle::RoundedBorder(180), ..field(key, hotkey, enabled, changed) }),
            Item::Kbd(hotkey.to_string()),
        ],
    )
}

/// Not in the Swift app: the shortcuts after a tap of the hotkey (`turn_shortcuts`), one row for each that is offered.
fn turn_shortcuts(snapshot: &Snapshot, cx: &PaneContext) -> Section {
    let settings = snapshot.settings();
    let shaping = snapshot.can_reshape_session;
    let row = |shortcut: TurnShortcut| {
        let (keys, model) = (settings.turn_shortcut(shortcut), cx.model.clone());
        let changed = move |keys: String| {
            // The shown text comes back when editing begins and ends: only a change is a choice.
            let settings = model.settings();
            if settings.turn_shortcut(shortcut) != keys {
                let choices = settings.choosing_turn_shortcut(shortcut, &keys);
                model.update(UntypeUISettingsPatch { turn_shortcuts: Some(choices), ..Default::default() });
            }
        };
        let field = Field {
            style: FieldStyle::RoundedBorder(180),
            prompt: Some("Off".into()),
            ..field(&format!("ptt.after.{}", shortcut.name()), keys.as_str(), shaping, changed)
        };
        let shown = (!keys.is_empty()).then(|| Item::Kbd(keys.clone()));
        labeled(shortcut.title(), [Item::Field(field)].into_iter().chain(shown).collect())
    };
    let is_offered = |shortcut: &TurnShortcut| match shortcut {
        TurnShortcut::Operator(key) => settings.is_available(*key),
        TurnShortcut::Settings => true,
    };
    let mut rows: Vec<Row> = TurnShortcut::ALL.into_iter().filter(is_offered).map(row).collect();
    let usual = cx.update(|()| UntypeUISettingsPatch { turn_shortcuts: Some(Default::default()), ..Default::default() });
    let changed = shaping && settings.turn_shortcuts.is_some();
    rows.push(Row::Buttons(vec![button("ptt.afterUsual", "Restore Defaults", changed, move || usual(()))]));
    Section::new(
        Some("After a tap of the hotkey"),
        rows,
        Some("Tap the push-to-talk hotkey, then press one of these: it switches that operator on, or off again, for the dictation that runs. “Open Settings” opens this window, and discards the dictation if nothing was said yet. While a hands-free dictation runs the app in front does not get these keys; empty a field to leave its keys to the app. Until you choose others they are the modifiers of the hotkey with the letter of the operator.".into()),
    )
}

/// `handsFreeBinding(_:)` (479-488).
fn hands_free(cx: &PaneContext, change: impl Fn(&mut HandsFreePreferences, bool) + 'static) -> impl Fn(bool) + 'static {
    let model = cx.model.clone();
    move |value| {
        let mut hands_free = model.settings().hands_free;
        change(&mut hands_free, value);
        model.set_hands_free_preferences(hands_free);
    }
}

/// Not in the Swift app: what the Mac plays while the user dictates (the user's wish of 2026-12-30).
fn mac_sound(snapshot: &Snapshot, cx: &PaneContext) -> Section {
    let sound = snapshot.settings().sound_while_dictating();
    let mut rows = vec![picker(
        "ptt.macSound",
        "While I dictate",
        MacSound::ALL_CASES.iter().map(|sound| (sound.title().into(), sound.as_str().into())).collect(),
        sound.as_str(),
        snapshot.can_reshape_session,
        cx.update(|value| UntypeUISettingsPatch { mac_sound: Some(value), ..Default::default() }),
    )];
    if sound == MacSound::Remove {
        let (value, screen_tone) = UntypeSettingsView::screen_recording_in_meetings(snapshot.screen_recording_granted);
        rows.push(permission_row(
            "ptt.macSound.permission",
            "Screen & System Audio Recording",
            value,
            tone(screen_tone),
            UntypeSettingsDeepLink::url(UntypeSettingsDeepLinkPane::ScreenCapture),
            cx,
        ));
    }
    let caption = match sound {
        MacSound::Leave => "A video or music from the loudspeakers can end up in your text, mostly when it is louder than you or while you pause.",
        MacSound::Silence => "The Mac's volume goes to nothing from the press of the hotkey to its release, and back to where it was. What plays goes on unheard. Not while untype records a meeting, so that you miss nothing, and not on outputs without a volume of their own (some displays).",
        MacSound::Remove => "You go on hearing it: untype takes what the Mac plays out of what the microphone hears, as in meetings. It listens to the Mac's sound all the time push-to-talk is ready, and macOS shows that in the menu bar; nothing of it is kept or sent. Words said over a loud video can still be lost. The text comes about a tenth of a second later. People in the room are not removed.",
    };
    Section::new(Some("The Mac's sound"), rows, Some(caption.into()))
}

pub(super) fn push_to_talk_pane(snapshot: &Snapshot, cx: &PaneContext) -> Vec<Section> {
    let settings = snapshot.settings();
    let shaping = snapshot.can_reshape_session;
    let pressed = snapshot.state.hotkey_pressed;
    let model = cx.model.clone();
    let press = move || {
        // PORT-NOTE: Swift's closure reads `model.hotkeyPressed` when the button is pressed.
        if model.read(|state| state.hotkey_pressed) {
            model.stop_hotkey_session("ui-button");
        } else {
            model.start_hotkey_session("ui-button");
        }
    };
    vec![
        Section::new(
            None,
            vec![
                toggle("ptt.enabled", "Enable push-to-talk", settings.hotkey_enabled, shaping, cx.update(|value| {
                    UntypeUISettingsPatch { hotkey_enabled: Some(value), ..Default::default() }
                })),
                hotkey_row("ptt.hotkey", &settings.hotkey, shaping, cx.update(|value| {
                    UntypeUISettingsPatch { hotkey: Some(value), ..Default::default() }
                })),
            ],
            Some("Hold the hotkey to record and release to submit. Tap it to keep recording hands-free, then press Enter to type the text and send it, the hotkey to type it only, or Esc to discard.".into()),
        ),
        // Not in the Swift app: the user's wish of 2026-12-27.
        Section::new(
            Some("Push-to-ask"),
            vec![
                toggle("ptt.askEnabled", "Enable push-to-ask", settings.ask_hotkey.is_some(), shaping, cx.update(|value| {
                    let hotkey = if value { UntypeUISettings::DEFAULT_ASK_HOTKEY } else { "" };
                    UntypeUISettingsPatch { ask_hotkey: Some(hotkey.to_string()), ..Default::default() }
                })),
                hotkey_row(
                    "ptt.askHotkey",
                    settings.ask_hotkey.as_deref().unwrap_or(UntypeUISettings::DEFAULT_ASK_HOTKEY),
                    shaping && settings.ask_hotkey.is_some(),
                    // An empty text would switch it off: that is the switch's work.
                    cx.update(|value: String| UntypeUISettingsPatch {
                        ask_hotkey: Some(if value.is_empty() { " ".to_string() } else { value }),
                        ..Default::default()
                    }),
                ),
            ],
            Some("Works like push-to-talk, with Ask on for that turn alone: say a question and the model's answer is typed in the field. “LeftShift” means only the left Shift key. Needs push-to-talk to be enabled.".into()),
        ),
        mac_sound(snapshot, cx),
        turn_shortcuts(snapshot, cx),
        Section::new(
            Some("Hands-free (after a tap)"),
            vec![
                toggle(
                    "ptt.punctuates",
                    "I end the sentences",
                    settings.hands_free.user_punctuates.unwrap_or(false),
                    true,
                    hands_free(cx, |preferences, value| preferences.user_punctuates = Some(value)),
                ),
                toggle(
                    "ptt.pause",
                    "Full stop after a long pause",
                    settings.hands_free.period_after_pause.unwrap_or(false),
                    settings.hands_free.leaves_punctuation_to_user(),
                    hands_free(cx, |preferences, value| preferences.period_after_pause = Some(value)),
                ),
            ],
            Some("On: while untype listens hands-free it writes no full stop when you pause, starts with a capital only after a full stop (or at the start of the text), and puts a space before its words when the cursor stands right after text. You type the full stops; between phrases you can also move the cursor and the next words go there. A name at the start of a phrase is written in lower case. “Full stop after a long pause” closes the sentence after about four seconds of silence, when the cursor is still at the end of what was dictated. Needs Focused input, and a field that reports its text (not terminals). Held push-to-talk is not changed.".into()),
        ),
        Section::new(
            None,
            vec![toggle("ptt.quickClose", "Quick Close", settings.quick_close, shaping, cx.update(|value| {
                UntypeUISettingsPatch { quick_close: Some(value), ..Default::default() }
            }))],
            Some("On release, submit the text heard so far without waiting for the speech provider's final transcript. Faster, but the last words can be less accurate.".into()),
        ),
        Section::new(
            Some("Test"),
            vec![
                labeled(
                    "Listener",
                    vec![Item::text(UntypeSettingsView::hotkey_status(settings, &snapshot.state.hotkey_monitor_status))],
                ),
                labeled(
                    "Try it without the hotkey",
                    vec![Item::Button(button(
                        "ptt.press",
                        if pressed { "Release Hotkey" } else { "Press Hotkey" },
                        settings.hotkey_enabled,
                        press,
                    ))],
                ),
            ],
            None,
        ),
    ]
}

pub(super) fn push_to_act_pane(snapshot: &Snapshot, cx: &PaneContext) -> Vec<Section> {
    let settings = snapshot.settings();
    let shaping = snapshot.can_reshape_session;
    vec![Section::new(
        None,
        vec![
            toggle("pta.enabled", "Enable Push-to-Act", settings.selection_hotkey_enabled, shaping, cx.update(|value| {
                UntypeUISettingsPatch { selection_hotkey_enabled: Some(value), ..Default::default() }
            })),
            hotkey_row(
                "pta.hotkey",
                &settings.selection_hotkey,
                shaping && settings.selection_hotkey_enabled,
                cx.update(|value: String| UntypeUISettingsPatch { selection_hotkey: Some(value), ..Default::default() }),
            ),
        ],
        Some(UntypeSettingsView::selection_hotkey_caption(settings).into()),
    )]
}
