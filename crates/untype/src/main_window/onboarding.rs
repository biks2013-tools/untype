//! Port of Sources/UntypeMac/NativeUntypeUILauncher.swift, `UntypeOnboardingView` (6200-6596).
//! Its rules are `untype_mac`'s `UntypeOnboardingView`.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{
    App, Context, Div, FocusHandle, InteractiveElement, IntoElement, ParentElement, PathBuilder, Render, SharedString,
    Styled, Window, canvas, div, point, px,
};
use objc2_foundation::NSUserDefaults;
use untype_mac::untype_overlay_controller::{
    OnboardingPrimaryAction, OnboardingStep, PermissionGuideBlock, UntypeOnboardingView as Rules,
};
use untype_mac::untype_ui_model::UntypeUIModel;
use untype_mac::untype_ui_settings::UntypeUISettings;

use super::credentials::section_header;
use super::sheets::{OnDismiss, PresentedSheet, present_credentials};
use super::support::{MeasuredText, ScrollPane, measure_text, read_state, scene, tone, wrapped_text};
use super::window::apply_color_scheme;
use crate::design::*;
use crate::model_view::{ModelSubscription, observe_model};
use crate::shell::ns_window;

const WIDTH: f32 = 760.0;
const HEIGHT: f32 = 640.0;
const PADDING: f32 = 32.0;
const CARD_RADIUS: f32 = 14.0;

/// `NSWorkspace.shared.open(url)`.
fn open_url(url: &str) {
    untype_mac::workspace::open_address(url);
}

pub struct UntypeOnboardingView {
    model: Arc<UntypeUIModel>,
    on_dismiss: OnDismiss,
    /// `showCredentials`.
    credentials: Option<PresentedSheet>,
    show_credentials_at_start: bool,
    show_permission_guide: bool,
    steps: [LabelledButton; 3],
    guide: [LabelledButton; 3],
    recheck: LabelledButton,
    skip: LabelledButton,
    primary: LabelledButton,
    scroll: ScrollPane,
    focus: FocusHandle,
    _model: ModelSubscription,
}

