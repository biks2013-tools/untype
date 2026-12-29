//! Port of Sources/UntypeMac/UntypeDesignSystem.swift
//!
//! Design system for the untype macOS UI. Tokens and primitives mirror the design handoff bundle
//! (docs/reference/design-bundle-macos-modernization/ in the Swift project). The Swift views are
//! SwiftUI `View` structs; here each is a GPUI `RenderOnce` component with the same name, the same
//! properties and the same defaults (`new(required…)` plus `with`-style setters for Swift's default
//! arguments). Numbers are the Swift ones; Swift line numbers are given at each declaration.
//!
//! Every component takes an opacity factor (`dim`) on all its colours: that is how SwiftUI's plain
//! button style shows the pressed (0.75) and the disabled (0.5) state of its label, see
//! `gpui_lib::kept::PlainButton`.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Bounds, ClickEvent, PathBuilder, canvas, point, size, ElementId, IntoElement, ParentElement, RenderOnce, Rgba, SharedString, Styled, Window,
    div, px,
};

use super::materials::Material;
use super::{PlainButton, PlainButtonState};
use super::sf_symbols::sf_symbol;
use super::shapes::{circular_rounded_rect, continuous_rounded_rectangle, outside_shadow, CAPSULE_RADIUS, UnitPoint, to_hsla, mix, swift_linear_gradient, swift_shadow, swift_shadow_spread};
use super::swift_text::swift_text;
use super::system_colors::{Palette, WHITE, srgb, with_opacity};
use super::system_fonts::{Design, SystemFont, SwiftTextStyle, Weight};

/// `UntypeDesignTokens` (UntypeDesignSystem.swift:11-23).
pub enum UntypeDesignTokens {}

impl UntypeDesignTokens {
    /// shared.jsx UN_THEMES.dark.accent
    pub const ACCENT_AMBER: Rgba = srgb(0.961, 0.639, 0.259, 1.0);
    /// light.accent
    pub const ACCENT_AMBER_STRONG: Rgba = srgb(0.878, 0.522, 0.110, 1.0);
    pub const RECORDING_RED: Rgba = srgb(1.000, 0.353, 0.302, 1.0);
    pub const RECORDING_RED_DEEP: Rgba = srgb(0.722, 0.200, 0.169, 1.0);
    pub const SUCCESS_GREEN: Rgba = srgb(0.227, 0.820, 0.478, 1.0);
    pub const WARN_GOLD: Rgba = srgb(0.941, 0.725, 0.310, 1.0);

    pub const CORNER_LARGE: f32 = 16.0;
    pub const CORNER_MEDIUM: f32 = 10.0;
    pub const CORNER_SMALL: f32 = 6.0;
    pub const CORNER_CHIP: f32 = 999.0;
}

/// `UntypeStatusTone` (UntypeDesignSystem.swift:25-41).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UntypeStatusTone {
    Ok,
    Warn,
    Recording,
    Accent,
    Off,
}

impl UntypeStatusTone {
    /// `var color: Color` (UntypeDesignSystem.swift:32-40).
    pub fn color(self, palette: &Palette) -> Rgba {
        match self {
            UntypeStatusTone::Ok => UntypeDesignTokens::SUCCESS_GREEN,
            UntypeStatusTone::Warn => UntypeDesignTokens::WARN_GOLD,
            UntypeStatusTone::Recording => UntypeDesignTokens::RECORDING_RED,
            UntypeStatusTone::Accent => UntypeDesignTokens::ACCENT_AMBER,
            UntypeStatusTone::Off => with_opacity(palette.secondary, 0.55),
        }
    }
}

/// `UntypeBrandMark` (UntypeDesignSystem.swift:43-68).
#[derive(IntoElement)]
pub struct UntypeBrandMark {
    size: f32,
    dim: f32,
}

