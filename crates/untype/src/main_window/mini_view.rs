//! Port of Sources/UntypeMac/NativeUntypeUILauncher.swift, `UntypeMiniView` (6601-6701): the
//! compact layout of the main window. Its rules are `untype_mac`'s `UntypeMiniView`.

use std::sync::Arc;
use std::time::Instant;

use gpui_kit::{Context, IntoElement, ParentElement, Render, Styled, Window, div, px};
use untype_mac::untype_overlay_controller::UntypeMiniView as Rules;
use untype_mac::untype_ui_model::UntypeUIModel;

use super::onboarding::at;
use super::support::{SelectableTexts, layered, measure_text, read_state, stack_widths, tone, wrapped_text};
use super::window::TITLEBAR_HEIGHT;
use crate::design::*;
use crate::model_view::{ModelSubscription, observe_model};

const PADDING: f32 = 14.0;

pub struct UntypeMiniView {
    model: Arc<UntypeUIModel>,
    record: Transition,
    texts: SelectableTexts,
    _model: ModelSubscription,
}

impl UntypeMiniView {
    pub(super) fn new(model: Arc<UntypeUIModel>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let is_running = read_state(&model).is_running;
        let subscription = {
            let model = model.clone();
            observe_model(cx, move |callback| model.observe(callback))
        };
        UntypeMiniView {
            model,
            record: Transition::new(if is_running { 1.0 } else { 0.0 }, sites::RECORD_BUTTON),
            texts: SelectableTexts::default(),
            _model: subscription,
        }
    }
}

