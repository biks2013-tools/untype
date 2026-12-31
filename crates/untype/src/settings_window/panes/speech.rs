//! Port of `speechPane` (UntypeSettingsWindow.swift 772-983).

use std::rc::Rc;

use untype_core::resolved_config::STTProvider;
use untype_mac::local_speech::LocalSpeechModel;
use untype_mac::pane_scroll_memory::UntypeSettingsView;
use untype_mac::voice_model::CoreMLVoiceModel;
use untype_mac::untype_ui_model::UntypeUIModel;
use untype_mac::untype_ui_settings::UntypeUISettingsPatch;

use super::super::context::{PaneContext, Snapshot};
use super::super::form::{
    Button, Field, FieldStyle, HeardForm, IconButton, Item, Note, NoteColor, Row, Section, Stepper, button, field, labeled,
    options, picker, toggle,
};
use super::super::number::{format_amount, parse_amount};
use super::speech_model;
use crate::design::{SwiftTextStyle, SystemFont, Weight};

pub(super) fn speech_pane(snapshot: &Snapshot, cx: &PaneContext) -> Vec<Section> {
    vec![
        speech_recognition(snapshot, cx),
        soniox_balance(snapshot, cx),
        dictionary(snapshot, cx),
        other_voices(snapshot, cx),
        protocol(snapshot, cx),
    ]
}

/// 797-829.
fn speech_recognition(snapshot: &Snapshot, cx: &PaneContext) -> Section {
    let settings = snapshot.settings();
    let shaping = snapshot.can_reshape_session;
    let provider = UntypeSettingsView::speech_provider(settings);
    let (model, drafts) = (cx.model.clone(), cx.drafts.clone());
    let choose_provider = move |value: String| {
        drafts.borrow_mut().typed_models.remove("speech.model");
        let patch = UntypeSettingsView::provider_patch(&model.settings(), &value);
        model.update(patch);
    };
    let model = cx.model.clone();
    let step = move |delta: i64| {
        let sample_rate = (model.settings().sample_rate + delta * 1_000).clamp(8_000, 48_000);
        model.update(UntypeUISettingsPatch { sample_rate: Some(sample_rate), ..Default::default() });
    };
    let model = cx.model.clone();
    let languages = Field {
        prompt: Some("el, en".into()),
        ..field("speech.languages", UntypeSettingsView::languages_text(settings), shaping, move |text| {
            model.update(UntypeSettingsView::languages_patch(&text))
        })
    };
    let mut rows = vec![picker(
        "speech.provider",
        "Provider",
        STTProvider::ALL_CASES.iter().map(|provider| (provider.title().into(), provider.as_str().into())).collect(),
        &settings.provider,
        shaping,
        choose_provider,
    )];
    let set_model = cx.update(|value| UntypeUISettingsPatch { model: Some(value), ..Default::default() });
    rows.extend(speech_model("speech.model", provider, &settings.model, shaping, cx, Rc::new(set_model)));
    if provider == STTProvider::Local {
        rows.extend(local_model(snapshot, cx));
    }
    rows.extend([
        labeled("Languages", vec![Item::Field(languages)]),
        labeled(
            "Sample rate",
            vec![
                Item::text(format!("{} Hz", settings.sample_rate)),
                Item::Stepper(Stepper {
                    key: "speech.sampleRate".into(),
                    enabled: shaping,
                    step: Rc::new(step),
                    can_step: (settings.sample_rate < 48_000, settings.sample_rate > 8_000),
                }),
            ],
        ),
        toggle("speech.endpoint", "Endpoint detection", settings.endpoint_detection, shaping, cx.update(|value| {
            UntypeUISettingsPatch { endpoint_detection: Some(value), ..Default::default() }
        })),
    ]);
    Section::new(
        Some("Speech recognition"),
        rows,
        Some(UntypeSettingsView::speech_provider_caption(settings).into()),
    )
}

/// The files of the chosen model on this Mac.
fn local_model(snapshot: &Snapshot, cx: &PaneContext) -> Vec<Row> {
    let (state, model) = (&snapshot.state.local_speech, &snapshot.settings().model);
    let (download, cancel, remove) = (cx.model.clone(), cx.model.clone(), cx.model.clone());
    let size = format!("{:.1} GB", LocalSpeechModel::gigabytes(model));
    let share = state.downloading.as_ref().filter(|(downloading, _)| downloading == model).map(|(_, share)| share);
    let items = if let Some(share) = share {
        vec![
            Item::text(format!("Downloading… {:.0}% of {size}", (share * 100.0).floor())),
            Item::Button(button("speech.local.cancel", "Cancel", true, move || cancel.cancel_local_speech_download())),
        ]
    } else if state.is_installed(model) {
        vec![
            Item::text(format!("On this Mac, {size}")),
            Item::Button(Button {
                help: Some("Removes the model from this Mac, also for untype studio".into()),
                ..button("speech.local.remove", "Remove", snapshot.can_reshape_session, move || remove.remove_local_speech())
            }),
        ]
    } else {
        // The file whisper.cpp uses is copied from its folder.
        let (words, title) = if LocalSpeechModel::is_elsewhere(model) {
            ("Found in ~/whisper-models", "Use It".to_string())
        } else {
            ("Not downloaded", format!("Download {size}"))
        };
        vec![
            Item::text(words),
            // One download at a time.
            Item::Button(button("speech.local.download", title, state.downloading.is_none(), move || download.download_local_speech())),
        ]
    };
    let mut rows = vec![labeled("Model files", items)];
    rows.extend(state.problem.as_ref().map(|problem| progress_note(problem, false)));
    rows
}

