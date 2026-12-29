//! Port of Sources/UntypeMac/NativeUntypeUILauncher.swift — `UntypeOverlayView` (5209–6025).
//!
//! The rules of the view (what is shown, the texts, the opacities, the place of the tooltip, the
//! traces) are `untype_mac::untype_overlay_controller::OverlayView`; this file draws them.
// PORT-NOTE: `.accessibilityLabel` and the other accessibility modifiers are not ported: GPUI has
// no counterpart for a panel that is never key.

use std::sync::Arc;
use std::time::Instant;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement, PathBuilder, Render, Rgba, Styled, Window,
    canvas, div, point, px,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use untype_core::resolved_config::TranslationPolicy;
use untype_mac::untype_overlay_controller::{
    OverlayContent, OverlayOperator, OverlayText, OverlayView, UntypeOverlayController, level_bars, pulsing_dot_opacity,
    trace_points,
};

use super::caret_indicator::paint_line;
use super::clock::{self, Timeline};
use super::overlay_drawing::{Frame, capsule, card_lines, dim, fit_tail, frame, shrink_line, text, text_width};
use crate::design::animations::sites;
use crate::design::{
    BLACK, CAPSULE_RADIUS, CLEAR, Design, PlainButton, SystemFont, Transition, UntypeDesignTokens, WHITE, Weight,
    circular_rounded_rect, continuous_rounded_rectangle, line_height, sf_symbol, srgb, swift_shadow, swiftui_pixel_rounding,
    symbol_bitmap, to_hsla, with_opacity,
};
use crate::model_view::{ModelSubscription, observe_model};

const TRACE_COLOR: Rgba = srgb(0.23, 0.44, 0.90, 1.0);
const MEETING_COLOR: Rgba = srgb(0.92, 0.26, 0.24, 1.0);
const SAVED_COLOR: Rgba = srgb(0.30, 0.80, 0.46, 1.0);
const QUIET_FILL: Rgba = srgb(1.0, 1.0, 1.0, 0.14);
/// `Color(white: 0.08)`.
const CARD: Rgba = srgb(0.08, 0.08, 0.08, 1.0);

/// `.padding(.top, 2)`, the chips at the bottom (16 high, 5 under them) and 6 between: what is
/// left for the content above the chips.
const CONTENT: Frame = frame(0.0, 2.0, 274.0, 55.0);
const CHIP: (f32, f32) = (20.0, 16.0);
const CHIP_SPACING: f32 = 6.0;
const CHIPS_Y: f32 = 63.0;

type Controller = Arc<UntypeOverlayController>;
type Press = fn(&UntypeOverlayController);

const fn rounded(size: f32, weight: Weight) -> SystemFont {
    SystemFont::new(size, weight, Design::Rounded)
}

fn white(opacity: f32) -> Rgba {
    with_opacity(WHITE, opacity)
}

/// A chip on its way (`.animation(.easeOut(duration: 0.15), value: chipsCollapsed)`): the chips that
/// stay move, the others fade in or out in their place.
#[derive(Clone, Copy)]
struct ChipMove {
    item: OverlayOperator,
    from_x: f32,
    to_x: f32,
    from_opacity: f32,
    to_opacity: f32,
}

pub struct UntypeOverlayView {
    controller: Controller,
    timeline: Timeline,
    /// 0…1 from the last change of `chips_collapsed`.
    chips_progress: Transition,
    chips: Vec<ChipMove>,
    was_collapsed: Option<bool>,
    /// The opacity of the tray (`.transition(.opacity)`).
    tray: Transition,
    was_tray_open: bool,
    /// The tray as it was last shown, for its way out.
    last_tray: Option<OverlayView>,
    _model: ModelSubscription,
}

/// Collects the frames of the controls (`UntypeOverlayChipFrames`) while the view is drawn.
type Frames = Vec<(String, CGRect)>;

impl UntypeOverlayView {
    pub fn new(controller: Controller, cx: &mut Context<Self>) -> Self {
        let observed = controller.clone();
        Self {
            controller,
            timeline: Timeline::default(),
            chips_progress: Transition::new(1.0, sites::OVERLAY_CHIPS),
            chips: Vec::new(),
            was_collapsed: None,
            tray: Transition::new(0.0, sites::OVERLAY_TRAY),
            was_tray_open: false,
            last_tray: None,
            _model: observe_model(cx, move |changed| observed.observe(changed)),
        }
    }

    // MARK: The chips

    fn chip_x(index: usize, count: usize) -> f32 {
        let row = count as f32 * CHIP.0 + count.saturating_sub(1) as f32 * CHIP_SPACING;
        (274.0 - row) / 2.0 + index as f32 * (CHIP.0 + CHIP_SPACING)
    }

    /// Where every chip is now, and what is left of the last change.
    fn move_chips(&mut self, view: &OverlayView, now: Instant) -> Vec<(OverlayOperator, f32, f32)> {
        let shown = view.shown_operators();
        let collapsed = view.chips_collapsed();
        let place = |label: &str| {
            shown.iter().position(|item| item.label == label).map(|index| Self::chip_x(index, shown.len()))
        };
        let animates = self.was_collapsed.is_some_and(|was| was != collapsed);
        let before: Vec<_> = {
            let progress = self.chips_progress.value(now);
            self.chips
                .iter()
                .map(|chip| {
                    let along = |from: f32, to: f32| from + (to - from) * progress;
                    (chip.item, along(chip.from_x, chip.to_x), along(chip.from_opacity, chip.to_opacity))
                })
                .collect()
        };
        let was_shown = |label: &str| self.chips.iter().any(|chip| chip.item.label == label && chip.to_opacity > 0.0);
        let same = self.chips.iter().filter(|chip| chip.to_opacity > 0.0).count() == shown.len()
            && shown.iter().all(|item| was_shown(item.label));
        if animates || !same {
            let mut chips: Vec<ChipMove> = shown
                .iter()
                .map(|item| {
                    let to_x = place(item.label).unwrap_or_default();
                    let old = before.iter().find(|(old, _, opacity)| old.label == item.label && *opacity > 0.0);
                    let (from_x, from_opacity) = old.map_or((to_x, 0.0), |(_, x, opacity)| (*x, *opacity));
                    ChipMove { item: *item, from_x, to_x, from_opacity, to_opacity: 1.0 }
                })
                .collect();
            for (item, x, opacity) in before {
                if opacity > 0.0 && place(item.label).is_none() {
                    chips.push(ChipMove { item, from_x: x, to_x: x, from_opacity: opacity, to_opacity: 0.0 });
                }
            }
            self.chips = chips;
            self.chips_progress.snap(0.0);
            if animates && self.was_collapsed.is_some() {
                self.chips_progress.set(1.0, now);
            } else {
                self.chips_progress.snap(1.0);
            }
        }
        self.was_collapsed = Some(collapsed);
        let progress = self.chips_progress.value(now);
        self.chips
            .iter()
            .filter_map(|chip| {
                // A chip that stays is drawn as it is switched now.
                let item = shown.iter().find(|item| item.label == chip.item.label).copied().unwrap_or(chip.item);
                let opacity = chip.from_opacity + (chip.to_opacity - chip.from_opacity) * progress;
                let x = chip.from_x + (chip.to_x - chip.from_x) * progress;
                (opacity > 0.0).then_some((item, x, opacity))
            })
            .collect()
    }