impl UntypeBrandMark {
    /// `init(size: CGFloat = 24)`.
    pub fn new() -> Self {
        UntypeBrandMark { size: 24.0, dim: 1.0 }
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    pub fn dim(mut self, dim: f32) -> Self {
        self.dim = dim;
        self
    }
}

impl Default for UntypeBrandMark {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderOnce for UntypeBrandMark {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let size = self.size;
        let dim = self.dim;
        let scale = window.scale_factor();
        let font = SystemFont::new(size * 0.55, Weight::Bold, Design::Rounded);
        // The "u" is centred in the square, then `.offset(y: -size * 0.02)`. SwiftUI snaps the
        // glyph's frame to device pixels after centring.
        let text_width = super::swift_text::swift_text_width("u", &font, 0.0, window);
        let text_height = font.line_height();
        let snap = |value: f32| (value * scale).round() / scale;
        let left = snap((size - text_width) / 2.0);
        let top = snap((size - text_height) / 2.0 - size * 0.02);
        div()
            .relative()
            .flex_none()
            .w(px(size))
            .h(px(size))
            .rounded(px(size * 0.28))
            .shadow(vec![swift_shadow(with_opacity(UntypeDesignTokens::ACCENT_AMBER, 0.35 * dim), 6.0, 0.0, 3.0)])
            .child(continuous_rounded_rectangle(size * 0.28).fill(swift_linear_gradient(
                with_opacity(UntypeDesignTokens::ACCENT_AMBER, dim),
                with_opacity(UntypeDesignTokens::ACCENT_AMBER_STRONG, dim),
                UnitPoint::TopLeading,
                UnitPoint::BottomTrailing,
                size,
                size,
            )))
            .child(
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .child(swift_text("u", font, to_hsla(with_opacity(WHITE, dim)))),
            )
    }
}

/// `UntypeStatusDot` (UntypeDesignSystem.swift:70-90).
#[derive(IntoElement)]
pub struct UntypeStatusDot {
    tone: UntypeStatusTone,
    size: f32,
    dim: f32,
}

impl UntypeStatusDot {
    /// `init(tone: UntypeStatusTone, size: CGFloat = 7)`.
    pub fn new(tone: UntypeStatusTone) -> Self {
        UntypeStatusDot { tone, size: 7.0, dim: 1.0 }
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    pub fn dim(mut self, dim: f32) -> Self {
        self.dim = dim;
        self
    }
}

impl RenderOnce for UntypeStatusDot {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let palette = Palette::of(window);
        let size = self.size;
        let color = with_opacity(self.tone.color(&palette), self.dim);
        // `.stroke(tone.color.opacity(0.25), lineWidth: max(2, size * 0.5))` is centred on the
        // circle's outline: half of it lies outside the frame and does not take part in layout.
        let line_width = (size * 0.5).max(2.0);
        let ring = with_opacity(color, 0.25);
        // `.shadow(color: tone.color.opacity(0.55), radius: size * 0.7)`: SwiftUI gives each drawn
        // shape its own shadow — the disc one at the full shadow opacity, the ring one at the
        // ring's 25 % of it (the ring's hole is far smaller than the blur and is left out).
        // A translucent shape casts a weaker one: the grey of `.off` counts twice (measured in the
        // Settings window, where the glow is all but gone).
        let tone = self.tone.color(&palette);
        let shadow = with_opacity(tone, 0.55 * self.dim * tone.a);
        div()
            .relative()
            .flex_none()
            .w(px(size))
            .h(px(size))
            .rounded(CAPSULE_RADIUS)
            .bg(to_hsla(color))
            .shadow(vec![
                swift_shadow_spread(with_opacity(shadow, 0.25), size * 0.7, 0.0, 0.0, line_width / 2.0),
                swift_shadow(shadow, size * 0.7, 0.0, 0.0),
            ])
            .child(
                // A path, not a border: its edges lie on quarter points.
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let mut builder = PathBuilder::stroke(px(line_width));
                        super::shapes::circular_rounded_rect(&mut builder, bounds, size / 2.0);
                        if let Ok(path) = builder.build() {
                            window.paint_path(path, to_hsla(ring));
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
    }
}

/// `UntypeStatusPill` (UntypeDesignSystem.swift:92-130).
#[derive(IntoElement)]
pub struct UntypeStatusPill {
    symbol: &'static str,
    label: SharedString,
    value: SharedString,
    tone: UntypeStatusTone,
    fill: Option<Rgba>,
}

impl UntypeStatusPill {
    /// `init(symbol:label:value:tone:)`.
    pub fn new(
        symbol: &'static str,
        label: impl Into<SharedString>,
        value: impl Into<SharedString>,
        tone: UntypeStatusTone,
    ) -> Self {
        UntypeStatusPill { symbol, label: label.into(), value: value.into(), tone, fill: None }
    }

