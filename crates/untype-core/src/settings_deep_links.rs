//! Port of Sources/UntypeCore/SettingsDeepLinks.swift

use crate::swift_compat::{OperatingSystemVersion, operating_system_version};

/// Deep links into the macOS System Settings privacy panes.
///
/// macOS 27 renamed the Accessibility pane to "Device Control and Data Access"
/// and stopped honouring the legacy `com.apple.preference.security` scheme. The
/// legacy URL still opens System Settings — `open` and `NSWorkspace.open` both
/// report success — but it lands on General instead of the requested pane, so
/// there is no runtime signal to detect the failure and retry with the other
/// scheme. The scheme has to be chosen up front, by OS version.
///
/// The pre-27 branch is the exact string that shipped before, so behaviour on
/// macOS 14-26 is unchanged.
///
/// Every entry point takes the choice as a parameter that defaults to this
/// Mac's own macOS, so tests can exercise both branches on either OS instead of
/// only the one the test machine happens to run.
///
/// Rust has no overloading: where Swift has `name` and `name(modernScheme:)`,
/// the first is `name()` and the second `name_with(modern_scheme)`.
pub enum UntypeSettingsDeepLink {}

/// Swift `UntypeSettingsDeepLink.Pane`.
///
/// Privacy panes untype links to. The raw values are the anchors both URL
/// schemes use; only the prefix differs between them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UntypeSettingsDeepLinkPane {
    Microphone,
    Accessibility,
    InputMonitoring,
    ScreenCapture,
}

impl UntypeSettingsDeepLinkPane {
    /// Swift `allCases`.
    pub const ALL_CASES: [Self; 4] = [Self::Microphone, Self::Accessibility, Self::InputMonitoring, Self::ScreenCapture];

    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Microphone => "Privacy_Microphone",
            Self::Accessibility => "Privacy_Accessibility",
            Self::InputMonitoring => "Privacy_ListenEvent",
            Self::ScreenCapture => "Privacy_ScreenCapture",
        }
    }

    /// Swift `Pane(rawValue:)`.
    pub fn from_raw(raw_value: &str) -> Option<Self> {
        Self::ALL_CASES.into_iter().find(|pane| pane.as_str() == raw_value)
    }
}

impl UntypeSettingsDeepLink {
    #[doc(hidden)]
    pub const LEGACY_PREFIX: &'static str = "x-apple.systempreferences:com.apple.preference.security?";
    #[doc(hidden)]
    pub const MODERN_PREFIX: &'static str = "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?";

    /// First macOS version that renamed the Accessibility pane and dropped the
    /// legacy scheme.
    #[doc(hidden)]
    pub const MODERN_SETTINGS_MAJOR_VERSION: i64 = 27;

    /// Swift `usesModernScheme(on:)`.
    #[doc(hidden)]
    pub fn uses_modern_scheme_on(version: OperatingSystemVersion) -> bool {
        version.major_version >= Self::MODERN_SETTINGS_MAJOR_VERSION
    }

    #[doc(hidden)]
    pub fn uses_modern_scheme() -> bool {
        Self::uses_modern_scheme_on(operating_system_version())
    }

    /// Swift `url(for:)`.
    pub fn url(pane: UntypeSettingsDeepLinkPane) -> String {
        Self::url_with(pane, Self::uses_modern_scheme())
    }

    /// Swift `url(for:modernScheme:)`.
    #[doc(hidden)]
    pub fn url_with(pane: UntypeSettingsDeepLinkPane, modern_scheme: bool) -> String {
        format!("{}{}", if modern_scheme { Self::MODERN_PREFIX } else { Self::LEGACY_PREFIX }, pane.as_str())
    }

    /// What the Accessibility pane is called in System Settings on this macOS,
    /// so the on-screen instructions match what the user actually sees.
    pub fn accessibility_pane_name() -> String {
        Self::accessibility_pane_name_with(Self::uses_modern_scheme())
    }

    #[doc(hidden)]
    pub fn accessibility_pane_name_with(modern_scheme: bool) -> String {
        if modern_scheme { "Device Control and Data Access" } else { "Accessibility" }.to_string()
    }

    /// Title of the onboarding card for this permission. Before macOS 27 the
    /// card said "Accessibility trust"; the renamed pane already reads as a
    /// capability, so it stands alone.
    pub fn accessibility_card_title() -> String {
        Self::accessibility_card_title_with(Self::uses_modern_scheme())
    }

