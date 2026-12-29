//! The design gallery (stage U1a): one window that shows every token and component of
//! `untype::design` in every state, laid out from `design_gallery.spec`. The Swift counterpart
//! builds the same window from the real `UntypeDesignSystem.swift`; the two are captured and
//! compared cell by cell (see docs/design/ui-inventory.md, "Design system").
//!
//! Run: `cargo run -p untype --example design_gallery`
//! Env: `GALLERY_APPEARANCE=light|dark` (default: the system's), `GALLERY_SECONDS=n` (quit after n
//! seconds), `GALLERY_SPEC=<path>` (default: the spec next to this file), `GALLERY_MEASURE=1`
//! (print text widths, line heights and system colours, for comparison with AppKit),
//! `GALLERY_EFFECT=1` (also open a small transparent window with an `NSVisualEffectView` under the
//! GPUI content, to try `install_visual_effect_view`).
use std::time::Duration;

use gpui_kit::*;
use objc2::MainThreadMarker;
use objc2_app_kit::NSApplication;
use untype::design::*;

struct Cell {
    index: usize,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    kind: String,
    args: Vec<String>,
}

fn load_spec() -> (Vec<Cell>, f32) {
    let text = match std::env::var("GALLERY_SPEC") {
        Ok(path) => std::fs::read_to_string(path).expect("GALLERY_SPEC must be readable"),
        Err(_) => include_str!("design_gallery.spec").to_string(),
    };
    let mut cells = Vec::new();
    let (mut x, mut y, mut row_height) = (0.0f32, 0.0f32, 0.0f32);
    for line in text.lines() {
        if let Some(height) = line.strip_prefix("row ") {
            y += row_height;
            x = 0.0;
            row_height = height.parse().expect("row height");
        } else if let Some(rest) = line.strip_prefix("cell ") {
            let (width, rest) = rest.split_once(' ').expect("cell width");
            let width: f32 = width.parse().expect("cell width");
            let mut parts = rest.split('|').map(str::to_string);
            let kind = parts.next().expect("cell kind");
            cells.push(Cell { index: cells.len(), x, y, w: width, h: row_height, kind, args: parts.collect() });
            x += width;
        }
    }
    (cells, y + row_height)
}

fn named_color(name: &str, palette: &Palette) -> Rgba {
    match name {
        "amber" => UntypeDesignTokens::ACCENT_AMBER,
        "amberStrong" => UntypeDesignTokens::ACCENT_AMBER_STRONG,
        "recordingRed" => UntypeDesignTokens::RECORDING_RED,
        "recordingRedDeep" => UntypeDesignTokens::RECORDING_RED_DEEP,
        "successGreen" => UntypeDesignTokens::SUCCESS_GREEN,
        "warnGold" => UntypeDesignTokens::WARN_GOLD,
        "toneOff" => UntypeStatusTone::Off.color(palette),
        "primary" => palette.primary,
        "secondary" => palette.secondary,
        "tertiary" => palette.tertiary,
        "quaternary" => palette.quaternary,
        "accent" => palette.accent,
        "red" => palette.red,
        "orange" => palette.orange,
        "windowBackground" => palette.window_background,
        "textBackground" => palette.text_background,
        "white" => WHITE,
        "black" => BLACK,
        "primary04" => with_opacity(palette.primary, 0.04),
        "primary06" => with_opacity(palette.primary, 0.06),
        "primary10" => with_opacity(palette.primary, 0.10),
        "white20" => with_opacity(WHITE, 0.20),
        "separator" => palette.separator,
        other => panic!("colour {other}"),
    }
}

fn tone(name: &str) -> UntypeStatusTone {
    match name {
        "ok" => UntypeStatusTone::Ok,
        "warn" => UntypeStatusTone::Warn,
        "recording" => UntypeStatusTone::Recording,
        "accent" => UntypeStatusTone::Accent,
        _ => UntypeStatusTone::Off,
    }
}