    /// What `.thinMaterial` shows on the surface the pill stands on, where that is not nothing.
    pub fn fill(mut self, fill: Rgba) -> Self {
        self.fill = Some(fill);
        self
    }
}

impl RenderOnce for UntypeStatusPill {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let palette = Palette::of(window);
        // The texts lie on the thin material: vibrant label colours.
        let vibrant = palette.on_material();
        let caption2_semibold = SwiftTextStyle::Caption2.font().weight(Weight::Semibold);
        let caption_medium = SwiftTextStyle::Caption.font().weight(Weight::Medium);
        div()
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .gap(px(6.0))
            .relative()
            .px(px(10.0))
            .py(px(5.0))
            .child(
                continuous_rounded_rectangle(UntypeDesignTokens::CORNER_CHIP)
                    .fill(to_hsla(self.fill.unwrap_or_else(|| Material::Thin.fill(palette.appearance))))
                    .stroke_border(with_opacity(palette.primary, 0.06), 1.0),
            )
            .child(sf_symbol(self.symbol, caption2_semibold, self.tone.color(&palette)))
            .child(swift_text(self.label, caption2_semibold, to_hsla(vibrant.secondary)).uppercase())
            // `.lineLimit(1)`, `.truncationMode(.tail)`: `SwiftText` is one line and cuts the tail.
            .child(swift_text(self.value, caption_medium, to_hsla(vibrant.primary)))
    }
}

/// `UntypeOperatorChip` (UntypeDesignSystem.swift:132-191).
#[derive(IntoElement)]
pub struct UntypeOperatorChip {
    id: ElementId,
    letter: SharedString,
    label: SharedString,
    is_on: bool,
    is_recording: bool,
    is_compact: bool,
    shows_label: bool,
    width: Option<f32>,
    disabled: bool,
    forced: Option<PlainButtonState>,
    action: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
}

impl UntypeOperatorChip {
    /// `init(letter:label:isOn:isRecording: = false, isCompact: = false, showsLabel: = true, action:)`.
    pub fn new(
        id: impl Into<ElementId>,
        letter: impl Into<SharedString>,
        label: impl Into<SharedString>,
        is_on: bool,
    ) -> Self {
        UntypeOperatorChip {
            id: id.into(),
            letter: letter.into(),
            label: label.into(),
            is_on,
            is_recording: false,
            is_compact: false,
            shows_label: true,
            width: None,
            disabled: false,
            forced: None,
            action: None,
        }
    }

    pub fn is_recording(mut self, is_recording: bool) -> Self {
        self.is_recording = is_recording;
        self
    }

    pub fn is_compact(mut self, is_compact: bool) -> Self {
        self.is_compact = is_compact;
        self
    }

    pub fn shows_label(mut self, shows_label: bool) -> Self {
        self.shows_label = shows_label;
        self
    }

    /// The width a crowded `HStack` gives the chip. When it is less than the chip's own, the two
    /// texts share what is left and are cut (the compact window).
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// The own width of a compact chip.
    pub fn compact_width(letter: &str, label: &str, window: &Window) -> f32 {
        let letter = super::swift_text::swift_text_width(letter, &SystemFont::new(11.0, Weight::Bold, Design::Monospaced), 0.0, window);
        let label = super::swift_text::swift_text_width(label, &SystemFont::new(11.0, Weight::Semibold, Design::Default), 0.0, window);
        9.0 + 5.0 + 5.0 + letter + 5.0 + label + 9.0
    }