    /// Lines 5907–5925.
    fn chips(&mut self, view: &OverlayView, now: Instant, frames: &mut Frames, window: &Window) -> Vec<AnyElement> {
        let shown = view.shown_operators();
        for (index, item) in shown.iter().enumerate() {
            let at = frame(Self::chip_x(index, shown.len()), CHIPS_Y, CHIP.0, CHIP.1);
            frames.push((item.label.to_string(), at.cg()));
        }
        let hovered = view.state.hovered_chip.clone();
        let row_opacity = view.chip_opacity() as f32;
        let mut elements = Vec::new();
        for (item, x, opacity) in self.move_chips(view, now) {
            let opacity = opacity * row_opacity;
            let is_hovered = hovered.as_deref() == Some(item.label);
            let letter_width = text_width(item.label, &rounded(10.0, Weight::Heavy), window);
            let controller = self.controller.clone();
            elements.push(
                frame(x, CHIPS_Y, CHIP.0, CHIP.1)
                    .element()
                    .child(
                        PlainButton::new(("overlay-chip", item.label.as_bytes()[0] as usize), move |state, _, _| {
                            operator_chip(item, is_hovered, letter_width, opacity * state.dim())
                        })
                        .on_click(move |_, _, _| controller.toggle_operator(item.label)),
                    )
                    .into_any_element(),
            );
            if view.shows_pin(item.label) {
                elements.push(self.pin_badge(view, item.label, x, opacity, frames));
            }
        }
        elements
    }

    /// The pin on the hovered chip's corner (only in the open tray), 5350–5374.
    fn pin_badge(&self, view: &OverlayView, letter: &'static str, chip_x: f32, opacity: f32, frames: &mut Frames) -> AnyElement {
        let key = format!("{}{letter}", UntypeOverlayController::PIN_KEY_PREFIX);
        let pinned = view.is_pinned(letter);
        let hovered = view.state.hovered_chip.as_deref() == Some(&key);
        // `.overlay(alignment: .topTrailing)`, `.offset(x: 8, y: -9)`.
        let at = frame(chip_x + CHIP.0 - 13.0 + 8.0, CHIPS_Y - 9.0, 13.0, 13.0);
        frames.push((key, at.cg()));
        let controller = self.controller.clone();
        at.element()
            .child(
                PlainButton::new(("overlay-pin", letter.as_bytes()[0] as usize), move |state, window, cx| {
                    let dimmed = opacity * state.dim();
                    let (symbol, color, fill) = if pinned {
                        ("pin.fill", with_opacity(BLACK, 0.85), WHITE)
                    } else {
                        ("pin", WHITE, CARD)
                    };
                    div()
                        .relative()
                        .w(px(13.0))
                        .h(px(13.0))
                        .child(
                            continuous_rounded_rectangle(6.5)
                                .fill(to_hsla(dim(fill, dimmed)))
                                .stroke_border(white((if hovered { 0.95 } else { 0.5 }) * dimmed), 1.0),
                        )
                        .child(symbol_in(frame(0.0, 0.0, 13.0, 13.0), symbol, SystemFont::system(6.5).weight(Weight::Bold), dim(color, dimmed), window, cx))
                        .into_any_element()
                })
                .on_click(move |_, _, _| controller.toggle_pin(letter)),
            )
            .into_any_element()
    }

    // MARK: Cards (recording a meeting, saved, naming)

    /// 5471–5487.
    fn round_button(&self, view: &OverlayView, symbol: &'static str, key: &'static str, fill: Rgba, at: Frame, opacity: f32, frames: &mut Frames, press: Press) -> AnyElement {
        let hovered = view.state.hovered_chip.as_deref() == Some(key);
        frames.push((key.to_string(), at.cg()));
        let controller = self.controller.clone();
        at.element()
            .child(
                PlainButton::new(key, move |state, window, cx| {
                    let dimmed = opacity * state.dim();
                    div()
                        .relative()
                        .w(px(24.0))
                        .h(px(24.0))
                        .child(continuous_rounded_rectangle(12.0).fill(to_hsla(dim(fill, dimmed))))
                        .child(symbol_in(frame(0.0, 0.0, 24.0, 24.0), symbol, SystemFont::system(9.5).weight(Weight::Heavy), white(dimmed), window, cx))
                        .when(hovered, |this| this.child(continuous_rounded_rectangle(12.0).fill(to_hsla(white(0.18 * dimmed)))))
                        .into_any_element()
                })
                .on_click(move |_, _, _| press(&controller)),
            )
            .into_any_element()
    }

