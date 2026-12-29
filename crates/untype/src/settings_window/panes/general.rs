//! Port of `generalPane` (UntypeSettingsWindow.swift 415-475) and of `UntypeUpdateSettingsRows`
//! (UntypeUpdater.swift 664-694).

use std::rc::Rc;

use untype_mac::pane_scroll_memory::UntypeSettingsView;
use untype_mac::untype_ui_model::UntypeUILayoutPatch;
use untype_mac::untype_updater::UntypeUpdatePhase;

use super::super::context::{PaneContext, Snapshot};
use super::super::form::{Item, Row, Section, Segmented, button, labeled, toggle};
use super::status;
use crate::design::UntypeStatusToneMap;

const THEMES: [(&str, &str); 3] = [("System", "system"), ("Light", "light"), ("Dark", "dark")];

pub(super) fn general_pane(snapshot: &Snapshot, cx: &PaneContext) -> Vec<Section> {
    let settings = snapshot.settings();
    let model = cx.model.clone();
    let theme = Segmented {
        key: "general.theme".into(),
        items: THEMES.iter().map(|(title, _)| title.to_string()).collect(),
        selected: THEMES.iter().position(|(_, tag)| *tag == settings.appearance),
        set: Rc::new(move |index| {
            model.update_layout(UntypeUILayoutPatch { appearance: Some(THEMES[index].1.into()), ..Default::default() });
        }),
    };
    let model = cx.model.clone();
    let overlay_always_visible = move |on| {
        model.update_layout(UntypeUILayoutPatch { overlay_always_visible: Some(on), ..Default::default() });
    };
    let model = cx.model.clone();
    vec![
        Section::new(Some("Appearance"), vec![labeled("Theme", vec![Item::Segmented(theme)])], None),
        Section::new(
            Some("Updates"),
            update_rows(snapshot, cx),
            Some("untype asks GitHub for its latest release a little after it starts and every six hours, and offers a newer build when there is one (never during a meeting recording or a dictation). Installing downloads the release, checks it against its published checksum and this app's own signature, replaces the app and restarts it. Nothing about you or this Mac is sent.".into()),
        ),
        Section::new(
            Some("Dictation overlay"),
            vec![
                toggle("general.overlay", "Keep overlay visible", settings.overlay_always_visible, true, overlay_always_visible),
                labeled(
                    "Position",
                    vec![
                        Item::text(UntypeSettingsView::overlay_position(settings)),
                        Item::Button(button("general.reset", "Reset", settings.overlay_position.is_some(), move || {
                            model.reset_overlay_position()
                        })),
                    ],
                ),
            ],
            Some("The overlay shows the waveform and the operator chips. Kept visible, the chips can be clicked at any time. Hover it for the tray: drag the tray to move the overlay; double-click it to reset.".into()),
        ),
        Section::new(
            Some("Current session"),
            vec![
                labeled(
                    "State",
                    vec![status(
                        &snapshot.state.session_state,
                        UntypeStatusToneMap::session(snapshot.state.is_running, snapshot.state.hotkey_pressed),
                    )],
                ),
                labeled("Audio", vec![Item::text(&snapshot.state.audio_status)]),
                labeled("Speech", vec![Item::Mono(format!("{} · {}", settings.provider, settings.model))]),
                labeled("Languages", vec![Item::Mono(settings.languages.join(" · "))]),
                labeled("Mode", vec![Item::Mono(settings.protocol_mode.clone())]),
            ],
            None,
        ),
    ]
}

/// `UntypeUpdateSettingsRows.body`.
fn update_rows(snapshot: &Snapshot, cx: &PaneContext) -> Vec<Row> {
    let updater = cx.model.updater.clone();
    let automatically = move |on| updater.set_checks_automatically(on);
    let mut items = Vec::new();
    if snapshot.is_update_available {
        let updater = cx.model.updater.clone();
        items.push(Item::Button(button("general.update.show", "Show…", true, move || updater.show_offer())));
    }
    let updater = cx.model.updater.clone();
    items.push(Item::Button(button(
        "general.update.check",
        "Check now",
        !(!snapshot.can_update || snapshot.update.phase == UntypeUpdatePhase::Checking),
        move || updater.check(true),
    )));
    vec![
        toggle(
            "general.update.automatic",
            "Look for new versions automatically",
            snapshot.update.checks_automatically,
            snapshot.can_update,
            automatically,
        ),
        labeled(update_status_text(snapshot), items),
    ]
}

/// `statusText` (681-693).
fn update_status_text(snapshot: &Snapshot) -> String {
    if !snapshot.can_update {
        return "This copy of untype is not an installed app".into();
    }
    match &snapshot.update.phase {
        UntypeUpdatePhase::Checking => "Looking…".into(),
        UntypeUpdatePhase::Available => match &snapshot.update.release {
            Some(release) => format!("Build {} is available", release.build),
            None => "A new version is available".into(),
        },
        UntypeUpdatePhase::Installing(message) | UntypeUpdatePhase::Failed(message) => message.clone(),
        UntypeUpdatePhase::UpToDate => format!("untype is up to date ({})", snapshot.version_label),
        UntypeUpdatePhase::Idle => format!("untype {}", snapshot.version_label),
    }
}
