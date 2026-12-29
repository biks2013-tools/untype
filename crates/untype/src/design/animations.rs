//! SwiftUI's animation curves for GPUI.
//!
//! Port of the `.animation(_:value:)`, `withAnimation` and `.transition` sites of
//! `Sources/UntypeMac/*.swift` (the table is in `docs/design/ui-inventory.md`, "Animations"). The UI
//! uses only timing curves — `.easeInOut(duration:)` and `.easeOut(duration:)` — plus
//! `TimelineView(.animation(minimumInterval:))` redraw loops and `.transition(.opacity)`.
//!
//! SwiftUI's timing curves are the CoreAnimation cubic Béziers: easeInOut (0.42, 0, 0.58, 1),
//! easeIn (0.42, 0, 1, 1), easeOut (0, 0, 0.58, 1). GPUI's own `ease_in_out` is a quadratic and
//! must not be used for them.

use std::time::{Duration, Instant};

use gpui_kit::Animation;

/// A SwiftUI timing curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curve {
    /// `.linear`.
    Linear,
    /// `.easeIn`.
    EaseIn,
    /// `.easeOut`.
    EaseOut,
    /// `.easeInOut`.
    EaseInOut,
    /// `.timingCurve(c1x, c1y, c2x, c2y)`.
    Bezier(f32, f32, f32, f32),
}

impl Curve {
    fn control_points(self) -> (f32, f32, f32, f32) {
        match self {
            Curve::Linear => (0.0, 0.0, 1.0, 1.0),
            Curve::EaseIn => (0.42, 0.0, 1.0, 1.0),
            Curve::EaseOut => (0.0, 0.0, 0.58, 1.0),
            Curve::EaseInOut => (0.42, 0.0, 0.58, 1.0),
            Curve::Bezier(a, b, c, d) => (a, b, c, d),
        }
    }

    /// The progress (0…1) of the animated value at the fraction `t` (0…1) of the duration.
    pub fn value(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        if self == Curve::Linear || t <= 0.0 || t >= 1.0 {
            return t;
        }
        let (x1, y1, x2, y2) = self.control_points();
        let bezier = |p1: f32, p2: f32, s: f32| {
            let inv = 1.0 - s;
            3.0 * inv * inv * s * p1 + 3.0 * inv * s * s * p2 + s * s * s
        };
        // Solve x(s) = t by bisection (x is monotonic for control points in 0…1).
        let (mut low, mut high) = (0.0f32, 1.0f32);
        for _ in 0..32 {
            let middle = (low + high) / 2.0;
            if bezier(x1, x2, middle) < t {
                low = middle;
            } else {
                high = middle;
            }
        }
        bezier(y1, y2, (low + high) / 2.0)
    }
}

/// `Animation.easeInOut(duration:)` and friends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwiftAnimation {
    pub curve: Curve,
    /// Seconds.
    pub duration: f32,
}

impl SwiftAnimation {
    pub const fn ease_in_out(duration: f32) -> Self {
        SwiftAnimation { curve: Curve::EaseInOut, duration }
    }

    pub const fn ease_out(duration: f32) -> Self {
        SwiftAnimation { curve: Curve::EaseOut, duration }
    }

    pub const fn ease_in(duration: f32) -> Self {
        SwiftAnimation { curve: Curve::EaseIn, duration }
    }

    pub const fn linear(duration: f32) -> Self {
        SwiftAnimation { curve: Curve::Linear, duration }
    }

    /// The GPUI animation for `element.with_animation(id, animation, |element, progress| …)`:
    /// `progress` runs 0 → 1 along this curve.
    pub fn gpui(self) -> Animation {
        let curve = self.curve;
        Animation::new(Duration::from_secs_f32(self.duration)).with_easing(move |t| curve.value(t))
    }
}

/// The animations of the Swift UI (file:line of the Swift source in the names' comments).
pub mod sites {
    use super::SwiftAnimation;

