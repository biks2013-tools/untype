//! Port of Sources/UntypeMac/PushToActPanel.swift — `PushToActView` (211–348), `PushToActKeyPanel`
//! (138–152) and the panel set-up of `PushToActPanelController.show` (47–94).
//!
//! The state, the keys, the choice and the life of the pop-up are
//! `untype_mac::push_to_act_panel`; this file is its window and what is drawn in it.
//!
//! **Size.** The window is as high as its content when it opens (`hosting.fittingSize`). What
//! happens when a key then changes the footer from one line to two was looked up on the Swift panel
//! (a scene of the reference harness that changes the choice after the panel is shown): a content
//! that got lower takes the window with it, the top edge staying where it is; a content that got
//! higher does not, the selected text gives up lines instead (then the footer) and the content is
//! centred in the window. [`PanelLayout::fitting`] is that rule.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use dispatch2::MainThreadBound;
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, Context, FocusHandle, InteractiveElement as _, IntoElement, ParentElement, Render,
    Rgba, Styled, Window, div, point, px, size,
};
use objc2::rc::Retained;
use objc2::MainThreadOnly;
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBeep, NSBox, NSBoxType, NSColor, NSTitlePosition, NSEvent, NSEventModifierFlags, NSEventType, NSImage, NSVisualEffectBlendingMode,
    NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView, NSWindow, NSWindowAnimationBehavior,
    NSWindowDidResignKeyNotification, NSWindowOrderingMode,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSEdgeInsets, NSPoint, NSRect, NSSize};
use untype_mac::observable::ObserverToken;
use untype_mac::push_to_act_panel::{
    FlowRow, KeyPress, PushToActPanel, PushToActPanelContent, PushToActPanelController, PushToActPanelRequest,
    PushToActPanelState, PushToActPanelSystem, PushToActView as Rules,
};
use untype_mac::untype_overlay_controller::ScreenInfo;
use untype_mac::untype_ui_model::collaborators::{PushToActPresentation, UntypeUIPushToActPanel};

use super::hosted_window::{HostedWindow, intercept_events, open_view, main_screen, mouse_location, screens};
use super::main_thread::{NotificationObserver, later, main_thread};
use super::overlay_drawing::{Frame, frame, text};
use crate::design::{
    Appearance, BLACK, ButtonLabel, ButtonTint, CAPSULE_RADIUS, CLEAR, CONTROL_HEIGHT, Design, LabelledButton, Palette, PlainButton, SystemFont,
    UntypeDesignTokens, WHITE, Weight, attributed_size, continuous_rounded_rectangle, half_up, labelled_button, ns_view,
    swiftui_pixel_rounding, textkit_lines, to_hsla, with_opacity,
};
use crate::model_view::{ModelSubscription, observe_model};
use crate::shell::panel::{make_key_panel, panel_options};

const PADDING: f32 = 16.0;
const SPACING: f32 = 12.0;
const INNER_WIDTH: f32 = Rules::WIDTH as f32 - 2.0 * PADDING;
/// `.lineLimit(3)` of the selected text.
const LINE_LIMIT: usize = 3;
/// The titles of the two buttons of the bottom row, from its trailing edge.
const RUN: &str = "Run  ⏎";
const CANCEL: &str = "Cancel";


const TITLE: SystemFont = SystemFont::new(15.0, Weight::Bold, Design::Rounded);
const SMALL: SystemFont = SystemFont::system(11.0);
const BODY: SystemFont = SystemFont::system(12.0);
const SECTION: SystemFont = SystemFont::new(10.0, Weight::Semibold, Design::Default);
const KEY: SystemFont = SystemFont::new(10.0, Weight::Heavy, Design::Rounded);

/// The width of a text without a window to measure it in: AppKit's, which GPUI's equals.
fn width_of(text: &str, font: SystemFont) -> f32 {
    half_up(attributed_size(text, &font.ns_font()).0)
}

