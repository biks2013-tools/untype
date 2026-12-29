//! The semantic colours SwiftUI and AppKit give the Swift UI, resolved to sRGB.
//!
//! Port of every use of `Color.primary`, `.secondary`, `.tertiary`, `.quaternary`,
//! `Color.accentColor`, `Color.red`, `Color.orange`, `Color(nsColor: .windowBackgroundColor)`,
//! `Color(nsColor: .textBackgroundColor)` and the divider colour in `Sources/UntypeMac/*.swift`.
//!
//! The values are read at run time from `NSColor` under the wanted `NSAppearance`, exactly as
//! SwiftUI does, so they follow the user's accent colour, "Increase contrast" and later macOS
//! versions. `measured()` is the table measured on macOS 27.3.1 (default accent, standard contrast)
//! inside a running app; `docs/design/ui-inventory.md` holds the same table. Two things to know:
//!
//! - Five values are those of the look of macOS 26 (the stamp of `build.rs`): `windowBackgroundColor`
//!   (236 / 50 in the look before), the dark `separatorColor`, `placeholderTextColor`.
//! - `Color.accentColor` draws as `NSColor.controlAccentColor` — (0, 122, 255) with the default
//!   accent — not as the value `Color.accentColor.resolve(in:)` returns (0, 136, 255).

use std::cell::RefCell;
use std::collections::HashMap;

use block2::RcBlock;
use gpui_kit::Rgba;
use objc2::rc::Retained;
use objc2_app_kit::{NSColor, NSColorSpace};

use super::appearance::Appearance;

/// A dynamic system colour (an `NSColor` class property).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SystemColor {
    /// `NSColor.labelColor` — SwiftUI `Color.primary`, `.foregroundStyle(.primary)`.
    Label,
    /// `NSColor.secondaryLabelColor` — SwiftUI `Color.secondary`, `.foregroundStyle(.secondary)`.
    SecondaryLabel,
    /// `NSColor.tertiaryLabelColor` — SwiftUI `.foregroundStyle(.tertiary)`.
    TertiaryLabel,
    /// `NSColor.quaternaryLabelColor` — SwiftUI `.quaternary`.
    QuaternaryLabel,
    /// `NSColor.windowBackgroundColor`.
    WindowBackground,
    /// `NSColor.textBackgroundColor`.
    TextBackground,
    /// `NSColor.controlBackgroundColor`.
    ControlBackground,
    /// `NSColor.separatorColor` — SwiftUI `Divider()`.
    Separator,
    /// `NSColor.controlAccentColor` — SwiftUI `Color.accentColor`, `.tint`. Follows the user's accent colour.
    ControlAccent,
    /// `NSColor.selectedContentBackgroundColor` — selected list rows. Follows the accent colour.
    SelectedContentBackground,
    /// `NSColor.unemphasizedSelectedContentBackgroundColor` — selected rows in an inactive window.
    UnemphasizedSelectedContentBackground,
    /// `NSColor.selectedTextBackgroundColor`. Follows the accent colour.
    SelectedTextBackground,
    /// `NSColor.placeholderTextColor`.
    PlaceholderText,
    /// `NSColor.disabledControlTextColor`.
    DisabledControlText,
    /// `NSColor.keyboardFocusIndicatorColor`. Follows the accent colour.
    KeyboardFocusIndicator,
    /// `NSColor.linkColor`.
    Link,
    /// `NSColor.systemRedColor` — SwiftUI `Color.red`.
    SystemRed,
    /// `NSColor.systemOrangeColor` — SwiftUI `Color.orange`.
    SystemOrange,
    /// `NSColor.systemYellowColor`.
    SystemYellow,
    /// `NSColor.systemGreenColor`.
    SystemGreen,
    /// `NSColor.systemBlueColor`.
    SystemBlue,
    /// `NSColor.systemGrayColor`.
    SystemGray,
}

