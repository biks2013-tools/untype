//! Port of Sources/UntypeMac/KeystrokeForwardingApps.swift

use untype_core::swift_compat;

/// Apps that pass the keyboard on to another computer: virtual machines and
/// remote desktops. They forward which physical key was pressed and drop the
/// text a synthetic key event carries, so untype's Unicode keystrokes arrive
/// as the same key over and over ("aaa…" or "ααα…"). Only real keys
/// (Command-V, Backspace, Return) and the shared clipboard reach the other
/// side, so text goes to these apps by pasting, never by typing.
pub enum KeystrokeForwardingApps {}

impl KeystrokeForwardingApps {
    /// The value logged as `target_kind` for these apps.
    pub const TARGET_KIND: &'static str = "keystroke-forwarding";

    pub fn contains(bundle_identifier: Option<&str>) -> bool {
        const EXACT: [&str; 12] = [
            "com.vmware.fusion",
            "com.vmware.horizon",
            "com.utmapp.utm",
            "com.microsoft.rdc.macos",
            "com.microsoft.rdc.mac",
            "com.citrix.receiver.icaviewer.mac",
            "com.apple.screensharing",
            "com.realvnc.vncviewer",
            "com.teamviewer.teamviewer",
            "com.philandro.anydesk",
            "com.jumpdesktop.jump-desktop",
            "com.microsoft.windowsapp",
        ];
        let Some(bundle_identifier) = bundle_identifier else {
            return false;
        };
        let normalized = swift_compat::lowercased(bundle_identifier);
        if EXACT.contains(&normalized.as_str()) {
            return true;
        }
        swift_compat::has_prefix(&normalized, "com.parallels.")
            || swift_compat::has_prefix(&normalized, "org.virtualbox.")
            || swift_compat::has_prefix(&normalized, "com.utmapp.")
    }
}
