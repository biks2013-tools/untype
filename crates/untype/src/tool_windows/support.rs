//! What the tool windows share: how their windows are made, their surfaces, a scroll view,
//! selectable text, and pointer watching over native views.
//!
//! **Surfaces.** The Swift windows leave the window's own background visible, and AppKit tints it
//! with the desktop picture. Here GPUI's window is transparent and the `NSWindow` keeps
//! `windowBackgroundColor`, so the same background shows through, on any desktop picture. A native
//! label that stands on it is given no backing colour.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui_kit::{
    AnyElement, AnyWindowHandle, App, Bounds, DispatchPhase, Div, Entity, EntityId, InteractiveElement, IntoElement, MouseExitEvent,
    MouseMoveEvent, ParentElement, Pixels, Render, Rgba, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Task,
    TitlebarOptions, Window, WindowBackgroundAppearance, WindowBounds, WindowOptions, canvas, div, point, px, size,
};
use objc2::rc::Retained;
use objc2_app_kit::{NSColor, NSWindow};
use untype_mac::untype_menu_bar_controller::AppWindowSpec;

use crate::design::*;
use crate::shell::ns_window;

/// A tool window: made, not on screen.
#[derive(Clone)]
pub struct ToolWindow {
    pub handle: AnyWindowHandle,
    /// For the `AppWindow` trait: frame memory, the show rule, `isKeyWindow`. Its close button (and
    /// `performClose`) only orders the window out, as `isReleasedWhenClosed = false` does in the
    /// Swift app; do not call `close()`, which would destroy GPUI's window.
    pub ns_window: Retained<NSWindow>,
}

impl ToolWindow {
    /// `NSWindow.close()` of a window that is kept.
    pub fn close(&self) {
        self.ns_window.orderOut(None);
    }
}

/// Makes the window of `spec` with the root view `build` makes. `min_size`: what the SwiftUI root's
/// `.frame(minWidth:minHeight:)` gives when the Swift code sets no `contentMinSize`. `will_close`
/// runs when the user closes the window (`windowWillClose`).
pub(super) fn open_tool_window<V: Render>(
    spec: &AppWindowSpec,
    min_size: Option<(f64, f64)>,
    cx: &mut App,
    will_close: impl Fn(&mut Window, &mut App) + 'static,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> Task<gpui_kit::Result<ToolWindow>> {
    let content = size(px(spec.width as f32), px(spec.height as f32));
    let options = WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some(SharedString::new_static(spec.title)),
            appears_transparent: false,
            traffic_light_position: None,
        }),
        show: false,
        focus: false,
        is_resizable: spec.resizable,
        is_minimizable: spec.resizable,
        window_background: WindowBackgroundAppearance::Transparent,
        window_min_size: spec.min_size.or(min_size).map(|(width, height)| size(px(width as f32), px(height as f32))),
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(0.0), px(0.0)), content))),
        ..Default::default()
    };
    let floating = spec.floating;
    let opened = crate::shell::open_clear_window(options, cx, build);
    cx.spawn(async move |cx| {
        let (handle, _) = opened.await?;
        let ns_window = cx
            .update(|cx| {
                handle.update(cx, |_, window, cx| {
                    let made = ns_window(window)?;
                    made.setOpaque(true);
                    made.setBackgroundColor(Some(&NSColor::windowBackgroundColor()));
                    // Measured: the first `center()` of a resizable window GPUI made does nothing, the
                    // second works. The owner's own (or its remembered frame) is then the second.
                    made.center();
                    if floating {
                        made.setLevel(crate::shell::panel::LEVEL_FLOATING);
                    }
                    let kept = made.clone();
                    window.on_window_should_close(cx, move |window, cx| {
                        will_close(window, cx);
                        kept.orderOut(None);
                        false
                    });
                    Some(made)
                })
            })?
            .ok_or_else(|| std::io::Error::other("the tool window has no NSWindow"))?;
        Ok(ToolWindow { handle, ns_window })
    })
}

// ---------------------------------------------------------------------------------------------
// Colours
// ---------------------------------------------------------------------------------------------

