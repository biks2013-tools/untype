//! Port of Tests/UntypeMacTests/UntypeOverlayLayoutTests.swift
#![cfg(feature = "data")]

use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use untype_mac::untype_overlay_layout::{
    UntypeOverlayLayout, UntypeOverlayOperators, UntypeOverlaySummary, UntypeWaveform, UntypeWaveformBuffer,
};

fn visible_frame() -> CGRect {
    CGRect::new(CGPoint::new(100.0, 200.0), CGSize::new(1000.0, 700.0))
}

#[test]
fn overlay_layout_uses_configured_fixed_size() {
    let layout = UntypeOverlayLayout { width: 240.0, height: 44.0, ..Default::default() };

    let frame = layout.panel_frame(visible_frame());

    assert_eq!(frame.size.width, 240.0);
    assert_eq!(frame.size.height, 44.0);
}

#[test]
fn overlay_layout_frame_is_bottom_centered() {
    let layout = UntypeOverlayLayout::new(240.0, 44.0, 46.0);
    let visible_frame = visible_frame();

    let frame = layout.panel_frame(visible_frame);

    let mid_x = |rect: CGRect| rect.origin.x + rect.size.width / 2.0;
    assert_eq!(mid_x(frame), mid_x(visible_frame));
    assert_eq!(frame.origin.y, visible_frame.origin.y + layout.bottom_offset);
}

fn pcm16(samples: &[i16]) -> Vec<u8> {
    samples.iter().flat_map(|sample| sample.to_le_bytes()).collect()
}

#[test]
fn waveform_buffer_averages_samples_down_to_display_points() {
    let buffer = UntypeWaveformBuffer::new(1.0);
    buffer.configure(16_000); // 8 samples per point
    buffer.append(&pcm16(&[[16_384; 8], [-16_384; 8]].concat()), 10.0);
    buffer.append(&pcm16(&[0; 16]), 10.0);

    // One chunk behind the newest audio, 10 s later (fully advanced).
    assert_eq!(buffer.window(4, 20.0), [0.5, -0.5, 0.0, 0.0]);
}

#[test]
fn waveform_buffer_scrolls_smoothly_between_chunks() {
    let buffer = UntypeWaveformBuffer::new(1.0);
    buffer.configure(16_000);
    buffer.append(&pcm16(&[8_192; 80]), 0.0);
    buffer.append(&pcm16(&[-8_192; 80]), 1.0);

    let at_arrival = buffer.window(10, 1.0);
    let halfway = buffer.window(10, 1.0 + 5.5 / UntypeWaveformBuffer::POINTS_PER_SECOND);
    assert_eq!(at_arrival, [0.25; 10]);
    assert_eq!(halfway[5..], [-0.25; 5]);
    assert_eq!(halfway[..5], [0.25; 5]);
}

#[test]
fn waveform_buffer_clear_resets_the_trace() {
    let buffer = UntypeWaveformBuffer::new(1.0);
    buffer.configure(16_000);
    buffer.append(&pcm16(&[30_000; 160]), 0.0);
    buffer.clear();
    assert!(buffer.window(20, 1.0).iter().all(|point| *point == 0.0));
}

#[test]
fn waveform_gain_lifts_quiet_speech_but_caps_silence() {
    assert!((UntypeWaveform::gain(0.1) - 9.2).abs() < 0.001);
    assert_eq!(UntypeWaveform::gain(0.0), 14.0);
    assert_eq!(UntypeWaveform::gain(0.001), 14.0);
    assert!((UntypeWaveform::gain(0.92) - 1.0).abs() < 0.001);
}

#[test]
fn waveform_gain_smoothing_drops_faster_than_it_rises() {
    let drop = 10.0 - UntypeWaveform::smoothed(10.0, 1.0, 1.0 / 60.0);
    let rise = UntypeWaveform::smoothed(1.0, 10.0, 1.0 / 60.0) - 1.0;
    assert!(drop > rise);
    assert_eq!(UntypeWaveform::smoothed(3.0, 9.0, 0.0), 3.0);
}

#[test]
fn overlay_summary_says_what_a_dictation_does() {
    let base = UntypeOverlayOperators { translation_policy: "to-en", ..Default::default() };
    let action = |operators: UntypeOverlayOperators<'_>| UntypeOverlaySummary::new(&operators).action;
    let detail = |operators: UntypeOverlayOperators<'_>| UntypeOverlaySummary::new(&operators).detail;

    let typed = UntypeOverlayOperators { focused_input: true, ..base.clone() };
    assert_eq!(UntypeOverlaySummary::new(&typed), UntypeOverlaySummary::new(&typed));
    assert_eq!(action(typed.clone()), "Types exactly what you say");
    assert_eq!(detail(typed), "Typed at cursor");
    let refined = UntypeOverlayOperators { refine: true, clipboard: true, focused_input: true, ..base.clone() };
    assert_eq!(action(refined.clone()), "Refines your words");
    assert_eq!(detail(refined), "Typed at cursor, copied");
    assert_eq!(
        action(UntypeOverlayOperators { refine: true, translate: true, translation_policy: "to-el", ..base.clone() }),
        "Refines and translates to Greek"
    );
    assert_eq!(
        action(UntypeOverlayOperators {
            translate: true,
            alternative: true,
            translation_policy: "opposite",
            ..base.clone()
        }),
        "Translates to the other language · alt model"
    );
    assert_eq!(
        action(UntypeOverlayOperators { ask: true, followup: true, ..base.clone() }),
        "Answers your question, continuing the chat"
    );
    assert_eq!(
        action(UntypeOverlayOperators { alternative: true, ..base.clone() }),
        "Types exactly what you say"
    );
    assert_eq!(detail(base.clone()), "Shown in the untype window only");
    assert_eq!(
        detail(UntypeOverlayOperators { selection: true, screenshot: true, clipboard: true, ..base }),
        "With selection + screenshot → copied"
    );
}