    /// `action:`.
    pub fn on_click(mut self, action: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.action = Some(Box::new(action));
        self
    }

    /// `.disabled(_:)` on the chip.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Show a state whatever the mouse does (the design gallery).
    pub fn force_state(mut self, state: Option<PlainButtonState>) -> Self {
        self.forced = state;
        self
    }
}

impl RenderOnce for UntypeOperatorChip {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let UntypeOperatorChip { id, letter, label, is_on, is_recording, is_compact, shows_label, width, disabled, forced, action } =
            self;
        let button = PlainButton::new(id, move |state, window, _cx| {
            let palette = Palette::of(window);
            let dim = state.dim();
            let amber = UntypeDesignTokens::ACCENT_AMBER;
            let tone = if !is_on {
                UntypeStatusTone::Off
            } else if is_recording {
                UntypeStatusTone::Recording
            } else {
                UntypeStatusTone::Accent
            };
            let size = if is_compact { 11.0 } else { 12.0 };
            let horizontal = if is_compact {
                9.0
            } else if shows_label {
                12.0
            } else {
                10.0
            };
            let vertical = if is_compact { 4.0 } else { 6.0 };
            let fill = if is_on { with_opacity(amber, 0.16) } else { with_opacity(palette.primary, 0.04) };
            let stroke = if is_on { with_opacity(amber, 0.45) } else { with_opacity(palette.primary, 0.10) };
            let letter_font = SystemFont::new(size, Weight::Bold, Design::Monospaced);
            let label_font = SystemFont::new(size, Weight::Semibold, Design::Default);
            // The letter takes at most an equal share, the label the rest.
            let gap = if is_compact { 5.0 } else { 7.0 };
            let limits = width.map(|width| {
                let dot = if is_compact { 5.0 } else { 6.0 };
                let texts = (width - 2.0 * horizontal - dot - gap - if shows_label { gap } else { 0.0 }).max(0.0);
                let share = if shows_label { texts / 2.0 } else { texts };
                let letter = super::swift_text::swift_text_width(&letter, &letter_font, 0.0, window).min(share);
                (letter, texts - letter)
            });
            div()
                .flex()
                .flex_row()
                .flex_none()
                .items_center()
                .gap(px(gap))
                .when_some(width, |this, width| this.w(px(width)))
                .relative()
                .px(px(horizontal))
                .py(px(vertical))
                .child(
                    continuous_rounded_rectangle(UntypeDesignTokens::CORNER_CHIP)
                        .fill(to_hsla(with_opacity(fill, dim)))
                        .stroke_border(with_opacity(stroke, dim), 1.0),
                )
                .child(UntypeStatusDot::new(tone).size(if is_compact { 5.0 } else { 6.0 }).dim(dim))
                .child(cut_text(
                    letter,
                    letter_font,
                    with_opacity(if is_on { amber } else { palette.secondary }, dim),
                    limits.map(|(letter, _)| letter),
                    window,
                ))
                .when(shows_label, |this| {
                    this.child(cut_text(
                        label,
                        label_font,
                        with_opacity(if is_on { palette.primary } else { palette.secondary }, dim),
                        limits.map(|(_, label)| label),
                        window,
                    ))
                })
                .into_any_element()
        })
        .disabled(disabled)
        .force_state(forced);
        match action {
            Some(action) => button.on_click(action),
            None => button,
        }
    }
}

/// A one-line text in at most `limit` points. Where not even one letter and the ellipsis fit,
/// SwiftUI draws the first letter and cuts it at the frame.
fn cut_text(text: SharedString, font: SystemFont, color: Rgba, limit: Option<f32>, window: &Window) -> gpui_kit::AnyElement {
    let own = super::swift_text::swift_text_width(&text, &font, 0.0, window);
    let Some(limit) = limit.filter(|limit| *limit < own - 0.01) else {
        return swift_text(text, font, to_hsla(color)).into_any_element();
    };
    let first: String = text.chars().take(1).collect();
    let shortest = super::swift_text::swift_text_width(&format!("{first}…"), &font, 0.0, window);
    if limit >= shortest {
        return div().flex_none().w(px(limit)).child(swift_text(text, font, to_hsla(color))).into_any_element();
    }
    let first_width = super::swift_text::swift_text_width(&first, &font, 0.0, window);
    div()
        .relative()
        .flex_none()
        .w(px(limit))
        .h(px(font.line_height()))
        .overflow_hidden()
        .child(div().absolute().top_0().left_0().w(px(first_width)).child(swift_text(first, font, to_hsla(color))))
        .into_any_element()
}

/// `UntypeRecordButton` (UntypeDesignSystem.swift:193-257).
#[derive(IntoElement)]
pub struct UntypeRecordButton {
    id: ElementId,
    is_recording: bool,
    title_idle: SharedString,
    title_recording: SharedString,
    progress: Option<f32>,
    disabled: bool,
    forced: Option<PlainButtonState>,
    action: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
}

impl UntypeRecordButton {
    /// `init(isRecording:titleIdle: = "Start Listening", titleRecording: = "Stop Recording", action:)`.
    pub fn new(id: impl Into<ElementId>, is_recording: bool) -> Self {
        UntypeRecordButton {
            id: id.into(),
            is_recording,
            title_idle: "Start Listening".into(),
            title_recording: "Stop Recording".into(),
            progress: None,
            disabled: false,
            forced: None,
            action: None,
        }
    }