impl UntypeOnboardingView {
    pub(super) fn new(model: Arc<UntypeUIModel>, on_dismiss: OnDismiss, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let this = cx.entity().downgrade();
        let scroll = ScrollPane::new("onboarding-scroll", window, cx);
        let button = |small: bool, action: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            let this = this.clone();
            labelled_button(small, window, move |window, cx| {
                let _ = this.update(cx, |this, cx| action(this, window, cx));
            })
        };
        let steps = [
            button(true, |this, window, cx| this.step_pressed(0, window, cx)),
            button(true, |this, window, cx| this.step_pressed(1, window, cx)),
            button(true, |this, window, cx| this.step_pressed(2, window, cx)),
        ];
        let guide = [
            button(true, |this, _, _| this.guide_pressed(0)),
            button(true, |this, _, _| this.guide_pressed(1)),
            button(true, |this, _, _| this.guide_pressed(2)),
        ];
        let recheck = button(true, |this, _, _| this.model.refresh_credentials());
        let skip = button(false, |this, window, cx| this.skip_pressed(window, cx));
        let primary = button(false, |this, window, cx| this.primary_pressed(window, cx));
        let subscription = {
            let model = model.clone();
            observe_model(cx, move |callback| model.observe(callback))
        };
        cx.observe_window_appearance(window, |_, _, cx| cx.notify()).detach();
        cx.observe_window_activation(window, |_, _, cx| cx.notify()).detach();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        UntypeOnboardingView {
            // `.onAppear`: open while something is missing.
            show_permission_guide: Rules::needs_permission(&read_state(&model).settings),
            model,
            on_dismiss,
            credentials: None,
            show_credentials_at_start: scene().show_credentials,
            steps,
            guide,
            recheck,
            skip,
            primary,
            scroll,
            focus,
            _model: subscription,
        }
    }

    fn settings(&self) -> UntypeUISettings {
        read_state(&self.model).settings
    }

    /// `showCredentials = true`.
    #[doc(hidden)]
    pub fn show_credentials(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.credentials.as_ref().is_some_and(PresentedSheet::is_presented) {
            self.credentials = Some(present_credentials(window, self.model.clone(), cx));
        }
    }

    #[doc(hidden)]
    pub fn credentials_sheet(&self) -> Option<&PresentedSheet> {
        self.credentials.as_ref()
    }

    /// The two buttons of the footer, for the example that exercises them.
    #[doc(hidden)]
    pub fn probe_buttons(&self) -> (&LabelledButton, &LabelledButton) {
        (&self.skip, &self.primary)
    }

    #[doc(hidden)]
    pub fn set_show_permission_guide(&mut self, show: bool, cx: &mut Context<Self>) {
        self.show_permission_guide = show;
        cx.notify();
    }

    fn step_pressed(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        match &Rules::steps(&self.settings())[index].deep_link {
            Some(link) => open_url(link),
            None => self.show_credentials(window, cx),
        }
    }

    fn guide_pressed(&self, index: usize) {
        open_url(&Rules::guide(&self.settings())[index].settings_url);
    }

    /// "Skip for now".
    fn skip_pressed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        Rules::mark_skipped(&NSUserDefaults::standardUserDefaults(), jiff::Timestamp::now());
        (self.on_dismiss.clone())(window, cx);
    }

    fn primary_pressed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match Rules::primary_action(&self.settings()) {
            OnboardingPrimaryAction::OpenSettings(url) => open_url(&url),
            OnboardingPrimaryAction::ShowCredentials => self.show_credentials(window, cx),
            OnboardingPrimaryAction::Dismiss => (self.on_dismiss.clone())(window, cx),
        }
    }

    /// The header of `onboardingContent` (6235-6252) and its height.
    fn welcome(&self, look: &Look, window: &Window) -> (Div, f32) {
        let caption = SystemFont::new(11.0, Weight::Bold, Design::Monospaced);
        let title = SystemFont::new(26.0, Weight::Semibold, Design::Default);
        let body = SystemFont::system(13.0);
        let text = measure_text(
            "untype is a Swift-native dictation companion for macOS. Push-to-talk in any app, with optional LLM refinement, translation, and clipboard or focused-input delivery.",
            body,
            520.0,
            window,
        );
        let height = caption.line_height() + 6.0 + 2.0 * title.line_height() + 6.0 + text.height(body);
        let view = div().relative().h(px(height)).child(UntypeBrandMark::new().size(52.0)).child(
            div()
                .absolute()
                .left(px(66.0))
                .top_0()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(swift_text("WELCOME", caption, UntypeDesignTokens::ACCENT_AMBER).tracking(1.2))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(swift_text("Hold a key. Speak.", title, look.vibrant.primary))
                        .child(swift_text("Type with your voice.", title, look.vibrant.primary)),
                )
                .child(wrapped_text(&text, body, look.vibrant.secondary)),
        );
        (view, height)
    }

    /// `onboardingStep(…)` (6525-6582). `height`: that of the row of cards.
    fn step(&self, index: usize, step: &OnboardingStep, texts: &StepTexts, height: f32, look: &Look, window: &mut Window, cx: &mut App) -> Div {
        let amber = UntypeDesignTokens::ACCENT_AMBER;
        let color = tone(step.tone).color(&look.palette);
        let badge_font = SystemFont::new(10.0, Weight::Bold, Design::Monospaced);
        let inner = texts.width - 28.0;
        let number = div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(px(22.0))
            .h(px(22.0))
            .child(continuous_rounded_rectangle(6.0).fill(to_hsla(with_opacity(amber, 0.14))))
            .child(swift_text(step.number.to_string(), SystemFont::new(12.0, Weight::Bold, Design::Monospaced), amber));
        let badge = step.badge().to_uppercase();
        let badge_width = 8.0 + 6.0 + 5.0 + swift_text_width(&badge, &badge_font, 0.4, window) + 8.0;
        let badge = div()
            .absolute()
            .left(px(inner - badge_width))
            .top(px((22.0 - 6.0 - badge_font.line_height()) / 2.0))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(5.0))
            .px(px(8.0))
            .py(px(3.0))
            .child(continuous_rounded_rectangle(UntypeDesignTokens::CORNER_CHIP).fill(to_hsla(with_opacity(color, 0.14))))
            .child(UntypeStatusDot::new(tone(step.tone)).size(6.0))
            .child(swift_text(badge, badge_font, color).tracking(0.4));
        let button = step.action_label.map(|label| self.steps[index].element(ButtonLabel::text(label), true, window, cx));
        card(texts.width, height, look).child(
            div()
                .absolute()
                .left(px(14.0))
                .top(px(14.0))
                .w(px(inner))
                .flex()
                .flex_col()
                .items_start()
                .gap(px(10.0))
                .child(div().relative().w(px(inner)).h(px(22.0)).child(number).child(badge))
                .child(wrapped_text(&texts.title, TITLE_FONT, look.vibrant.primary))
                .child(wrapped_text(&texts.body, BODY_FONT, look.vibrant.secondary))
                .children(button),
        )
    }

    /// `permissionGuide` (6358-6443) and its height.
    fn permission_guide(&self, settings: &UntypeUISettings, width: f32, look: &Look, window: &mut Window, cx: &mut Context<Self>) -> (Div, f32) {
        let inner = width - 32.0;
        let title_font = SystemFont::new(13.0, Weight::Semibold, Design::Default);
        let badge_font = SystemFont::new(10.0, Weight::Bold, Design::Monospaced);
        let amber = UntypeDesignTokens::ACCENT_AMBER;
        let icon_width = symbol_width("lock.shield", SystemFont::system(13.0), window, cx);
        let needed = Rules::needs_permission(settings);
        let badge_width = swift_text_width("ACTION NEEDED", &badge_font, 0.4, window);
        // Disclosure triangle 11.5, then the label's stack: icon, title, spacer (8 at least), badge.
        let mut title_width = inner - TRIANGLE_WIDTH - icon_width - 8.0 - 8.0 - 8.0;
        if needed {
            title_width -= 8.0 + badge_width;
        }
        let title = measure_text(&Rules::guide_title(), title_font, title_width, window);
        let label_height = title.height(title_font).max(16.0);
        // SwiftUI gives the label 4 points above and below.
        let row_height = 4.0 + label_height + 4.0;
        let open = self.show_permission_guide;
        let this = cx.entity().downgrade();
        let label = div()
            .absolute()
            .left(px(16.0))
            .top(px(16.0))
            .w(px(inner))
            .h(px(row_height))
            .child(div().absolute().left_0().top(px((row_height - 24.0) / 2.0)).child(disclosure_triangle(
                "permission-guide",
                open,
                triangle_color(&look.vibrant),
                move |_, cx| {
                    let _ = this.update(cx, |this, cx| this.set_show_permission_guide(!open, cx));
                },
            )))
            .child(
                div()
                    .absolute()
                    .left(px(TRIANGLE_WIDTH))
                    .top_0()
                    .h(px(row_height))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(sf_symbol("lock.shield", SystemFont::system(13.0), amber))
                    .child(wrapped_text(&title, title_font, look.vibrant.primary)),
            )
            .children(needed.then(|| {
                div()
                    .absolute()
                    // The label ends 4 points before the content.
                    .left(px(inner - 4.0 - badge_width))
                    .top(px((row_height - badge_font.line_height()) / 2.0))
                    .child(swift_text("ACTION NEEDED", badge_font, UntypeStatusTone::Warn.color(&look.palette)).tracking(0.4))
            }));
        let mut y = 16.0 + row_height;
        let mut parts = vec![label.into_any_element()];
        if open {
            y += 10.0;
            let intro = measure_text(
                "macOS grants these per app. After changing any of them, quit untype and open it again. Each pane lists untype only after it has been added there once.",
                BODY_FONT,
                inner,
                window,
            );
            parts.push(at(16.0, y, wrapped_text(&intro, BODY_FONT, look.vibrant.secondary)));
            y += intro.height(BODY_FONT) + 14.0;
            for (index, block) in Rules::guide(settings).iter().enumerate() {
                let (view, height) = self.guide_block(index, block, inner, look, window, cx);
                parts.push(at(16.0, y, view));
                y += height + 14.0;
            }
            let label = ButtonLabel::label("Re-check status", "arrow.clockwise");
            let font = SystemFont::system(11.0);
            let (button_width, button_height) = self.recheck.layout_size(&label, window);
            let text = measure_text(
                "Status is read live from macOS; if it still disagrees with what untype reports during dictation, use the remove-and-add-again step above.",
                font,
                inner - button_width - 8.0,
                window,
            );
            let height = text.height(font).max(button_height);
            parts.push(at(16.0, y + (height - button_height) / 2.0, self.recheck.element(label, true, window, cx)));
            parts.push(at(
                16.0 + button_width + 8.0,
                y + (height - text.height(font)) / 2.0,
                wrapped_text(&text, font, look.vibrant.secondary),
            ));
            y += height;
        }
        let height = y + 16.0;
        (card(width, height, look).children(parts), height)
    }

    /// `permissionGuideBlock(…)` (6445-6485) and its height.
    fn guide_block(&self, index: usize, block: &PermissionGuideBlock, width: f32, look: &Look, window: &mut Window, cx: &mut App) -> (Div, f32) {
        let title_font = SystemFont::new(12.0, Weight::Semibold, Design::Default);
        let status_font = SystemFont::new(10.5, Weight::Regular, Design::Monospaced);
        let step_font = SystemFont::system(11.5);
        let number_font = SystemFont::new(11.5, Weight::Semibold, Design::Monospaced);
        let label = ButtonLabel::text(block.settings_label.clone());
        let button_size = self.guide[index].layout_size(&label, window);
        let status_width = block.status.as_ref().map(|(status, _)| swift_text_width(status, &status_font, 0.0, window));
        // Title, dot, status, spacer (8 at least), button, 8 apart.
        let beside = status_width.map_or(0.0, |status| 8.0 + 6.0 + 8.0 + status) + 8.0 + 8.0 + 8.0 + button_size.0;
        let title = measure_text(&block.title, title_font, width - beside, window);
        let head_height = title.height(title_font).max(button_size.1);
        let mut head = div()
            .relative()
            .w(px(width))
            .h(px(head_height))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .child(wrapped_text(&title, title_font, look.vibrant.primary));
        if let Some((status, status_tone)) = &block.status {
            let status_tone = tone(*status_tone);
            head = head
                .child(UntypeStatusDot::new(status_tone).size(6.0))
                .child(swift_text(status.clone(), status_font, status_tone.color(&look.palette)));
        }
        head = head.child(
            div()
                .absolute()
                .left(px(width - button_size.0))
                .top(px((head_height - button_size.1) / 2.0))
                .child(self.guide[index].element(label, true, window, cx)),
        );
        let mut height = head_height;
        let mut view = div().relative().w(px(width)).child(head);
        for (number, step) in block.steps.iter().enumerate() {
            let text = measure_text(step, step_font, width - 18.0 - 8.0, window);
            let number = format!("{}.", number + 1);
            let number_width = swift_text_width(&number, &number_font, 0.0, window);
            height += 6.0;
            view = view
                .child(at(18.0 - number_width, height, swift_text(number, number_font, look.vibrant.secondary)))
                .child(at(26.0, height, wrapped_text(&text, step_font, look.vibrant.primary)));
            height += text.height(step_font);
        }
        (view.h(px(height)), height)
    }

    /// The last card (6285-6328) and its height.
    fn hotkey_and_config(&self, settings: &UntypeUISettings, width: f32, look: &Look, window: &mut Window) -> (Div, f32) {
        let column = (width - 32.0 - 36.0 - 1.0) / 2.0;
        let small = SystemFont::new(11.0, Weight::Regular, Design::Monospaced);
        let path_font = SystemFont::new(11.5, Weight::Regular, Design::Monospaced);
        let header = SystemFont::system(11.0).line_height();

        // The hotkey.
        let cap_height = SystemFont::new(11.0, Weight::Semibold, Design::Monospaced).line_height() + 4.0;
        let mut keys = div().relative().w(px(column)).h(px(cap_height));
        let mut x = 0.0;
        for token in Rules::hotkey_tokens(settings) {
            let (cap, cap_width) = scaled_kbd(token, look, window);
            keys = keys.child(at(x, 0.0, cap));
            x += cap_width + 4.0 + 8.0;
        }
        let model = self.model.clone();
        let change_color = look.vibrant.secondary;
        // PORT-NOTE: a borderless button; its pressed look is the plain button's.
        keys = keys.child(at(
            x,
            (cap_height - 16.0) / 2.0,
            PlainButton::new("onboarding-change-hotkey", move |state, _, _| {
                swift_text("Change…", SystemFont::system(13.0), with_opacity(change_color, state.dim())).into_any_element()
            })
            .on_click(move |_, _, _| model.show_settings_window(Some("push-to-talk"))),
        ));
        let text = measure_text(
            "Hold to record, release to submit; or tap, then Enter sends, the hotkey types only, Esc discards. Auto-warms a new provider session after each turn.",
            small,
            column,
            window,
        );
        let left_height = header + 8.0 + cap_height + 8.0 + text.height(small);
        let left = div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(section_header("Push-to-talk hotkey", &look.vibrant))
            .child(keys)
            .child(wrapped_text(&text, small, look.vibrant.secondary));

        // The search path.
        let lines = [
            ("CLI flag", look.vibrant.secondary),
            ("./.env", look.vibrant.secondary),
            ("~/.tool-agents/untype/.env", UntypeDesignTokens::ACCENT_AMBER),
            ("shell environment", look.vibrant.secondary),
        ];
        let box_height = 20.0 + 4.0 * path_font.line_height() + 3.0 * 2.0;
        let right_height = header + 8.0 + box_height;
        let right = div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(section_header("Config search path", &look.vibrant))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .p(px(10.0))
                    .w(px(column))
                    .h(px(box_height))
                    .child(continuous_rounded_rectangle(8.0).fill(to_hsla(with_opacity(look.palette.primary, 0.04))))
                    .children(lines.map(|(line, color)| swift_text(line, path_font, color))),
            );

        let height = 32.0 + left_height.max(right_height);
        let view = card(width, height, look)
            .child(at(16.0, 16.0, left))
            .child(
                div()
                    .absolute()
                    .left(px(16.0 + column + 18.0))
                    .top(px(16.0))
                    .w(px(1.0))
                    .h(px(88.0))
                    .bg(to_hsla(look.vibrant.quaternary)),
            )
            .child(at(16.0 + column + 37.0, 16.0, right));
        (view, height)
    }

    /// `footer` (6331-6354).
    fn footer(&self, settings: &UntypeUISettings, width: f32, look: &Look, window: &mut Window, cx: &mut App) -> Div {
        let font = SystemFont::system(12.0);
        let mut footer = div().relative().w(px(width)).h(px(CONTROL_HEIGHT)).child(at(
            0.0,
            (CONTROL_HEIGHT - font.line_height()) / 2.0,
            swift_text(Rules::footer_summary(settings), font, look.vibrant.secondary),
        ));
        let mut right = width;
        for (button, title, tint) in [
            (&self.primary, SharedString::from(Rules::primary_action_title(settings)), ButtonTint::Prominent(UntypeDesignTokens::ACCENT_AMBER)),
            (&self.skip, SharedString::from("Skip for now"), ButtonTint::None),
        ] {
            let label = ButtonLabel::text(title);
            button.set_tint(tint);
            right -= button.layout_size(&label, window).0;
            footer = footer.child(at(right, 0.0, button.element(label, true, window, cx)));
            right -= 10.0;
        }
        footer
    }
}

