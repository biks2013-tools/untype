//! SwiftUI materials (`.thinMaterial`, `.regularMaterial`) and `NSVisualEffectView` for GPUI.
//!
//! Port of the 18 `.background(.thinMaterial …)` / `.background(.regularMaterial …)` of the Swift UI.
//! No Swift file creates an `NSVisualEffectView` and no window is translucent: every material sits
//! inside an opaque window, where SwiftUI blends it with the views BEHIND IT IN THE SAME WINDOW.
//!
//! What a material does there, measured on macOS 27.3.1 (gallery captures, scale 2):
//!
//! | backdrop (sRGB 0–255)        | thin, light   | regular, light | thin, dark   | regular, dark |
//! |------------------------------|---------------|----------------|--------------|---------------|
//! | window background 236 / 50   | 236…239, 234…236, 234…236 | 236…237, 235, 235 | 50…53, 48…50, 48…49 | 50…51, 48…49, 48 |
//! | accent amber (245, 163, 66)  | (241, 194, 101) | (237, 206, 130) | (171, 100, 29) | (152, 87, 33) |
//!
//! Over the window background a material is the background itself, to within 3 levels (it adds a
//! faint noise texture, which is where the spread comes from). Over a coloured backdrop it blurs,
//! changes saturation and brightness per channel and mixes towards the window grey; the amber row
//! does not fit `backdrop * (1 - a) + tint * a` for any grey tint, in either colour space, so
//! there is no fill colour that reproduces it in general. GPUI cannot blur what is drawn under an
//! element either.
//!
//! Every material in the Swift UI lies on the window background or on another material on it, so
//! [`Material::fill`] is what such a use shows: nothing (a clear fill); the shape then only carries
//! its stroke. A material over anything else must be sampled from the Swift window and given an
//! explicit colour; the gallery's last row shows the two cases that are not reproduced (amber,
//! stripes).
//!
//! A material that shows what is BEHIND THE WINDOW (a sidebar, a popover, a HUD panel — none in
//! the Swift UI today, whose windows are opaque) is reproducible exactly: [`visual_effect_view`]
//! puts a real `NSVisualEffectView` into the GPUI window as a GPUI `NativeView`, which GPUI
//! composites beneath its own content and shows wherever the handle is used as an element.
//! `WindowBackgroundAppearance::Blurred` is the cruder alternative (the window server blurs what
//! is behind the whole window, without a material's tint).

use gpui_kit::{Rgba, Window};
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView,
};

use super::appearance::Appearance;

/// SwiftUI `Material`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Material {
    /// `.ultraThinMaterial`.
    UltraThin,
    /// `.thinMaterial`.
    Thin,
    /// `.regularMaterial`.
    Regular,
    /// `.thickMaterial`.
    Thick,
    /// `.ultraThickMaterial`.
    UltraThick,
}

impl Material {
    /// The fill that stands for the material where the Swift UI uses it: over the window
    /// background. Measured: the material leaves that background unchanged (see the module text),
    /// in light and in dark appearance, so the fill is clear.
    pub fn fill(self, _appearance: Appearance) -> Rgba {
        Rgba { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }
    }

    /// What the material shows over the accent amber (245, 163, 66), as measured; the only coloured
    /// backdrop measured. For reference and for the gallery.
    pub fn measured_over_amber(self, appearance: Appearance) -> Option<Rgba> {
        let (r, g, b) = match (self, appearance) {
            (Material::Thin, Appearance::Light) => (241, 194, 101),
            (Material::Regular, Appearance::Light) => (237, 206, 130),
            (Material::Thin, Appearance::Dark) => (171, 100, 29),
            (Material::Regular, Appearance::Dark) => (152, 87, 33),
            _ => return None,
        };
        Some(Rgba { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a: 1.0 })
    }
}

pub use gpui_lib::appkit::ns_view;

/// An `NSVisualEffectView` as a GPUI element: `material` drawn from what is behind the window.
///
/// Use the returned handle as an element (`div().child(view.clone())`, sized by its parent or its
/// own style); elements painted after it are drawn over it. Keep the handle for as long as the
/// view is shown. GPUI treats a native view as opaque and rectangular: round its corners with
/// `NSVisualEffectView.maskImage` (the handle of the AppKit view is returned for that), not with a
/// GPUI corner radius.
pub fn visual_effect_view(
    material: NSVisualEffectMaterial,
    blending_mode: NSVisualEffectBlendingMode,
    state: NSVisualEffectState,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) -> gpui_kit::Result<(gpui_kit::NativeView, Retained<NSVisualEffectView>)> {
    // GPUI's windows and their contexts live on the main thread.
    let mtm = MainThreadMarker::new().expect("a GPUI window is used on the main thread");
    let effect = NSVisualEffectView::initWithFrame(
        NSVisualEffectView::alloc(mtm),
        objc2_foundation::NSRect::new(objc2_foundation::NSPoint::new(0.0, 0.0), objc2_foundation::NSSize::new(1.0, 1.0)),
    );
    effect.setMaterial(material);
    effect.setBlendingMode(blending_mode);
    effect.setState(state);
    let view = super::native_view(&effect, window, cx)?;
    Ok((view, effect))
}