impl Render for UntypeMiniView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = read_state(&self.model);
        let settings = &state.settings;
        let is_recording = state.is_running;
        let palette = Palette::of(window);
        let vibrant = palette.on_material();
        let size = window.viewport_size();
        // The background takes the whole window, the content stays under the toolbar.
        let (width, height) = (f32::from(size.width), f32::from(size.height) - TITLEBAR_HEIGHT);
        let inner = width - 2.0 * PADDING;
        let mono = |size: f32, weight| SystemFont::new(size, weight, Design::Monospaced);
        let (caption, caption_tone, text_caption, sound) = Rules::labels(is_recording);
        let caption_color = tone(caption_tone).color(&palette);

        let now = Instant::now();
        self.record.set(if is_recording { 1.0 } else { 0.0 }, now);
        if self.record.is_running(now) {
            window.request_animation_frame();
        }

        // The head.
        let model = self.model.clone();
        let titles = ["Listen", "Stop"];
        let button_font = SystemFont::new(13.0, Weight::Semibold, Design::Default);
        let button_width = 14.0 + 16.0 + 9.0 + swift_text_width(titles[is_recording as usize], &button_font, 0.0, window) + 14.0;
        let state_font = SystemFont::new(14.0, Weight::Semibold, Design::Default);
        let status = div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(UntypeStatusDot::new(tone(caption_tone)).size(6.0))
                    .child(swift_text(caption, mono(10.0, Weight::Bold), caption_color).tracking(0.7))
                    .child(swift_text(format!("· {}", settings.provider), mono(10.5, Weight::Regular), vibrant.secondary)),
            )
            .child(swift_text(state.session_state.clone(), state_font, vibrant.primary));
        let status_height = mono(10.5, Weight::Regular).line_height() + 2.0 + state_font.line_height();
        let head_height = 32.0;
        let head = div()
            .relative()
            .w(px(inner))
            .h(px(head_height))
            .child(UntypeBrandMark::new().size(32.0))
            .child(at(42.0, (head_height - status_height) / 2.0, status))
            .child(at(
                inner - button_width,
                1.0,
                UntypeRecordButton::new("mini-record", is_recording)
                    .title_idle(titles[0])
                    .title_recording(titles[1])
                    .progress(Some(self.record.value(now)))
                    .on_click(move |_, _, _| if model.read(|state| state.is_running) { model.stop_primary_session() } else { model.start_manual_session() }),
            ));

        // The live text.
        let text_caption_font = mono(9.5, Weight::Bold);
        let live_font = SystemFont::system(13.0);
        let (live, is_live) = Rules::live_text(state.timeline.partial(), settings);
        let measured = measure_text(&live, live_font, inner - 20.0, window);
        let live_height = 20.0 + text_caption_font.line_height() + 4.0 + measured.height(live_font);
        let panel = thin_material_on_regular(palette.appearance);
        let live_box = div()
            .relative()
            .w(px(inner))
            .h(px(live_height))
            .child(continuous_rounded_rectangle(10.0).fill(to_hsla(panel)))
            .child(at(
                10.0,
                10.0,
                swift_text(text_caption, text_caption_font, if is_recording { UntypeDesignTokens::RECORDING_RED } else { vibrant.secondary })
                    .tracking(0.7),
            ))
            .child(at(
                10.0,
                10.0 + text_caption_font.line_height() + 4.0,
                self.texts.element(
                    "live",
                    &live,
                    &measured,
                    live_font,
                    !is_live,
                    match (is_live, palette.appearance) {
                        (false, _) => palette.secondary,
                        (true, Appearance::Light) => palette.primary,
                        // Captured as 235 on 55: the material's primary.
                        (true, Appearance::Dark) => vibrant.primary,
                    },
                    layered(&[regular_material_on_window(palette.appearance), panel]),
                    None,
                    window,
                    cx,
                ),
            ));
        self.texts.sweep();

        // The operators.
        let chips = Rules::chips(settings);
        let sound_font = mono(10.0, Weight::Semibold);
        let waveform_width = 4.0 + 18.0 * 3.0 + 17.0 * 2.0 + 4.0;
        // Chips, spacer (8 at least), waveform, word: 6 apart.
        let gaps = (chips.len() + 2) as f32 * 6.0;
        let mut children: Vec<(f32, f32)> =
            chips.iter().map(|chip| (0.0, UntypeOperatorChip::compact_width(chip.letter, chip.label, window))).collect();
        children.push((0.0, swift_text_width(sound, &sound_font, 0.0, window)));
        let room = inner - gaps - 8.0 - waveform_width;
        let mut widths = stack_widths(room, &children);
        let sound_text = measure_text(sound, sound_font, widths[chips.len()], window);
        if sound_text.width < widths[chips.len()] {
            // The word broke into lines and is narrower than its share: the chips get the rest.
            widths = stack_widths(room - sound_text.width, &children[..chips.len()]);
        }
        let row_height = 22.0_f32.max(sound_text.height(sound_font));
        let mut row = div().relative().w(px(inner)).h(px(row_height));
        let mut x = 0.0;
        for (chip, width) in chips.iter().zip(&widths) {
            let model = self.model.clone();
            let key = chip.key;
            row = row.child(at(
                // SwiftUI cuts a stack's positions down to half points here.
                (x * 2.0_f32).floor() / 2.0,
                (row_height - 22.0) / 2.0,
                UntypeOperatorChip::new(chip.letter, chip.letter, chip.label, chip.is_on)
                    .is_recording(is_recording)
                    .is_compact(true)
                    .width(*width)
                    .on_click(move |_, _, _| model.toggle_operator(key)),
            ));
            x += width + 6.0;
        }
        let sound_left = inner - sound_text.width;
        row = row
            .child(at(
                sound_left - 6.0 - waveform_width,
                (row_height - 20.0) / 2.0,
                UntypeWaveformView::new(is_recording).bar_count(18).height(20.0),
            ))
            .child(at(
                sound_left,
                (row_height - sound_text.height(sound_font)) / 2.0,
                wrapped_text(&sound_text, sound_font, if is_recording { UntypeDesignTokens::RECORDING_RED } else { vibrant.secondary }),
            ));

        let content = PADDING * 2.0 + head_height + 10.0 + live_height + 10.0 + row_height;
        // The live text's material blurs the shadows of the head away.
        let head = div()
            .relative()
            .w(px(inner))
            .h(px(head_height))
            .child(div().absolute().left(px(-PADDING)).top(px(-30.0)).w(px(width)).h(px(30.0 + head_height + 10.0)).overflow_hidden().child(at(PADDING, 30.0, head)));
        div().relative().size_full().bg(to_hsla(regular_material_on_window(palette.appearance))).child(
            div()
                .absolute()
                .left(px(PADDING))
                .top(px(TITLEBAR_HEIGHT + (height - content) / 2.0 + PADDING))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(head)
                .child(live_box)
                .child(row),
        )
    }
}

/// What the view's own `.regularMaterial` adds to the window's background (captures: 243/242/241
/// becomes 238/237/236 in light; no change in dark).
fn regular_material_on_window(appearance: Appearance) -> gpui_kit::Rgba {
    match appearance {
        Appearance::Light => srgb(0.0, 0.0, 0.0, 0.021),
        Appearance::Dark => CLEAR,
    }
}

/// What `.thinMaterial` adds to the window's `.regularMaterial` (captures: 238/236/235 becomes
/// 239/236/234 in light; no change in dark).
fn thin_material_on_regular(appearance: Appearance) -> gpui_kit::Rgba {
    match appearance {
        Appearance::Light => srgb(1.0, 0.93, 0.85, 0.1),
        Appearance::Dark => CLEAR,
    }
}