    /// Recording a meeting: pulsing red dot, elapsed time, level bars, stop (5495–5517).
    fn meeting_card(&self, view: &OverlayView, now: f64, opacity: f32, frames: &mut Frames, window: &Window) -> Vec<AnyElement> {
        // 12, dot 7, 7, text 52, 7, bars 76, 7, button 24, 6.
        let card = CONTENT.centered(198.0, 36.0);
        let trace = self.controller.meeting_trace(OverlayView::trace_count(), now);
        let headline = rounded(11.0, Weight::Semibold).monospaced_digit();
        let detail = rounded(9.5, Weight::Medium);
        let middle = card.mid_y();
        let (elapsed, elapsed_width) = fit_tail(&view.meeting_elapsed(clock::now()), &headline, 52.0, window);
        let (recording, recording_width) = fit_tail("Recording", &detail, 52.0, window);
        vec![
            card.element()
                .rounded(CAPSULE_RADIUS)
                .child(cast_shadow(0.94, with_opacity(BLACK, 0.35 * opacity), 6.0, 2.0))
                .child(
                    continuous_rounded_rectangle(f32::from(CAPSULE_RADIUS))
                        .fill(to_hsla(with_opacity(CARD, 0.94 * opacity)))
                        .stroke_border(white(0.10 * opacity), 1.0),
                )
                .into_any_element(),
            pulsing_dot((card.x + 12.0, middle - 3.5), MEETING_COLOR, now, opacity),
            text((card.x + 26.0, middle - 13.5), elapsed_width, elapsed, headline, white(opacity)),
            text((card.x + 26.0, middle + 1.5), recording_width, recording, detail, white(0.6 * opacity)),
            bars(frame(card.x + 85.0, middle - 9.0, 76.0, 18.0), &trace, 16, dim(MEETING_COLOR, opacity)),
            self.round_button(
                view,
                "stop.fill",
                UntypeOverlayController::MEETING_KEY,
                MEETING_COLOR,
                frame(card.x + 168.0, middle - 12.0, 24.0, 24.0),
                opacity,
                frames,
                |controller| controller.toggle_meeting(),
            ),
        ]
    }

    /// The taller card (saved, naming), 5521–5532: its background.
    fn tall_card(opacity: f32) -> AnyElement {
        TALL_CARD
            .element()
            .child(
                continuous_rounded_rectangle(14.0)
                    .fill(to_hsla(with_opacity(CARD, 0.94 * opacity)))
                    .stroke_border(white(0.10 * opacity), 1.0),
            )
            .into_any_element()
    }

    /// A labelled button of the tall cards, with the key that does the same (5549–5592). `row`: 0 or
    /// 1, of `rows` stacked with 4 between.
    fn pill_button(&self, view: &OverlayView, pill: Pill, row: usize, rows: usize, opacity: f32, frames: &mut Frames, press: Press) -> AnyElement {
        let height = rows as f32 * 19.0 + (rows as f32 - 1.0) * 4.0;
        let at = frame(204.0, TALL_CARD.mid_y() - height / 2.0 + row as f32 * 23.0, 62.0, 19.0);
        let hovered = view.state.hovered_chip.as_deref() == Some(pill.key);
        frames.push((pill.key.to_string(), at.cg()));
        let controller = self.controller.clone();
        at.element()
            .child(
                PlainButton::new(pill.key, move |state, window, cx| {
                    let dimmed = opacity * state.dim();
                    let title_font = rounded(10.0, Weight::Bold);
                    let symbol_font = SystemFont::system(7.5).weight(Weight::Heavy);
                    let key_font = rounded(8.0, Weight::Semibold);
                    let symbol_size = pill.key_symbol.map(|symbol| symbol_frame(symbol, symbol_font, window, cx));
                    let key_width = pill.key_text.map(|key| text_width(key, &key_font, window));
                    let beside = symbol_size.map_or(0.0, |size| size.0 + 3.0) + key_width.map_or(0.0, |width| width + 3.0);
                    let (title, title_width) = fit_tail(&pill.title, &title_font, 62.0 - beside, window);
                    let left = (62.0 - title_width - beside) / 2.0;
                    let after = left + title_width + 3.0;
                    div()
                        .relative()
                        .w(px(62.0))
                        .h(px(19.0))
                        .child(continuous_rounded_rectangle(f32::from(CAPSULE_RADIUS)).fill(to_hsla(dim(pill.fill, dimmed))))
                        .child(text((left, 3.0), title_width, title, title_font, white(dimmed)))
                        .children(pill.key_symbol.zip(symbol_size).map(|(symbol, (w, h))| {
                            frame(after, (19.0 - h) / 2.0, w, h).element().child(sf_symbol(symbol, symbol_font, white(0.7 * dimmed)))
                        }))
                        .children(pill.key_text.zip(key_width).map(|(key, width)| {
                            text((after, 4.5), width, key, key_font, white(0.6 * dimmed))
                        }))
                        .when(hovered, |this| {
                            this.child(continuous_rounded_rectangle(f32::from(CAPSULE_RADIUS)).fill(to_hsla(white(0.16 * dimmed))))
                        })
                        .into_any_element()
                })
                .on_click(move |_, _, _| press(&controller)),
            )
            .into_any_element()
    }

    /// Saved or renamed: what happened, the meeting's name in full, Open and Name / Rename (5598–5630).
    fn saved_card(&self, view: &OverlayView, headline: &str, opacity: f32, frames: &mut Frames, window: &Window, cx: &App) -> Vec<AnyElement> {
        let caption = rounded(9.5, Weight::Semibold);
        let symbol_font = SystemFont::system(9.5).weight(Weight::Semibold);
        let (symbol_width, symbol_height) = symbol_frame("checkmark.circle.fill", symbol_font, window, cx);
        let row_height = symbol_height.max(12.0);
        let body = view.state.notice_detail.as_deref().map(|name| {
            card_lines(name, rounded(11.0, Weight::Semibold), CARD_TEXT_WIDTH, 0.82, false, window)
        });
        let top = card_top(row_height, body.as_ref());
        let caption_left = TALL_CARD.x + 11.0 + symbol_width + 4.0;
        let (headline, headline_width) = fit_tail(headline, &caption, CARD_TEXT_WIDTH - symbol_width - 4.0, window);
        let rows = if view.state.notice_rename_action.is_some() { 2 } else { 1 };
        let mut elements = vec![
            Self::tall_card(opacity),
            frame(TALL_CARD.x + 11.0, top + (row_height - symbol_height) / 2.0, symbol_width, symbol_height)
                .element()
                .child(sf_symbol("checkmark.circle.fill", symbol_font, dim(SAVED_COLOR, opacity)))
                .into_any_element(),
            text((caption_left, top + (row_height - 12.0) / 2.0), headline_width, headline, caption, dim(SAVED_COLOR, opacity)),
        ];
        elements.extend(card_body(body, top + row_height + 2.0, white(opacity)));
        elements.push(self.pill_button(
            view,
            Pill::new("Open", UntypeOverlayController::NOTICE_KEY, QUIET_FILL),
            0,
            rows,
            opacity,
            frames,
            |controller| controller.perform_notice_action(),
        ));
        if rows == 2 {
            let word = view.state.notice_rename_label.clone();
            elements.push(self.pill_button(
                view,
                Pill::new(word, UntypeOverlayController::RENAME_KEY, QUIET_FILL),
                1,
                rows,
                opacity,
                frames,
                |controller| controller.perform_rename_action(),
            ));
        }
        elements
    }

