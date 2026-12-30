//! The panes of the Settings window: ports of the pane builders of `UntypeSettingsView`
//! (UntypeSettingsWindow.swift 385-1331). Each function gives the sections of one pane from a
//! snapshot of the state; the closures in them do what the Swift bindings do, on the live model.

mod general;
mod meetings;
mod models;
mod operators;
mod permissions;
mod push_to;
mod speech;

use std::rc::Rc;

use untype_core::resolved_config::STTProvider;
use untype_mac::pane_scroll_memory::UntypeSettingsPane;

use super::context::{PaneContext, Request, Snapshot};
use super::form::{Button, Field, Item, Row, Section, Set, field, labeled, picker};
use crate::design::UntypeStatusTone;

/// `paneContent(for:)` (384-397). Prompts has its own view.
pub fn pane_content(pane: UntypeSettingsPane, snapshot: &Snapshot, cx: &PaneContext) -> Vec<Section> {
    match pane {
        UntypeSettingsPane::General => general::general_pane(snapshot, cx),
        UntypeSettingsPane::PushToTalk => push_to::push_to_talk_pane(snapshot, cx),
        UntypeSettingsPane::PushToAct => push_to::push_to_act_pane(snapshot, cx),
        UntypeSettingsPane::Meetings => meetings::meetings_pane(snapshot, cx),
        UntypeSettingsPane::Speech => speech::speech_pane(snapshot, cx),
        UntypeSettingsPane::Operators => operators::operators_pane(snapshot, cx),
        UntypeSettingsPane::Models => models::models_pane(snapshot, cx),
        UntypeSettingsPane::Permissions => permissions::permissions_pane(snapshot, cx),
        UntypeSettingsPane::Prompts => Vec::new(),
    }
}

/// The model of a speech provider: a pop-up with its models and "Other…", which gives a row to type
/// a name in (`<key>.name`). A model that is not in the list was typed.
fn speech_model(key: &'static str, provider: STTProvider, model: &str, enabled: bool, cx: &PaneContext, set: Set<String>) -> Vec<Row> {
    let models = provider.models();
    let typed = provider != STTProvider::Local && (!models.contains(&model) || cx.drafts.borrow().typed_models.contains(key));
    let mut choices: Vec<(String, String)> = models.iter().map(|model| (model.to_string(), model.to_string())).collect();
    // The model on this Mac is the one there is.
    if provider != STTProvider::Local {
        choices.push(("Other…".to_string(), String::new()));
    }
    let (drafts, choose) = (cx.drafts.clone(), set.clone());
    let mut rows = vec![picker(key, "Model", choices, if typed { "" } else { model }, enabled, move |value| {
        if value.is_empty() {
            drafts.borrow_mut().typed_models.insert(key);
        } else {
            drafts.borrow_mut().typed_models.remove(key);
            choose(value);
        }
    })];
    if typed {
        rows.push(labeled(
            "Model name",
            vec![Item::Field(Field {
                prompt: Some(provider.default_model().into()),
                changed: Rc::clone(&set),
                ..field(&format!("{key}.name"), model, enabled, |_| {})
            })],
        ));
    }
    rows
}

/// `status(_:tone:)` (1267-1274).
fn status(value: impl Into<String>, tone: UntypeStatusTone) -> Item {
    Item::Status { value: value.into(), tone, help: None }
}

/// The tone the rules of `untype-mac` give, for the design system.
fn tone(tone: untype_mac::untype_menu_bar_controller::UntypeStatusTone) -> UntypeStatusTone {
    use untype_mac::untype_menu_bar_controller::UntypeStatusTone as Rule;
    match tone {
        Rule::Ok => UntypeStatusTone::Ok,
        Rule::Warn => UntypeStatusTone::Warn,
        Rule::Accent => UntypeStatusTone::Accent,
        Rule::Recording => UntypeStatusTone::Recording,
        Rule::Off => UntypeStatusTone::Off,
    }
}

/// `permissionRow` (1241-1255).
fn permission_row(key: &str, label: &str, value: &str, tone: UntypeStatusTone, deep_link: String, cx: &PaneContext) -> Row {
    let mut items = vec![status(value, tone)];
    if tone == UntypeStatusTone::Warn {
        let cx = cx.clone();
        items.push(Item::Button(Button {
            key: key.into(),
            title: "Open System Settings".into(),
            small: true,
            enabled: true,
            help: None,
            click: std::rc::Rc::new(move || cx.request(Request::OpenUrl(deep_link.clone()))),
        }));
    }
    labeled(label, items)
}