impl SystemColor {
    pub const ALL: [SystemColor; 22] = [
        SystemColor::Label,
        SystemColor::SecondaryLabel,
        SystemColor::TertiaryLabel,
        SystemColor::QuaternaryLabel,
        SystemColor::WindowBackground,
        SystemColor::TextBackground,
        SystemColor::ControlBackground,
        SystemColor::Separator,
        SystemColor::ControlAccent,
        SystemColor::SelectedContentBackground,
        SystemColor::UnemphasizedSelectedContentBackground,
        SystemColor::SelectedTextBackground,
        SystemColor::PlaceholderText,
        SystemColor::DisabledControlText,
        SystemColor::KeyboardFocusIndicator,
        SystemColor::Link,
        SystemColor::SystemRed,
        SystemColor::SystemOrange,
        SystemColor::SystemYellow,
        SystemColor::SystemGreen,
        SystemColor::SystemBlue,
        SystemColor::SystemGray,
    ];

    /// The `NSColor` property name.
    pub fn name(self) -> &'static str {
        match self {
            SystemColor::Label => "labelColor",
            SystemColor::SecondaryLabel => "secondaryLabelColor",
            SystemColor::TertiaryLabel => "tertiaryLabelColor",
            SystemColor::QuaternaryLabel => "quaternaryLabelColor",
            SystemColor::WindowBackground => "windowBackgroundColor",
            SystemColor::TextBackground => "textBackgroundColor",
            SystemColor::ControlBackground => "controlBackgroundColor",
            SystemColor::Separator => "separatorColor",
            SystemColor::ControlAccent => "controlAccentColor",
            SystemColor::SelectedContentBackground => "selectedContentBackgroundColor",
            SystemColor::UnemphasizedSelectedContentBackground => "unemphasizedSelectedContentBackgroundColor",
            SystemColor::SelectedTextBackground => "selectedTextBackgroundColor",
            SystemColor::PlaceholderText => "placeholderTextColor",
            SystemColor::DisabledControlText => "disabledControlTextColor",
            SystemColor::KeyboardFocusIndicator => "keyboardFocusIndicatorColor",
            SystemColor::Link => "linkColor",
            SystemColor::SystemRed => "systemRedColor",
            SystemColor::SystemOrange => "systemOrangeColor",
            SystemColor::SystemYellow => "systemYellowColor",
            SystemColor::SystemGreen => "systemGreenColor",
            SystemColor::SystemBlue => "systemBlueColor",
            SystemColor::SystemGray => "systemGrayColor",
        }
    }

    /// Whether the colour changes with System Settings → Appearance → Accent colour.
    pub fn follows_accent(self) -> bool {
        matches!(
            self,
            SystemColor::ControlAccent
                | SystemColor::SelectedContentBackground
                | SystemColor::SelectedTextBackground
                | SystemColor::KeyboardFocusIndicator
        )
    }

    fn ns_color(self) -> Retained<NSColor> {
        match self {
            SystemColor::Label => NSColor::labelColor(),
            SystemColor::SecondaryLabel => NSColor::secondaryLabelColor(),
            SystemColor::TertiaryLabel => NSColor::tertiaryLabelColor(),
            SystemColor::QuaternaryLabel => NSColor::quaternaryLabelColor(),
            SystemColor::WindowBackground => NSColor::windowBackgroundColor(),
            SystemColor::TextBackground => NSColor::textBackgroundColor(),
            SystemColor::ControlBackground => NSColor::controlBackgroundColor(),
            SystemColor::Separator => NSColor::separatorColor(),
            SystemColor::ControlAccent => NSColor::controlAccentColor(),
            SystemColor::SelectedContentBackground => NSColor::selectedContentBackgroundColor(),
            SystemColor::UnemphasizedSelectedContentBackground => {
                NSColor::unemphasizedSelectedContentBackgroundColor()
            }
            SystemColor::SelectedTextBackground => NSColor::selectedTextBackgroundColor(),
            SystemColor::PlaceholderText => NSColor::placeholderTextColor(),
            SystemColor::DisabledControlText => NSColor::disabledControlTextColor(),
            SystemColor::KeyboardFocusIndicator => NSColor::keyboardFocusIndicatorColor(),
            SystemColor::Link => NSColor::linkColor(),
            SystemColor::SystemRed => NSColor::systemRedColor(),
            SystemColor::SystemOrange => NSColor::systemOrangeColor(),
            SystemColor::SystemYellow => NSColor::systemYellowColor(),
            SystemColor::SystemGreen => NSColor::systemGreenColor(),
            SystemColor::SystemBlue => NSColor::systemBlueColor(),
            SystemColor::SystemGray => NSColor::systemGrayColor(),
        }
    }

    /// The colour as macOS resolves it now for `appearance`: `NSColor.<name>.usingColorSpace(.sRGB)`
    /// inside `NSAppearance.performAsCurrentDrawingAppearance`. Cached; call
    /// [`invalidate_system_colors`] when `NSSystemColorsDidChangeNotification` arrives.
    pub fn resolve(self, appearance: Appearance) -> Rgba {
        thread_local! {
            static CACHE: RefCell<HashMap<(SystemColor, Appearance), Rgba>> = RefCell::new(HashMap::new());
        }
        if INVALIDATED.with(|flag| flag.replace(false)) {
            CACHE.with(|cache| cache.borrow_mut().clear());
        }
        if let Some(color) = CACHE.with(|cache| cache.borrow().get(&(self, appearance)).copied()) {
            return color;
        }
        let color = self.resolve_uncached(appearance);
        CACHE.with(|cache| cache.borrow_mut().insert((self, appearance), color));
        color
    }

    fn resolve_uncached(self, appearance: Appearance) -> Rgba {
        let out = std::rc::Rc::new(std::cell::Cell::new(None::<Rgba>));
        let block = RcBlock::new({
            let out = out.clone();
            move || {
                let srgb = NSColorSpace::sRGBColorSpace();
                if let Some(color) = self.ns_color().colorUsingColorSpace(&srgb) {
                    out.set(Some(Rgba {
                        r: color.redComponent() as f32,
                        g: color.greenComponent() as f32,
                        b: color.blueComponent() as f32,
                        a: color.alphaComponent() as f32,
                    }));
                }
            }
        });
        appearance.ns_appearance().performAsCurrentDrawingAppearance(&block);
        out.get().unwrap_or_else(|| panic!("NSColor.{} has no sRGB form", self.name()))
    }

    /// The value measured on macOS 27.3.1 (build 26C91), default accent colour, standard contrast,
    /// in a running app, as 8-bit sRGB plus alpha. Documentation and test reference; the UI uses
    /// [`SystemColor::resolve`].
    pub fn measured(self, appearance: Appearance) -> [f32; 4] {
        let dark = appearance.is_dark();
        let (rgb, a): ([u8; 3], f32) = match (self, dark) {
            (SystemColor::Label, false) => ([0, 0, 0], 0.8471),
            (SystemColor::Label, true) => ([255, 255, 255], 0.8471),
            (SystemColor::SecondaryLabel, false) => ([0, 0, 0], 0.4980),
            (SystemColor::SecondaryLabel, true) => ([255, 255, 255], 0.5490),
            (SystemColor::TertiaryLabel, false) => ([0, 0, 0], 0.2588),
            (SystemColor::TertiaryLabel, true) => ([255, 255, 255], 0.2471),
            (SystemColor::QuaternaryLabel, false) => ([0, 0, 0], 0.0980),
            (SystemColor::QuaternaryLabel, true) => ([255, 255, 255], 0.0980),
            (SystemColor::WindowBackground, false) => ([255, 255, 255], 1.0),
            (SystemColor::WindowBackground, true) => ([30, 30, 30], 1.0),
            (SystemColor::TextBackground, false) => ([255, 255, 255], 1.0),
            (SystemColor::TextBackground, true) => ([30, 30, 30], 1.0),
            (SystemColor::ControlBackground, false) => ([255, 255, 255], 1.0),
            (SystemColor::ControlBackground, true) => ([30, 30, 30], 1.0),
            (SystemColor::Separator, false) => ([0, 0, 0], 0.0980),
            (SystemColor::Separator, true) => ([255, 255, 255], 0.1200),
            (SystemColor::ControlAccent, _) => ([0, 122, 255], 1.0),
            (SystemColor::SelectedContentBackground, false) => ([0, 100, 225], 1.0),
            (SystemColor::SelectedContentBackground, true) => ([0, 89, 209], 1.0),
            (SystemColor::UnemphasizedSelectedContentBackground, false) => ([220, 220, 220], 1.0),
            (SystemColor::UnemphasizedSelectedContentBackground, true) => ([70, 70, 70], 1.0),
            (SystemColor::SelectedTextBackground, false) => ([179, 215, 255], 1.0),
            (SystemColor::SelectedTextBackground, true) => ([63, 99, 139], 1.0),
            (SystemColor::PlaceholderText, false) => ([0, 0, 0], 0.4980),
            (SystemColor::PlaceholderText, true) => ([255, 255, 255], 0.5490),
            (SystemColor::DisabledControlText, false) => ([0, 0, 0], 0.2471),
            (SystemColor::DisabledControlText, true) => ([255, 255, 255], 0.2471),
            (SystemColor::KeyboardFocusIndicator, false) => ([0, 103, 244], 0.4980),
            (SystemColor::KeyboardFocusIndicator, true) => ([26, 169, 255], 0.4980),
            (SystemColor::Link, false) => ([0, 104, 218], 1.0),
            (SystemColor::Link, true) => ([65, 156, 255], 1.0),
            (SystemColor::SystemRed, false) => ([255, 56, 60], 1.0),
            (SystemColor::SystemRed, true) => ([255, 66, 69], 1.0),
            (SystemColor::SystemOrange, false) => ([255, 141, 40], 1.0),
            (SystemColor::SystemOrange, true) => ([255, 146, 48], 1.0),
            (SystemColor::SystemYellow, false) => ([255, 204, 0], 1.0),
            (SystemColor::SystemYellow, true) => ([255, 214, 0], 1.0),
            (SystemColor::SystemGreen, false) => ([52, 199, 89], 1.0),
            (SystemColor::SystemGreen, true) => ([48, 209, 88], 1.0),
            (SystemColor::SystemBlue, false) => ([0, 136, 255], 1.0),
            (SystemColor::SystemBlue, true) => ([0, 145, 255], 1.0),
            (SystemColor::SystemGray, false) => ([142, 142, 147], 1.0),
            (SystemColor::SystemGray, true) => ([152, 152, 157], 1.0),
        };
        [rgb[0] as f32 / 255.0, rgb[1] as f32 / 255.0, rgb[2] as f32 / 255.0, a]
    }
}