    /// A meeting of the calendar is on (5635–5660).
    fn reminder_card(&self, view: &OverlayView, now: f64, opacity: f32, frames: &mut Frames, window: &Window) -> Vec<AnyElement> {
        let caption = rounded(9.5, Weight::Semibold);
        let body = card_lines(&view.state.reminder_title, rounded(11.0, Weight::Semibold), CARD_TEXT_WIDTH, 0.82, false, window);
        let top = card_top(12.0, Some(&body));
        let (line, line_width) = fit_tail(&view.reminder_line(), &caption, CARD_TEXT_WIDTH - 12.0, window);
        let mut elements = vec![
            Self::tall_card(opacity),
            pulsing_dot((TALL_CARD.x + 11.0, top + 2.5), MEETING_COLOR, now, opacity),
            text((TALL_CARD.x + 23.0, top), line_width, line, caption, white(0.75 * opacity)),
        ];
        elements.extend(card_body(Some(body), top + 14.0, white(opacity)));
        elements.push(self.pill_button(
            view,
            Pill::new("Record", UntypeOverlayController::REMINDER_RECORD_KEY, with_opacity(MEETING_COLOR, 0.9)),
            0,
            2,
            opacity,
            frames,
            |controller| controller.record_reminder(),
        ));
        elements.push(self.pill_button(
            view,
            Pill::new("Dismiss", UntypeOverlayController::REMINDER_DISMISS_KEY, QUIET_FILL),
            1,
            2,
            opacity,
            frames,
            |controller| controller.dismiss_reminder(),
        ));
        elements
    }

    /// Naming a meeting by voice (5665–5725).
    fn naming_view(&self, view: &OverlayView, now: f64, opacity: f32, frames: &mut Frames, window: &Window) -> Vec<AnyElement> {
        let busy = view.state.naming_working;
        let width = if busy { CARD_TEXT_WIDTH + 70.0 } else { CARD_TEXT_WIDTH };
        let caption = rounded(9.5, Weight::Semibold);
        let (words, placeholder) = view.naming_text();
        // The newest words stay in view.
        let body = card_lines(words, rounded(11.0, Weight::Semibold), width, 0.82, !placeholder, window);
        let top = card_top(12.0, Some(&body));
        let (line, line_width) = fit_tail(view.naming_caption(), &caption, width - 12.0, window);
        let left = TALL_CARD.x + 11.0;
        let dot = if busy { UntypeDesignTokens::ACCENT_AMBER } else { TRACE_COLOR };
        let mut elements = vec![
            Self::tall_card(opacity),
            pulsing_dot((left, top + 2.5), dot, now, opacity),
            text((left + 12.0, top), line_width, line, caption, white(0.75 * opacity)),
        ];
        if !busy {
            let trace = self.controller.naming_trace(OverlayView::trace_count(), now);
            elements.push(bars(frame(left + 17.0 + line_width, top + 1.0, 44.0, 10.0), &trace, 12, dim(TRACE_COLOR, opacity)));
        }
        elements.extend(card_body(Some(body), top + 14.0, white(if placeholder { 0.55 } else { 1.0 } * opacity)));
        if !busy {
            let keys = view.state.naming_keys_active;
            let mut done = Pill::new("Done", UntypeOverlayController::NAMING_DONE_KEY, with_opacity(SAVED_COLOR, 0.85));
            done.key_symbol = keys.then_some("return");
            let mut cancel = Pill::new("Cancel", UntypeOverlayController::NAMING_CANCEL_KEY, QUIET_FILL);
            cancel.key_text = keys.then_some("esc");
            elements.push(self.pill_button(view, done, 0, 2, opacity, frames, |controller| controller.finish_naming()));
            elements.push(self.pill_button(view, cancel, 1, 2, opacity, frames, |controller| controller.cancel_naming()));
        }
        elements
    }

    /// A notice, with a second, smaller line when it has a detail (5849–5872).
    fn notice(view: &OverlayView, notice: &str, opacity: f32, window: &Window) -> Vec<AnyElement> {
        let headline = rounded(11.0, Weight::Semibold);
        let small = rounded(9.5, Weight::Medium);
        let width = CONTENT.w - 16.0;
        let mut lines: Vec<(String, SystemFont, f32, f32, f32)> = Vec::new();
        let detail = view.state.notice_detail.as_deref();
        if detail.is_none() {
            let (broken, _) = card_lines(notice, headline, width, 1.0, false, window);
            for line in broken {
                let line_width = text_width(&line, &headline, window);
                lines.push((line, headline, line_width, 14.0, 1.0));
            }
        } else {
            let (line, line_width) = fit_tail(notice, &headline, width, window);
            lines.push((line, headline, line_width, 14.0, 1.0));
        }
        if let Some(detail) = detail {
            let (line, line_width) = fit_tail(detail, &small, width, window);
            lines.push((line, small, line_width, 12.0, 0.8));
        }
        let spacing = if detail.is_some() { 1.0 } else { 0.0 };
        let height = lines.iter().map(|line| line.3).sum::<f32>() + spacing;
        let widest = lines.iter().map(|line| line.2).fold(0.0, f32::max);
        let pill = CONTENT.centered(widest + 16.0, height + 8.0);
        let mut elements = vec![capsule(pill, with_opacity(BLACK, 0.7 * opacity)).into_any_element()];
        let mut y = pill.y + 4.0;
        for (line, font, line_width, line_height, strength) in lines {
            elements.push(text((pill.x + 8.0 + (widest - line_width) / 2.0, y), line_width, line, font, white(strength * opacity)));
            y += line_height + spacing;
        }
        elements
    }

    // MARK: The tray

