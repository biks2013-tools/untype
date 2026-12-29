//! Port of Tests/UntypeMacTests/CaretIndicatorTests.swift
#![cfg(feature = "text")]

use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use untype_mac::caret_indicator::{CaretIndicatorLayout, CaretLocator};

const PRIMARY_HEIGHT: f64 = 900.0;

fn rect(x: f64, y: f64, width: f64, height: f64) -> CGRect {
    CGRect { origin: CGPoint { x, y }, size: CGSize { width, height } }
}

/// One 1440×900 display; the menu bar takes the top 25 points.
fn screen() -> CGRect {
    rect(0.0, 0.0, 1440.0, 875.0)
}

fn frame(caret: CGRect, screens: &[CGRect]) -> Option<CGRect> {
    CaretIndicatorLayout::frame(caret, PRIMARY_HEIGHT, screens)
}

#[test]
fn caret_indicator_sits_under_the_caret() {
    // Caret 13 points high, its top 122 points from the top of the display.
    let frame = frame(rect(319.0, 122.0, 1.0, 13.0), &[screen()]).unwrap();
    assert_eq!(frame.size, CaretIndicatorLayout::SIZE);
    assert_eq!(frame.min().x, 319.0);
    // AppKit coordinates: the caret's bottom edge is at 900 - 135 = 765.
    assert_eq!(frame.max().y, 765.0 - CaretIndicatorLayout::GAP);
}

#[test]
fn caret_indicator_goes_above_a_caret_at_the_bottom_of_the_screen() {
    let frame = frame(rect(100.0, 885.0, 1.0, 13.0), &[screen()]).unwrap();
    // The caret's top edge is at 900 - 885 = 15.
    assert_eq!(frame.min().y, 15.0 + CaretIndicatorLayout::GAP);
}

#[test]
fn caret_indicator_stays_inside_the_screen_at_the_right_edge() {
    let frame = frame(rect(1435.0, 300.0, 1.0, 16.0), &[screen()]).unwrap();
    assert_eq!(frame.max().x, screen().max().x);
}

#[test]
fn caret_indicator_is_not_placed_for_a_caret_off_every_screen() {
    assert_eq!(frame(rect(5000.0, 300.0, 1.0, 16.0), &[screen()]), None);
}

#[test]
fn caret_indicator_uses_the_screen_the_caret_is_on() {
    // A second display to the right of the primary one.
    let second = rect(1440.0, 0.0, 1920.0, 1080.0);
    let frame = frame(rect(2000.0, 400.0, 1.0, 18.0), &[screen(), second]).unwrap();
    assert!(frame.min().x >= second.min().x && frame.max().x <= second.max().x);
    assert!(frame.min().y >= second.min().y && frame.max().y <= second.max().y);
}

#[test]
fn empty_or_absurd_caret_rectangles_are_rejected() {
    // What Electron apps answer instead of an error (seen with Teams).
    assert!(!CaretLocator::is_usable(rect(0.0, 1440.0, 0.0, 0.0)));
    assert!(!CaretLocator::is_usable(rect(0.0, 0.0, 0.0, 13.0)));
    assert!(!CaretLocator::is_usable(rect(10.0, 10.0, 1.0, 2000.0)));
    assert!(CaretLocator::is_usable(rect(319.0, 122.0, 0.0, 13.0)));
}
