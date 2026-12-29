//! SF Symbols for GPUI: `Image(systemName:)` drawn by AppKit into a bitmap and shown as an image.
//!
//! Port of every `Image(systemName:)` / `Label(_, systemImage:)` of the Swift UI (the list of
//! symbols and of the size and weight at each use is in `docs/design/ui-inventory.md`).
//!
//! How it matches SwiftUI:
//! - the picture is `NSImage(systemSymbolName:)` with `NSImage.SymbolConfiguration(pointSize:weight:scale: .medium)`
//!   — SwiftUI's `.font(.system(size:weight:))` on an `Image` is exactly that configuration —
//!   drawn at the window's scale; only the coverage (alpha) is kept and the colour is applied per
//!   pixel, so the result is the template image tinted as `.foregroundStyle(color)` does;
//! - the frame SwiftUI gives the image is NOT `NSImage.size` (AppKit rounds that up to whole
//!   points; SwiftUI keeps half points and no public API returns them), so the frames come from a
//!   table generated from SwiftUI itself (`sf_symbol_table.rs`, 80 symbols × 16 sizes × 5 weights).
//!   For a symbol, size or weight outside the table the frame is the alignment rectangle's width and
//!   the image's height, which can be half a point too tall — add the case to the table instead;
//! - the bitmap's bottom edge is the frame's bottom edge (the baseline is kept; the frame may be
//!   half a point shorter than the bitmap at the top) and its left edge is `alignmentRect.origin.x`
//!   to the left of the frame's (0 for most symbols, 2 pt for `doc.badge.plus`).
//!
//! Bitmaps are cached by (name, size, weight, scale, colour).

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{
    App, ImageSource, IntoElement, ObjectFit, ParentElement, RenderImage, RenderOnce, Rgba,
    Styled, StyledImage, Window, div, img, px,
};
use objc2::AnyThread;
use objc2_app_kit::{
    NSBitmapImageRep, NSDeviceRGBColorSpace, NSGraphicsContext, NSImage, NSImageSymbolConfiguration,
    NSImageSymbolScale,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

use super::sf_symbol_table;
use super::system_fonts::{SystemFont, Weight};

/// `Image(systemName: name).font(font).foregroundStyle(color)`.
#[derive(IntoElement)]
pub struct SfSymbol {
    name: &'static str,
    font: SystemFont,
    color: Rgba,
}

/// `Image(systemName: name).font(font).foregroundStyle(color)`.
pub fn sf_symbol(name: &'static str, font: SystemFont, color: Rgba) -> SfSymbol {
    SfSymbol { name, font, color }
}

/// A rendered symbol: the bitmap, the size of its canvas in points and the frame SwiftUI lays out.
#[derive(Clone)]
pub struct SymbolBitmap {
    pub image: Arc<RenderImage>,
    /// `NSImage.size` (whole points).
    pub canvas: (f32, f32),
    /// Where the frame's left edge lies in the canvas (`alignmentRect.origin.x`): symbols with a
    /// badge (`doc.badge.plus`) draw to the left of their frame.
    pub frame_x_in_canvas: f32,
    /// The baseline of the symbol, in points above the frame's bottom edge
    /// (`alignmentRect.origin.y`): what `.firstTextBaseline` alignment uses.
    pub baseline_from_bottom: f32,
    /// The frame of SwiftUI's `Image` (half points).
    pub frame: (f32, f32),
    /// Whether `frame` came from the generated table.
    pub frame_is_measured: bool,
}

/// The frame SwiftUI gives the symbol, from the generated table.
pub fn measured_symbol_frame(name: &str, size: f32, weight: Weight) -> Option<(f32, f32)> {
    let size_index = sf_symbol_table::SIZES.iter().position(|candidate| *candidate == size)?;
    let weight_index = sf_symbol_table::WEIGHTS.iter().position(|candidate| *candidate == weight.as_str())?;
    let (_, frames) = sf_symbol_table::TABLE.iter().find(|(candidate, _)| *candidate == name)?;
    let [width, height] = frames[size_index * sf_symbol_table::WEIGHTS.len() + weight_index];
    Some((width as f32 / 2.0, height as f32 / 2.0))
}

/// The names in the generated table.
pub fn measured_symbol_names() -> impl Iterator<Item = &'static str> {
    sf_symbol_table::TABLE.iter().map(|(name, _)| *name)
}