/// 831-870.
fn soniox_balance(snapshot: &Snapshot, cx: &PaneContext) -> Section {
    let settings = snapshot.settings();
    let is_on = settings.balance_alert.is_on();
    let model = cx.model.clone();
    let warn = move |on| model.set_balance_alert_threshold(UntypeSettingsView::balance_alert_threshold(on));
    let model = cx.model.clone();
    // `TextField(value:format:)`: every edit that begins with a number sets the value; when editing
    // ends the value becomes the number the field then shows.
    let amount = move |text: String| {
        let Some(value) = parse_amount(&text) else { return };
        if let Some(value) = UntypeSettingsView::balance_amount_typed(&model.settings().balance_alert, value) {
            model.set_balance_alert_threshold(Some(value));
        }
    };
    let model = cx.model.clone();
    let checking = snapshot.state.balance_checking;
    let mut rows = vec![
        toggle("speech.warn", "Warn when the balance is low", is_on, true, warn),
        labeled(
            "Warn below",
            vec![
                Item::text("$"),
                Item::Field(Field {
                    style: FieldStyle::RoundedBorder(90),
                    ..field(
                        "speech.amount",
                        format_amount(UntypeSettingsView::balance_amount(&settings.balance_alert)),
                        is_on,
                        amount,
                    )
                }),
                Item::Button(button(
                    "speech.balance",
                    if checking { "Checking…" } else { "Check now" },
                    is_on && !checking,
                    move || model.check_soniox_balance(true),
                )),
            ],
        ),
    ];
    if is_on && !snapshot.state.balance_status.is_empty() {
        rows.push(Row::Note(Note {
            text: snapshot.state.balance_status.clone(),
            font: SwiftTextStyle::Callout.font(),
            color: NoteColor::Secondary,
            selectable: true,
        }));
    }
    Section::new(Some("Soniox balance"), rows, Some(UntypeSettingsView::balance_caption()))
}

/// The line that says what Teach or Learn is doing (927-931, 957-961).
fn progress_note(text: &str, is_running: bool) -> Row {
    let font = SwiftTextStyle::Callout.font();
    Row::Note(Note {
        text: text.into(),
        font: if is_running { font.weight(Weight::Semibold) } else { font },
        color: if is_running { NoteColor::Attention } else { NoteColor::Secondary },
        selectable: false,
    })
}

/// 872-936.
fn dictionary(snapshot: &Snapshot, cx: &PaneContext) -> Section {
    let state = &snapshot.state;
    let word = cx.drafts.borrow().new_dictionary_word.clone();
    let drafts = cx.drafts.clone();
    let submit = cx.clone();
    let add = cx.clone();
    let mut rows = vec![Row::AddWord {
        field: Field {
            prompt: Some("A name, an abbreviation, a term".into()),
            style: FieldStyle::Leading,
            submitted: Some(Rc::new(move |_| submit.add_dictionary_word())),
            ..field("speech.newWord", word.clone(), true, move |text| drafts.borrow_mut().new_dictionary_word = text)
        },
        add: button("speech.add", "Add", UntypeSettingsView::can_add_dictionary_word(&word), move || add.add_dictionary_word()),
    }];
    let teaching = state.dictionary_teaching.as_deref();
    for entry in state.dictionary.entries() {
        let term = entry.term.clone();
        let (teach, teach_term) = (cx.model.clone(), term.clone());
        let (remove, remove_term) = (cx.model.clone(), term.clone());
        rows.push(Row::Word {
            teach: Button {
                help: Some("Say the word: untype learns how speech recognition writes it".into()),
                ..button(
                    &format!("speech.teach.{term}"),
                    if teaching == Some(&term) { "Listening…" } else { "Teach" },
                    !(teaching.is_some() || state.voice_learn_pending),
                    move || teach.teach_dictionary_word(&teach_term),
                )
            },
            remove: IconButton {
                key: format!("speech.remove.{term}"),
                symbol: "trash",
                font: SystemFont::system(13.0),
                enabled: teaching.is_none(),
                help: "Remove the word".into(),
                click: Rc::new(move || remove.remove_dictionary_word(&remove_term)),
            },
            heard: entry
                .heard_as
                .iter()
                .map(|heard| {
                    let (model, term, form) = (cx.model.clone(), term.clone(), heard.clone());
                    HeardForm {
                        text: heard.clone(),
                        remove: IconButton {
                            key: format!("speech.forget.{term}.{heard}"),
                            symbol: "xmark.circle.fill",
                            font: SwiftTextStyle::Caption.font(),
                            enabled: true,
                            help: format!("Stop writing “{term}” for “{heard}”"),
                            click: Rc::new(move || model.remove_dictionary_heard_form(&form, &term)),
                        },
                    }
                })
                .collect(),
            term,
        });
    }
    if !state.dictionary_status.is_empty() {
        rows.push(progress_note(&state.dictionary_status, teaching.is_some()));
    }
    Section::new(
        Some("Dictionary"),
        rows,
        Some(UntypeSettingsView::dictionary_caption(UntypeUIModel::DICTIONARY_TEACH_SECONDS)),
    )
}