/// What the two buttons and the three gaps of the bottom row (8 each), less the 8 of the spacer,
/// leave for the footer.
fn footer_text_width() -> f32 {
    let button = |title: &str| f32::from(gpui_lib::controls::push_size(None, Some(width_of(title, SystemFont::system(13.0))), false).width);
    INNER_WIDTH - button(CANCEL) - button(RUN) - 4.0 * 8.0
}

/// `Text` with a line limit: its lines, the last one cut when there are more.
fn limited_lines(text: &str, font: SystemFont, width: f32, limit: usize) -> Vec<String> {
    let ns_font = font.ns_font();
    let mut lines = textkit_lines(text, &ns_font, width);
    if lines.len() > limit {
        let rest = lines.split_off(limit - 1).join(" ");
        // `.truncationMode(.tail)`.
        let count = untype_core::swift_compat::count(&rest);
        let cut = |n: usize| format!("{}…", untype_core::swift_compat::prefix(&rest, n).trim_end());
        let (mut low, mut high) = (0, count);
        while low < high {
            let middle = (low + high).div_ceil(2);
            if width_of(&cut(middle), font) <= width { low = middle } else { high = middle - 1 }
        }
        lines.push(cut(low));
    }
    lines
}

/// A pill, or the note beside the only one.
struct FlowItem {
    size: CGSize,
    at: Frame,
}

/// Where everything is, from the top of the content.
struct PanelLayout {
    selected: Vec<String>,
    footer: Vec<String>,
    /// Model, Operators, Translation: the top of the title and the items under it.
    sections: [(f32, Vec<FlowItem>); 3],
    divider: f32,
    bottom_row: (f32, f32),
    height: f32,
}

fn pill_size(title: &str, key: Option<&str>, on: bool) -> CGSize {
    let title = width_of(title, title_font(on));
    let key = key.map_or(0.0, |key| width_of(key, KEY) + 5.0);
    CGSize::new((9.0 + key + title + 9.0).into(), 23.0)
}

const fn title_font(on: bool) -> SystemFont {
    SystemFont::new(12.0, if on { Weight::Semibold } else { Weight::Regular }, Design::Default)
}

impl PanelLayout {
    /// With at most so many lines of the selected text and of the footer.
    fn new(state: &PushToActPanelState, selected_limit: usize, footer_limit: usize) -> Self {
        let selected = limited_lines(&state.selected_text, BODY, INNER_WIDTH - 16.0, selected_limit);
        let footer = limited_lines(state.footer_line(), SMALL, footer_text_width(), footer_limit);
        let mut model: Vec<CGSize> =
            state.model_pills().iter().map(|pill| pill_size(&pill.title, pill.key.as_deref(), pill.is_on)).collect();
        model.extend(state.no_alternative_note().map(|note| CGSize::new(width_of(note, SMALL).into(), 14.0)));
        let operators = state.operator_pills().iter().map(|pill| pill_size(&pill.title, pill.key.as_deref(), pill.is_on)).collect();
        let translation = state.translation_pills().iter().map(|pill| pill_size(&pill.title, pill.key.as_deref(), pill.is_on)).collect();

        // The title row: 19 high, its two texts on one baseline.
        let mut y = PADDING + 19.0 + SPACING;
        y += selected.len().max(1) as f32 * 15.0 + 16.0 + SPACING;
        let flow = FlowRow { spacing: 6.0 };
        let sections = [model, operators, translation].map(|sizes: Vec<CGSize>| {
            let top = y;
            let row_top = top + 13.0 + 6.0;
            let bounds = CGRect::new(CGPoint::new(PADDING.into(), row_top.into()), CGSize::new(INNER_WIDTH.into(), 0.0));
            let items = sizes
                .iter()
                .zip(flow.places(bounds, &sizes))
                .map(|(size, at)| FlowItem {
                    size: *size,
                    at: frame(at.x as f32, at.y as f32, size.width as f32, size.height as f32),
                })
                .collect();
            y = row_top + flow.size_that_fits(Some(INNER_WIDTH.into()), &sizes).height as f32 + SPACING;
            (top, items)
        });
        let divider = y;
        let row_height = (footer.len() as f32 * 14.0).max(CONTROL_HEIGHT);
        let bottom_row = (divider + 1.0 + SPACING, row_height);
        Self { selected, footer, sections, divider, bottom_row, height: bottom_row.0 + row_height + PADDING }
    }