fn text_style(name: &str) -> SystemFont {
    match name {
        "body" => SwiftTextStyle::Body.font(),
        "callout" => SwiftTextStyle::Callout.font(),
        "caption" => SwiftTextStyle::Caption.font(),
        "caption2" => SwiftTextStyle::Caption2.font(),
        "headline" => SwiftTextStyle::Headline.font(),
        "caption2.semibold" => SwiftTextStyle::Caption2.font().weight(Weight::Semibold),
        "caption.medium" => SwiftTextStyle::Caption.font().weight(Weight::Medium),
        "callout.semibold" => SwiftTextStyle::Callout.font().weight(Weight::Semibold),
        other => panic!("style {other}"),
    }
}

fn forced(state: &str) -> Option<PlainButtonState> {
    match state {
        "pressed" => Some(PlainButtonState::Pressed),
        "disabled" => Some(PlainButtonState::Disabled),
        _ => None,
    }
}

/// `&'static str` for symbol names read from the spec (the gallery lives as long as the process).
fn leak(name: &str) -> &'static str {
    thread_local! {
        static NAMES: std::cell::RefCell<std::collections::HashMap<String, &'static str>> = Default::default();
    }
    NAMES.with(|names| *names.borrow_mut().entry(name.to_string()).or_insert_with(|| Box::leak(name.to_string().into_boxed_str())))
}

fn cell_content(cell: &Cell, palette: &Palette, window: &Window) -> AnyElement {
    let a = &cell.args;
    let number = |index: usize| -> f32 { a[index].parse().expect("number") };
    match cell.kind.as_str() {
        "color" => div().w(px(32.0)).h(px(20.0)).bg(to_hsla(named_color(&a[0], palette))).into_any_element(),
        "shape" if a[1] == "continuous" => div()
            .relative()
            .w(px(64.0))
            .h(px(40.0))
            .child(
                continuous_rounded_rectangle(number(0))
                    .fill(to_hsla(with_opacity(palette.primary, 0.10)))
                    .stroke_border(with_opacity(palette.primary, 0.45), 1.0),
            )
            .into_any_element(),
        "shape" => div()
            .w(px(64.0))
            .h(px(40.0))
            .rounded(px(number(0)))
            .bg(to_hsla(with_opacity(palette.primary, 0.10)))
            .border(px(1.0))
            .border_color(to_hsla(with_opacity(palette.primary, 0.45)))
            .into_any_element(),
        "brand" => UntypeBrandMark::new().size(number(0)).into_any_element(),
        "dot" => UntypeStatusDot::new(tone(&a[0])).size(number(1)).into_any_element(),
        "pill" => UntypeStatusPill::new(leak(&a[0]), a[1].clone(), a[2].clone(), tone(&a[3])).into_any_element(),
        "chip" => UntypeOperatorChip::new(("chip", cell.index), a[0].clone(), a[1].clone(), a[2] == "1")
            .is_recording(a[3] == "1")
            .is_compact(a[4] == "1")
            .shows_label(a[5] == "1")
            .force_state(forced(&a[6]))
            .into_any_element(),
        "record" => UntypeRecordButton::new(("record", cell.index), a[0] == "1")
            .force_state(forced(&a[1]))
            .into_any_element(),
        "wave" => UntypeWaveformView::new(a[0] == "1")
            .bar_count(a[1].parse().expect("bar count"))
            .height(number(2))
            .seed(a[3].parse().expect("seed"))
            .into_any_element(),
        "kbd" => UntypeKbd::new(a[0].clone()).into_any_element(),
        "header" => UntypeSectionHeader::new(a[0].clone()).into_any_element(),
        "style" => swift_text(a[1].clone(), text_style(&a[0]), to_hsla(palette.primary)).into_any_element(),
        "text" => swift_text(
            a[3].clone(),
            SystemFont::new(number(2), Weight::from_raw(&a[1]).expect("weight"), Design::from_raw(&a[0]).expect("design")),
            to_hsla(palette.primary),
        )
        .into_any_element(),
        "symbol" => sf_symbol(
            leak(&a[0]),
            SystemFont::system(number(1)).weight(Weight::from_raw(&a[2]).expect("weight")),
            named_color(&a[3], palette),
        )
        .into_any_element(),
        "symbolstyle" => sf_symbol(leak(&a[0]), text_style(&a[1]), named_color(&a[2], palette)).into_any_element(),
        "label" => swift_label(a[0].clone(), leak(&a[1]), text_style(&a[2]), palette.primary).into_any_element(),
        "mattext" => {
            let material = if a[0] == "thin" { Material::Thin } else { Material::Regular };
            let vibrant = palette.on_material();
            let color = match a[1].as_str() {
                "primary" => vibrant.primary,
                "secondary" => vibrant.secondary,
                "tertiary" => vibrant.tertiary,
                _ => vibrant.quaternary,
            };
            div()
                .relative()
                .px(px(10.0))
                .py(px(5.0))
                .child(continuous_rounded_rectangle(UntypeDesignTokens::CORNER_CHIP).fill(to_hsla(material.fill(palette.appearance))))
                .child(swift_text("Material text", SystemFont::system(12.0), to_hsla(color)))
                .into_any_element()
        }
        "material" => {
            let material = if a[0] == "thin" { Material::Thin } else { Material::Regular };
            let backdrop = match a[2].as_str() {
                "amber" => div().absolute().inset_0().bg(to_hsla(UntypeDesignTokens::ACCENT_AMBER)),
                "stripes" => div().absolute().inset_0().flex().flex_row().children((0..8).map(|i| {
                    div().flex_1().h_full().bg(to_hsla(if i % 2 == 0 {
                        UntypeDesignTokens::RECORDING_RED
                    } else {
                        UntypeDesignTokens::SUCCESS_GREEN
                    }))
                })),
                _ => div().absolute().inset_0(),
            };
            // SwiftUI centres the box and rounds its origin to a device pixel, half pixels away from
            // zero; GPUI's layout rounds them the other way, so the origin is computed here.
            let font = SystemFont::system(12.0);
            let box_width = swift_text_width("Material", &font, 0.0, window) + 20.0;
            let box_height = font.line_height() + 10.0;
            let scale = window.scale_factor();
            let snap = |value: f32| (value * scale + 0.5).floor() / scale;
            div()
                .relative()
                .w(px(96.0))
                .h(px(40.0))
                .child(backdrop)
                .child(
                    div()
                        .absolute()
                        .left(px(snap((96.0 - box_width) / 2.0)))
                        .top(px(snap((40.0 - box_height) / 2.0)))
                        .px(px(10.0))
                        .py(px(5.0))
                        .rounded(if a[1] == "capsule" { CAPSULE_RADIUS } else { px(10.0) })
                        .bg(to_hsla(match a[2].as_str() {
                            // The one coloured backdrop with a measured value.
                            "amber" => material.measured_over_amber(palette.appearance).expect("measured"),
                            _ => material.fill(palette.appearance),
                        }))
                        .child(swift_text("Material", SystemFont::system(12.0), to_hsla(palette.on_material().primary))),
                )
                .into_any_element()
        }
        other => div().child(format!("?{other}")).into_any_element(),
    }
}