    /// The tray's top row: translation direction on the left, Record and Settings on the right
    /// (5777–5865). Its frames are reported also while it is not drawn (`visible` false).
    fn tray_row(&self, view: &OverlayView, opacity: f32, visible: bool, frames: &mut Frames, window: &Window) -> Vec<AnyElement> {
        let hovered = view.state.hovered_chip.clone();
        let is_hovered = |key: &str| hovered.as_deref() == Some(key);
        // `.padding(.top, 7)`, the row as high as the Record button.
        let row = frame(12.0, CONTENT.y + 7.0, 250.0, 17.0);
        let choices = view.offered_translation_choices();
        let icons = if view.is_meeting() { 3.0 } else { 2.0 };
        let translate_font = rounded(9.0, Weight::Semibold);
        let record_font = rounded(10.0, Weight::Bold);
        let record_symbol_font = SystemFont::system(7.0).weight(Weight::Bold);
        let (record_symbol, record_title) = view.record_button();
        // The width of the symbol is the same in every frame; it is measured where it is drawn.
        let symbol_size = crate::design::measured_symbol_frame(record_symbol, 7.0, Weight::Bold).unwrap_or((7.5, 8.0));

        // How SwiftUI's HStack shares the row: what cannot shrink first, then the rest is offered in
        // equal parts, to the text that can shrink least first (Record, then "Translate").
        let fixed = choices.len() as f32 * 24.0 + icons * 18.0;
        let gaps = 4.0 * (choices.len() as f32 + icons + 2.0);
        let share = (row.w - fixed - gaps) / 2.0;
        let around = 16.0 + symbol_size.0 + 3.0;
        let (record_title, record_width) = fit_tail(record_title, &record_font, share - around, window);
        let record_width = record_width + around;
        let rest = row.w - fixed - gaps - record_width - 2.0;
        let (translate, translate_width) = fit_tail("Translate", &translate_font, rest, window);

        let mut elements = Vec::new();
        if visible {
            elements.push(text((row.x, row.mid_y() - 5.5), translate_width, translate, translate_font, white(0.6 * opacity)));
        }
        let mut x = row.x + translate_width + 2.0 + 4.0;
        for choice in choices {
            let at = frame(x, row.mid_y() - 7.5, 24.0, 15.0);
            x += 28.0;
            frames.push((format!("{}{}", UntypeOverlayController::TRANSLATION_KEY_PREFIX, choice.policy.as_str()), at.cg()));
            if visible {
                let selected = view.translation_policy() == choice.policy.as_str();
                elements.push(self.translation_choice(choice.policy, choice.label, selected, at, opacity));
            }
        }
        let icons_left = row.max_x() - icons * 18.0 - (icons - 1.0) * 4.0;
        let record = frame(icons_left - 4.0 - record_width, row.y, record_width, 17.0);
        frames.push((UntypeOverlayController::MEETING_KEY.to_string(), record.cg()));
        if visible {
            let fill = with_opacity(MEETING_COLOR, if is_hovered(UntypeOverlayController::MEETING_KEY) { 1.0 } else { 0.85 });
            let controller = self.controller.clone();
            elements.push(
                record
                    .element()
                    .child(
                        PlainButton::new("tray-record", move |state, _, _| {
                            let dimmed = opacity * state.dim();
                            div()
                                .relative()
                                .w(px(record_width))
                                .h(px(17.0))
                                .child(continuous_rounded_rectangle(f32::from(CAPSULE_RADIUS)).fill(to_hsla(dim(fill, dimmed))))
                                .child(
                                    frame(8.0, (17.0 - symbol_size.1) / 2.0, symbol_size.0, symbol_size.1)
                                        .element()
                                        .child(sf_symbol(record_symbol, record_symbol_font, white(dimmed))),
                                )
                                .child(text((11.0 + symbol_size.0, 2.0), record_width - around, record_title, record_font, white(dimmed)))
                                .into_any_element()
                        })
                        .on_click(move |_, _, _| controller.toggle_meeting()),
                    )
                    .into_any_element(),
            );
        }
        let mut icon_x = icons_left;
        let mut icon = |key: &'static str, symbol: &'static str, press: Press| {
            let at = frame(icon_x, row.mid_y() - 7.5, 18.0, 15.0);
            icon_x += 22.0;
            frames.push((key.to_string(), at.cg()));
            if !visible {
                return;
            }
            let color = white(if is_hovered(key) { 0.95 } else { 0.7 });
            let controller = self.controller.clone();
            elements.push(
                at.element()
                    .child(
                        PlainButton::new(key, move |state, window, cx| {
                            let font = SystemFont::system(10.0).weight(Weight::Semibold);
                            div()
                                .relative()
                                .w(px(18.0))
                                .h(px(15.0))
                                .child(symbol_in(frame(0.0, 0.0, 18.0, 15.0), symbol, font, dim(color, opacity * state.dim()), window, cx))
                                .into_any_element()
                        })
                        .on_click(move |_, _, _| press(&controller)),
                    )
                    .into_any_element(),
            );
        };
        if view.is_meeting() {
            icon(UntypeOverlayController::ATTACH_KEY, "paperclip", |controller| controller.attach_clipboard());
        }
        icon(UntypeOverlayController::TRANSCRIPTION_KEY, "captions.bubble.fill", |controller| controller.open_transcription_window());
        icon(UntypeOverlayController::SETTINGS_KEY, "gearshape.fill", |controller| controller.open_settings());
        elements
    }

    fn translation_choice(&self, policy: TranslationPolicy, label: &'static str, selected: bool, at: Frame, opacity: f32) -> AnyElement {
        let controller = self.controller.clone();
        at.element()
            .child(
                PlainButton::new(policy.as_str(), move |state, window, _| {
                    let dimmed = opacity * state.dim();
                    let font = rounded(9.5, Weight::Bold);
                    let width = text_width(label, &font, window);
                    let color = if selected { with_opacity(BLACK, 0.85) } else { white(0.8) };
                    div()
                        .relative()
                        .w(px(24.0))
                        .h(px(15.0))
                        .child(
                            continuous_rounded_rectangle(f32::from(CAPSULE_RADIUS))
                                .fill(to_hsla(white(if selected { 0.9 } else { 0.08 } * dimmed))),
                        )
                        .child(text(((24.0 - width) / 2.0, 1.5), width, label, font, dim(color, dimmed)))
                        .into_any_element()
                })
                .on_click(move |_, _, _| controller.set_translation_policy(policy)),
            )
            .into_any_element()
    }