    fn ideal(state: &PushToActPanelState) -> Self {
        Self::new(state, LINE_LIMIT, usize::MAX)
    }

    /// The content in a window `height` high; see the module text.
    fn fitting(state: &PushToActPanelState, height: f32) -> Self {
        let mut layout = Self::ideal(state);
        for limit in (1..LINE_LIMIT).rev() {
            if layout.height <= height {
                return layout;
            }
            layout = Self::new(state, limit, usize::MAX);
        }
        if layout.height > height { Self::new(state, 1, 1) } else { layout }
    }
}

/// The view (211–348).
pub struct PushToActView {
    state: Arc<PushToActPanelState>,
    cancel: LabelledButton,
    run: LabelledButton,
    focus: FocusHandle,
    _model: ModelSubscription,
}

impl PushToActView {
    pub fn new(state: Arc<PushToActPanelState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let button = |press: fn(&PushToActPanelState)| {
            let state = state.clone();
            labelled_button(false, window, move |_, _| {
                // Closes this window: after the click is over.
                let state = state.clone();
                later(move || press(&state));
            })
        };
        let cancel = button(PushToActPanelState::cancel);
        let run = button(PushToActPanelState::run);
        run.set_tint(ButtonTint::Prominent(UntypeDesignTokens::ACCENT_AMBER_STRONG));
        let observed = state.clone();
        Self {
            state,
            cancel,
            run,
            focus: cx.focus_handle(),
            _model: observe_model(cx, move |changed| observed.observe(changed)),
        }
    }

    /// Lines 313–347.
    fn pill(
        &self,
        id: (&'static str, usize),
        at: Frame,
        title: String,
        key: Option<String>,
        on: bool,
        palette: Palette,
        action: impl Fn(&PushToActPanelState) + 'static,
    ) -> AnyElement {
        let state = self.state.clone();
        let vibrant = palette.on_material();
        at.element()
            .child(
                PlainButton::new(id, move |button, _, _| {
                    let dim = button.dim();
                    let color = with_opacity(if on { with_opacity(BLACK, 0.85) } else { vibrant.primary }, dim);
                    let fill = if on { UntypeDesignTokens::ACCENT_AMBER } else { with_opacity(palette.primary, 0.06) };
                    let stroke = if on { CLEAR } else { with_opacity(palette.primary, 0.18) };
                    let key_width = key.as_ref().map_or(0.0, |key| width_of(key, KEY));
                    let left = 9.0 + if key.is_some() { key_width + 5.0 } else { 0.0 };
                    div()
                        .relative()
                        .w(px(at.w))
                        .h(px(at.h))
                        .child(
                            continuous_rounded_rectangle(f32::from(CAPSULE_RADIUS))
                                .fill(to_hsla(with_opacity(fill, dim)))
                                .stroke_border(with_opacity(stroke, dim), 1.0),
                        )
                        .children(key.map(|key| text((9.0, 5.0), key_width, key, KEY, with_opacity(color, 0.7))))
                        .child(text((left, 4.0), at.w - left - 9.0, title, title_font(on), color))
                        .into_any_element()
                })
                .on_click(move |_, _, _| action(&state)),
            )
            .into_any_element()
    }
}

impl Render for PushToActView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::of(window);
        let vibrant = palette.on_material();
        let state = self.state.clone();
        let window_height = f32::from(window.viewport_size().height);
        let layout = PanelLayout::fitting(&state, window_height);

