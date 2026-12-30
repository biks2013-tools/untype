//! Port of `meetingsPane` (UntypeSettingsWindow.swift 490-686) and of `MeetingAssistantModelPicker`
//! (MeetingAssistant.swift 736-806).

use std::rc::Rc;

use untype_core::meeting_transcript::MeetingTranscriptLanguage;
use untype_core::resolved_config::STTProvider;
use untype_core::settings_deep_links::{UntypeSettingsDeepLink, UntypeSettingsDeepLinkPane};
use untype_mac::meeting_assistant::MeetingAssistantChoice;
use untype_mac::meeting_audio::{MeetingAudioLayout, MeetingAudioSources};
use untype_mac::pane_scroll_memory::UntypeSettingsView;

use super::super::context::{PaneContext, Request, Snapshot};
use super::super::form::{
    Item, Note, NoteColor, Row, Section, Stepper, Truncation, button, field, labeled, picker, pop_up, toggle,
};
use super::{permission_row, speech_model, tone};
use crate::design::SystemFont;

pub(super) fn meetings_pane(snapshot: &Snapshot, cx: &PaneContext) -> Vec<Section> {
    let settings = snapshot.settings();
    let meeting = &settings.meeting;
    let model = cx.model.clone();
    let transcription_window = move || model.show_transcription_window();
    let model = cx.model.clone();
    let assistant_window = move || model.show_assistant_window();

    let mut audio = vec![picker(
        "meetings.sources",
        "Save audio",
        MeetingAudioSources::ALL_CASES.iter().map(|sources| (sources.title().into(), sources.as_str().into())).collect(),
        &UntypeSettingsView::meeting_audio_sources(meeting),
        true,
        cx.meeting(|meeting, value| meeting.audio_sources = Some(value)),
    )];
    if let Some(layout) = UntypeSettingsView::meeting_audio_layout(meeting) {
        audio.push(picker(
            "meetings.layout",
            "Audio files",
            MeetingAudioLayout::ALL_CASES.iter().map(|layout| (layout.title().into(), layout.as_str().into())).collect(),
            &layout,
            true,
            cx.meeting(|meeting, value| meeting.audio_layout = Some(value)),
        ));
    }
    audio.push(toggle(
        "meetings.echo",
        "Remove speaker sound from the microphone",
        meeting.removes_speaker_sound(),
        true,
        cx.meeting(|meeting, value| meeting.echo_cancellation = Some(value)),
    ));
    audio.push(toggle(
        "meetings.onlyMyVoice",
        "Only my voice in the microphone's transcript",
        meeting.keeps_only_my_voice(),
        !UntypeSettingsView::only_my_voice_disabled(snapshot.state.voice_sample.is_some(), meeting),
        cx.meeting(|meeting, value| meeting.only_my_voice = Some(value)),
    ));

    let choose_folder = cx.clone();
    let model = cx.model.clone();
    let open_folder = move || model.open_meetings_folder();
    let step = cx.meeting(|meeting, delta: i64| meeting.silence_minutes = (meeting.silence_minutes + delta).clamp(0, 60));
    let (value, screen_tone) = UntypeSettingsView::screen_recording_in_meetings(snapshot.screen_recording_granted);
    let set_model = cx.meeting(|meeting, value| meeting.speech_model = Some(value));
    let mut transcript =
        speech_model("meetings.model", STTProvider::Soniox, &meeting.transcription_model(), true, cx, Rc::new(set_model));
    transcript.extend([
        picker(
            "meetings.language",
            "Language",
            MeetingTranscriptLanguage::ALL_CASES
                .iter()
                .map(|language| (language.title().into(), language.as_str().into()))
                .collect(),
            &meeting.language,
            true,
            cx.meeting(|meeting, value| meeting.language = value),
        ),
        labeled(
            "Transcription window",
            vec![Item::Button(button("meetings.transcription", "Open", true, transcription_window))],
        ),
    ]);
    vec![
        Section::new(
            Some("Transcript"),
            transcript,
            Some("Meetings are transcribed by Soniox (SONIOX_API_KEY), whatever dictation uses. Hover the overlay and click ⏺ to record both sides of a call: your microphone and the call's sound. The transcript always covers both sides; the transcription window shows it live.".into()),
        ),
        Section::new(
            Some("Assistant"),
            vec![
                assistant_picker(snapshot, cx),
                labeled("Assistant window", vec![Item::Button(button("meetings.assistant", "Open", true, assistant_window))]),
            ],
            Some("The meeting assistant answers your questions about the meeting while it is recorded and after it: it reads the transcript and what you attached. It has its own model, apart from Refine and Translate, and uses that provider's API key from Settings → API keys. It only reads; what you ask and the parts of the meeting it reads go to that provider.".into()),
        ),
        Section::new(Some("Audio"), audio, Some("Saved next to the transcript as .mic.m4a and .system.m4a, or one .m4a when mixed (AAC, speech quality). Without headphones the microphone also hears the call from the loudspeakers: “Remove speaker sound” takes it out of the microphone's audio and transcript: untype removes what the Mac plays from what the microphone hears, so the microphone itself is not changed and the app you are calling with hears you as usual. Your side of the live transcript can lag by up to a few seconds while the Mac's sound reaches untype late; loudspeakers with a long delay (AirPlay) are not covered. It applies from the next recording. “Only my voice” leaves the microphone's audio alone: it sends your saved voice sample (Settings → Speech → Other voices → Learn) to Soniox at the start of the recording and keeps only your words in the microphone's side of the transcript, so the call heard from the loudspeakers and other people in the room are not written as yours. The saved microphone audio still contains them. Words you say while the loudspeakers are talking can be lost. Without “Only my voice” everyone the microphone hears is written and told apart, so a meeting around one microphone reads as a conversation: “You” (recognised by your saved voice sample; without one nobody is marked as you and you are “Person 1” when alone) and “Person 2”, “Person 3”, … for the others. Soniox tells the voices apart, so people who sound alike or talk at the same moment can be mixed up, and a call heard from the loudspeakers counts as a person too (use headphones or “Remove speaker sound”).".into())),
        Section::new(
            Some("Dictation during a meeting"),
            vec![toggle(
                "meetings.mute",
                "Mute the microphone while dictating",
                meeting.mutes_microphone_while_dictating(),
                true,
                cx.meeting(|meeting, value| meeting.mute_while_dictating = Some(value)),
            )],
            Some(UntypeSettingsView::meeting_mute_caption(meeting).into()),
        ),
        Section::new(
            Some("Files"),
            vec![
                labeled(
                    "Folder",
                    vec![
                        Item::Text { text: UntypeSettingsView::meeting_folder(meeting), truncation: Truncation::Middle },
                        Item::Button(button("meetings.choose", "Choose…", true, move || {
                            choose_folder.request(Request::ChooseMeetingFolder)
                        })),
                        Item::Button(button("meetings.open", "Open", true, open_folder)),
                    ],
                ),
                toggle(
                    "meetings.notes",
                    "Also save the transcript to Apple Notes",
                    meeting.saves_to_apple_notes(),
                    true,
                    cx.meeting(|meeting, value| meeting.apple_notes = Some(value)),
                ),
            ],
            Some("Each meeting gets its own folder, recording-<date>-<time>, with the meeting's name in front once it has one. Its files are named as the ntakker recorder names them and are written while the meeting runs. “Also save the transcript to Apple Notes” writes the finished transcript as a note in the folder “untype” of Notes when the recording ends, with the meeting's name as its title; the files are saved as always. The first time, macOS asks whether untype may control Notes. A meeting renamed later keeps the note's first title.".into()),
        ),
        Section::new(
            Some("Ending"),
            vec![labeled(
                "Stop after silence",
                vec![
                    Item::text(UntypeSettingsView::silence_label(meeting)),
                    Item::Stepper(Stepper {
                        key: "meetings.silence".into(),
                        enabled: true,
                        step: Rc::new(step),
                        can_step: (meeting.silence_minutes < 60, meeting.silence_minutes > 0),
                    }),
                ],
            )],
            Some("The recording stops by itself when neither side has spoken for this long. Off: it runs until you stop it.".into()),
        ),
        Section::new(Some("Calendar"), calendar_rows(snapshot, cx), Some("A command that prints your calendar as JSON (the format of m365mail calendar export); {from} and {to} become the first and last day (YYYY-MM-DD). Give the program's full path: apps started from the Dock do not see your shell's PATH. Empty: no calendar. With it, the overlay says when an online meeting you accepted starts, with a Record button; a recording made during a meeting is named after it, its required participants listed at the top of the transcript.".into())),
        Section::new(
            Some("Permission"),
            vec![permission_row(
                "meetings.screenRecording",
                "Screen & System Audio Recording",
                value,
                tone(screen_tone),
                UntypeSettingsDeepLink::url(UntypeSettingsDeepLinkPane::ScreenCapture),
                cx,
            )],
            None,
        ),
    ]
}