struct Gallery {
    cells: Vec<Cell>,
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::of(window);
        div().size_full().bg(to_hsla(palette.window_background)).child(swiftui_pixel_rounding().children(self.cells.iter().map(|cell| {
                div()
                    .absolute()
                    .left(px(cell.x + 16.0))
                    .top(px(cell.y + 16.0))
                    .w(px(cell.w - 16.0))
                    .h(px(cell.h - 16.0))
                    .flex()
                    .flex_row()
                    .items_start()
                    .child(cell_content(cell, &palette, window))
            })))
    }
}

struct EffectProbe {
    effect: Option<NativeView>,
}

impl Render for EffectProbe {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::of(window);
        div()
            .size_full()
            .bg(to_hsla(palette.window_background))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.0))
            .child(
                // The effect view, with GPUI text over it.
                div()
                    .relative()
                    .w(px(200.0))
                    .h(px(80.0))
                    .children(self.effect.clone().map(|view| div().absolute().inset_0().child(view)))
                    .child(div().absolute().left(px(12.0)).top(px(32.0)).child(swift_text(
                        "GPUI text over the effect",
                        SystemFont::system(13.0).weight(Weight::Semibold),
                        to_hsla(WHITE),
                    ))),
            )
    }
}

fn measure(window: &Window) {
    for appearance in Appearance::ALL {
        for color in SystemColor::ALL {
            let c = color.resolve(appearance);
            let m = color.measured(appearance);
            let same = (c.r - m[0]).abs() < 0.003 && (c.g - m[1]).abs() < 0.003 && (c.b - m[2]).abs() < 0.003 && (c.a - m[3]).abs() < 0.003;
            println!(
                "COLOR {} {} {:.4} {:.4} {:.4} {:.4} {}",
                appearance.as_str(),
                color.name(),
                c.r,
                c.g,
                c.b,
                c.a,
                if same { "= measured table" } else { "DIFFERS from the measured table" }
            );
        }
    }
    let strings = ["Start Listening", "MICROPHONE", "The quick brown fox jumps over the lazy dog", "Ελληνικά κείμενο", "0123456789"];
    for design in Design::ALL {
        for weight in Weight::ALL {
            for size in [9.5f32, 10.0, 11.0, 12.0, 13.0, 15.0, 26.0] {
                let font = SystemFont::new(size, weight, design);
                let ns_font = font.ns_font();
                for text in strings {
                    let gpui = swift_text_width(text, &font, 0.0, window);
                    let (appkit, height) = attributed_size(text, &ns_font);
                    let appkit_ceiled = (appkit * 2.0 - 0.01).ceil() / 2.0;
                    println!(
                        "TEXT {} {} {size} | {text} | gpui {gpui} appkit {appkit:.4} ({appkit_ceiled}) height {height} {}",
                        design.as_str(),
                        weight.as_str(),
                        if gpui == appkit_ceiled { "=" } else { "DIFFERS" }
                    );
                }
            }
        }
    }
}