        let mut parts: Vec<AnyElement> = Vec::new();
        // The title row (218–226).
        parts.push(text((PADDING, PADDING), 200.0, "Push-to-Act", TITLE, vibrant.primary));
        let line = state.character_line();
        let line_width = width_of(&line, SMALL);
        parts.push(text((PADDING + INNER_WIDTH - line_width, PADDING + 4.0), line_width, line, SMALL, vibrant.secondary));
        // The selected text (228–239).
        let box_top = PADDING + 19.0 + SPACING;
        let selected_box = frame(PADDING, box_top, INNER_WIDTH, layout.selected.len().max(1) as f32 * 15.0 + 16.0);
        parts.push(
            selected_box
                .element()
                .child(continuous_rounded_rectangle(UntypeDesignTokens::CORNER_SMALL).fill(to_hsla(with_opacity(palette.primary, 0.06))))
                .into_any_element(),
        );
        for (index, line) in layout.selected.iter().enumerate() {
            let at = (selected_box.x + 8.0, selected_box.y + 8.0 + index as f32 * 15.0);
            parts.push(text(at, INNER_WIDTH - 16.0, line.clone(), BODY, vibrant.secondary));
        }
        // The three sections (241–277).
        for ((top, _), title) in layout.sections.iter().zip(["MODEL", "OPERATORS", "TRANSLATION"]) {
            parts.push(text((PADDING, *top), INNER_WIDTH, title, SECTION, vibrant.secondary));
        }
        let [(_, model), (_, operators), (_, translation)] = &layout.sections;
        for (index, (pill, item)) in state.model_pills().into_iter().zip(model).enumerate() {
            parts.push(self.pill(("model", index), item.at, pill.title, pill.key, pill.is_on, palette, move |state| {
                state.press_model(pill.value);
            }));
        }
        if let Some((note, item)) = state.no_alternative_note().zip(model.last()) {
            parts.push(text((item.at.x, item.at.y), item.size.width as f32, note, SMALL, vibrant.secondary));
        }
        for (index, (pill, item)) in state.operator_pills().into_iter().zip(operators).enumerate() {
            parts.push(self.pill(("operator", index), item.at, pill.title, pill.key, pill.is_on, palette, move |state| {
                state.press_operator(pill.value);
            }));
        }
        for (index, (pill, item)) in state.translation_pills().into_iter().zip(translation).enumerate() {
            parts.push(self.pill(("translation", index), item.at, pill.title, pill.key, pill.is_on, palette, move |state| {
                state.press_translation(pill.value);
            }));
        }
        // The bottom row (279–292).
        // The separator on the material: 212 on 237 in light, 81 on 46 in dark.
        let separator = if palette.appearance.is_dark() { with_opacity(WHITE, 0.167) } else { with_opacity(BLACK, 0.105) };
        parts.push(frame(PADDING, layout.divider, INNER_WIDTH, 1.0).element().bg(to_hsla(separator)).into_any_element());
        let can_run = state.choice().can_run();
        let (row_top, row_height) = layout.bottom_row;
        let footer_color: Rgba = if can_run { vibrant.secondary } else { UntypeDesignTokens::WARN_GOLD };
        let footer_top = row_top + (row_height - layout.footer.len() as f32 * 14.0) / 2.0;
        for (index, line) in layout.footer.iter().enumerate() {
            parts.push(text((PADDING, footer_top + index as f32 * 14.0), footer_text_width(), line.clone(), SMALL, footer_color));
        }
        let button_top = row_top + (row_height - CONTROL_HEIGHT) / 2.0;
        let mut right = PADDING + INNER_WIDTH;
        for (button, title, enabled) in [(&self.run, RUN, can_run), (&self.cancel, CANCEL, true)] {
            let label = ButtonLabel::text(title);
            let (width, height) = button.layout_size(&label, window);
            right -= width;
            parts.push(
                frame(right, button_top, width, height)
                    .element()
                    .child(button.element(label, enabled, window, cx))
                    .into_any_element(),
            );
            right -= 8.0;
        }

