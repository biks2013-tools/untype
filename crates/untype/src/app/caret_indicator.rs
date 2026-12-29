//! Port of Sources/UntypeMac/CaretIndicator.swift — `CaretIndicatorView` (297–334) and the panel of
//! `CaretIndicatorController.makePanel` (273–294). The controller, which follows the caret, is
//! `untype_mac::untype_overlay_controller::CaretIndicatorController`.

use std::rc::Rc;
use std::sync::Arc;

use dispatch2::MainThreadBound;
use gpui_kit::{
    AppContext as _, Bounds, Context, IntoElement, ParentElement, Render, Rgba, Styled, Window, canvas, div, point, px, size,
};
use objc2_app_kit::NSWindowAnimationBehavior;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use gpui_kit::{LineCap, LineJoin, PathBuilder, PathStyle, StrokeOptions};
use untype_mac::caret_indicator::CaretIndicatorLayout;
use untype_mac::untype_overlay_controller::{CaretIndicatorPanel, CaretIndicatorSystem, ScreenInfo, caret_indicator_line};

use super::clock;
use super::hosted_window::{HostedWindow, open_view, screens};
use super::main_thread::main_thread;
use crate::design::{BLACK, CAPSULE_RADIUS, WHITE, continuous_rounded_rectangle, srgb, to_hsla, with_opacity};
use crate::shell::panel::{make_overlay_panel, panel_options};

/// The processing line: a travelling wave in a small dark capsule, readable over light and dark
/// text fields.
pub struct CaretIndicatorView;

const LINE_COLOR: Rgba = srgb(0.45, 0.66, 1.0, 1.0);

/// `canvas.stroke(path, style: StrokeStyle(lineWidth:, lineCap: .round, lineJoin: .round))`.
pub(super) fn paint_line(points: &[CGPoint], origin: gpui_kit::Point<gpui_kit::Pixels>, width: f32, color: Rgba, window: &mut Window) {
    let style = PathStyle::Stroke(StrokeOptions {
        line_width: width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    });
    let mut builder = PathBuilder::stroke(px(width)).with_style(style);
    for (index, at) in points.iter().enumerate() {
        let at = point(origin.x + px(at.x as f32), origin.y + px(at.y as f32));
        if index == 0 { builder.move_to(at) } else { builder.line_to(at) }
    }
    if let Ok(path) = builder.build() {
        window.paint_path(path, to_hsla(color));
    }
}

impl Render for CaretIndicatorView {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // `TimelineView(.animation(minimumInterval: 1.0 / 60.0))`.
        if !clock::is_frozen() {
            window.request_animation_frame();
        }
        let time = clock::seconds_since_reference_date();
        div()
            .relative()
            .size_full()
            .child(continuous_rounded_rectangle(f32::from(CAPSULE_RADIUS)).fill(to_hsla(with_opacity(BLACK, 0.72))))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let content =
                            CGSize::new(f32::from(bounds.size.width) as f64, f32::from(bounds.size.height) as f64);
                        paint_line(&caret_indicator_line(content, time), bounds.origin, 1.4, LINE_COLOR, window);
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .child(continuous_rounded_rectangle(f32::from(CAPSULE_RADIUS)).stroke_border(with_opacity(WHITE, 0.18), 0.5))
    }
}

/// The indicator's `NSPanel`: it never takes the mouse or the focus.
pub struct GpuiCaretPanel(MainThreadBound<Rc<HostedWindow>>);

impl GpuiCaretPanel {
    pub fn host(&self) -> &Rc<HostedWindow> {
        self.0.get(main_thread())
    }

    /// `makePanel()`.
    pub fn new() -> Self {
        let panel_size = CaretIndicatorLayout::SIZE;
        let content = size(px(panel_size.width as f32), px(panel_size.height as f32));
        let host = HostedWindow::open(
            CGRect::new(CGPoint::new(0.0, 0.0), panel_size),
            true,
            open_view(panel_options(Bounds::new(point(px(0.0), px(0.0)), content)), |_, cx| cx.new(|_| CaretIndicatorView)),
            |window, _| {
                let ns_window = make_overlay_panel(window, true)?;
                ns_window.setAnimationBehavior(NSWindowAnimationBehavior::Default);
                Some(ns_window)
            },
        );
        Self(MainThreadBound::new(host, main_thread()))
    }
}

impl Default for GpuiCaretPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl CaretIndicatorPanel for GpuiCaretPanel {
    fn is_visible(&self) -> bool {
        self.host().is_visible()
    }

    fn frame(&self) -> CGRect {
        self.host().frame()
    }

    fn set_frame(&self, frame: CGRect) {
        self.host().set_frame(frame);
    }

    fn order_front_regardless(&self) {
        self.host().order_front_regardless();
    }

    fn order_out(&self) {
        self.host().order_out();
    }
}

/// The calls of `CaretIndicatorController` to the system.
pub struct GpuiCaretSystem;

impl CaretIndicatorSystem for GpuiCaretSystem {
    fn make_panel(&self) -> Arc<dyn CaretIndicatorPanel> {
        Arc::new(GpuiCaretPanel::new())
    }

    fn screens(&self) -> Vec<ScreenInfo> {
        screens()
    }
}