fn main() {
    let appearance = std::env::var("GALLERY_APPEARANCE").ok();
    let seconds: Option<u64> = std::env::var("GALLERY_SECONDS").ok().and_then(|value| value.parse().ok());
    let measure_mode = std::env::var("GALLERY_MEASURE").is_ok();
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        // An accessory app: no Dock icon, and opening the window does not take the keyboard.
        cx.set_activation_policy(ActivationPolicy::Accessory);
        if let (Some(name), Some(mtm)) = (appearance.as_deref(), MainThreadMarker::new()) {
            let wanted = if name == "dark" { Appearance::Dark } else { Appearance::Light };
            NSApplication::sharedApplication(mtm).setAppearance(Some(&wanted.ns_appearance()));
        }
        let (cells, height) = load_spec();
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions { title: Some("untype design gallery (GPUI)".into()), ..Default::default() }),
            focus: false,
            is_resizable: false,
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(60.0), px(40.0)),
                size(px(1280.0), px(height)),
            ))),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            if let Some(view) = ns_view(window)
                && let Some(ns_window) = view.window()
            {
                println!("WINDOW {} content 1280x{} scale {}", ns_window.windowNumber(), height, window.scale_factor());
            }
            if measure_mode {
                measure(window);
            }
            cx.new(|_| Gallery { cells })
        })
        .detach_and_log_err(cx);
        if std::env::var("GALLERY_EFFECT").is_ok() {
            let options = WindowOptions {
                titlebar: Some(TitlebarOptions { title: Some("effect view (GPUI)".into()), ..Default::default() }),
                focus: false,
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(80.0), px(80.0)),
                    size(px(360.0), px(160.0)),
                ))),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                let effect = visual_effect_view(
                    objc2_app_kit::NSVisualEffectMaterial::HUDWindow,
                    objc2_app_kit::NSVisualEffectBlendingMode::BehindWindow,
                    objc2_app_kit::NSVisualEffectState::Active,
                    window,
                    cx,
                );
                println!("EFFECT installed {}", effect.is_ok());
                // System controls as native views, at their own fitting sizes.
                cx.new(|_| EffectProbe { effect: effect.ok().map(|(view, _)| view) })
            })
            .detach_and_log_err(cx);
        }
        if let Some(seconds) = seconds {
            cx.spawn(async move |cx| {
                cx.background_executor().timer(Duration::from_secs(seconds)).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        }
    });
}