    pub fn title_idle(mut self, title: impl Into<SharedString>) -> Self {
        self.title_idle = title.into();
        self
    }

    pub fn title_recording(mut self, title: impl Into<SharedString>) -> Self {
        self.title_recording = title.into();
        self
    }

    /// `.animation(.easeInOut(duration: 0.18), value: isRecording)` (UntypeDesignSystem.swift:254):
    /// the position between the idle (0) and the recording (1) look while the change animates, from
    /// a `Transition` built with `animations::sites::RECORD_BUTTON`. Colours and the shadow are mixed;
    /// the square and the circle, and the two titles, cross-fade. `None`: the look of `is_recording`.
    pub fn progress(mut self, progress: Option<f32>) -> Self {
        self.progress = progress;
        self
    }

    /// `action:`.
    pub fn on_click(mut self, action: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.action = Some(Box::new(action));
        self
    }

    /// `.disabled(_:)` on the button.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Show a state whatever the mouse does (the design gallery).
    pub fn force_state(mut self, state: Option<PlainButtonState>) -> Self {
        self.forced = state;
        self
    }
}

impl RenderOnce for UntypeRecordButton {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let UntypeRecordButton { id, is_recording, title_idle, title_recording, progress, disabled, forced, action } = self;
        let button = PlainButton::new(id, move |state, window, _cx| {
            let dim = state.dim();
            let t = progress.unwrap_or(if is_recording { 1.0 } else { 0.0 }).clamp(0.0, 1.0);
            let top = mix(UntypeDesignTokens::ACCENT_AMBER, UntypeDesignTokens::RECORDING_RED, t);
            let bottom = mix(UntypeDesignTokens::ACCENT_AMBER_STRONG, UntypeDesignTokens::RECORDING_RED_DEEP, t);
            let glow = mix(UntypeDesignTokens::ACCENT_AMBER, UntypeDesignTokens::RECORDING_RED, t);
            let font = SystemFont::new(13.0, Weight::Semibold, Design::Default);
            let white = |opacity: f32| to_hsla(with_opacity(WHITE, opacity * dim));
            // The label's size follows the title that is (or is becoming) current.
            let showing_recording = t >= 0.5;
            let title = if showing_recording { title_recording.clone() } else { title_idle.clone() };
            let title_opacity = if showing_recording { (t - 0.5) * 2.0 } else { (0.5 - t) * 2.0 };
            let title_width = super::swift_text::swift_text_width(&title, &font, 0.0, window);
            let width = 14.0 + 16.0 + 9.0 + title_width + 14.0;
            let height = 7.0 + font.line_height().max(16.0) + 7.0;
            let icon = |radius: gpui_kit::Pixels, opacity: f32| {
                div().absolute().left(px(2.0)).top(px(2.0)).w(px(12.0)).h(px(12.0)).rounded(radius).bg(white(opacity))
            };
            div()
                .flex()
                .flex_row()
                .flex_none()
                .items_center()
                .gap(px(9.0))
                .relative()
                .px(px(14.0))
                .py(px(7.0))
                .rounded(CAPSULE_RADIUS)
                // A dimmed label does not let its own shadow through, see `outside_shadow`.
                .when(dim >= 1.0, |this| this.shadow(vec![swift_shadow(with_opacity(glow, 0.45), 10.0, 0.0, 5.0)]))
                .when(dim < 1.0, |this| {
                    this.child(outside_shadow(with_opacity(glow, 0.45 * dim), 10.0, 0.0, 5.0, CAPSULE_RADIUS))
                })
                .child(
                    continuous_rounded_rectangle(UntypeDesignTokens::CORNER_CHIP)
                        .fill(swift_linear_gradient(
                            with_opacity(top, dim),
                            with_opacity(bottom, dim),
                            UnitPoint::Top,
                            UnitPoint::Bottom,
                            width,
                            height,
                        ))
                        .stroke_border(with_opacity(WHITE, 0.20 * dim), 1.0),
                )
                .child(
                    div()
                        .relative()
                        .flex_none()
                        .w(px(16.0))
                        .h(px(16.0))
                        .when(t < 1.0, |this| this.child(icon(CAPSULE_RADIUS, 1.0 - t)))
                        .when(t > 0.0, |this| this.child(icon(px(3.0), t))),
                )
                .child(swift_text(title, font, white(title_opacity)))
                .into_any_element()
        })
        .disabled(disabled)
        .force_state(forced);
        match action {
            Some(action) => button.on_click(action),
            None => button,
        }
    }
}