        let top = (window_height - layout.height) / 2.0;
        swiftui_pixel_rounding().id("push-to-act").track_focus(&self.focus).child(
            div()
                .absolute()
                .left_0()
                .top(px(top))
                .w(px(Rules::WIDTH as f32))
                .h(px(layout.height))
                .children(parts)
                .child(
                    continuous_rounded_rectangle(UntypeDesignTokens::CORNER_LARGE)
                        .stroke_border(with_opacity(palette.primary, 0.12), 1.0),
                ),
        )
    }
}

/// `.background(.regularMaterial)` clipped to the rounded rectangle.
///
/// PORT-NOTE: in a clear window SwiftUI's material shows what is behind the window, blurred. That
/// is not in a capture of the panel alone (there it is a flat grey); it was measured with a window
/// of four colours behind both panels, captured together (`push-to-act-over`). AppKit's nearest
/// is an `NSVisualEffectView` under the GPUI view that blends WITHIN the window: in light the
/// popover material (a smaller blur), in dark the HUD material.
struct Backdrop {
    effect: Retained<NSVisualEffectView>,
}

impl Backdrop {
    fn install(window: &mut Window) -> Option<Self> {
        let content = ns_view(window).and_then(|view| unsafe { view.superview() })?;
        let effect = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(main_thread()), content.bounds());
        let dark = Appearance::of(window).is_dark();
        effect.setMaterial(if dark { NSVisualEffectMaterial::HUDWindow } else { NSVisualEffectMaterial::Popover });
        effect.setBlendingMode(NSVisualEffectBlendingMode::WithinWindow);
        effect.setState(NSVisualEffectState::Active);
        effect.setMaskImage(Some(&rounded_mask(UntypeDesignTokens::CORNER_LARGE.into())));
        effect.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        // The material of macOS 26 lets so much through that the texts could not be read over a ground
        // of the other kind (light on light in the dark appearance): a veil of the window's own colour,
        // as in the dropdown (`shell::popover`).
        let veil = NSBox::initWithFrame(NSBox::alloc(main_thread()), effect.bounds());
        veil.setBoxType(NSBoxType::Custom);
        veil.setTitlePosition(NSTitlePosition::NoTitle);
        veil.setBorderWidth(0.0);
        veil.setCornerRadius(UntypeDesignTokens::CORNER_LARGE.into());
        // 55 %: the user's choice, as in the dropdown.
        let (white, alpha) = if dark { (30.0 / 255.0, 0.55) } else { (1.0, 0.55) };
        veil.setFillColor(&NSColor::colorWithSRGBRed_green_blue_alpha(white, white, white, alpha));
        veil.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
        effect.addSubview(&veil);
        content.addSubview_positioned_relativeTo(&effect, NSWindowOrderingMode::Below, None);
        Some(Self { effect })
    }

    /// As high as the content, in the middle of the window.
    fn set_height(&self, height: f64) {
        let Some(content) = (unsafe { self.effect.superview() }) else { return };
        let room = content.bounds().size;
        self.effect.setFrame(NSRect::new(NSPoint::new(0.0, (room.height - height) / 2.0), NSSize::new(room.width, height)));
    }
}

/// A rounded square that stretches in the middle.
fn rounded_mask(radius: f64) -> Retained<NSImage> {
    use block2::RcBlock;
    use objc2::runtime::Bool;
    // The corner of a continuous rounded rectangle is 1.53 radii long.
    let edge = (radius * 1.6).ceil() * 2.0 + 1.0;
    let block = RcBlock::new(move |rect: NSRect| {
        NSColor::blackColor().setFill();
        continuous_path(rect, radius).fill();
        Bool::YES
    });
    let image = NSImage::imageWithSize_flipped_drawingHandler(NSSize::new(edge, edge), false, &block);
    let inset = (edge - 1.0) / 2.0;
    image.setCapInsets(NSEdgeInsets { top: inset, left: inset, bottom: inset, right: inset });
    image.setResizingMode(objc2_app_kit::NSImageResizingMode::Stretch);
    image
}