type CacheKey = (&'static str, u32, Weight, u32, [u8; 4], bool);

/// The most symbol bitmaps kept; the cache is emptied when it would grow past this.
const SYMBOL_CACHE_LIMIT: usize = 1024;

thread_local! {
    static CACHE: RefCell<HashMap<CacheKey, Option<SymbolBitmap>>> = RefCell::new(HashMap::new());
}

/// Draw (or take from the cache) the symbol. `None` when macOS has no symbol of that name.
pub fn symbol_bitmap(name: &'static str, font: SystemFont, color: Rgba, scale: f32, cx: &App) -> Option<SymbolBitmap> {
    cached_symbol(name, font, color, scale, false, cx)
}

/// The symbol at `.imageScale(.large)`, which the icons of a sidebar list have by themselves. The
/// generated table is for the medium scale: the frame here is AppKit's (whole points).
pub fn large_symbol_bitmap(name: &'static str, font: SystemFont, color: Rgba, scale: f32, cx: &App) -> Option<SymbolBitmap> {
    cached_symbol(name, font, color, scale, true, cx)
}

fn cached_symbol(name: &'static str, font: SystemFont, color: Rgba, scale: f32, large: bool, cx: &App) -> Option<SymbolBitmap> {
    let rgba8 = [
        (color.r * 255.0).round() as u8,
        (color.g * 255.0).round() as u8,
        (color.b * 255.0).round() as u8,
        (color.a * 255.0).round() as u8,
    ];
    let key: CacheKey = (name, font.size.to_bits(), font.weight, scale.to_bits(), rgba8, large);
    if let Some(cached) = CACHE.with(|cache| cache.borrow().get(&key).cloned()) {
        return cached;
    }
    let bitmap = draw_symbol(name, font, color, scale, large, cx);
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        // A symbol whose colour animates makes a new bitmap per frame: keep the cache bounded by
        // starting over when it is full.
        if cache.len() >= SYMBOL_CACHE_LIMIT {
            cache.clear();
        }
        cache.insert(key, bitmap.clone());
    });
    bitmap
}

fn draw_symbol(name: &'static str, font: SystemFont, color: Rgba, scale: f32, large: bool, cx: &App) -> Option<SymbolBitmap> {
    let base = NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(name), None)?;
    let configuration = NSImageSymbolConfiguration::configurationWithPointSize_weight_scale(
        font.size as f64,
        font.weight.ns_font_weight(),
        if large { NSImageSymbolScale::Large } else { NSImageSymbolScale::Medium },
    );
    let image = base.imageWithSymbolConfiguration(&configuration)?;
    let canvas = image.size();
    let alignment = image.alignmentRect();
    let pixels_wide = (canvas.width * scale as f64).ceil() as isize;
    let pixels_high = (canvas.height * scale as f64).ceil() as isize;
    if pixels_wide <= 0 || pixels_high <= 0 {
        return None;
    }
    let rep = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            pixels_wide,
            pixels_high,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            0,
            0,
        )
    }?;
    // The rep's size in points makes the context scale by the display scale.
    rep.setSize(NSSize::new(canvas.width, canvas.height));
    let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
    NSGraphicsContext::saveGraphicsState_class();
    NSGraphicsContext::setCurrentContext(Some(&context));
    image.drawInRect(NSRect::new(NSPoint::new(0.0, 0.0), canvas));
    context.flushGraphics();
    NSGraphicsContext::restoreGraphicsState_class();

    // Coverage → BGRA with straight alpha in the wanted colour, as a top-down 32-bit BMP (what GPUI's
    // image decoder takes without a rounding step in between).
    let row_bytes = rep.bytesPerRow() as usize;
    let data = rep.bitmapData();
    if data.is_null() {
        return None;
    }
    let (width, height) = (pixels_wide as usize, pixels_high as usize);
    let source = unsafe { std::slice::from_raw_parts(data, row_bytes * height) };
    let blue = (color.b * 255.0).round() as u8;
    let green = (color.g * 255.0).round() as u8;
    let red = (color.r * 255.0).round() as u8;
    let mut pixels = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        let row = &source[y * row_bytes..y * row_bytes + width * 4];
        for pixel in row.chunks_exact(4) {
            let coverage = pixel[3] as f32 / 255.0;
            let alpha = (coverage * color.a * 255.0).round() as u8;
            pixels.extend_from_slice(&[blue, green, red, alpha]);
        }
    }
    let image = super::bitmap::render_image(width, height, &pixels, cx)?;

    let canvas = (canvas.width as f32, canvas.height as f32);
    let (frame, frame_is_measured) = match measured_symbol_frame(name, font.size, font.weight).filter(|_| !large) {
        Some(frame) => (frame, true),
        None => ((alignment.size.width as f32, canvas.1), false),
    };
    Some(SymbolBitmap { image, canvas, frame_x_in_canvas: alignment.origin.x as f32,
        baseline_from_bottom: alignment.origin.y as f32,
        frame, frame_is_measured })
}

