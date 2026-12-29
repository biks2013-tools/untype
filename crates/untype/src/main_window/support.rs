//! What several views of this folder share: the scripted state of the reference scenes, a stack's
//! width rule, wrapped and selectable texts, and the vertical scroll view.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::{
    App, Div, ElementId, Hsla, InteractiveElement, IntoElement, ParentElement, Rgba, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Window, div, point, px,
};
use objc2::rc::Retained;
use objc2_app_kit::{
    NSFont, NSFontDescriptorSymbolicTraits,
};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use untype_core::untype_ui_export::UntypeUIExportDocument;
use untype_mac::untype_menu_bar_controller::UntypeStatusTone as MacTone;
use untype_mac::untype_ui_model::{UntypeUIModel, UntypeUIState};

use crate::design::*;

// ---- The model's state ----

/// A scripted state for the reference scenes (`examples/main_scenes.rs`): the views show what
/// `patch` makes of the model's state. The app never sets one.
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct MainScene {
    pub patch: Option<Rc<dyn Fn(&mut UntypeUIState)>>,
    pub primary_session_button_title: Option<&'static str>,
    /// Initial value of `UntypeCredentialsEditorView.revealSecrets`.
    pub reveal_secrets: bool,
    /// Initial value of `UntypeOnboardingView.showCredentials`.
    pub show_credentials: bool,
}

thread_local! {
    static SCENE: RefCell<MainScene> = RefCell::new(MainScene::default());
}

#[doc(hidden)]
pub fn set_main_scene(scene: MainScene) {
    SCENE.with(|current| *current.borrow_mut() = scene);
}

pub(super) fn scene() -> MainScene {
    SCENE.with(|scene| scene.borrow().clone())
}

/// The published properties a view draws from.
pub(super) fn read_state(model: &UntypeUIModel) -> UntypeUIState {
    let mut state = model.state();
    if let Some(patch) = scene().patch {
        patch(&mut state);
    }
    state
}

/// `model.primarySessionButtonTitle`.
pub(super) fn primary_session_button_title(model: &UntypeUIModel) -> &'static str {
    scene().primary_session_button_title.unwrap_or_else(|| model.primary_session_button_title())
}

/// `model.canExportTranscript` of the state that is shown.
pub(super) fn can_export_transcript(state: &UntypeUIState) -> bool {
    UntypeUIExportDocument::transcript(&state.timeline, jiff_now()).is_some()
}

/// `model.canExportEvents` of the state that is shown.
pub(super) fn can_export_events(state: &UntypeUIState) -> bool {
    UntypeUIExportDocument::events(&state.events, jiff_now()).is_some()
}

fn jiff_now() -> jiff::Timestamp {
    jiff::Timestamp::now()
}

/// The tone of `untype-mac` as the design system's.
pub(super) fn tone(tone: MacTone) -> UntypeStatusTone {
    match tone {
        MacTone::Ok => UntypeStatusTone::Ok,
        MacTone::Warn => UntypeStatusTone::Warn,
        MacTone::Recording => UntypeStatusTone::Recording,
        MacTone::Accent => UntypeStatusTone::Accent,
        MacTone::Off => UntypeStatusTone::Off,
    }
}

// ---- Layout ----

/// How an `HStack` divides `available` points (without its spacing) among flexible children with
/// the given (smallest, ideal) widths: the least flexible child is asked first, with an equal
/// share of what is left.
pub(super) fn stack_widths(available: f32, children: &[(f32, f32)]) -> Vec<f32> {
    let mut order: Vec<usize> = (0..children.len()).collect();
    order.sort_by(|a, b| (children[*a].1 - children[*a].0).total_cmp(&(children[*b].1 - children[*b].0)));
    let mut widths = vec![0.0; children.len()];
    let mut left = available;
    for (done, index) in order.iter().enumerate() {
        let share = left / (children.len() - done) as f32;
        let (least, ideal) = children[*index];
        widths[*index] = share.clamp(least.min(ideal), ideal);
        left -= widths[*index];
    }
    widths
}