thread_local! {
    static INVALIDATED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Forget the cached colours (the accent colour or the contrast setting changed). Main thread.
pub fn invalidate_system_colors() {
    INVALIDATED.with(|flag| flag.set(true));
}

/// `Color.opacity(_:)`: multiplies the alpha.
pub fn with_opacity(color: Rgba, opacity: f32) -> Rgba {
    Rgba { a: color.a * opacity, ..color }
}

/// `Color(.sRGB, red:green:blue:opacity:)`.
pub const fn srgb(r: f32, g: f32, b: f32, a: f32) -> Rgba {
    Rgba { r, g, b, a }
}

/// `Color.white`.
pub const WHITE: Rgba = srgb(1.0, 1.0, 1.0, 1.0);
/// `Color.black`.
pub const BLACK: Rgba = srgb(0.0, 0.0, 0.0, 1.0);
/// `Color.clear`.
pub const CLEAR: Rgba = srgb(0.0, 0.0, 0.0, 0.0);

/// The SwiftUI names of the system colours, resolved for one appearance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub appearance: Appearance,
    /// `Color.primary`, `.foregroundStyle(.primary)`.
    pub primary: Rgba,
    /// `Color.secondary`, `.foregroundStyle(.secondary)`.
    pub secondary: Rgba,
    /// `.foregroundStyle(.tertiary)`.
    pub tertiary: Rgba,
    /// `.quaternary`.
    pub quaternary: Rgba,
    /// `Color.accentColor`.
    pub accent: Rgba,
    /// `Color.red`.
    pub red: Rgba,
    /// `Color.orange`.
    pub orange: Rgba,
    /// `Color(nsColor: .windowBackgroundColor)`.
    pub window_background: Rgba,
    /// `Color(nsColor: .textBackgroundColor)`.
    pub text_background: Rgba,
    /// The colour of `Divider()`.
    pub separator: Rgba,
}