const TITLE_FONT: SystemFont = SystemFont::new(15.0, Weight::Semibold, Design::Default);
const BODY_FONT: SystemFont = SystemFont::system(12.0);

/// The colours of a surface on a material.
struct Look {
    palette: Palette,
    vibrant: Palette,
}

struct StepTexts {
    width: f32,
    title: Rc<MeasuredText>,
    body: Rc<MeasuredText>,
}

impl StepTexts {
    fn height(&self, has_button: bool) -> f32 {
        // The last 10 points stand before the `Spacer(minLength: 0)`.
        let button = if has_button { 10.0 + SMALL_CONTROL_HEIGHT } else { 0.0 };
        14.0 + 22.0 + 10.0 + self.title.height(TITLE_FONT) + 10.0 + self.body.height(BODY_FONT) + button + 10.0 + 14.0
    }
}

impl MeasuredText {
    pub(super) fn height(&self, font: SystemFont) -> f32 {
        self.lines.len() as f32 * font.line_height()
    }
}

pub(super) fn at(x: f32, y: f32, child: impl IntoElement) -> gpui_kit::AnyElement {
    div().absolute().left(px(x)).top(px(y)).child(child).into_any_element()
}

/// The width of `Image(systemName:)`.
fn symbol_width(name: &'static str, font: SystemFont, window: &Window, cx: &App) -> f32 {
    symbol_bitmap(name, font, WHITE, window.scale_factor(), cx).map_or(0.0, |bitmap| bitmap.frame.0)
}

