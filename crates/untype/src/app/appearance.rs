//! `.preferredColorScheme` on a window: light, dark, or None, the system's.

use objc2_app_kit::{NSAppearanceCustomization as _, NSWindow};

use crate::design::Appearance;

pub fn apply(window: &NSWindow, scheme: Option<Appearance>) {
    let wanted = scheme.map(Appearance::ns_appearance);
    let current = window.appearance().map(|appearance| appearance.name().to_string());
    if current != wanted.as_ref().map(|appearance| appearance.name().to_string()) {
        window.setAppearance(wanted.as_deref());
    }
}