    /// UntypeDesignSystem.swift:254 — `UntypeRecordButton`, `value: isRecording`.
    pub const RECORD_BUTTON: SwiftAnimation = SwiftAnimation::ease_in_out(0.18);
    /// NativeUntypeUILauncher.swift:3744 — root view, `value: monitorSidebarExpanded`.
    pub const MONITOR_SIDEBAR: SwiftAnimation = SwiftAnimation::ease_in_out(0.16);
    /// NativeUntypeUILauncher.swift:3745 — root view, `value: compactWindow`.
    pub const COMPACT_WINDOW: SwiftAnimation = SwiftAnimation::ease_in_out(0.18);
    /// NativeUntypeUILauncher.swift:5925 — overlay, `value: chipsCollapsed`.
    pub const OVERLAY_CHIPS: SwiftAnimation = SwiftAnimation::ease_out(0.15);
    /// NativeUntypeUILauncher.swift:5967 — overlay, `value: controller.trayOpen`.
    pub const OVERLAY_TRAY: SwiftAnimation = SwiftAnimation::ease_out(0.15);
    /// The redraw interval of `TimelineView(.animation(minimumInterval: 1.0 / 30.0))`
    /// (NativeUntypeUILauncher.swift:5498, 5632, 5662).
    pub const TIMELINE_30: f32 = 1.0 / 30.0;
    /// `TimelineView(.animation(minimumInterval: 1.0 / 60.0))`
    /// (CaretIndicator.swift:303, NativeUntypeUILauncher.swift:5883).
    pub const TIMELINE_60: f32 = 1.0 / 60.0;
}

/// A value that moves to its target along a SwiftUI curve: the state behind
/// `.animation(animation, value: target)` for one animatable number (a progress, an opacity, a width).
///
/// PORT-NOTE: SwiftUI does not shorten or skip these animations when "Reduce motion" is on (the
/// Swift code never reads `accessibilityReduceMotion`), so neither does this.
///
/// Keep it in the view; call [`Transition::set`] when the model value changes, read
/// [`Transition::value`] in `render`, and while [`Transition::is_running`] ask for the next frame
/// (`window.request_animation_frame()`).
#[derive(Clone, Copy, Debug)]
pub struct Transition {
    from: f32,
    to: f32,
    started: Option<Instant>,
    animation: SwiftAnimation,
}

impl Transition {
    /// At rest at `value`.
    pub fn new(value: f32, animation: SwiftAnimation) -> Self {
        Transition { from: value, to: value, started: None, animation }
    }

    /// Start moving to `target` from wherever the value is now (as SwiftUI retargets a running animation).
    pub fn set(&mut self, target: f32, now: Instant) {
        if target == self.to {
            return;
        }
        self.from = self.value(now);
        self.to = target;
        self.started = Some(now);
    }

    /// Jump to `target` without animating (`withAnimation(nil)`, the first render).
    pub fn snap(&mut self, target: f32) {
        self.from = target;
        self.to = target;
        self.started = None;
    }

    pub fn target(&self) -> f32 {
        self.to
    }

    pub fn value(&self, now: Instant) -> f32 {
        match self.started {
            None => self.to,
            Some(started) => {
                let t = now.saturating_duration_since(started).as_secs_f32() / self.animation.duration.max(f32::EPSILON);
                self.from + (self.to - self.from) * self.animation.curve.value(t)
            }
        }
    }

    pub fn is_running(&self, now: Instant) -> bool {
        self.started.is_some_and(|started| now.saturating_duration_since(started).as_secs_f32() < self.animation.duration)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reference values of CAMediaTimingFunction (easeInEaseOut, easeIn, easeOut) at t = 0.25, 0.5, 0.75.
    #[test]
    fn curves_match_core_animation() {
        let close = |a: f32, b: f32| (a - b).abs() < 0.0005;
        assert!(close(Curve::EaseInOut.value(0.25), 0.1291), "{}", Curve::EaseInOut.value(0.25));
        assert!(close(Curve::EaseInOut.value(0.5), 0.5));
        assert!(close(Curve::EaseInOut.value(0.75), 0.8709));
        assert!(close(Curve::EaseIn.value(0.5), 0.3154), "{}", Curve::EaseIn.value(0.5));
        assert!(close(Curve::EaseOut.value(0.5), 0.6846), "{}", Curve::EaseOut.value(0.5));
        assert_eq!(Curve::Linear.value(0.3), 0.3);
        assert_eq!(Curve::EaseInOut.value(0.0), 0.0);
        assert!(close(Curve::EaseInOut.value(1.0), 1.0));
    }

    #[test]
    fn transition_retargets_from_the_current_value() {
        let start = Instant::now();
        let mut transition = Transition::new(0.0, SwiftAnimation::linear(1.0));
        transition.set(1.0, start);
        let half = start + Duration::from_millis(500);
        assert!((transition.value(half) - 0.5).abs() < 1e-4);
        transition.set(0.0, half);
        assert!((transition.value(half) - 0.5).abs() < 1e-4);
        assert!((transition.value(half + Duration::from_millis(500)) - 0.25).abs() < 1e-4);
        assert!(!transition.is_running(half + Duration::from_secs(2)));
        assert_eq!(transition.value(half + Duration::from_secs(2)), 0.0);
    }
}