impl Palette {
    pub fn new(appearance: Appearance) -> Self {
        Palette {
            appearance,
            primary: SystemColor::Label.resolve(appearance),
            secondary: SystemColor::SecondaryLabel.resolve(appearance),
            tertiary: SystemColor::TertiaryLabel.resolve(appearance),
            quaternary: SystemColor::QuaternaryLabel.resolve(appearance),
            accent: SystemColor::ControlAccent.resolve(appearance),
            red: SystemColor::SystemRed.resolve(appearance),
            orange: SystemColor::SystemOrange.resolve(appearance),
            window_background: SystemColor::WindowBackground.resolve(appearance),
            text_background: SystemColor::TextBackground.resolve(appearance),
            separator: SystemColor::Separator.resolve(appearance),
        }
    }

    /// The palette of the window's effective appearance.
    pub fn of(window: &gpui_kit::Window) -> Self {
        Palette::new(Appearance::of(window))
    }

    /// The palette for content drawn ON a SwiftUI material (`.background(.thinMaterial, in: …)`):
    /// there SwiftUI draws the hierarchical styles (`.primary` … `.quaternary`) "vibrantly", with
    /// other strengths than on a plain background. Colours given explicitly (`Color.red`, the
    /// design tokens, `Color.primary.opacity(_)` used as a fill) are not changed.
    ///
    /// Measured on text over `.thinMaterial` and `.regularMaterial` (equal within 2 levels) on the
    /// window background, as the opacity of black (light) or white (dark) that gives the same
    /// pixels: light 0.699 / 0.542 / 0.275 / 0.110 (71, 108, 171, 210 on 236), dark 0.898 / 0.612 /
    /// 0.322 / 0.176 (234, 176, 116, 86 on 50). The real blend is not source-over, so these hold on
    /// the window background, where the UI uses materials.
    pub fn on_material(self) -> Self {
        let (base, strengths) = match self.appearance {
            Appearance::Light => (0.0, [0.699, 0.542, 0.275, 0.110]),
            Appearance::Dark => (1.0, [0.898, 0.612, 0.322, 0.176]),
        };
        let level = |alpha: f32| srgb(base, base, base, alpha);
        Palette {
            primary: level(strengths[0]),
            secondary: level(strengths[1]),
            tertiary: level(strengths[2]),
            quaternary: level(strengths[3]),
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything but the colours that follow the user's accent resolves to the measured table in
    /// a test process too (the test executable carries the same SDK stamp as the app, see
    /// `build.rs`; without it `windowBackgroundColor`, `separatorColor` and `placeholderTextColor`
    /// resolve to other values).
    #[test]
    fn resolved_colors_match_the_measured_table() {
        let mut wrong = Vec::new();
        for appearance in Appearance::ALL {
            for color in SystemColor::ALL {
                if color.follows_accent() {
                    continue;
                }
                let got = color.resolve(appearance);
                let want = color.measured(appearance);
                let close = [got.r, got.g, got.b, got.a].into_iter().zip(want).all(|(got, want)| (got - want).abs() < 0.003);
                if !close {
                    wrong.push(format!("{} {appearance:?}: {:?} vs {want:?}", color.name(), [got.r, got.g, got.b, got.a]));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }
}
