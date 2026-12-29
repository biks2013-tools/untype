//! Port of `operatorsPane` and `operatorRow` (UntypeSettingsWindow.swift 985-1067).
//!
//! PORT-NOTE: `operatorControlsDisabled` (380-382) is false whatever the session does
//! (`UntypeUIControlAvailability.protocolOperatorControlsEnabled` is the constant true), so the
//! `.disabled(operatorControlsDisabled)` of the sections is not repeated here.

use untype_mac::untype_turn_context::SelectionRole;
use untype_core::protocol_state_machine::OperatorKey;
use untype_mac::pane_scroll_memory::UntypeSettingsView;
use untype_mac::untype_ui_settings::{UntypeUISettings, UntypeUISettingsPatch};

use super::super::context::{PaneContext, Snapshot};
use super::super::form::{OperatorRow, PopUp, Row, Section, Switch, options, picker, pop_up, toggle};

fn operator_row(
    label: &'static str,
    detail: &'static str,
    letter: &'static str,
    key: OperatorKey,
    snapshot: &Snapshot,
    cx: &PaneContext,
) -> Row {
    let settings = snapshot.settings();
    let model = cx.model.clone();
    let lasts = PopUp {
        small: true,
        help: Some("“This turn”: switched off again after each push-to-talk turn".into()),
        ..pop_up(
            &format!("operators.lasts.{letter}"),
            options(&[("Until changed", "false"), ("This turn", "true")]),
            if settings.is_per_turn(key) { "true" } else { "false" },
            true,
            move |value| model.set_operator_per_turn(key, value == "true"),
        )
    };
    let toggle = Switch {
        key: format!("operators.on.{letter}"),
        on: settings.value_of(key),
        enabled: true,
        set: std::rc::Rc::new(cx.update(move |value| UntypeUISettings::operator_patch(key, value))),
    };
    Row::Operator(OperatorRow { label, detail, letter, lasts, toggle })
}

pub(super) fn operators_pane(snapshot: &Snapshot, cx: &PaneContext) -> Vec<Section> {
    let settings = snapshot.settings();
    let row = |label, detail, letter, key| operator_row(label, detail, letter, key, snapshot, cx);
    let mut experimental = vec![toggle(
        "operators.experimental",
        "Experimental operators",
        settings.experimental_operators,
        true,
        cx.update(|value| UntypeUISettingsPatch { experimental_operators: Some(value), ..Default::default() }),
    )];
    if settings.experimental_operators {
        experimental.extend([
            row("Follow-up", "Ask continues the conversation", "F", OperatorKey::Followup),
            row("Selection", "Include the text selected in the active app", "S", OperatorKey::Selection),
            row("Screenshot", "Send the app's window; also copied to the clipboard", "W", OperatorKey::Screenshot),
            row(
                "Window text",
                "Send the text of the app's window, also what is scrolled out of view",
                "X",
                OperatorKey::WindowText,
            ),
            picker(
                "operators.selectionRole",
                "Selected text is",
                options(&[
                    ("Material — processed and replaced", SelectionRole::Material.as_str()),
                    ("Context — reference only", SelectionRole::Context.as_str()),
                ]),
                &settings.selection_role,
                true,
                cx.update(|value| UntypeUISettingsPatch { selection_role: Some(value), ..Default::default() }),
            ),
        ]);
    }
    vec![
        Section::new(
            Some("Processing"),
            vec![
                row("Refine", "Clean up the dictated text", "R", OperatorKey::Refine),
                row("Translate", "Translate the text", "T", OperatorKey::Translate),
                row("Ask", "Treat the dictation as a request and insert the answer", "A", OperatorKey::Ask),
                row("Alternative LLM", "Refine, translate and Ask use the alternative model", "L", OperatorKey::Alternative),
            ],
            Some("“This turn” switches an operator off again after each push-to-talk turn; “Until changed” keeps it as you set it.".into()),
        ),
        Section::new(
            Some("Delivery"),
            vec![
                row("Clipboard", "Copy the result to the clipboard", "C", OperatorKey::Clipboard),
                row("Focused input", "Type the result where the cursor is", "I", OperatorKey::Input),
            ],
            None,
        ),
        Section::new(
            Some("Translation"),
            vec![picker(
                "operators.direction",
                "Direction",
                options(&[("Opposite", "opposite"), ("To English", "to-en"), ("To Greek", "to-el")]),
                &settings.translation_policy,
                snapshot.can_reshape_session,
                cx.update(|value| UntypeUISettingsPatch { translation_policy: Some(value), ..Default::default() }),
            )],
            None,
        ),
        Section::new(Some("Experimental"), experimental, Some(UntypeSettingsView::experimental_caption(settings).into())),
    ]
}