/// `.background(.thinMaterial, in: RoundedRectangle(cornerRadius: 14))` with its hairline.
fn card(width: f32, height: f32, look: &Look) -> Div {
    div().relative().flex_none().w(px(width)).h(px(height)).child(
        continuous_rounded_rectangle(CARD_RADIUS)
            .fill(to_hsla(thin_material_on_sheet(look.palette.appearance)))
            .stroke_border(with_opacity(look.palette.primary, 0.06), 1.0),
    )
}

/// What `.thinMaterial` adds to the sheet's material (captures: 236/235/235 becomes 238/234/234 in
/// light, 47/44/44 becomes 50/46/46 in dark).
fn thin_material_on_sheet(appearance: Appearance) -> Rgba {
    match appearance {
        Appearance::Light => srgb(1.0, 0.78, 0.78, 0.06),
        Appearance::Dark => srgb(1.0, 0.8, 0.8, 0.012),
    }
}

use gpui_kit::Rgba;

/// The colour of the triangle (captures: 173 on 238 in light, white in dark).
pub(super) fn triangle_color(vibrant: &Palette) -> Rgba {
    if vibrant.appearance.is_dark() { WHITE } else { vibrant.tertiary }
}

/// How far the label of a `DisclosureGroup` stands from its start.
pub(super) const TRIANGLE_WIDTH: f32 = 11.5;