impl RenderOnce for SfSymbol {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Some(bitmap) = symbol_bitmap(self.name, self.font, self.color, window.scale_factor(), cx) else {
            // PORT-NOTE: SwiftUI shows nothing (an empty image) for an unknown symbol name.
            return div();
        };
        div().relative().flex_none().w(px(bitmap.frame.0)).h(px(bitmap.frame.1)).child(
            img(ImageSource::Render(bitmap.image))
                .absolute()
                .left(px(-bitmap.frame_x_in_canvas))
                .bottom(px(0.0))
                .w(px(bitmap.canvas.0))
                .h(px(bitmap.canvas.1))
                .object_fit(ObjectFit::Fill),
        )
    }
}

/// `Label(title, systemImage: symbol).font(font).foregroundStyle(color)` in its default
/// (title and icon) style on macOS.
///
/// Measured for `.body`, `.callout` and `.caption` (frames 118×18, 79.5×15.5, 50×13.5 for
/// `doc.on.doc`, `paperclip`, `trash`): the icon and the title are 8 pt apart and aligned on their
/// first baselines, the icon's baseline being `alignmentRect.origin.y` above its frame's bottom.
/// The icon keeps its own frame (no fixed icon column outside a `List` or a menu).
#[derive(IntoElement)]
pub struct SwiftLabel {
    title: gpui_kit::SharedString,
    symbol: &'static str,
    font: SystemFont,
    color: Rgba,
}

/// `Label(title, systemImage: symbol).font(font).foregroundStyle(color)`.
pub fn swift_label(
    title: impl Into<gpui_kit::SharedString>,
    symbol: &'static str,
    font: SystemFont,
    color: Rgba,
) -> SwiftLabel {
    SwiftLabel { title: title.into(), symbol, font, color }
}

/// The distance between the icon and the title of a `Label`.
pub const LABEL_SPACING: f32 = 8.0;

impl RenderOnce for SwiftLabel {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let text_width = super::swift_text::swift_text_width(&self.title, &self.font, 0.0, window);
        let text_above = self.font.first_baseline();
        let text_below = self.font.line_height() - text_above;
        let (icon_width, icon_above, icon_below) =
            match symbol_bitmap(self.symbol, self.font, self.color, window.scale_factor(), cx) {
                Some(bitmap) => {
                    (bitmap.frame.0, bitmap.frame.1 - bitmap.baseline_from_bottom, bitmap.baseline_from_bottom)
                }
                None => (0.0, 0.0, 0.0),
            };
        let above = text_above.max(icon_above);
        let below = text_below.max(icon_below);
        div()
            .relative()
            .flex_none()
            .w(px(icon_width + LABEL_SPACING + text_width))
            .h(px(above + below))
            .child(div().absolute().left(px(0.0)).top(px(above - icon_above)).child(sf_symbol(
                self.symbol,
                self.font,
                self.color,
            )))
            .child(
                div()
                    .absolute()
                    .left(px(icon_width + LABEL_SPACING))
                    .top(px(above - text_above))
                    .child(super::swift_text::swift_text(self.title, self.font, gpui_kit::Hsla::from(self.color))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_come_from_the_measured_table() {
        assert_eq!(measured_symbol_frame("doc.on.doc", 13.0, Weight::Regular), Some((16.0, 18.0)));
        assert_eq!(measured_symbol_frame("paperclip", 12.0, Weight::Regular), Some((14.0, 15.5)));
        assert_eq!(measured_symbol_frame("key.fill", 10.0, Weight::Semibold), Some((8.5, 14.5)));
        assert_eq!(measured_symbol_frame("trash", 10.0, Weight::Regular), Some((10.5, 13.0)));
        assert_eq!(measured_symbol_frame("trash", 10.25, Weight::Regular), None);
        assert_eq!(measured_symbol_frame("no.such.symbol", 10.0, Weight::Regular), None);
        assert_eq!(measured_symbol_names().count(), 80);
    }

    /// The frame's width is `NSImage.alignmentRect.width` for every symbol in the table.
    #[test]
    fn widths_equal_the_alignment_rectangle() {
        for name in ["trash", "doc.badge.plus", "cpu", "key.fill", "mic.fill", "power"] {
            for (size, weight) in [(10.0, Weight::Semibold), (12.0, Weight::Regular), (15.0, Weight::Semibold)] {
                let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(name), None)
                    .expect("symbol");
                let configuration = NSImageSymbolConfiguration::configurationWithPointSize_weight_scale(
                    size as f64,
                    weight.ns_font_weight(),
                    NSImageSymbolScale::Medium,
                );
                let image = image.imageWithSymbolConfiguration(&configuration).expect("configured");
                let frame = measured_symbol_frame(name, size, weight).expect("in the table");
                assert_eq!(image.alignmentRect().size.width as f32, frame.0, "{name} {size} {weight:?}");
            }
        }
    }
}