/// `RoundedRectangle(cornerRadius:style: .continuous)` as an AppKit path (the curve of
/// `design::continuous_rounded_rect`, for a rectangle with room for its corners).
fn continuous_path(rect: NSRect, r: f64) -> Retained<objc2_app_kit::NSBezierPath> {
    let path = objc2_app_kit::NSBezierPath::new();
    let (w, h) = (rect.size.width, rect.size.height);
    let (s, c1, c2) = (1.528_665 * r, 1.088_492_96 * r, 0.868_406_94 * r);
    let (m1, m2, k1, k2) = (0.631_493_79 * r, 0.074_911_39 * r, 0.372_823_83 * r, 0.169_059_56 * r);
    // One corner, along its two edges: from (s, 0) to (0, s) from the corner.
    let corner = |at: &dyn Fn(f64, f64) -> NSPoint, first: bool| {
        if first { path.moveToPoint(at(s, 0.0)) } else { path.lineToPoint(at(s, 0.0)) }
        path.curveToPoint_controlPoint1_controlPoint2(at(m1, m2), at(c1, 0.0), at(c2, 0.0));
        path.curveToPoint_controlPoint1_controlPoint2(at(m2, m1), at(k1, k2), at(k2, k1));
        path.curveToPoint_controlPoint1_controlPoint2(at(0.0, s), at(0.0, c2), at(0.0, c1));
    };
    let (x, y) = (rect.origin.x, rect.origin.y);
    corner(&|along, across| NSPoint::new(x + along, y + across), true);
    corner(&|along, across| NSPoint::new(x + across, y + h - along), false);
    corner(&|along, across| NSPoint::new(x + w - along, y + h - across), false);
    corner(&|along, across| NSPoint::new(x + w - across, y + along), false);
    path.closePath();
    path
}

struct PanelParts {
    host: Rc<HostedWindow>,
    height: f32,
    _resign: Rc<Cell<Option<NotificationObserver>>>,
    _sizes: ObserverToken,
}

/// `PushToActKeyPanel` on a GPUI window.
pub struct GpuiPushToActPanel(MainThreadBound<PanelParts>);

impl GpuiPushToActPanel {
    fn parts(&self) -> &PanelParts {
        self.0.get(main_thread())
    }
}

impl PushToActPanel for GpuiPushToActPanel {
    fn is_visible(&self) -> bool {
        self.parts().host.is_visible()
    }

    fn fitting_size(&self) -> CGSize {
        CGSize::new(Rules::WIDTH, self.parts().height.into())
    }

    fn set_frame(&self, frame: CGRect) {
        self.parts().host.set_frame(frame);
    }

    fn make_key_and_order_front(&self) {
        self.parts().host.make_key_and_order_front();
    }

    fn order_out(&self) {
        self.parts().host.order_out();
    }

    fn close(&self) {
        self.parts().host.close();
    }
}

/// The parts of an `NSEvent` key press the pop-up reads.
fn key_press(event: &NSEvent) -> KeyPress {
    let flags = event.modifierFlags();
    KeyPress {
        key_code: event.keyCode(),
        command: flags.contains(NSEventModifierFlags::Command),
        control: flags.contains(NSEventModifierFlags::Control),
        option: flags.contains(NSEventModifierFlags::Option),
        characters_ignoring_modifiers: event.charactersIgnoringModifiers().map(|characters| characters.to_string()),
    }
}

/// The AppKit calls of `PushToActPanelController`.
pub struct GpuiPushToActSystem;