    /// The tray: its background, its row of controls and, under it, two lines that say what a
    /// dictation does now, or what the control under the mouse is (5727–5775).
    fn tray(&self, view: &OverlayView, opacity: f32, frames: &mut Frames, window: &Window) -> Vec<AnyElement> {
        let mut elements = vec![
            frame(1.0, 1.0, 272.0, 82.0)
                .element()
                .child(
                    continuous_rounded_rectangle(14.0)
                        .fill(to_hsla(with_opacity(CARD, 0.94 * opacity)))
                        .stroke_border(white(0.10 * opacity), 1.0),
                )
                .into_any_element(),
        ];
        elements.extend(self.tray_row(view, opacity, true, frames, window));
        if let Some(OverlayText { title, detail }) = view.tray_status() {
            // The room under the row is 25.5 high for the two lines and the 1 between them. The
            // detail takes what it needs; the title shrinks until its line fits in the rest
            // (measured on the captures: 9.75 points over a detail of 9.5, 10.5 over a smaller one).
            let width = CONTENT.w - 20.0;
            let middle = |line_width: f32| (CONTENT.w - line_width) / 2.0;
            let detail = detail.unwrap_or_else(|| " ".to_string());
            let (detail, detail_font, detail_width) = shrink_line(&detail, rounded(9.5, Weight::Medium), width, 0.75, window);
            let room = 25.5 - 1.0 - detail_font.line_height();
            let mut size = 10.5;
            while size > 10.5 * 0.75 && line_height(size) > room {
                size -= 0.25;
            }
            let (title, title_font, title_width) = shrink_line(&title, rounded(size, Weight::Semibold), width, 7.875 / size, window);
            // Half a point above the bottom of the content.
            let top = CONTENT.y + CONTENT.h - 0.5 - detail_font.line_height() - 1.0 - title_font.line_height();
            elements.push(text((middle(title_width), top), title_width, title, title_font, white(opacity)));
            let below = top + title_font.line_height() + 1.0;
            elements.push(text((middle(detail_width), below), detail_width, detail, detail_font, white(0.6 * opacity)));
        }
        elements
    }

    // MARK: The trace and the tooltip

    /// Lines 5880–5902.
    fn trace(&self, now: f64, strength: f64, hint: Option<&str>, window: &Window) -> Vec<AnyElement> {
        let trace = self.controller.oscilloscope_trace(OverlayView::trace_count(), now);
        let points = trace_points(&trace, CGSize::new(CONTENT.w.into(), CONTENT.h.into()));
        let color = with_opacity(TRACE_COLOR, strength as f32);
        let mut elements = vec![
            CONTENT
                .element()
                .child(
                    canvas(|_, _, _| (), move |bounds, _, window, _| draw_trace(&points, bounds.origin, color, window))
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                )
                .into_any_element(),
        ];
        if let Some(hint) = hint {
            let font = rounded(9.5, Weight::Semibold);
            let (hint, width) = fit_tail(hint, &font, CONTENT.w - 14.0, window);
            let pill = frame((CONTENT.w - width - 14.0) / 2.0, CONTENT.y, width + 14.0, 16.0);
            elements.push(capsule(pill, with_opacity(BLACK, 0.7)).into_any_element());
            elements.push(text((pill.x + 7.0, pill.y + 2.0), width, hint, font, WHITE));
        }
        elements
    }

    /// Lines 5937–5966: placed by its own measured size over the chip under the mouse.
    fn tooltip(view: &OverlayView, frames: &Frames, window: &Window) -> Vec<AnyElement> {
        let Some((OverlayText { title, detail }, key)) = view.floating_tooltip().zip(view.state.hovered_chip.as_ref()) else {
            return Vec::new();
        };
        let Some((_, anchor)) = frames.iter().rev().find(|(frame_key, _)| frame_key == key) else { return Vec::new() };
        let room = CONTENT.w - 16.0;
        let (title, title_font, title_width) = shrink_line(&title, rounded(10.0, Weight::Semibold), room, 0.8, window);
        let detail = detail.map(|detail| shrink_line(&detail, rounded(9.5, Weight::Regular), room, 0.8, window));
        let widest = detail.as_ref().map_or(title_width, |(_, _, width)| width.max(title_width));
        let height = 13.0 + if detail.is_some() { 13.0 } else { 0.0 } + 6.0;
        let at = OverlayView::tooltip_origin(
            CGSize::new((widest + 16.0).into(), height.into()),
            *anchor,
            CGSize::new(CONTENT.w.into(), 84.0),
        );
        let bubble = frame(at.x as f32, at.y as f32, widest + 16.0, height);
        let middle = |width: f32| bubble.x + (bubble.w - width) / 2.0;
        let mut elements = vec![
            bubble.element().child(continuous_rounded_rectangle(7.0).fill(to_hsla(with_opacity(BLACK, 0.75)))).into_any_element(),
            text((middle(title_width), bubble.y + 3.0), title_width, title, title_font, WHITE),
        ];
        if let Some((detail, font, width)) = detail {
            elements.push(text((middle(width), bubble.y + 17.0), width, detail, font, white(0.85)));
        }
        elements
    }

    /// `.animation(.easeOut(duration: 0.15), value: trayOpen)`: the tray's opacity now. Only a change
    /// of `tray_open` is animated; the tray that a press takes away goes at once.
    fn tray_opacity(&mut self, view: &OverlayView, now: Instant) -> f32 {
        let target = if view.shows_tray() { 1.0 } else { 0.0 };
        if view.state.tray_open != self.was_tray_open {
            self.tray.set(target, now);
        } else if self.tray.target() != target {
            self.tray.snap(target);
        }
        self.was_tray_open = view.state.tray_open;
        self.tray.value(now)
    }
}