/// `UntypeWaveformView` (UntypeDesignSystem.swift:259-294).
#[derive(IntoElement)]
pub struct UntypeWaveformView {
    is_active: bool,
    bar_count: i64,
    height: f32,
    seed: i64,
}

impl UntypeWaveformView {
    /// `init(isActive:barCount: = 28, height: = 22, seed: = 0)`.
    pub fn new(is_active: bool) -> Self {
        UntypeWaveformView { is_active, bar_count: 28, height: 22.0, seed: 0 }
    }

    pub fn bar_count(mut self, bar_count: i64) -> Self {
        self.bar_count = bar_count;
        self
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    pub fn seed(mut self, seed: i64) -> Self {
        self.seed = seed;
        self
    }

    /// `private var bars: [CGFloat]` (UntypeDesignSystem.swift:272-279).
    #[doc(hidden)]
    pub fn bars(&self) -> Vec<f64> {
        (0..self.bar_count)
            .map(|i| {
                let x = (i + self.seed * 7) as f64 * 0.31;
                let v = x.sin() * 0.4 + (x * 2.3).sin() * 0.3 + (x * 0.5).sin() * 0.3;
                (v * 0.5 + 0.5).min(1.0).max(0.10)
            })
            .collect()
    }
}

impl RenderOnce for UntypeWaveformView {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let color = if self.is_active { UntypeDesignTokens::RECORDING_RED } else { UntypeDesignTokens::ACCENT_AMBER };
        let color = with_opacity(color, if self.is_active { 0.95 } else { 0.45 });
        let height = self.height as f64;
        let factor = if self.is_active { 1.0 } else { 0.4 };
        let bars: Vec<f32> = self.bars().into_iter().map(|value| (value * height * factor).max(2.0) as f32).collect();
        // `HStack(alignment: .center, spacing: 2)` of 3-pt bars, `.padding(.horizontal, 4)`.
        let width = 4.0 + bars.len() as f32 * 3.0 + bars.len().saturating_sub(1) as f32 * 2.0 + 4.0;
        // The bars' heights are not whole pixels and SwiftUI draws each bar at its exact centred
        // frame, so the bars are painted as paths (a `div` would be snapped to device pixels).
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let total = f32::from(bounds.size.height);
                for (index, bar) in bars.iter().enumerate() {
                    let frame = Bounds::new(
                        point(
                            bounds.origin.x + px(4.0 + index as f32 * 5.0),
                            bounds.origin.y + px((total - bar) / 2.0),
                        ),
                        size(px(3.0), px(*bar)),
                    );
                    let mut builder = PathBuilder::fill();
                    circular_rounded_rect(&mut builder, frame, 1.5);
                    if let Ok(path) = builder.build() {
                        window.paint_path(path, to_hsla(color));
                    }
                }
            },
        )
        .flex_none()
        .w(px(width))
        .h(px(self.height))
    }
}