    #[doc(hidden)]
    pub fn accessibility_card_title_with(modern_scheme: bool) -> String {
        if modern_scheme { Self::accessibility_pane_name_with(true) } else { "Accessibility trust".to_string() }
    }

    /// `System Settings › Privacy & Security › <pane>` for the Accessibility
    /// pane, in the wording of this macOS.
    pub fn accessibility_pane_path() -> String {
        Self::accessibility_pane_path_with(Self::uses_modern_scheme())
    }

    #[doc(hidden)]
    pub fn accessibility_pane_path_with(modern_scheme: bool) -> String {
        format!("System Settings › Privacy & Security › {}", Self::accessibility_pane_name_with(modern_scheme))
    }
}

// Port of Tests/UntypeMacTests/SettingsDeepLinkTests.swift
#[cfg(test)]
mod tests {
    use super::*;

    const LEGACY_PREFIX: &str = "x-apple.systempreferences:com.apple.preference.security?";
    const MODERN_PREFIX: &str = "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?";

    fn all_panes() -> [UntypeSettingsDeepLinkPane; 4] {
        UntypeSettingsDeepLinkPane::ALL_CASES
    }

    fn version(major: i64) -> OperatingSystemVersion {
        OperatingSystemVersion::new(major, 0, 0)
    }

    // MARK: - the version gate itself

    #[test]
    fn mac_os_up_to_26_keeps_the_legacy_scheme() {
        for major in [14, 15, 23, 26] {
            assert!(!UntypeSettingsDeepLink::uses_modern_scheme_on(version(major)));
        }
    }

    #[test]
    fn mac_os_27_and_later_uses_the_modern_scheme() {
        for major in [27, 28, 40] {
            assert!(UntypeSettingsDeepLink::uses_modern_scheme_on(version(major)));
        }
    }

    #[test]
    fn the_gate_turns_exactly_at_mac_os_27() {
        assert!(!UntypeSettingsDeepLink::uses_modern_scheme_on(OperatingSystemVersion::new(26, 9, 9)));
        assert!(UntypeSettingsDeepLink::uses_modern_scheme_on(version(27)));
    }

    // MARK: - the URLs each branch produces

    #[test]
    fn the_legacy_branch_is_byte_identical_to_what_shipped_before() {
        // These four strings were hardcoded in the app before the gate existed.
        // macOS 14-26 must keep getting exactly them.
        assert_eq!(
            UntypeSettingsDeepLink::url_with(UntypeSettingsDeepLinkPane::Microphone, false),
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
        );
        assert_eq!(
            UntypeSettingsDeepLink::url_with(UntypeSettingsDeepLinkPane::Accessibility, false),
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
        );
        assert_eq!(
            UntypeSettingsDeepLink::url_with(UntypeSettingsDeepLinkPane::InputMonitoring, false),
            "x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent"
        );
        assert_eq!(
            UntypeSettingsDeepLink::url_with(UntypeSettingsDeepLinkPane::ScreenCapture, false),
            "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"
        );
    }

    #[test]
    fn the_modern_branch_is_the_scheme_confirmed_on_mac_os_27() {
        // Confirmed by hand on macOS 27.0.1: this one navigates, the legacy one
        // opens General.
        assert_eq!(
            UntypeSettingsDeepLink::url_with(UntypeSettingsDeepLinkPane::Accessibility, true),
            "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_Accessibility"
        );
        assert_eq!(
            UntypeSettingsDeepLink::url_with(UntypeSettingsDeepLinkPane::InputMonitoring, true),
            "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_ListenEvent"
        );
    }

    #[test]
    fn both_branches_keep_the_pane_anchors_and_differ_only_in_the_prefix() {
        for pane in all_panes() {
            let legacy = UntypeSettingsDeepLink::url_with(pane, false);
            let modern = UntypeSettingsDeepLink::url_with(pane, true);
            assert_eq!(legacy, format!("{LEGACY_PREFIX}{}", pane.as_str()));
            assert_eq!(modern, format!("{MODERN_PREFIX}{}", pane.as_str()));
            assert_ne!(legacy, modern);
            // Swift: `URL(string:) != nil`.
            assert!(url::Url::parse(&legacy).is_ok());
            assert!(url::Url::parse(&modern).is_ok());
        }
    }

