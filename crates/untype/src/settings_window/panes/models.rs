//! Port of `modelsPane` and `languageModelCheckRow` (UntypeSettingsWindow.swift 1069-1178).

use untype_core::llm_failure_notice::LLMSlot;
use untype_mac::llm_setup::LLMConnectionCheck;
use untype_mac::pane_scroll_memory::{UntypeSettingsPane, UntypeSettingsView};
use untype_mac::untype_ui_settings::UntypeUISettingsPatch;

use super::super::context::{PaneContext, Snapshot};
use super::super::form::{Item, Note, NoteColor, Row, Section, button, field, labeled, picker, toggle};
use super::tone;
use crate::design::SwiftTextStyle;

pub(super) fn models_pane(snapshot: &Snapshot, cx: &PaneContext) -> Vec<Section> {
    let settings = snapshot.settings();
    let shaping = snapshot.can_reshape_session;
    let mut primary = vec![
        toggle("models.enabled", "Use a language model", settings.llm_enabled, shaping, cx.update(|value| {
            UntypeUISettingsPatch { llm_enabled: Some(value), ..Default::default() }
        })),
        picker(
            "models.provider",
            "Provider",
            UntypeSettingsView::provider_options(&settings.llm_provider),
            &settings.llm_provider,
            shaping,
            cx.update(|value| UntypeUISettingsPatch { llm_provider: Some(value), ..Default::default() }),
        ),
        labeled("Model", vec![Item::Field(field("models.model", &settings.llm_model, shaping, cx.update(|value| {
            UntypeUISettingsPatch { llm_model: Some(value), ..Default::default() }
        })))]),
    ];
    if let Some(note) = &snapshot.state.primary_deployment_note {
        primary.push(labeled("Deployment in use", vec![Item::Mono(note.clone())]));
    }
    primary.extend(check_rows(LLMSlot::Primary, snapshot, cx));

    let mut alternative = vec![
        picker(
            "models.alt.provider",
            "Provider",
            with_none(&settings.alt_llm_provider),
            &settings.alt_llm_provider,
            shaping,
            cx.update(|value| UntypeUISettingsPatch { alt_llm_provider: Some(value), ..Default::default() }),
        ),
        labeled("Model", vec![Item::Field(field("models.alt.model", &settings.alt_llm_model, shaping, cx.update(|value| {
            UntypeUISettingsPatch { alt_llm_model: Some(value), ..Default::default() }
        })))]),
    ];
    if !settings.alt_llm_provider.is_empty() {
        alternative.extend(check_rows(LLMSlot::Alternative, snapshot, cx));
    }

    let mut alternative2 = vec![
        picker(
            "models.alt2.provider",
            "Provider",
            with_none(&settings.alt2_llm_provider),
            &settings.alt2_llm_provider,
            shaping,
            cx.update(|value| UntypeUISettingsPatch { alt2_llm_provider: Some(value), ..Default::default() }),
        ),
        labeled("Model", vec![Item::Field(field("models.alt2.model", &settings.alt2_llm_model, shaping, cx.update(|value| {
            UntypeUISettingsPatch { alt2_llm_model: Some(value), ..Default::default() }
        })))]),
    ];
    if !settings.alt2_llm_provider.is_empty() {
        alternative2.extend(check_rows(LLMSlot::Alternative2, snapshot, cx));
    }

    let open = |key: &str, title: &str, pane: UntypeSettingsPane| {
        let model = cx.model.clone();
        Item::Button(button(key, title, true, move || model.set_settings_tab(pane.as_str())))
    };
    let provider = UntypeSettingsView::speech_provider(settings);
    let speech = vec![
        labeled("Dictation", vec![
            Item::text(format!("{} · {}", provider.title(), settings.model)),
            open("models.openSpeech", "Open Speech", UntypeSettingsPane::Speech),
        ]),
        labeled("Meetings", vec![
            Item::text(format!("Soniox · {}", settings.meeting.transcription_model())),
            open("models.openMeetings", "Open Meetings", UntypeSettingsPane::Meetings),
        ]),
    ];
    vec![
        Section::new(Some("Speech"), speech, Some("The models that turn your voice into text are chosen in Speech and in Meetings.".into())),
        Section::new(Some("Primary"), primary, Some("Used by refine, translate and Ask. API keys are set in Permissions & Keys.".into())),
        Section::new(Some("Alternative"), alternative, Some(UntypeSettingsView::alternative_llm_caption(settings))),
        Section::new(
            Some("Alternative 2 (Push-to-Act)"),
            alternative2,
            Some(UntypeSettingsView::alternative2_llm_caption(settings)),
        ),
    ]
}

/// `Text("None").tag("")` before `providerOptions` (1099-1102).
fn with_none(current: &str) -> Vec<(String, String)> {
    let mut options = vec![("None".to_string(), String::new())];
    options.extend(UntypeSettingsView::provider_options(current));
    options
}

/// `languageModelCheckRow(_:)`: the row, and what to do about a failure as a row of its own.
fn check_rows(slot: LLMSlot, snapshot: &Snapshot, cx: &PaneContext) -> Vec<Row> {
    let check = snapshot.check(slot);
    let outcome = check.and_then(|check| check.outcome.as_ref());
    let running = check.is_some() && outcome.is_none();
    let mut items = Vec::new();
    if let Some(outcome) = outcome {
        let summary = LLMConnectionCheck::summary(outcome);
        items.push(Item::Status {
            value: summary.clone(),
            tone: tone(UntypeSettingsView::language_model_check_tone(outcome)),
            help: Some(summary),
        });
    } else if running {
        items.push(Item::Spinner(format!("models.checking.{}", slot.as_str())));
        items.push(Item::text("Checking…"));
    }
    let model = cx.model.clone();
    items.push(Item::Button(button(&format!("models.check.{}", slot.as_str()), "Check", !running, move || {
        model.check_language_model(slot)
    })));
    let mut rows = vec![labeled("Connection", items)];
    if let Some(advice) = outcome.and_then(LLMConnectionCheck::advice) {
        // `caption(_:)` as a row.
        rows.push(Row::Note(Note {
            text: advice,
            font: SwiftTextStyle::Caption.font(),
            color: NoteColor::Secondary,
            selectable: false,
        }));
    }
    rows
}