/// The triangle of a `DisclosureGroup`: a chevron in a box 11.5 x 24 at the start of the label.
///
/// PORT-NOTE: SwiftUI turns the chevron and slides the content open; here both change at once.
pub(super) fn disclosure_triangle(
    id: impl Into<gpui_kit::ElementId>,
    open: bool,
    color: Rgba,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    PlainButton::new(id, move |state, _, _| {
        let color = with_opacity(color, state.dim());
        div()
            .relative()
            .w(px(TRIANGLE_WIDTH))
            .h(px(24.0))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let origin = bounds.origin;
                        let p = |x: f32, y: f32| point(origin.x + px(x), origin.y + px(y));
                        let mut path = PathBuilder::stroke(px(1.5));
                        if open {
                            path.move_to(p(-0.45, 10.3));
                            path.line_to(p(3.05, 13.8));
                            path.line_to(p(6.55, 10.3));
                        } else {
                            path.move_to(p(2.2, 8.1));
                            path.line_to(p(5.7, 11.6));
                            path.line_to(p(2.2, 15.1));
                        }
                        if let Ok(path) = path.build() {
                            window.paint_path(path, to_hsla(color));
                        }
                    },
                )
                .size_full(),
            )
            .into_any_element()
    })
    .on_click(move |_, window, cx| on_click(window, cx))
}