    #[test]
    fn the_four_pane_anchors_are_the_ones_mac_os_understands() {
        assert_eq!(UntypeSettingsDeepLinkPane::Microphone.as_str(), "Privacy_Microphone");
        assert_eq!(UntypeSettingsDeepLinkPane::Accessibility.as_str(), "Privacy_Accessibility");
        assert_eq!(UntypeSettingsDeepLinkPane::InputMonitoring.as_str(), "Privacy_ListenEvent");
        assert_eq!(UntypeSettingsDeepLinkPane::ScreenCapture.as_str(), "Privacy_ScreenCapture");
    }

    // MARK: - the on-screen wording

    #[test]
    fn the_pane_is_named_the_way_each_mac_os_names_it() {
        assert_eq!(UntypeSettingsDeepLink::accessibility_pane_name_with(false), "Accessibility");
        assert_eq!(UntypeSettingsDeepLink::accessibility_pane_name_with(true), "Device Control and Data Access");
        assert_eq!(
            UntypeSettingsDeepLink::accessibility_pane_path_with(false),
            "System Settings › Privacy & Security › Accessibility"
        );
        assert_eq!(
            UntypeSettingsDeepLink::accessibility_pane_path_with(true),
            "System Settings › Privacy & Security › Device Control and Data Access"
        );
    }

    // MARK: - what this Mac actually gets

    #[test]
    fn the_host_resolves_to_the_branch_its_mac_os_needs() {
        let expect_modern = UntypeSettingsDeepLink::uses_modern_scheme_on(operating_system_version());
        for pane in all_panes() {
            assert_eq!(UntypeSettingsDeepLink::url(pane), UntypeSettingsDeepLink::url_with(pane, expect_modern));
        }
        assert_eq!(
            UntypeSettingsDeepLink::accessibility_pane_name(),
            UntypeSettingsDeepLink::accessibility_pane_name_with(expect_modern)
        );
    }

    // MARK: - macOS 26 and earlier must be untouched

    /// Every user-visible string the gate feeds, as it read before the gate existed.
    /// These are copied from the pre-gate source; if a change makes macOS 26 say
    /// anything else, this fails.
    #[test]
    fn pre_27_wording_is_exactly_what_shipped_before() {
        assert_eq!(UntypeSettingsDeepLink::accessibility_pane_name_with(false), "Accessibility");
        assert_eq!(UntypeSettingsDeepLink::accessibility_card_title_with(false), "Accessibility trust");
        assert_eq!(
            UntypeSettingsDeepLink::accessibility_pane_path_with(false),
            "System Settings › Privacy & Security › Accessibility"
        );

        // The guide block title, step and button label are built from the pane name.
        assert_eq!(
            format!("{} (push-to-talk hotkey and text insertion)", UntypeSettingsDeepLink::accessibility_pane_name_with(false)),
            "Accessibility (push-to-talk hotkey and text insertion)"
        );
        assert_eq!(
            format!("Open {} settings", UntypeSettingsDeepLink::accessibility_pane_name_with(false)),
            "Open Accessibility settings"
        );
        assert_eq!(
            format!("Grant {}", UntypeSettingsDeepLink::accessibility_pane_name_with(false)),
            "Grant Accessibility"
        );
        assert_eq!(
            format!(
                "How to enable Microphone, {} and Input Monitoring",
                UntypeSettingsDeepLink::accessibility_pane_name_with(false)
            ),
            "How to enable Microphone, Accessibility and Input Monitoring"
        );

        // WindowTextCapture keeps its own arrow separators, not the guide's.
        assert_eq!(
            format!(
                "Accessibility permission is missing: allow untype in System Settings → Privacy & Security → {}.",
                UntypeSettingsDeepLink::accessibility_pane_name_with(false)
            ),
            "Accessibility permission is missing: allow untype in System Settings → Privacy & Security → Accessibility."
        );
    }

    #[test]
    fn mac_os_27_gets_the_renamed_pane_everywhere() {
        assert_eq!(UntypeSettingsDeepLink::accessibility_pane_name_with(true), "Device Control and Data Access");
        assert_eq!(UntypeSettingsDeepLink::accessibility_card_title_with(true), "Device Control and Data Access");
    }
}