/// `UntypeKbd` (UntypeDesignSystem.swift:296-312).
#[derive(IntoElement)]
pub struct UntypeKbd {
    keys: SharedString,
}

impl UntypeKbd {
    /// `init(_ keys: String)`.
    pub fn new(keys: impl Into<SharedString>) -> Self {
        UntypeKbd { keys: keys.into() }
    }
}

impl RenderOnce for UntypeKbd {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let palette = Palette::of(window);
        div()
            .flex()
            .flex_none()
            .relative()
            .px(px(6.0))
            .py(px(2.0))
            .child(
                continuous_rounded_rectangle(5.0)
                    .fill(to_hsla(with_opacity(palette.primary, 0.06)))
                    .stroke_border(with_opacity(palette.primary, 0.10), 1.0),
            )
            .child(swift_text(
                self.keys,
                SystemFont::new(11.0, Weight::Semibold, Design::Monospaced),
                to_hsla(palette.primary),
            ))
    }
}

/// `UntypeSectionHeader` (UntypeDesignSystem.swift:314-325).
#[derive(IntoElement)]
pub struct UntypeSectionHeader {
    title: SharedString,
}

impl UntypeSectionHeader {
    /// `init(_ title: String)`.
    pub fn new(title: impl Into<SharedString>) -> Self {
        UntypeSectionHeader { title: title.into() }
    }
}

impl RenderOnce for UntypeSectionHeader {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let palette = Palette::of(window);
        swift_text(self.title, SystemFont::new(11.0, Weight::Semibold, Design::Default), to_hsla(palette.secondary))
            .uppercase()
            .tracking(0.8)
    }
}

/// `UntypeStatusToneMap` (UntypeDesignSystem.swift:327-365).
///
/// Status tone helpers — translate runtime status strings into a tone enum so every status surface
/// in the app uses identical color semantics. Inputs are the string values produced by
/// `UntypeUISettings.refreshingCredentialStatus`.
pub enum UntypeStatusToneMap {}

impl UntypeStatusToneMap {
    pub fn microphone(status: &str) -> UntypeStatusTone {
        let lower = status.to_lowercase();
        if lower.contains("grant") || lower.contains("ok") || lower.contains("authorized") {
            return UntypeStatusTone::Ok;
        }
        if lower.contains("denied") || lower.contains("missing") {
            return UntypeStatusTone::Warn;
        }
        UntypeStatusTone::Off
    }

    /// The rule of `untype_mac`, which decides about the window at launch too: "not trusted" is `Warn`.
    pub fn accessibility(status: &str) -> UntypeStatusTone {
        use untype_mac::untype_menu_bar_controller::{UntypeStatusTone as Tone, UntypeStatusToneMap as Rule};
        match Rule::accessibility(status) {
            Tone::Ok => UntypeStatusTone::Ok,
            Tone::Warn => UntypeStatusTone::Warn,
            Tone::Recording => UntypeStatusTone::Recording,
            Tone::Accent => UntypeStatusTone::Accent,
            Tone::Off => UntypeStatusTone::Off,
        }
    }

    pub fn credential(status: &str) -> UntypeStatusTone {
        let lower = status.to_lowercase();
        if lower.contains("configured") || lower.contains("ok") {
            return UntypeStatusTone::Ok;
        }
        if lower.contains("missing") {
            return UntypeStatusTone::Warn;
        }
        UntypeStatusTone::Off
    }