/// Translucent colours painted on each other, first the lowest, as one colour.
pub(super) fn layered(layers: &[Rgba]) -> Rgba {
    let mut result = CLEAR;
    for top in layers {
        let alpha = top.a + result.a * (1.0 - top.a);
        if alpha <= 0.0 {
            continue;
        }
        let mix = |top_channel: f32, below: f32| (top_channel * top.a + below * result.a * (1.0 - top.a)) / alpha;
        result = Rgba { r: mix(top.r, result.r), g: mix(top.g, result.g), b: mix(top.b, result.b), a: alpha };
    }
    result
}

// ---- Texts ----

/// A text broken into lines for a width.
pub(super) struct MeasuredText {
    pub lines: Vec<String>,
    /// Of the widest line, in half points.
    pub width: f32,
}

type TextKey = (String, u32, u8, u8, u32);

thread_local! {
    static MEASURED: RefCell<HashMap<TextKey, Rc<MeasuredText>>> = RefCell::new(HashMap::new());
}

/// The most texts measured and kept; the cache is emptied when it would grow past this.
const MEASURED_LIMIT: usize = 4096;

/// `Text(text)` in at most `width` points: its lines and its own width.
pub(super) fn measure_text(text: &str, font: SystemFont, width: f32, window: &Window) -> Rc<MeasuredText> {
    let key = (text.to_string(), font.size.to_bits(), font.weight as u8, font.design as u8, width.to_bits());
    if let Some(found) = MEASURED.with(|measured| measured.borrow().get(&key).cloned()) {
        return found;
    }
    let one_line = |line: &str| swift_text_width(line, &font, 0.0, window);
    let natural = if text.contains('\n') { f32::INFINITY } else { one_line(text) };
    let measured = if natural <= width {
        MeasuredText { lines: vec![text.to_string()], width: natural }
    } else {
        let mut lines = textkit_lines(text, &font.ns_font(), width);
        if lines.iter().any(|line| one_line(line) > width) {
            // SwiftUI rounds the text's width up before it decides, TextKit does not.
            lines = textkit_lines(text, &font.ns_font(), width - 0.5);
        }
        let widest = lines.iter().map(|line| one_line(line)).fold(0.0, f32::max);
        MeasuredText { lines, width: widest.min(width) }
    };
    let measured = Rc::new(measured);
    MEASURED.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= MEASURED_LIMIT {
            cache.clear();
        }
        cache.insert(key, measured.clone());
    });
    measured
}

/// The measured text as a column of lines, `text.width` wide.
pub(super) fn wrapped_text(text: &MeasuredText, font: SystemFont, color: impl Into<Hsla>) -> Div {
    let color = color.into();
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(text.width))
        .h(px(text.lines.len() as f32 * font.line_height()))
        .children(text.lines.iter().map(|line| swift_text(line.clone(), font, color)))
}

/// `Text(text).lineLimit(1).truncationMode(.middle)`: what is shown in `width` points.
pub(super) fn truncate_middle(text: &str, font: &SystemFont, width: f32, window: &Window) -> String {
    if swift_text_width(text, font, 0.0, window) <= width + 0.01 {
        return text.to_string();
    }
    let characters: Vec<char> = text.chars().collect();
    for kept in (0..characters.len()).rev() {
        let head = kept.div_ceil(2);
        let tail = characters.len() - (kept - head);
        let candidate: String = characters[..head].iter().chain(&['…']).chain(&characters[tail..]).collect();
        if swift_text_width(&candidate, font, 0.0, window) <= width + 0.01 {
            return candidate;
        }
    }
    "…".to_string()
}

/// `.italic()`.
pub(super) fn italic(font: &NSFont) -> Retained<NSFont> {
    let descriptor = font.fontDescriptor().fontDescriptorWithSymbolicTraits(NSFontDescriptorSymbolicTraits::TraitItalic);
    NSFont::fontWithDescriptor_size(&descriptor, font.pointSize()).unwrap_or_else(|| NSFont::systemFontOfSize(font.pointSize()))
}

struct SelectableText {
    text: SharedString,
    color: Rgba,
    width: f32,
    italic: bool,
    control: NativeText,
}