/// 648-672.
fn calendar_rows(snapshot: &Snapshot, cx: &PaneContext) -> Vec<Row> {
    let meeting = &snapshot.settings().meeting;
    let draft = cx.drafts.borrow().calendar_command.clone();
    let drafts = cx.drafts.clone();
    let submit = cx.clone();
    let mut command = field("meetings.calendar", draft.clone(), true, move |text| drafts.borrow_mut().calendar_command = text);
    command.prompt = Some("/full/path/m365mail calendar export --from {from} --to {to} --no-description".into());
    let use_draft = move || {
        let draft = submit.drafts.borrow().calendar_command.clone();
        submit.model.set_calendar_command(&draft);
    };
    let use_draft = Rc::new(use_draft);
    let on_submit = use_draft.clone();
    command.submitted = Some(Rc::new(move |_| on_submit()));
    let clear = cx.clone();
    let mut rows = vec![
        labeled("Calendar command", vec![Item::Field(command)]),
        Row::Buttons(vec![
            button(
                "meetings.calendar.clear",
                "Clear",
                UntypeSettingsView::can_clear_calendar_command(meeting, &draft),
                move || {
                    clear.drafts.borrow_mut().calendar_command.clear();
                    clear.model.set_calendar_command("");
                },
            ),
            button("meetings.calendar.use", "Use", UntypeSettingsView::can_use_calendar_command(meeting, &draft), move || {
                use_draft()
            }),
        ]),
    ];
    if !snapshot.state.calendar_status.is_empty() {
        rows.push(labeled(
            "Status",
            vec![Item::Text { text: snapshot.state.calendar_status.clone(), truncation: Truncation::Tail(2) }],
        ));
    }
    rows
}