/// `UntypeKbd(token).scaleEffect(1.15, anchor: .leading)`: drawn 1.15 times larger from the middle
/// of its leading edge, in the layout as it is. Returns the unscaled width.
fn scaled_kbd(token: String, look: &Look, window: &Window) -> (Div, f32) {
    const SCALE: f32 = 1.15;
    let font = SystemFont::new(11.0, Weight::Semibold, Design::Monospaced);
    let width = 6.0 + swift_text_width(&token, &font, 0.0, window) + 6.0;
    let height = 2.0 + font.line_height() + 2.0;
    let large = SystemFont::new(11.0 * SCALE, Weight::Semibold, Design::Monospaced);
    let view = div().relative().w(px(width)).h(px(height)).child(
        div()
            .absolute()
            .left_0()
            .top(px(-(SCALE - 1.0) * height / 2.0))
            .w(px(width * SCALE))
            .h(px(height * SCALE))
            .child(
                continuous_rounded_rectangle(5.0 * SCALE)
                    .fill(to_hsla(with_opacity(look.palette.primary, 0.06)))
                    .stroke_border(with_opacity(look.palette.primary, 0.10), SCALE),
            )
            .child(div().absolute().left(px(6.0 * SCALE)).top(px(2.65 * SCALE)).child(swift_text(token, large, look.vibrant.primary))),
    );
    (view, width)
}