/// The `Text(…).textSelection(.enabled)` of a view, by name: each a selectable label of AppKit.
/// Only the texts that were asked for since the last [`SelectableTexts::sweep`] are kept.
#[derive(Default)]
pub(super) struct SelectableTexts {
    texts: HashMap<SharedString, SelectableText>,
    used: HashSet<SharedString>,
}

impl SelectableTexts {
    /// The text `name`, in the lines `measured` found. `fill`: the translucent colours GPUI paints
    /// under it, which the label must repeat (it shows through a hole in GPUI's content).
    #[allow(clippy::too_many_arguments)]
    pub fn element(
        &mut self,
        name: impl Into<SharedString>,
        text: &str,
        measured: &MeasuredText,
        font: SystemFont,
        is_italic: bool,
        color: Rgba,
        fill: Rgba,
        wheel: Option<&WheelSender>,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        let name = name.into();
        let height = measured.lines.len() as f32 * font.line_height();
        // SwiftUI's selection overlay is 2 points wider than the text on each side, the label's
        // own insets. One more point keeps AppKit from breaking a line that just fits.
        let width = measured.width.ceil() + 5.0;
        let stale = self.texts.get(&name).is_none_or(|old| {
            old.text.as_ref() != text || old.color != color || old.width != width || old.italic != is_italic
        });
        if stale {
            let ns_font = if is_italic { italic(&font.ns_font()) } else { font.ns_font() };
            self.texts.remove(&name);
            if let Ok(control) = native_selectable_text(text, &ns_font, color, width, window, cx) {
                if let Some(wheel) = wheel {
                    control.set_on_wheel(wheel.handler());
                }
                control.set_frame_size(width, height);
                self.texts.insert(
                    name.clone(),
                    SelectableText { text: text.to_string().into(), color, width, italic: is_italic, control },
                );
            }
        }
        let content = div().relative().flex_none().w(px(measured.width)).h(px(height));
        self.used.insert(name.clone());
        match self.texts.get(&name) {
            Some(shown) => {
                shown.control.set_backing(fill, cx);
                content.child(div().absolute().top_0().left_0().child(shown.control.element()))
            }
            None => content,
        }
    }

    /// Drops the labels no one asked for since the last call.
    pub fn sweep(&mut self) {
        let used = std::mem::take(&mut self.used);
        self.texts.retain(|name, _| used.contains(name));
    }
}

// ---- The vertical scroll view ----

/// Passes the scroll wheel over a selectable text on to its scroll view.
#[derive(Clone)]
pub(super) struct WheelSender(UnboundedSender<f32>);

impl WheelSender {
    pub fn handler(&self) -> impl Fn(f32) + 'static {
        let sender = self.0.clone();
        move |distance| {
            let _ = sender.send(distance);
        }
    }
}

/// `ScrollView { … }`: GPUI scrolls the content; the scroll bars are the library's.
///
/// PORT-NOTE: there is no rubber band at the ends.
pub(super) struct ScrollPane {
    id: ElementId,
    pub handle: ScrollHandle,
    pub wheel: WheelSender,
    last_offset: Cell<f32>,
    moved_at: Cell<Option<Instant>>,
}

/// How long the drawn bar stays after the last movement, and how long it fades.
const BAR_STAYS: Duration = Duration::from_millis(500);
const BAR_FADES: Duration = Duration::from_millis(250);

impl ScrollPane {
    pub fn new(id: &'static str, window: &mut Window, cx: &mut App) -> Self {
        let handle = ScrollHandle::new();
        let (sender, mut receiver) = unbounded_channel::<f32>();
        let by_wheel = handle.clone();
        window
            .spawn(cx, async move |cx| {
                while let Some(distance) = receiver.recv().await {
                    if cx.update(|window, _| scroll_by(&by_wheel, distance, window)).is_err() {
                        break;
                    }
                }
            })
            .detach();
        let wheel = WheelSender(sender);
        ScrollPane { id: ElementId::Name(id.into()), handle, wheel, last_offset: Cell::new(0.0), moved_at: Cell::new(None) }
    }