impl PushToActPanelSystem for GpuiPushToActSystem {
    fn make_panel(&self, request: PushToActPanelRequest) -> Arc<dyn PushToActPanel> {
        let PushToActPanelRequest { state, content_size, on_key_down, on_resign_key } = request;
        let height = PanelLayout::ideal(&state).height;
        let panel_size = CGSize::new(content_size.width, height.into());
        let options = panel_options(Bounds::new(point(px(0.0), px(0.0)), size(px(content_size.width as f32), px(height))));
        let resign: Rc<Cell<Option<NotificationObserver>>> = Rc::default();
        let backdrop: Rc<Cell<Option<Backdrop>>> = Rc::default();
        let (shown, resign_slot, backdrop_slot) = (state.clone(), resign.clone(), backdrop.clone());
        let host = HostedWindow::open(
            CGRect::new(CGPoint::new(0.0, 0.0), panel_size),
            false,
            open_view(options, move |window, cx: &mut App| {
                let view = cx.new(|cx| PushToActView::new(shown, window, cx));
                let focus = view.read(cx).focus.clone();
                window.focus(&focus, cx);
                view
            }),
            move |window, _| {
                let ns_window = make_key_panel(window)?;
                ns_window.setAnimationBehavior(NSWindowAnimationBehavior::Default);
                backdrop_slot.set(Backdrop::install(window));
                // Every key press goes to the pop-up's handler first (`sendEvent(_:)`, 146–151).
                intercept_events(&ns_window, move |event| {
                    event.r#type() == NSEventType::KeyDown && on_key_down(&key_press(event))
                });
                let resigned = on_resign_key.clone();
                resign_slot.set(Some(NotificationObserver::new(
                    unsafe { NSWindowDidResignKeyNotification },
                    Some(&ns_window),
                    move || {
                        let resigned = resigned.clone();
                        later(move || resigned());
                    },
                )));
                Some(ns_window)
            },
        );
        // The rule of the module text, after every change of the choice.
        let sizes = {
            let bound = MainThreadBound::new((host.clone(), backdrop, Arc::downgrade(&state)), main_thread());
            let bound = Arc::new(bound);
            state.observe(Arc::new(move || {
                let bound = bound.clone();
                untype_mac::main_queue::dispatch_main(move || {
                    let (host, backdrop, state) = bound.get(main_thread());
                    let Some(state) = state.upgrade() else { return };
                    let ideal = f64::from(PanelLayout::ideal(&state).height);
                    let now = host.frame();
                    if ideal < now.size.height {
                        let top = now.origin.y + now.size.height;
                        host.set_frame(CGRect::new(CGPoint::new(now.origin.x, top - ideal), CGSize::new(now.size.width, ideal)));
                    }
                    let window_height = ideal.min(now.size.height);
                    let shown = f64::from(PanelLayout::fitting(&state, window_height as f32).height);
                    let backdrop = backdrop.clone();
                    host.call(move |window: &NSWindow| {
                        if let Some(view) = backdrop.take() {
                            view.set_height(shown);
                            backdrop.set(Some(view));
                        }
                        // The shadow follows the shape of what is drawn.
                        window.invalidateShadow();
                    });
                });
            }))
        };
        Arc::new(GpuiPushToActPanel(MainThreadBound::new(
            PanelParts { host, height, _resign: resign, _sizes: sizes },
            main_thread(),
        )))
    }

    fn mouse_location(&self) -> CGPoint {
        mouse_location()
    }

    fn screens(&self) -> Vec<ScreenInfo> {
        screens()
    }

    fn main_screen(&self) -> Option<ScreenInfo> {
        main_screen()
    }

    fn beep(&self) {
        NSBeep();
    }
}

/// The pop-up as `UntypeUIModel` uses it.
pub struct ModelPushToActPanel(pub Arc<PushToActPanelController>);

impl UntypeUIPushToActPanel for ModelPushToActPanel {
    fn is_visible(&self) -> bool {
        self.0.is_visible()
    }

    fn cancel(&self) {
        self.0.cancel();
    }