impl Render for UntypeOnboardingView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = self.settings();
        if let Some(window) = ns_window(window) {
            apply_color_scheme(&window, &settings.appearance);
        }
        if std::mem::take(&mut self.show_credentials_at_start) {
            cx.defer_in(window, |this, window, cx| this.show_credentials(window, cx));
        }
        let palette = Palette::of(window);
        let look = Look { palette, vibrant: palette.on_material() };
        let inner = WIDTH - 2.0 * PADDING;
        let scroll_height = HEIGHT - 2.0 * PADDING - 14.0 - CONTROL_HEIGHT;
        // Every state is taller than the view, so the scroller always takes its width.
        let width = ScrollPane::content_width(inner, scroll_height, f32::INFINITY);

        let steps = Rules::steps(&settings);
        let card_width = (width - 24.0) / 3.0;
        let texts = steps.each_ref().map(|step| StepTexts {
            width: card_width,
            title: measure_text(&step.title, TITLE_FONT, card_width - 28.0, window),
            body: measure_text(step.body, BODY_FONT, card_width - 28.0, window),
        });
        let cards_height =
            steps.iter().zip(&texts).map(|(step, texts)| texts.height(step.action_label.is_some())).fold(168.0, f32::max);

        let (welcome, welcome_height) = self.welcome(&look, window);
        let mut cards = div().flex().flex_row().gap(px(12.0));
        for (index, step) in steps.iter().enumerate() {
            cards = cards.child(self.step(index, step, &texts[index], cards_height, &look, window, cx));
        }
        let (guide, guide_height) = self.permission_guide(&settings, width, &look, window, cx);
        let (last, last_height) = self.hotkey_and_config(&settings, width, &look, window);
        let content_height = welcome_height + 22.0 + cards_height + 22.0 + guide_height + 22.0 + last_height + 8.0;
        let content = div().flex().flex_col().gap(px(22.0)).child(welcome).child(cards).child(guide).child(last);
        let scroll = self.scroll.element((inner, scroll_height), content_height, content, window, cx);
        let footer = self.footer(&settings, inner, &look, window, cx);

        with_focus_traversal(div()).track_focus(&self.focus).size_full().child(
            swiftui_pixel_rounding().child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .p(px(PADDING))
                    .w(px(WIDTH))
                    .h(px(HEIGHT))
                    .child(scroll)
                    .child(footer),
            ),
        )
    }
}