const fn rgb8(r: u8, g: u8, b: u8) -> Rgba {
    srgb(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
}

/// `color` drawn over `under`, as an opaque colour.
pub(super) fn over(color: Rgba, under: Rgba) -> Rgba {
    let mix = |top: f32, bottom: f32| top * color.a + bottom * (1.0 - color.a);
    srgb(mix(color.r, under.r), mix(color.g, under.g), mix(color.b, under.b), 1.0)
}

// ---------------------------------------------------------------------------------------------
// Placing
// ---------------------------------------------------------------------------------------------

/// `child` with its top-left corner at `(x, y)` of its (relative) parent.
pub(super) fn at(x: f32, y: f32, child: impl IntoElement) -> Div {
    div().absolute().left(px(x)).top(px(y)).child(child)
}

/// A filled rectangle.
pub(super) fn block(x: f32, y: f32, width: f32, height: f32, color: Rgba) -> Div {
    div().absolute().left(px(x)).top(px(y)).w(px(width)).h(px(height)).bg(color)
}

/// `RoundedRectangle(cornerRadius:style: .continuous).fill(color)`.
pub(super) fn rounded_block(x: f32, y: f32, width: f32, height: f32, radius: f32, color: Rgba) -> Div {
    div()
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(width))
        .h(px(height))
        .child(continuous_rounded_rectangle(radius).fill(to_hsla(color)))
}

/// The width of a one-line `Text`.
pub(super) fn text_width(text: &str, font: SystemFont, window: &Window) -> f32 {
    half_up(swift_text_width(text, &font, 0.0, window))
}

/// `Text(text).lineLimit(1).truncationMode(.middle)` in `width` points.
pub(super) fn truncated_middle(text: &str, font: SystemFont, width: f32, window: &Window) -> String {
    if swift_text_width(text, &font, 0.0, window) <= width + 0.01 {
        return text.to_string();
    }
    // The two ends are equally wide, not equally long; the tail takes what the head leaves.
    let characters: Vec<char> = text.chars().collect();
    let longest = |fits: &dyn Fn(&str) -> bool, from_end: bool| -> String {
        let piece = |count: usize| -> String {
            if from_end { characters[characters.len() - count..].iter().collect() } else { characters[..count].iter().collect() }
        };
        let (mut low, mut high) = (0, characters.len());
        while low < high {
            let middle = (low + high).div_ceil(2);
            if fits(&piece(middle)) {
                low = middle;
            } else {
                high = middle - 1;
            }
        }
        piece(low)
    };
    let half = (width - swift_text_width("…", &font, 0.0, window)) / 2.0;
    let head = longest(&|piece| swift_text_width(piece, &font, 0.0, window) <= half, false);
    let tail = longest(&|piece| swift_text_width(&format!("{head}…{piece}"), &font, 0.0, window) <= width + 0.01, true);
    format!("{head}…{tail}")
}

/// `Text(text).lineLimit(limit)`: the lines, the last one with the rest of the text, which
/// `swift_text` cuts with "…".
pub(super) fn limited_lines(text: &str, font: SystemFont, width: f32, limit: usize) -> Vec<String> {
    let mut lines = textkit_lines(text, &font.ns_font(), width);
    if lines.len() > limit {
        let rest = lines.split_off(limit - 1);
        // A line that ends with a line break is cut there, not joined with the next.
        let first = rest.first().cloned().unwrap_or_default();
        let position = text.find(&first).unwrap_or(0);
        let paragraph = text[position..].split('\n').next().unwrap_or_default().to_string();
        lines.push(if paragraph.len() > first.len() { paragraph } else { format!("{}…", first.trim_end()) });
    }
    lines
}

/// The lines of [`limited_lines`] as a column.
pub(super) fn text_lines(lines: Vec<String>, font: SystemFont, color: Rgba, width: f32) -> Div {
    div()
        .flex()
        .flex_col()
        .items_start()
        .w(px(width))
        .children(lines.into_iter().map(move |line| swift_text(line, font, to_hsla(color))))
}

// ---------------------------------------------------------------------------------------------
// Pointer
// ---------------------------------------------------------------------------------------------