    fn show(&self, presentation: PushToActPresentation) {
        let PushToActPresentation {
            choice,
            selected_text,
            whole_field_name,
            primary_model,
            alternative_model,
            alternative2_model,
            on_run,
            on_cancel,
        } = presentation;
        self.0.show(
            PushToActPanelContent {
                choice,
                selected_text,
                whole_field_name: whole_field_name.map(str::to_string),
                primary_model,
                alternative_model,
                alternative2_model,
            },
            Box::new(move |choice| on_run(choice)),
            Box::new(move || on_cancel()),
        );
    }
}

#[cfg(test)]
mod tests {
    use untype_mac::selection_hotkey::PushToActChoice;
    use untype_mac::untype_ui_settings::UntypeUISettings;

    use super::*;

    struct NoSystem;

    impl PushToActPanelSystem for NoSystem {
        fn make_panel(&self, _: PushToActPanelRequest) -> Arc<dyn PushToActPanel> {
            unreachable!("the layout needs no panel")
        }
        fn mouse_location(&self) -> CGPoint {
            CGPoint::new(0.0, 0.0)
        }
        fn screens(&self) -> Vec<ScreenInfo> {
            Vec::new()
        }
        fn main_screen(&self) -> Option<ScreenInfo> {
            None
        }
        fn beep(&self) {}
    }

    fn state(selected: &str, alternative: Option<&str>) -> Arc<PushToActPanelState> {
        PushToActPanelState::new(
            PushToActPanelContent {
                choice: PushToActChoice::new(&UntypeUISettings::default(), alternative.is_some(), false),
                selected_text: selected.to_string(),
                whole_field_name: None,
                primary_model: "gpt-5.4".to_string(),
                alternative_model: alternative.map(str::to_string),
                alternative2_model: None,
            },
            Arc::new(NoSystem),
        )
    }

    const OFFER: &str = "Please find attached the revised offer. We kept the delivery date and changed the payment terms as discussed on Tuesday.";

    /// The view dumps of the Swift panel: `push-to-act`, and the two scenes that change the choice
    /// while the panel is open. A bottom row with one line of footer is as high as its buttons, 24
    /// points where the Swift panel's are 20: such a panel is 4 points higher.
    #[test]
    fn the_heights_are_those_of_the_swift_panel_and_its_buttons() {
        let offer = state(OFFER, None);
        let layout = PanelLayout::ideal(&offer);
        assert_eq!((layout.selected.len(), layout.height), (2, 349.0));
        assert_eq!(layout.divider, 296.0);
        offer.change(|choice| choice.refine = true);
        assert_eq!(PanelLayout::ideal(&offer).height, 353.0);
        let squeezed = PanelLayout::fitting(&offer, 345.0);
        assert_eq!((squeezed.selected.len(), squeezed.footer.len(), squeezed.height), (1, 2, 338.0));
        assert_eq!(squeezed.footer, ["L model · letters toggle · 1–3 translate to ·", "Esc cancel"]);

        let field = state("Καλημέρα σας, σας στέλνω την αναθεωρημένη προσφορά.", Some("claude-sonnet-4-5"));
        field.change(|choice| choice.translate = true);
        assert_eq!(PanelLayout::ideal(&field).height, 338.0);
        field.change(|choice| choice.translate = false);
        assert_eq!(PanelLayout::ideal(&field).height, 334.0);
        // Nothing else can give way: the footer is cut.
        field.change(|choice| choice.translate = true);
        let squeezed = PanelLayout::fitting(&field, 334.0);
        assert_eq!((squeezed.footer.len(), squeezed.height), (1, 334.0));
        assert!(squeezed.footer[0].ends_with('…'));
    }

    #[test]
    fn the_pills_are_as_wide_as_in_the_swift_panel() {
        let offer = state(OFFER, None);
        let layout = PanelLayout::ideal(&offer);
        let widths: Vec<f64> = layout.sections[1].1.iter().map(|item| item.size.width).collect();
        assert_eq!(widths, [66.5, 82.0, 52.0, 86.0, 98.0, 86.0]);
        let at = layout.sections[1].1[4].at;
        assert_eq!((at.x, at.y), (16.0, 207.0));
    }
}