    /// The width that is left for content of `content` points in a view of `width` x `height`.
    pub fn content_width(width: f32, height: f32, content: f32) -> f32 {
        if content > height && uses_legacy_scrollers() { width - LEGACY_SCROLLER_WIDTH } else { width }
    }

    /// `proxy.scrollTo(last, anchor: .bottom)`.
    pub fn scroll_to(&self, bottom: f32, height: f32) {
        self.handle.set_offset(point(px(0.0), px(-(bottom - height).max(0.0))));
    }

    /// The part of the content that shows, in its own points.
    pub fn visible(&self, height: f32) -> (f32, f32) {
        let top = -f32::from(self.handle.offset().y);
        (top, top + height)
    }

    /// The scroll view, `width` x `height`, with `child` as its document of `content` points.
    pub fn element(
        &self,
        (width, height): (f32, f32),
        content: f32,
        child: impl IntoElement,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        let inner = Self::content_width(width, height, content);
        let offset = -f32::from(self.handle.offset().y);
        let offset = offset.clamp(0.0, (content - height).max(0.0));
        if self.last_offset.replace(offset) != offset {
            self.moved_at.set(Some(Instant::now()));
        }
        let view = div().relative().flex_none().w(px(width)).h(px(height)).child(
            div()
                .id(self.id.clone())
                .absolute()
                .top_0()
                .left_0()
                .w(px(inner))
                .h(px(height))
                .overflow_hidden()
                .overflow_y_scroll()
                .track_scroll(&self.handle)
                .child(div().relative().flex_none().w(px(inner)).h(px(content)).child(child)),
        );
        if content <= height {
            return view;
        }
        if inner < width {
            let handle = self.handle.clone();
            let scroll = move |to: f32, window: &mut Window, _: &mut App| {
                handle.set_offset(point(px(0.0), px(-to)));
                window.refresh();
            };
            let id = ElementId::from((self.id.clone(), "bar"));
            let bar = scroll_bar(id, height, content, offset, scroll, window, cx);
            return view.children(bar.map(|bar| div().absolute().top_0().left(px(inner)).child(bar)));
        }
        let since = self.moved_at.get().map(|at| at.elapsed());
        let strength = match since {
            Some(since) if since < BAR_STAYS => 1.0,
            Some(since) if since < BAR_STAYS + BAR_FADES => {
                1.0 - (since - BAR_STAYS).as_secs_f32() / BAR_FADES.as_secs_f32()
            }
            _ => 0.0,
        };
        if strength <= 0.0 {
            return view;
        }
        window.request_animation_frame();
        view.child(
            div().absolute().top_0().left_0().size_full().children(thin_scroll_bar(height, content, offset, strength, window)),
        )
    }
}

fn scroll_by(handle: &ScrollHandle, distance: f32, window: &mut Window) {
    let offset = handle.offset();
    let y = (offset.y + px(distance)).clamp(-handle.max_offset().y, px(0.0));
    if y != offset.y {
        handle.set_offset(point(offset.x, y));
        window.refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rows of the compact window in the captures `main-compact` and `main-compact-recording`.
    #[test]
    fn a_stack_asks_the_least_flexible_child_first() {
        let chips = [(18.0, 90.0); 6];
        let widths = stack_widths(260.0, &[&chips[..], &[(0.0, 25.0)]].concat());
        assert_eq!(widths[6], 25.0);
        assert!((widths[0] - 235.0 / 6.0).abs() < 0.001);
        let widths = stack_widths(154.0, &[(0.0, 149.0), (0.0, 47.5)]);
        assert_eq!(widths, vec![106.5, 47.5]);
        let widths = stack_widths(154.0, &[(0.0, 64.0), (0.0, 91.0)]);
        assert_eq!(widths, vec![64.0, 90.0]);
    }

    #[test]
    fn layers_become_one_colour() {
        let grey = layered(&[srgb(0.0, 0.0, 0.0, 0.5), srgb(0.0, 0.0, 0.0, 0.5)]);
        assert_eq!(grey.a, 0.75);
        let over = layered(&[srgb(0.0, 0.0, 0.0, 1.0), srgb(1.0, 1.0, 1.0, 0.25)]);
        assert_eq!((over.r, over.a), (0.25, 1.0));
    }
}
