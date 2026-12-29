//! Port of the sidebar (UntypeSettingsWindow.swift 286-322): `List(selection:)` with
//! `.listStyle(.sidebar)` on a material, and the version under it.
//!
//! PORT-NOTE: the list is drawn by GPUI. AppKit's outline view behind SwiftUI's `List` also has
//! type-to-select and scrolls when it is too tall; it is 309 points tall and the window at least
//! 520, so it never scrolls.

use std::rc::Rc;

use gpui_kit::{App, Div, ImageSource, InteractiveElement, MouseButton, ParentElement, Rgba, Styled, Window, div, img, px};
use untype_mac::pane_scroll_memory::{SettingsPaneColor, UntypeSettingsPane};

use super::view::SIDEBAR_WIDTH;
use crate::design::{
    Appearance, Palette, SwiftTextStyle, SystemColor, SystemFont, UnitPoint, WHITE, Weight, continuous_rounded_rectangle, help,
    large_symbol_bitmap, mix, srgb, swift_linear_gradient, swift_text, swift_text_width, symbol_bitmap, to_hsla,
};

const fn rgb8(r: u8, g: u8, b: u8) -> Rgba {
    srgb(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
}

/// `.background(.regularMaterial)` over the window's own material, as composited (light 236, 235,
/// 235; dark 47 to 50 with the noise of the material).
pub(super) fn sidebar_background(appearance: Appearance) -> Rgba {
    match appearance {
        Appearance::Light => rgb8(236, 235, 235),
        Appearance::Dark => rgb8(49, 48, 46),
    }
}

/// `Color.<name>.gradient`: the colours at the top and at the bottom of the icon's tile, sampled.
fn gradient(color: SettingsPaneColor, appearance: Appearance) -> (Rgba, Rgba) {
    let dark = appearance.is_dark();
    match (color, dark) {
        (SettingsPaneColor::Gray, _) => (rgb8(175, 175, 180), rgb8(142, 142, 147)),
        (SettingsPaneColor::Red, false) => (rgb8(255, 92, 95), rgb8(245, 47, 50)),
        (SettingsPaneColor::Red, true) => (rgb8(255, 110, 110), rgb8(255, 71, 71)),
        (SettingsPaneColor::Purple, false) => (rgb8(215, 89, 231), rgb8(183, 43, 200)),
        (SettingsPaneColor::Purple, true) => (rgb8(253, 109, 255), rgb8(229, 71, 251)),
        (SettingsPaneColor::Pink, false) => (rgb8(255, 81, 118), rgb8(245, 35, 74)),
        (SettingsPaneColor::Pink, true) => (rgb8(255, 105, 141), rgb8(255, 65, 104)),
        (SettingsPaneColor::Blue, false) => (rgb8(48, 156, 255), rgb8(0, 120, 239)),
        (SettingsPaneColor::Blue, true) => (rgb8(66, 186, 255), rgb8(9, 152, 254)),
        (SettingsPaneColor::Orange, false) => (rgb8(255, 168, 86), rgb8(245, 134, 36)),
        (SettingsPaneColor::Orange, true) => (rgb8(255, 185, 94), rgb8(255, 158, 50)),
        (SettingsPaneColor::Indigo, false) => (rgb8(133, 122, 255), rgb8(92, 80, 230)),
        (SettingsPaneColor::Indigo, true) => (rgb8(149, 136, 255), rgb8(113, 99, 255)),
        (SettingsPaneColor::Teal, false) => (rgb8(57, 207, 218), rgb8(0, 179, 191)),
        (SettingsPaneColor::Teal, true) => (rgb8(89, 232, 240), rgb8(45, 215, 224)),
        (SettingsPaneColor::Green, false) => (rgb8(87, 216, 121), rgb8(38, 191, 76)),
        (SettingsPaneColor::Green, true) => (rgb8(101, 236, 135), rgb8(59, 219, 98)),
    }
}

/// How the selected row and the texts are drawn: by whether the list has the keyboard and whether
/// the window is the key one.
struct ListColors {
    selection: Rgba,
    selected_text: Rgba,
    text: Rgba,
}

fn list_colors(appearance: Appearance, focused: bool, active: bool) -> ListColors {
    let on_material = Palette::new(appearance).on_material();
    let accent = SystemColor::ControlAccent.resolve(appearance);
    let dark = appearance.is_dark();
    if active && focused {
        // The accent colour through the material: 45, 146, 251 and 55, 140, 229 for the blue one.
        let selection =
            if dark { mix(accent, rgb8(181, 181, 181), 0.303) } else { mix(accent, WHITE, 0.176) };
        return ListColors { selection, selected_text: WHITE, text: on_material.primary };
    }
    if active {
        return ListColors {
            selection: if dark { rgb8(99, 98, 97) } else { rgb8(205, 204, 203) },
            selected_text: on_material.primary,
            text: on_material.primary,
        };
    }
    ListColors {
        selection: if dark { rgb8(73, 71, 70) } else { rgb8(212, 211, 210) },
        selected_text: if dark { srgb(1.0, 1.0, 1.0, 0.68) } else { srgb(0.0, 0.0, 0.0, 0.6) },
        text: on_material.secondary,
    }
}

/// The top of a row's text in the row. The title stands on the baseline of the icon, which is that
/// of its symbol: its place differs from row to row (view dump).
fn text_top(pane: UntypeSettingsPane) -> f32 {
    match pane {
        UntypeSettingsPane::PushToTalk | UntypeSettingsPane::Meetings => 7.0,
        UntypeSettingsPane::PushToAct => 7.5,
        UntypeSettingsPane::Prompts => 6.0,
        _ => 6.5,
    }
}

/// Selects a pane.
pub(super) type SelectPane = Rc<dyn Fn(UntypeSettingsPane, &mut Window, &mut App)>;

pub(super) fn sidebar(
    selected: UntypeSettingsPane,
    version: &str,
    height: f32,
    focused: bool,
    select: SelectPane,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let appearance = Appearance::of(window);
    let colors = list_colors(appearance, focused, window.is_window_active());
    let mut list = div().relative().size_full().bg(sidebar_background(appearance));
    // The list starts 10 below the title bar (28); rows are 30 tall, groups 13 apart.
    let mut y = 38.0;
    for (index, group) in UntypeSettingsPane::GROUPS.iter().enumerate() {
        if index > 0 {
            y += 13.0;
        }
        for pane in group.iter().copied() {
            list = list.child(row(pane, pane == selected, y, appearance, &colors, select.clone(), window, cx));
            y += 30.0;
        }
    }
    let palette = Palette::new(appearance).on_material();
    let caption = SwiftTextStyle::Caption.font();
    let text = format!("untype {version}");
    let tip = help("settings.version", "The version and build of the untype that is running", window, cx);
    list.child(
        div()
            .absolute()
            .left(px(0.0))
            .top(px(height - 33.0))
            .w(px(SIDEBAR_WIDTH))
            .h(px(33.0))
            .child(div().absolute().left(px(16.0)).top(px(10.0)).child(swift_text(text, caption, to_hsla(palette.secondary))))
            .child(tip),
    )
}

#[allow(clippy::too_many_arguments)]
fn row(
    pane: UntypeSettingsPane,
    selected: bool,
    y: f32,
    appearance: Appearance,
    colors: &ListColors,
    select: SelectPane,
    window: &Window,
    cx: &App,
) -> Div {
    let font = if selected { SystemFont::system(13.0).weight(Weight::Semibold) } else { SystemFont::system(13.0) };
    let (top, bottom) = gradient(pane.color(), appearance);
    let icon_font = SystemFont::system(11.0).weight(Weight::Semibold);
    let bitmap = large_symbol_bitmap(pane.symbol(), icon_font, WHITE, window.scale_factor(), cx);
    div()
        .absolute()
        .left(px(0.0))
        .top(px(y))
        .w(px(SIDEBAR_WIDTH))
        .h(px(30.0))
        .on_mouse_down(MouseButton::Left, move |_, window, cx| select(pane, window, cx))
        .children(selected.then(|| {
            div().absolute().left(px(10.0)).top(px(0.0)).w(px(195.0)).h(px(30.0)).child(
                continuous_rounded_rectangle(5.0).fill(to_hsla(colors.selection)),
            )
        }))
        .child(
            div().absolute().left(px(15.0)).top(px(4.0)).w(px(22.0)).h(px(22.0)).child(
                continuous_rounded_rectangle(5.5).fill(swift_linear_gradient(top, bottom, UnitPoint::Top, UnitPoint::Bottom, 22.0, 22.0)),
            ),
        )
        .children(bitmap.map(|bitmap| {
            // Centred in the tile.
            let centred = |size: f32| ((22.0 - size) / 2.0 * 2.0).ceil() / 2.0;
            img(ImageSource::Render(bitmap.image))
                .absolute()
                .left(px(15.0 + centred(bitmap.frame.0)))
                .top(px(4.0 + centred(bitmap.canvas.1)))
                .w(px(bitmap.canvas.0))
                .h(px(bitmap.canvas.1))
        }))
        .child(div().absolute().left(px(40.0)).top(px(text_top(pane))).child(swift_text(
            pane.title(),
            font,
            to_hsla(if selected { colors.selected_text } else { colors.text }),
        )))
}

/// The width of a `Label`.
pub(super) fn label_width(title: &str, symbol: &'static str, font: SystemFont, window: &Window, cx: &App) -> f32 {
    let icon = symbol_bitmap(symbol, font, WHITE, window.scale_factor(), cx).map_or(0.0, |bitmap| bitmap.frame.0);
    icon + crate::design::LABEL_SPACING + swift_text_width(title, &font, 0.0, window)
}