/// `MeetingAssistantModelPicker.body`.
fn assistant_picker(snapshot: &Snapshot, cx: &PaneContext) -> Row {
    let note = |text: &str| {
        Row::Note(Note { text: text.into(), font: SystemFont::system(11.0), color: NoteColor::Secondary, selectable: false })
    };
    let state = &snapshot.assistant;
    let Some(catalog) = &state.catalog else {
        return if let Some(problem) = &state.catalog_problem {
            note(problem)
        } else if snapshot.assistant_available {
            Row::Waiting("meetings.assistant.waiting".into())
        } else {
            note("The assistant is not part of this build of untype.")
        };
    };
    let (provider, model_id) = {
        let drafts = cx.drafts.borrow();
        (drafts.assistant_provider.clone(), drafts.assistant_model.clone())
    };
    let choose_item = || vec![("Choose…".to_string(), String::new())];
    let mut providers = choose_item();
    providers.extend(catalog.providers.iter().map(|provider| {
        let title = if provider.configured { provider.name.clone() } else { format!("{} (no API key)", provider.name) };
        (title, provider.id.clone())
    }));
    let mut models = choose_item();
    if let Some(provider) = catalog.providers.iter().find(|candidate| candidate.id == provider) {
        models.extend(provider.models.iter().map(|item| {
            let title = if item.name == item.id { item.id.clone() } else { format!("{} ({})", item.name, item.id) };
            (title, item.id.clone())
        }));
    }
    let pick_provider = cx.clone();
    let pick_model = cx.drafts.clone();
    let choose = cx.clone();
    let is_current = state.choice == Some(MeetingAssistantChoice::new(provider.clone(), model_id.clone()));
    Row::Assistant {
        provider: pop_up("meetings.assistant.provider", providers, &provider, true, move |value| {
            pick_provider.pick_assistant_provider(value)
        }),
        model: pop_up("meetings.assistant.model", models, &model_id, !provider.is_empty(), move |value| {
            pick_model.borrow_mut().assistant_model = value
        }),
        choose: button(
            "meetings.assistant.choose",
            "Use this model",
            !(provider.is_empty() || model_id.is_empty() || is_current),
            move || {
                let drafts = choose.drafts.borrow().clone();
                choose.model.assistant.choose(&drafts.assistant_provider, &drafts.assistant_model);
            },
        ),
        now: state.choice.as_ref().map(|choice| format!("Now: {} / {}", choice.provider, choice.model)),
    }
}
