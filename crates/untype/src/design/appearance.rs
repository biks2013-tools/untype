//! Light or dark appearance, as SwiftUI's `colorScheme` / AppKit's `NSAppearance` (aqua, darkAqua).
//!
//! Port of how the Swift UI reads the appearance: the views resolve every semantic colour in the
//! effective appearance of their window (`NSApp.appearance`, `window.appearance`,
//! `.preferredColorScheme`). Here the appearance is read from the GPUI window and passed on.

use gpui_kit::{Window, WindowAppearance};
use objc2::rc::Retained;
use objc2_app_kit::{NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua};

/// `ColorScheme.light` / `.dark`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Appearance {
    Light,
    Dark,
}

impl Appearance {
    pub const ALL: [Appearance; 2] = [Appearance::Light, Appearance::Dark];

    /// The effective appearance of a GPUI window.
    pub fn of(window: &Window) -> Self {
        match window.appearance() {
            WindowAppearance::Light | WindowAppearance::VibrantLight => Appearance::Light,
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Appearance::Dark,
        }
    }

    pub fn is_dark(self) -> bool {
        self == Appearance::Dark
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        }
    }

    /// `NSAppearance(named: .aqua)` / `NSAppearance(named: .darkAqua)`.
    pub fn ns_appearance(self) -> Retained<NSAppearance> {
        let name = unsafe {
            match self {
                Appearance::Light => NSAppearanceNameAqua,
                Appearance::Dark => NSAppearanceNameDarkAqua,
            }
        };
        NSAppearance::appearanceNamed(name).expect("the aqua and darkAqua appearances always exist")
    }
}