/// A layer over its (relative) parent that says whether the pointer is over it, also where a native
/// view lies on it (GPUI's `on_hover` stops at a native view). `changed` runs at every move: keep
/// the last answer.
pub(super) fn pointer_watch(changed: impl Fn(bool, &mut Window, &mut App) + 'static) -> impl IntoElement {
    let changed = Rc::new(changed);
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let shown = bounds.intersect(&window.content_mask().bounds);
            let moved = changed.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture {
                    moved(shown.contains(&event.position), window, cx);
                }
            });
            window.on_mouse_event(move |_: &MouseExitEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture {
                    changed(false, window, cx);
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// Which of a view's rows the pointer is on.
#[derive(Clone, Default)]
pub(super) struct Hovered(Rc<Cell<Option<u64>>>);

impl Hovered {
    pub fn is(&self, key: u64) -> bool {
        self.0.get() == Some(key)
    }

    /// Shows the row as hovered whatever the pointer does: for probes.
    pub fn force(&self, key: Option<u64>) {
        self.0.set(key);
    }

    pub fn watch(&self, key: u64, view: EntityId) -> impl IntoElement {
        let hovered = self.0.clone();
        pointer_watch(move |inside, _, cx| {
            let now = if inside {
                Some(key)
            } else if hovered.get() == Some(key) {
                None
            } else {
                return;
            };
            if hovered.replace(now) != now {
                cx.notify(view);
            }
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Selectable text
// ---------------------------------------------------------------------------------------------

struct Label {
    key: u64,
    layout: Rc<RichLayout>,
    color: Rgba,
    control: NativeText,
}

/// The texts with `.textSelection(.enabled)` of one view.
///
/// SwiftUI draws such a text itself and lays an invisible text field over it for the selection.
/// Here the text is drawn by GPUI, and the native label (`native_selectable_text`, the same glyphs)
/// takes its place while the pointer is on it and while it has the keyboard: a transcript of
/// thousands of lines has no native views, and nothing lags while it scrolls.
#[derive(Clone, Default)]
pub(super) struct SelectableTexts {
    labels: Rc<RefCell<Vec<Label>>>,
    hovered: Hovered,
}

impl SelectableTexts {
    /// Puts the native label in the place of the text `key`: for probes.
    pub fn force(&self, key: Option<u64>) {
        self.hovered.force(key);
    }

    pub fn has_label(&self) -> bool {
        !self.labels.borrow().is_empty()
    }

    /// Call at the start of `render`: forgets the labels that are not needed.
    pub fn sweep(&self) {
        self.labels.borrow_mut().retain(|label| self.hovered.is(label.key) || label.control.is_first_responder());
    }

    /// The text `key`, as wide as its widest line. `backing`: the opaque colour under it (`None`:
    /// the window's own background).
    #[allow(clippy::too_many_arguments)]
    pub fn text(
        &self,
        key: u64,
        layout: &Rc<RichLayout>,
        color: Rgba,
        backing: Option<Rgba>,
        view: EntityId,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let (width, height) = (layout.width(window), layout.height());
        let mut labels = self.labels.borrow_mut();
        labels.retain(|label| label.key != key || (Rc::ptr_eq(&label.layout, layout) && label.color == color));
        if self.hovered.is(key)
            && !labels.iter().any(|label| label.key == key)
            && let Ok(control) = make_label(layout, color, width, window, cx)
        {
            labels.push(Label { key, layout: layout.clone(), color, control });
        }
        let place = div().relative().flex_none().w(px(width)).h(px(height));
        let place = match labels.iter().find(|label| label.key == key) {
            Some(label) => {
                if let Some(backing) = backing {
                    label.control.set_backing(backing, cx);
                }
                place.overflow_hidden().child(label.control.element())
            }
            None => place.child(rich_text(layout.clone(), to_hsla(color))),
        };
        place.child(self.hovered.watch(key, view)).into_any_element()
    }
}

fn make_label(
    layout: &Rc<RichLayout>,
    color: Rgba,
    width: f32,
    window: &mut Window,
    cx: &mut App,
) -> gpui_kit::Result<NativeText> {
    let appearance = Palette::of(window).appearance;
    let font = layout.runs.first().map_or(SystemFont::system(13.0), |run| run.font);
    // One line must not wrap when its width is rounded; several must break where they were drawn.
    let room = if layout.line_count() > 1 { layout.available } else { width + 8.0 };
    let control = native_selectable_text("", &font.ns_font(), color, room, window, cx)?;
    let field = &control.control;
    // Without this the first click replaces the styles with the field's own font.
    field.setAllowsEditingTextAttributes(true);
    field.setAttributedStringValue(&attributed_text(&layout.runs, color, SystemColor::Link.resolve(appearance)));
    let insets = control.insets();
    control.set_frame_size(room + insets.left + insets.right, layout.height());
    Ok(control)
}

// ---------------------------------------------------------------------------------------------
// Scroll view
// ---------------------------------------------------------------------------------------------

/// A vertical SwiftUI `ScrollView`: GPUI scrolls the content, the scroll bar is the library's.
///
/// PORT-NOTE: with overlay scrollers ("Show scroll bars: when scrolling") a thin bar is drawn while
/// the pointer is over the view, not faded after a scroll, and it cannot be dragged. The rubber
/// band at the ends of an `NSScrollView` is not there.
pub(super) struct ScrollPane {
    pub handle: ScrollHandle,
    over: Hovered,
}

impl Default for ScrollPane {
    fn default() -> Self {
        ScrollPane { handle: ScrollHandle::new(), over: Hovered::default() }
    }
}

impl ScrollPane {
    /// How far the content is scrolled, 0 at the top.
    pub fn offset(&self) -> f32 {
        -f32::from(self.handle.offset().y)
    }

    pub fn set_offset(&self, offset: f32) {
        self.handle.set_offset(point(px(0.0), px(-offset.max(0.0))));
    }

    /// `proxy.scrollTo(bottom, anchor: .bottom)` for the content height of the next `render`.
    pub fn bottom(viewport: f32, content: f32) -> f32 {
        (content - viewport).max(0.0)
    }

    /// The width that is left for the content, and the content's height at that width.
    pub fn fit(width: f32, height: f32, measure: impl Fn(f32) -> f32) -> (f32, f32) {
        let content = measure(width);
        if content <= height || !uses_legacy_scrollers() {
            return (width, content);
        }
        let narrower = width - LEGACY_SCROLLER_WIDTH;
        (narrower, measure(narrower))
    }

    /// The scroll view: `width` x `height` points, `content` (of `content_width` x `content_height`,
    /// from [`ScrollPane::fit`]) inside.
    #[allow(clippy::too_many_arguments)]
    pub fn element(
        &self,
        id: &'static str,
        view: EntityId,
        (width, height): (f32, f32),
        (content_width, content_height): (f32, f32),
        content: Div,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        let overflows = content_height > height;
        // GPUI keeps an offset beyond the end until it lays out: the scroller must not see it.
        let limit = Self::bottom(height, content_height);
        if self.offset() > limit {
            self.set_offset(limit);
        }
        let mut pane = div().relative().w(px(width)).h(px(height)).child(
            div()
                .id(id)
                .absolute()
                .top_0()
                .left_0()
                .w(px(content_width))
                .h(px(height))
                .overflow_y_scroll()
                .track_scroll(&self.handle)
                .child(content.relative().w(px(content_width)).h(px(content_height))),
        );
        if overflows && uses_legacy_scrollers() {
            let handle = self.handle.clone();
            let scroll = move |to: f32, _: &mut Window, cx: &mut App| {
                handle.set_offset(point(px(0.0), px(-to)));
                cx.notify(view);
            };
            let bar = scroll_bar((id, 1usize), height, content_height, self.offset(), scroll, window, cx);
            pane = pane.children(bar.map(|bar| at(width - LEGACY_SCROLLER_WIDTH, 0.0, bar)));
        } else if overflows {
            pane = pane.child(self.over.watch(0, view));
            if self.over.is(0) {
                pane = pane.children(thin_scroll_bar(height, content_height, self.offset(), 1.0, window));
            }
        }
        pane
    }

    /// The part of the content that is visible, from top to bottom.
    pub fn visible(&self, height: f32) -> (f32, f32) {
        (self.offset(), self.offset() + height)
    }
}

/// The bounds of the last paint of an element, for what opens at it (a menu, a popover).
#[derive(Clone, Default)]
pub(super) struct Anchor(Rc<Cell<Bounds<Pixels>>>);

impl Anchor {
    pub fn bounds(&self) -> Bounds<Pixels> {
        self.0.get()
    }

    /// A layer over its (relative) parent that remembers where it is.
    pub fn mark(&self) -> impl IntoElement {
        let place = self.0.clone();
        canvas(move |bounds, _, _| place.set(bounds), |_, _, _, _| {}).absolute().top_0().left_0().size_full()
    }
}

// ---------------------------------------------------------------------------------------------
// Windows and views
// ---------------------------------------------------------------------------------------------

/// Redraws the view when the appearance or the key state of its window changes.
pub(super) fn follow_window<V: 'static>(window: &mut Window, cx: &mut gpui_kit::Context<V>) {
    cx.observe_window_appearance(window, |_, _, cx| cx.notify()).detach();
    cx.observe_window_activation(window, |_, _, cx| cx.notify()).detach();
}

/// The root element of a tool window's content: SwiftUI's pixel rounding, the Tab order, and a
/// focus handle, so that the window's own keys work while no control has the keyboard.
pub(super) fn root(focus: &gpui_kit::FocusHandle) -> Div {
    with_focus_traversal(div()).track_focus(focus).size_full()
}

/// `NSWorkspace.shared.open(url)`.
pub(super) fn open_url(address: &str) {
    untype_mac::workspace::open_address(address);
}

/// `NSWorkspace.shared.activateFileViewerSelecting([url])`.
pub(super) fn show_in_finder(file: &std::path::Path) {
    untype_mac::workspace::reveal(file);
}

/// `Label(text, systemImage: symbol)` with a text that wraps: its height for `width` points.
pub(super) fn wrapped_label_height(text: &str, symbol: &'static str, font: SystemFont, width: f32) -> f32 {
    let icon = measured_symbol_frame(symbol, font.size, font.weight).map_or(font.size, |frame| frame.0);
    plain_layout(text, font, width - icon - LABEL_SPACING).height()
}

/// The label itself; the icon stands on the first line's baseline.
pub(super) fn wrapped_label(text: &str, symbol: &'static str, font: SystemFont, color: Rgba, width: f32, window: &Window, cx: &App) -> Div {
    let bitmap = symbol_bitmap(symbol, font, color, window.scale_factor(), cx);
    let (icon_width, icon_above) =
        bitmap.map_or((font.size, font.size), |bitmap| (bitmap.frame.0, bitmap.frame.1 - bitmap.baseline_from_bottom));
    let layout = plain_layout(text, font, width - icon_width - LABEL_SPACING);
    div()
        .relative()
        .w(px(width))
        .h(px(layout.height()))
        .child(at(0.0, font.first_baseline() - icon_above, sf_symbol(symbol, font, color)))
        .child(at(icon_width + LABEL_SPACING, 0.0, rich_text(layout, to_hsla(color))))
}

// ---------------------------------------------------------------------------------------------
// Pictures
// ---------------------------------------------------------------------------------------------

/// An `NSImage` drawn at `width` x `height` points for the display.
pub(super) fn picture(image: &objc2_app_kit::NSImage, width: f32, height: f32, scale: f32, cx: &App) -> Option<std::sync::Arc<gpui_kit::RenderImage>> {
    use objc2::AnyThread;
    use objc2_app_kit::{NSBitmapImageRep, NSDeviceRGBColorSpace, NSGraphicsContext};
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    let (wide, high) = ((width * scale).round() as isize, (height * scale).round() as isize);
    if wide <= 0 || high <= 0 {
        return None;
    }
    let rep = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(), std::ptr::null_mut(), wide, high, 8, 4, true, false, NSDeviceRGBColorSpace, 0, 0,
        )
    }?;
    let points = NSSize::new(width as f64, height as f64);
    rep.setSize(points);
    let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
    NSGraphicsContext::saveGraphicsState_class();
    NSGraphicsContext::setCurrentContext(Some(&context));
    image.drawInRect(NSRect::new(NSPoint::new(0.0, 0.0), points));
    context.flushGraphics();
    NSGraphicsContext::restoreGraphicsState_class();
    let data = rep.bitmapData();
    if data.is_null() {
        return None;
    }
    let (wide, high, row) = (wide as usize, high as usize, rep.bytesPerRow() as usize);
    let source = unsafe { std::slice::from_raw_parts(data, row * high) };
    let mut pixels = Vec::with_capacity(wide * high * 4);
    for y in 0..high {
        for pixel in source[y * row..y * row + wide * 4].chunks_exact(4) {
            // The bitmap is premultiplied, GPUI's image is not.
            let straight = |value: u8| if pixel[3] == 0 { 0 } else { (value as u32 * 255 / pixel[3] as u32).min(255) as u8 };
            pixels.extend_from_slice(&[straight(pixel[2]), straight(pixel[1]), straight(pixel[0]), pixel[3]]);
        }
    }
    crate::design::bitmap::render_image(wide, high, &pixels, cx)
}

/// The nearest half point, ties down: where SwiftUI puts the top of a centred control.
pub(super) fn half_down_to(value: f32) -> f32 {
    (value * 2.0 - 0.5 + 0.001).ceil() / 2.0
}

pub(super) fn srgb8(r: u8, g: u8, b: u8) -> Rgba {
    rgb8(r, g, b)
}

/// `Text(text).multilineTextAlignment(.center)` centred in `width` points.
pub(super) fn centered_text(text: &str, font: SystemFont, color: Rgba, width: f32, window: &Window) -> Div {
    let mut column = div().relative().w(px(width));
    for (index, line) in textkit_lines(text, &font.ns_font(), width).into_iter().enumerate() {
        let left = half_nearest((width - text_width(&line, font, window)) / 2.0);
        column = column.child(at(left, index as f32 * font.line_height(), swift_text(line, font, to_hsla(color))));
    }
    column
}

/// The frame of `Image(systemName:)`.
pub(super) fn symbol_frame(name: &'static str, font: SystemFont, window: &Window, cx: &App) -> (f32, f32) {
    symbol_bitmap(name, font, WHITE, window.scale_factor(), cx).map_or((font.size, font.size), |bitmap| bitmap.frame)
}