/// 938-966.
fn other_voices(snapshot: &Snapshot, cx: &PaneContext) -> Section {
    let settings = snapshot.settings();
    let state = &snapshot.state;
    let is_soniox = UntypeSettingsView::speech_provider(settings) == STTProvider::Soniox;
    let model = cx.model.clone();
    let only_my_voice = move |value| {
        let mut voice_filter = model.settings().voice_filter;
        voice_filter.enabled = Some(value);
        model.set_voice_filter_preferences(voice_filter);
    };
    let model = cx.model.clone();
    let switch = toggle("speech.onlyMyVoice", "Only my voice", settings.voice_filter.is_on(), is_soniox, only_my_voice);
    // Not in the Swift app: the hotkey that turns the switch.
    let keys = settings.voice_hotkey_keys().unwrap_or_default();
    let (choosing, shown) = (cx.model.clone(), keys.clone());
    let hotkey = Field {
        style: FieldStyle::RoundedBorder(180),
        prompt: Some("Off".into()),
        ..field("speech.voiceHotkey", keys.as_str(), snapshot.can_reshape_session, move |keys: String| {
            // The shown text comes back when editing begins and ends: only a change is a choice.
            if choosing.settings().voice_hotkey_keys().unwrap_or_default() != keys {
                choosing.update(UntypeUISettingsPatch { voice_hotkey: Some(keys), ..Default::default() });
            }
        })
    };
    let hotkey = labeled(
        "Hotkey",
        [Item::Field(hotkey)].into_iter().chain((!shown.is_empty()).then(|| Item::Kbd(shown))).collect(),
    );
    // Judged on the Mac (not in the Swift app).
    if CoreMLVoiceModel::is_bundled() {
        let forgetting = cx.model.clone();
        let mut voices = vec![
            Item::text(UntypeSettingsView::taught_voices_label(state.taught_voices)),
            Item::Button(button("speech.learn", "Add my voice", is_soniox && !state.voice_learn_pending, move || {
                model.learn_voice_level()
            })),
        ];
        if state.taught_voices.0 > 0 {
            voices.push(Item::Button(button("speech.forgetVoice", "Forget", !state.voice_learn_pending, move || {
                forgetting.forget_taught_voices()
            })));
        }
        let mut rows = vec![switch, hotkey, labeled("My voice", voices)];
        if !state.voice_learn_status.is_empty() {
            rows.push(progress_note(&state.voice_learn_status, state.voice_learn_pending));
        }
        let caption = UntypeSettingsView::taught_voice_caption(UntypeUIModel::VOICE_TEACH_SECONDS);
        return Section::new(Some("Other voices"), rows, Some(caption));
    }
    let mut rows = vec![
        switch,
        hotkey,
        labeled(
            "My voice",
            vec![
                Item::text(UntypeSettingsView::voice_sample_label(state.voice_sample.as_ref().map(|sample| sample.seconds()))),
                Item::Button(button(
                    "speech.learn",
                    if state.voice_sample.is_none() { "Learn" } else { "Learn again" },
                    is_soniox && !state.voice_learn_pending,
                    move || model.learn_voice_level(),
                )),
            ],
        ),
    ];
    if !state.voice_learn_status.is_empty() {
        rows.push(progress_note(&state.voice_learn_status, state.voice_learn_pending));
    }
    Section::new(Some("Other voices"), rows, Some(UntypeSettingsView::voice_caption(UntypeUIModel::VOICE_LEARN_SECONDS)))
}

/// 968-982.
fn protocol(snapshot: &Snapshot, cx: &PaneContext) -> Section {
    let settings = snapshot.settings();
    let shaping = snapshot.can_reshape_session;
    Section::new(
        Some("Protocol"),
        vec![
            picker(
                "speech.mode",
                "Mode",
                options(&[("Dictation", "dictation"), ("Agent", "agent-protocol"), ("Hybrid", "hybrid")]),
                &settings.protocol_mode,
                shaping,
                cx.update(|value| UntypeUISettingsPatch { protocol_mode: Some(value), ..Default::default() }),
            ),
            toggle("speech.voiceCommands", "Voice commands", settings.voice_commands, shaping, cx.update(|value| {
                UntypeUISettingsPatch { voice_commands: Some(value), ..Default::default() }
            })),
        ],
        Some(UntypeSettingsView::voice_commands_caption(settings).into()),
    )
}