impl Render for UntypeOverlayView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = self.controller.view();
        let now = Instant::now();
        let content = view.content();
        let interval = match content {
            OverlayContent::Naming | OverlayContent::Reminder | OverlayContent::Meeting => Some(sites::TIMELINE_30),
            OverlayContent::Trace { .. } => Some(sites::TIMELINE_60),
            _ => None,
        };
        let time = self.timeline.tick(interval.unwrap_or(sites::TIMELINE_60).into());
        let tray_opacity = self.tray_opacity(&view, now);

        let mut frames = Frames::new();
        // What gives way to the tray, or comes back from under it.
        let beside_tray = if content == OverlayContent::Tray { 0.0 } else { 1.0 - tray_opacity };
        let mut layers = match &content {
            OverlayContent::Naming => self.naming_view(&view, time, beside_tray, &mut frames, window),
            OverlayContent::Reminder => self.reminder_card(&view, time, beside_tray, &mut frames, window),
            OverlayContent::Saved(headline) => self.saved_card(&view, headline, beside_tray, &mut frames, window, cx),
            OverlayContent::Notice(notice) => Self::notice(&view, notice, beside_tray, window),
            OverlayContent::Tray => Vec::new(),
            OverlayContent::Meeting => self.meeting_card(&view, time, beside_tray, &mut frames, window),
            OverlayContent::InvisibleTray => self.tray_row(&view, 0.0, false, &mut frames, window),
            OverlayContent::Trace { opacity, hint } => self.trace(time, *opacity, hint.as_deref(), window),
        };
        if content == OverlayContent::Tray {
            layers.extend(self.tray(&view, tray_opacity, &mut frames, window));
            self.last_tray = Some(view.clone());
        } else if tray_opacity > 0.0 {
            // On its way out the tray is drawn as it was, and takes no clicks.
            if let Some(last) = &self.last_tray {
                let fading = self.tray(last, tray_opacity, &mut Frames::new(), window);
                layers.insert(0, div().absolute().top_0().left_0().size_full().children(fading).into_any_element());
            }
        } else {
            self.last_tray = None;
        }
        layers.extend(self.chips(&view, now, &mut frames, window));
        layers.extend(Self::tooltip(&view, &frames, window));
        self.controller.set_chip_frames(frames);

        let animates = interval.is_some() && !clock::is_frozen();
        if animates || self.tray.is_running(now) || self.chips_progress.is_running(now) {
            window.request_animation_frame();
        }
        swiftui_pixel_rounding().id("untype-overlay").child(div().relative().w(px(274.0)).h(px(84.0)).children(layers))
    }
}

// MARK: Parts without the controller

/// `.padding(.horizontal, 3)` around a card 51 high, in the middle of the content.
const TALL_CARD: Frame = frame(3.0, 4.0, 268.0, 51.0);
/// From 11 inside the card to the buttons (62 wide, 5 inside, 8 between).
const CARD_TEXT_WIDTH: f32 = 182.0;

struct Pill {
    title: String,
    key: &'static str,
    fill: Rgba,
    key_symbol: Option<&'static str>,
    key_text: Option<&'static str>,
}

impl Pill {
    fn new(title: impl Into<String>, key: &'static str, fill: Rgba) -> Self {
        Self { title: title.into(), key, fill, key_symbol: None, key_text: None }
    }
}

/// The top of a tall card's text: a caption, 2, and the body's lines, in the middle of the card.
fn card_top(caption_height: f32, body: Option<&(Vec<String>, SystemFont)>) -> f32 {
    let height = caption_height + body.map_or(0.0, |(lines, font)| 2.0 + lines.len() as f32 * font.line_height());
    TALL_CARD.mid_y() - height / 2.0
}

fn card_body(body: Option<(Vec<String>, SystemFont)>, top: f32, color: Rgba) -> Vec<AnyElement> {
    let Some((lines, font)) = body else { return Vec::new() };
    let height = font.line_height();
    lines
        .into_iter()
        .enumerate()
        .map(|(index, line)| text((TALL_CARD.x + 11.0, top + index as f32 * height), 252.0, line, font, color))
        .collect()
}

/// The frame SwiftUI gives a symbol.
fn symbol_frame(symbol: &'static str, font: SystemFont, window: &Window, cx: &App) -> (f32, f32) {
    symbol_bitmap(symbol, font, WHITE, window.scale_factor(), cx).map_or((0.0, 0.0), |bitmap| bitmap.frame)
}

/// `Image(systemName:).frame(width:height:)`: the symbol in the middle of the frame.
fn symbol_in(at: Frame, symbol: &'static str, font: SystemFont, color: Rgba, window: &Window, cx: &App) -> AnyElement {
    let (width, height) = symbol_frame(symbol, font, window, cx);
    at.centered(width, height).element().child(sf_symbol(symbol, font, color)).into_any_element()
}

/// On: solid amber with a dark letter. Off: dark with a white letter and a light outline, readable on
/// light and dark windows alike. Both carry a shadow so they stay readable over any window behind the
/// panel (5972–5999).
fn operator_chip(item: OverlayOperator, hovered: bool, letter_width: f32, opacity: f32) -> AnyElement {
    let (fill, letter, stroke) = if item.enabled {
        (UntypeDesignTokens::ACCENT_AMBER, with_opacity(BLACK, 0.85), CLEAR)
    } else {
        (srgb(0.12, 0.12, 0.12, 0.72), white(0.95), white(0.45))
    };
    div()
        .relative()
        .w(px(CHIP.0))
        .h(px(CHIP.1))
        .child(cast_shadow(if item.enabled { 1.0 } else { 0.78 }, with_opacity(BLACK, 0.3 * opacity), 1.5, 0.5))
        .child(
            continuous_rounded_rectangle(f32::from(CAPSULE_RADIUS))
                .fill(to_hsla(dim(fill, opacity)))
                .stroke_border(dim(stroke, opacity), 1.0),
        )
        .children(letter_shadow(((CHIP.0 - letter_width) / 2.0, 1.5), letter_width, item.label, dim(letter, opacity)))
        .child(text(((CHIP.0 - letter_width) / 2.0, 1.5), letter_width, item.label, rounded(10.0, Weight::Heavy), dim(letter, opacity)))
        .when(hovered, |this| {
            this.child(continuous_rounded_rectangle(f32::from(CAPSULE_RADIUS)).stroke_border(white(0.95 * opacity), 1.5))
        })
        .into_any_element()
}

