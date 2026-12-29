//! Port of `permissionsPane` (UntypeSettingsWindow.swift 1180-1239).

use untype_core::settings_deep_links::{UntypeSettingsDeepLink, UntypeSettingsDeepLinkPane};
use untype_mac::pane_scroll_memory::UntypeSettingsView;

use super::super::context::{PaneContext, Request, Snapshot};
use super::super::form::{Item, Section, button, labeled};
use super::{permission_row, status, tone};
use crate::design::{UntypeStatusTone, UntypeStatusToneMap};

pub(super) fn permissions_pane(snapshot: &Snapshot, cx: &PaneContext) -> Vec<Section> {
    let settings = snapshot.settings();
    let (screen_value, screen_tone) = UntypeSettingsView::screen_recording_in_permissions(snapshot.screen_recording_granted);
    let guide = cx.clone();
    let edit_keys = cx.clone();
    vec![
        Section::new(
            Some("macOS permissions"),
            vec![
                permission_row(
                    "permissions.microphone",
                    "Microphone",
                    &settings.microphone_status,
                    UntypeStatusToneMap::microphone(&settings.microphone_status),
                    UntypeSettingsDeepLink::url(UntypeSettingsDeepLinkPane::Microphone),
                    cx,
                ),
                permission_row(
                    "permissions.accessibility",
                    &UntypeSettingsDeepLink::accessibility_pane_name(),
                    &settings.accessibility_status,
                    UntypeStatusToneMap::accessibility(&settings.accessibility_status),
                    UntypeSettingsDeepLink::url(UntypeSettingsDeepLinkPane::Accessibility),
                    cx,
                ),
                permission_row(
                    "permissions.input",
                    "Input Monitoring",
                    &settings.input_status,
                    if settings.focused_input { UntypeStatusTone::Accent } else { UntypeStatusTone::Off },
                    UntypeSettingsDeepLink::url(UntypeSettingsDeepLinkPane::InputMonitoring),
                    cx,
                ),
                permission_row(
                    "permissions.screen",
                    "Screen & System Audio Recording",
                    screen_value,
                    tone(screen_tone),
                    UntypeSettingsDeepLink::url(UntypeSettingsDeepLinkPane::ScreenCapture),
                    cx,
                ),
                labeled(
                    "Step-by-step guide",
                    vec![Item::Button(button("permissions.guide", "Open Permission Setup…", true, move || {
                        guide.model.refresh_credentials();
                        guide.request(Request::ShowOnboarding);
                    }))],
                ),
            ],
            None,
        ),
        Section::new(
            Some("API keys"),
            vec![
                labeled(
                    &settings.api_key_name,
                    vec![status(&settings.api_key_status, UntypeStatusToneMap::credential(&settings.api_key_status))],
                ),
                labeled("Source", vec![Item::Mono(settings.storage_status.clone())]),
                labeled("Expiry", vec![Item::Mono(settings.expiry_status.clone())]),
                labeled(
                    "Provider keys",
                    vec![Item::Button(button("permissions.keys", "Edit Keys…", true, move || {
                        edit_keys.request(Request::ShowCredentials)
                    }))],
                ),
            ],
            Some("Keys are stored in ~/.tool-agents/untype/.env, readable only by you.".into()),
        ),
    ]
}