    pub fn session(is_running: bool, is_hotkey_pressed: bool) -> UntypeStatusTone {
        if is_hotkey_pressed {
            return UntypeStatusTone::Recording;
        }
        if is_running {
            return UntypeStatusTone::Accent;
        }
        UntypeStatusTone::Off
    }

    pub fn audio(status: &str) -> UntypeStatusTone {
        let lower = status.to_lowercase();
        if lower.contains("active") {
            return UntypeStatusTone::Recording;
        }
        if lower.contains("muted") {
            return UntypeStatusTone::Warn;
        }
        if lower.contains("silent") {
            return UntypeStatusTone::Off;
        }
        UntypeStatusTone::Off
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_tone_map_follows_the_swift_rules() {
        use UntypeStatusTone::*;
        assert_eq!(UntypeStatusToneMap::microphone("Granted"), Ok);
        assert_eq!(UntypeStatusToneMap::microphone("authorized"), Ok);
        assert_eq!(UntypeStatusToneMap::microphone("Denied"), Warn);
        assert_eq!(UntypeStatusToneMap::microphone("missing"), Warn);
        assert_eq!(UntypeStatusToneMap::microphone("unknown"), Off);
        // "token" contains "ok".
        assert_eq!(UntypeStatusToneMap::microphone("token"), Ok);
        assert_eq!(UntypeStatusToneMap::accessibility("trusted"), Ok);
        assert_eq!(UntypeStatusToneMap::accessibility("not trusted"), Warn);
        assert_eq!(UntypeStatusToneMap::accessibility("denied"), Warn);
        assert_eq!(UntypeStatusToneMap::accessibility(""), Off);
        assert_eq!(UntypeStatusToneMap::credential("Configured"), Ok);
        assert_eq!(UntypeStatusToneMap::credential("missing"), Warn);
        assert_eq!(UntypeStatusToneMap::credential("?"), Off);
        assert_eq!(UntypeStatusToneMap::session(true, true), Recording);
        assert_eq!(UntypeStatusToneMap::session(false, true), Recording);
        assert_eq!(UntypeStatusToneMap::session(true, false), Accent);
        assert_eq!(UntypeStatusToneMap::session(false, false), Off);
        assert_eq!(UntypeStatusToneMap::audio("Active"), Recording);
        assert_eq!(UntypeStatusToneMap::audio("muted"), Warn);
        assert_eq!(UntypeStatusToneMap::audio("silent"), Off);
        assert_eq!(UntypeStatusToneMap::audio("idle"), Off);
    }

    #[test]
    fn waveform_bars_follow_the_swift_formula() {
        let bars = UntypeWaveformView::new(true).bars();
        assert_eq!(bars.len(), 28);
        // i = 0, seed = 0: x = 0, v = 0, value = 0.5.
        assert_eq!(bars[0], 0.5);
        // i = 1: x = 0.31.
        let x = 0.31f64;
        let v = x.sin() * 0.4 + (x * 2.3).sin() * 0.3 + (x * 0.5).sin() * 0.3;
        assert_eq!(bars[1], (v * 0.5 + 0.5).min(1.0).max(0.10));
        assert!(bars.iter().all(|value| (0.10..=1.0).contains(value)));
        // The seed shifts the phase by 7 bars.
        let seeded = UntypeWaveformView::new(true).bar_count(18).seed(3).bars();
        let plain = UntypeWaveformView::new(true).bar_count(40).bars();
        assert_eq!(seeded[0], plain[21]);
    }

    #[test]
    fn tokens_are_the_swift_values() {
        assert_eq!(UntypeDesignTokens::ACCENT_AMBER, srgb(0.961, 0.639, 0.259, 1.0));
        assert_eq!(UntypeDesignTokens::CORNER_LARGE, 16.0);
        assert_eq!(UntypeDesignTokens::CORNER_MEDIUM, 10.0);
        assert_eq!(UntypeDesignTokens::CORNER_SMALL, 6.0);
        assert_eq!(UntypeDesignTokens::CORNER_CHIP, 999.0);
    }
}