/// `.shadow(color:radius:y:)` of a capsule that lets `1 - strength` of what is behind it through. SwiftUI
/// draws the shadow under the whole shape, so it darkens a translucent one, and as strong as the shape
/// is opaque. `strength` of a chip that is off: 0.72 inside, 0.85 under its line.
fn cast_shadow(strength: f32, color: Rgba, radius: f32, y: f32) -> AnyElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .rounded(CAPSULE_RADIUS)
        .shadow(vec![swift_shadow(dim(color, strength), radius, 0.0, y)])
        .into_any_element()
}

/// The shadow of a chip's letter on the chip (`.black.opacity(0.3), radius: 1.5, y: 0.5`): SwiftUI gives
/// every layer of the view its own.
///
/// PORT-NOTE: GPUI cannot blur text. The letter is drawn faintly at the points around it, each as strong
/// as the blur is there.
fn letter_shadow(at: (f32, f32), width: f32, letter: &'static str, color: Rgba) -> Vec<AnyElement> {
    blur_points(1.5)
        .map(|(dx, dy, share)| {
            let color = with_opacity(BLACK, 0.3 * color.a * share);
            text((at.0 + dx, at.1 + 0.5 + dy), width, letter, rounded(10.0, Weight::Heavy), color)
        })
        .collect()
}

/// A Gaussian of `radius` as points one point apart: where they are, and their shares, 1 together.
fn blur_points(radius: f32) -> impl Iterator<Item = (f32, f32, f32)> {
    let reach = (2.0 * radius).ceil() as i32;
    let strength = move |x: i32, y: i32| (-((x * x + y * y) as f32) / (2.0 * radius * radius)).exp();
    let points = move || (-reach..=reach).flat_map(move |y| (-reach..=reach).map(move |x| (x, y))).filter(move |(x, y)| x * x + y * y <= reach * reach);
    let sum: f32 = points().map(|(x, y)| strength(x, y)).sum();
    points().map(move |(x, y)| (x as f32, y as f32, strength(x, y) / sum))
}

/// A softly pulsing status dot (5429–5436).
fn pulsing_dot(at: (f32, f32), color: Rgba, time: f64, opacity: f32) -> AnyElement {
    let color = dim(color, pulsing_dot_opacity(time) as f32 * opacity);
    frame(at.0, at.1, 7.0, 7.0)
        .element()
        .rounded(CAPSULE_RADIUS)
        .shadow(vec![swift_shadow(dim(color, 0.7), 3.0, 0.0, 0.0)])
        .child(continuous_rounded_rectangle(3.5).fill(to_hsla(color)))
        .into_any_element()
}

/// The trace as a few rounded level bars, centred on the middle line (5439–5455).
fn bars(at: Frame, trace: &[f32], count: usize, color: Rgba) -> AnyElement {
    let bars = level_bars(trace, CGSize::new(at.w.into(), at.h.into()), count);
    at.element()
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    for bar in bars {
                        let bar = gpui_kit::Bounds::new(
                            point(bounds.origin.x + px(bar.origin.x as f32), bounds.origin.y + px(bar.origin.y as f32)),
                            gpui_kit::size(px(bar.size.width as f32), px(bar.size.height as f32)),
                        );
                        let mut builder = PathBuilder::fill();
                        circular_rounded_rect(&mut builder, bar, 1.25);
                        if let Ok(path) = builder.build() {
                            window.paint_path(path, to_hsla(color));
                        }
                    }
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .into_any_element()
}

/// A thin line through every point; a faint shadow keeps it readable on both light and dark windows
/// behind the transparent panel (6002–6025).
///
/// PORT-NOTE: GPUI cannot blur a path. The shadow of a line `w` wide blurred by `r` is a band whose
/// strength falls off with the distance from the line; it is drawn as strokes of growing width, each
/// adding what is missing to that profile.
fn draw_trace(points: &[CGPoint], origin: gpui_kit::Point<gpui_kit::Pixels>, color: Rgba, window: &mut Window) {
    if points.is_empty() {
        return;
    }
    let width = 1.2_f32;
    let mut drawn = 0.0_f32;
    for (distance, strength) in shadow_profile(width, 1.5, 0.35 * color.a) {
        // `drawn` over what is there, then `step` over it, gives `strength`.
        let step = (strength - drawn) / (1.0 - drawn);
        paint_line(points, origin, 2.0 * distance, with_opacity(BLACK, step), window);
        drawn = strength;
    }
    paint_line(points, origin, width, color, window);
}

/// The strength of a line's blurred shadow at some distances from its middle, the farthest first.
fn shadow_profile(width: f32, radius: f32, opacity: f32) -> Vec<(f32, f32)> {
    let step = radius / 4.0;
    // The share of the blur between two distances: the normal distribution, from its density.
    let density = |x: f32| (-x * x / (2.0 * radius * radius)).exp() / (radius * (2.0 * std::f32::consts::PI).sqrt());
    let at = |distance: f32| {
        let parts = 16;
        let part = width / parts as f32;
        (0..parts).map(|index| density(distance - width / 2.0 + (index as f32 + 0.5) * part) * part).sum::<f32>() * opacity
    };
    (1..=12).rev().map(|index| (index as f32 * step, at((index as f32 - 0.5) * step))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chips_stand_where_swiftui_puts_them() {
        // Six chips: [62 63 20 16] … [192 63 20 16] in the view dump of `overlay-idle`.
        let six: Vec<f32> = (0..6).map(|index| UntypeOverlayView::chip_x(index, 6)).collect();
        assert_eq!(six, [62.0, 88.0, 114.0, 140.0, 166.0, 192.0]);
        assert_eq!(UntypeOverlayView::chip_x(0, 3), 101.0);
    }

    #[test]
    fn the_shares_of_a_blur_are_one_together() {
        let points: Vec<_> = blur_points(1.5).collect();
        assert_eq!(points.len(), 29);
        assert!((points.iter().map(|point| point.2).sum::<f32>() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn the_shadow_of_the_trace_fades_away_from_the_line() {
        let profile = shadow_profile(1.2, 1.5, 0.35);
        assert!(profile.windows(2).all(|pair| pair[0].0 > pair[1].0 && pair[0].1 < pair[1].1));
        // Beside the line: 1.2 wide of a blur 1.5 deep, 0.35 strong.
        let nearest = profile.last().unwrap().1;
        assert!((nearest - 0.108).abs() < 0.004, "{nearest}");
        assert!(profile[0].1 < 0.004);
    }
}
