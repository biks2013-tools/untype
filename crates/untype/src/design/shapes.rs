//! SwiftUI shapes, strokes, shadows and gradients as GPUI styles.
//!
//! Port of the shape vocabulary the Swift UI uses: `Capsule(style: .continuous)`,
//! `RoundedRectangle(cornerRadius:style: .continuous)`, `Circle()`, `.strokeBorder(_:)`,
//! `.stroke(_:lineWidth:)`, `.shadow(color:radius:x:y:)` and `LinearGradient(colors:startPoint:endPoint:)`.
//!
//! GPUI's own corners are circular arcs. A SwiftUI `.continuous` corner (a squircle) is drawn here
//! as a path with the exact curve SwiftUI uses, see [`continuous_rounded_rect`].

use gpui_kit::{
    App, Bounds, IntoElement, PathBuilder, RenderOnce, Styled, Window, canvas,
};
use gpui_kit::{Background, BoxShadow, Hsla, Pixels, Rgba, linear_color_stop, linear_gradient, point, px};

/// `Capsule()`: the corner radius is half the shorter side; any large radius gives that in GPUI.
pub const CAPSULE_RADIUS: Pixels = px(9999.0);

/// Converts for GPUI's style methods.
pub fn to_hsla(color: Rgba) -> Hsla {
    color.into()
}

/// `.shadow(color:radius:x:y:)`.
///
/// Measured on the gallery captures by fitting a Gaussian to the shadow of the record button
/// (`radius: 10`, scale 2): SwiftUI's shadow has a standard deviation of 19.9 px = the radius in
/// points; GPUI's shader uses `blur_radius` as the standard deviation as well (fitted 9.9 px for
/// `blur_radius` 5 pt), so the radius is passed through unchanged.
pub fn swift_shadow(color: Rgba, radius: f32, x: f32, y: f32) -> BoxShadow {
    swift_shadow_spread(color, radius, x, y, 0.0)
}

/// As [`swift_shadow`], for a shape that is `spread` points larger than the element on every side.
pub fn swift_shadow_spread(color: Rgba, radius: f32, x: f32, y: f32, spread: f32) -> BoxShadow {
    BoxShadow {
        color: to_hsla(color),
        offset: point(px(x), px(y)),
        blur_radius: px(radius),
        spread_radius: px(spread),
        inset: false,
    }
}

/// `UnitPoint` (the cases the UI uses).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum UnitPoint {
    TopLeading,
    Top,
    Bottom,
    BottomTrailing,
    Leading,
    Trailing,
}

impl UnitPoint {
    fn xy(self) -> (f32, f32) {
        match self {
            UnitPoint::TopLeading => (0.0, 0.0),
            UnitPoint::Top => (0.5, 0.0),
            UnitPoint::Bottom => (0.5, 1.0),
            UnitPoint::BottomTrailing => (1.0, 1.0),
            UnitPoint::Leading => (0.0, 0.5),
            UnitPoint::Trailing => (1.0, 0.5),
        }
    }
}

/// `LinearGradient(colors: [from, to], startPoint:, endPoint:)` filling a `width` × `height` shape.
///
/// GPUI takes a CSS angle (0° = towards the top, clockwise). For the unit points the UI uses the
/// CSS gradient line of that angle has the same length and end colours as SwiftUI's.
pub fn swift_linear_gradient(
    from: Rgba,
    to: Rgba,
    start: UnitPoint,
    end: UnitPoint,
    width: f32,
    height: f32,
) -> Background {
    let (sx, sy) = start.xy();
    let (ex, ey) = end.xy();
    let dx = (ex - sx) * width;
    let dy = (ey - sy) * height;
    let angle = dx.atan2(-dy).to_degrees().rem_euclid(360.0);
    linear_gradient(angle, linear_color_stop(to_hsla(from), 0.0), linear_color_stop(to_hsla(to), 1.0))
}

/// Linear interpolation of two colours (for animated colour changes).
pub fn mix(from: Rgba, to: Rgba, t: f32) -> Rgba {
    Rgba {
        r: from.r + (to.r - from.r) * t,
        g: from.g + (to.g - from.g) * t,
        b: from.b + (to.b - from.b) * t,
        a: from.a + (to.a - from.a) * t,
    }
}

/// The outline of `RoundedRectangle(cornerRadius: radius, style: .continuous)` in `bounds`.
///
/// The curve is SwiftUI's own, read from `RoundedRectangle(…).path(in:)`: each corner is three cubic
/// Béziers that start 1.528665 radii from the corner. When a side is shorter than two such
/// lengths, the radius is first limited to half the shorter side, and on a side where the curve
/// still does not fit, its start and first two control points move linearly towards (1, 0.96,
/// 0.82) radii, the values at a side of exactly two radii. Checked against SwiftUI's path for
/// 100×100 r 10, 52×52 r 14.56, 100×40 r 14, 64×40 r 16 and 64×40 r 999 (all coordinates equal to
/// four decimals).
pub fn continuous_rounded_rect(builder: &mut PathBuilder, bounds: Bounds<Pixels>, radius: f32) {
    let (x0, y0) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let r = radius.min(w / 2.0).min(h / 2.0).max(0.0);
    let side = |available: f32| -> (f32, f32, f32) {
        let excess = (1.528_665 * r - available).max(0.0);
        (
            1.528_665 * r - excess,
            1.088_492_96 * r - 0.243_052 * excess,
            0.868_406_94 * r - 0.091_564 * excess,
        )
    };
    let (sx, c1x, c2x) = side(w / 2.0);
    let (sy, c1y, c2y) = side(h / 2.0);
    let (m1, m2) = (0.631_493_79 * r, 0.074_911_39 * r);
    let (k1, k2) = (0.372_823_83 * r, 0.169_059_56 * r);
    let p = |x: f32, y: f32| point(px(x0 + x), px(y0 + y));
    builder.move_to(p(sx, 0.0));
    // top right
    builder.line_to(p(w - sx, 0.0));
    builder.cubic_bezier_to(p(w - m1, m2), p(w - c1x, 0.0), p(w - c2x, 0.0));
    builder.cubic_bezier_to(p(w - m2, m1), p(w - k1, k2), p(w - k2, k1));
    builder.cubic_bezier_to(p(w, sy), p(w, c2y), p(w, c1y));
    // bottom right
    builder.line_to(p(w, h - sy));
    builder.cubic_bezier_to(p(w - m2, h - m1), p(w, h - c1y), p(w, h - c2y));
    builder.cubic_bezier_to(p(w - m1, h - m2), p(w - k2, h - k1), p(w - k1, h - k2));
    builder.cubic_bezier_to(p(w - sx, h), p(w - c2x, h), p(w - c1x, h));
    // bottom left
    builder.line_to(p(sx, h));
    builder.cubic_bezier_to(p(m1, h - m2), p(c1x, h), p(c2x, h));
    builder.cubic_bezier_to(p(m2, h - m1), p(k1, h - k2), p(k2, h - k1));
    builder.cubic_bezier_to(p(0.0, h - sy), p(0.0, h - c2y), p(0.0, h - c1y));
    // top left
    builder.line_to(p(0.0, sy));
    builder.cubic_bezier_to(p(m2, m1), p(0.0, c1y), p(0.0, c2y));
    builder.cubic_bezier_to(p(m1, m2), p(k2, k1), p(k1, k2));
    builder.cubic_bezier_to(p(sx, 0.0), p(c2x, 0.0), p(c1x, 0.0));
    builder.close();
}

/// The outline of `RoundedRectangle(cornerRadius: radius)` (circular corners) in `bounds`, for
/// shapes whose edges do not lie on device pixels: SwiftUI draws a shape at its exact fractional
/// frame, where a GPUI `div` is snapped to whole pixels.
pub fn circular_rounded_rect(builder: &mut PathBuilder, bounds: Bounds<Pixels>, radius: f32) {
    let (x0, y0) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let r = radius.min(w / 2.0).min(h / 2.0).max(0.0);
    // A quarter circle as one cubic Bézier.
    let k = r * 0.552_284_75;
    let p = |x: f32, y: f32| point(px(x0 + x), px(y0 + y));
    builder.move_to(p(r, 0.0));
    builder.line_to(p(w - r, 0.0));
    builder.cubic_bezier_to(p(w, r), p(w - r + k, 0.0), p(w, r - k));
    builder.line_to(p(w, h - r));
    builder.cubic_bezier_to(p(w - r, h), p(w, h - r + k), p(w - r + k, h));
    builder.line_to(p(r, h));
    builder.cubic_bezier_to(p(0.0, h - r), p(r - k, h), p(0.0, h - r + k));
    builder.line_to(p(0.0, r));
    builder.cubic_bezier_to(p(r, 0.0), p(0.0, r - k), p(r - k, 0.0));
    builder.close();
}

/// `RoundedRectangle(cornerRadius:style: .continuous)` with a fill and/or a `strokeBorder`, as a
/// layer that covers its (positioned) parent: add it as the first child of a `relative()` element.
#[derive(IntoElement)]
pub struct ContinuousRoundedRectangle {
    radius: f32,
    fill: Option<Background>,
    stroke_border: Option<(Rgba, f32)>,
}

/// `RoundedRectangle(cornerRadius: radius, style: .continuous)`; with `CAPSULE_RADIUS` it is
/// `Capsule(style: .continuous)`.
pub fn continuous_rounded_rectangle(radius: f32) -> ContinuousRoundedRectangle {
    ContinuousRoundedRectangle { radius, fill: None, stroke_border: None }
}

impl ContinuousRoundedRectangle {
    /// `.fill(_:)`.
    pub fn fill(mut self, fill: impl Into<Background>) -> Self {
        self.fill = Some(fill.into());
        self
    }

    /// `.strokeBorder(color, lineWidth: width)`: the stroke lies inside the shape.
    pub fn stroke_border(mut self, color: Rgba, width: f32) -> Self {
        self.stroke_border = Some((color, width));
        self
    }
}

impl RenderOnce for ContinuousRoundedRectangle {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let ContinuousRoundedRectangle { radius, fill, stroke_border } = self;
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                if let Some(fill) = fill {
                    let mut builder = PathBuilder::fill();
                    continuous_rounded_rect(&mut builder, bounds, radius);
                    if let Ok(path) = builder.build() {
                        window.paint_path(path, fill);
                    }
                }
                if let Some((color, width)) = stroke_border {
                    // `strokeBorder` strokes the shape inset by half the line width.
                    let inset = width / 2.0;
                    let inner = Bounds::new(
                        point(bounds.origin.x + px(inset), bounds.origin.y + px(inset)),
                        gpui_kit::size(bounds.size.width - px(width), bounds.size.height - px(width)),
                    );
                    let limit = f32::from(bounds.size.width).min(f32::from(bounds.size.height)) / 2.0;
                    let mut builder = PathBuilder::stroke(px(width));
                    continuous_rounded_rect(&mut builder, inner, radius.min(limit) - inset);
                    if let Ok(path) = builder.build() {
                        window.paint_path(path, to_hsla(color));
                    }
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }
}

/// The root of a window's content, with SwiftUI's pixel rounding.
///
/// Both toolkits snap every element's edges to device pixels. An edge that falls exactly between
/// two pixels (a 13-pt text centred in a 14.5-pt row at scale 2, a 48.5-pt box centred in 96 pt)
/// goes to the right/lower pixel in SwiftUI and to the left/upper one in GPUI (measured on the
/// gallery: status pill with `key.fill`, the centred material boxes; GPUI: "midpoints are rounded
/// toward zero", gpui/src/taffy.rs). GPUI rounds absolute positions, so moving the whole content by
/// a few thousandths of a device pixel turns every such tie SwiftUI's way and changes nothing else.
/// Put the window's content inside this element.
pub fn swiftui_pixel_rounding() -> gpui_kit::Div {
    // A relative offset is resolved by the layout engine and so is not pre-rounded like a length
    // in points: 0.000001 of a 300…3000-pt window is 0.0006…0.006 device pixels at scale 2.
    gpui_kit::div()
        .relative()
        .left(gpui_kit::relative(PIXEL_TIE_BIAS))
        .top(gpui_kit::relative(PIXEL_TIE_BIAS))
        .size_full()
}

const PIXEL_TIE_BIAS: f32 = 0.000_001;

/// `.shadow(color:radius:x:y:)` of an opaque rounded shape that is drawn with reduced opacity (the
/// label of a pressed or disabled plain button): the shadow outside the shape, nothing under it.
///
/// Measured (scratch test with `.opacity(0.5)` inside and outside `.shadow`, and a disabled plain
/// button): SwiftUI composes each drawn shape together with its own shadow and applies the opacity
/// to the pair, so the shadow never shows through the shape that casts it — inside the capsule the
/// pixels equal those of the same capsule without a shadow, outside the shadow has `opacity` times
/// its strength. GPUI paints a box shadow under the whole element, where a translucent fill lets it
/// through, so this case is drawn from a computed bitmap instead. Give `color` with the opacity
/// already applied. The element covers its positioned parent (plus the shadow's reach).
#[derive(IntoElement)]
pub struct OutsideShadow {
    color: Rgba,
    radius: f32,
    x: f32,
    y: f32,
    corner_radius: f32,
}

/// See [`OutsideShadow`]. `corner_radius` is the (circular) corner radius of the casting shape;
/// `CAPSULE_RADIUS` for a capsule.
pub fn outside_shadow(color: Rgba, radius: f32, x: f32, y: f32, corner_radius: Pixels) -> OutsideShadow {
    OutsideShadow { color, radius, x, y, corner_radius: f32::from(corner_radius) }
}

type OutsideShadowKey = ([u32; 7], [u8; 4]);

/// The most shadow bitmaps kept; the cache is emptied when it would grow past this.
const OUTSIDE_SHADOW_CACHE_LIMIT: usize = 128;

thread_local! {
    static OUTSIDE_SHADOWS: std::cell::RefCell<std::collections::HashMap<OutsideShadowKey, Option<std::sync::Arc<gpui_kit::RenderImage>>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

impl RenderOnce for OutsideShadow {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let OutsideShadow { color, radius, x, y, corner_radius } = self;
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let scale = window.scale_factor();
                let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let rgba8 = [
                    (color.r * 255.0).round() as u8,
                    (color.g * 255.0).round() as u8,
                    (color.b * 255.0).round() as u8,
                    (color.a * 255.0).round() as u8,
                ];
                let key: OutsideShadowKey = (
                    [w, h, radius, x, y, corner_radius, scale].map(f32::to_bits),
                    rgba8,
                );
                // The reach of the blur (3 standard deviations) plus the offset, in whole points.
                let margin = (3.0 * radius).ceil() + x.abs().max(y.abs()).ceil();
                let image = OUTSIDE_SHADOWS.with(|cache| cache.borrow().get(&key).cloned()).unwrap_or_else(|| {
                    let image = outside_shadow_image(w, h, corner_radius, radius, x, y, color, margin, scale, cx);
                    OUTSIDE_SHADOWS.with(|cache| {
                        let mut cache = cache.borrow_mut();
                        // A shadow whose colour animates makes a new bitmap per frame: keep the
                        // cache bounded by starting over when it is full.
                        if cache.len() >= OUTSIDE_SHADOW_CACHE_LIMIT {
                            cache.clear();
                        }
                        cache.insert(key, image.clone());
                    });
                    image
                });
                if let Some(image) = image {
                    let target = Bounds::new(
                        point(bounds.origin.x - px(margin), bounds.origin.y - px(margin)),
                        gpui_kit::size(px(w + 2.0 * margin), px(h + 2.0 * margin)),
                    );
                    let _ = window.paint_image(target, target, gpui_kit::Corners::default(), image, 0, false);
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }
}

#[allow(clippy::too_many_arguments)]
fn outside_shadow_image(
    w: f32,
    h: f32,
    corner_radius: f32,
    sigma: f32,
    dx: f32,
    dy: f32,
    color: Rgba,
    margin: f32,
    scale: f32,
    cx: &App,
) -> Option<std::sync::Arc<gpui_kit::RenderImage>> {
    let width = ((w + 2.0 * margin) * scale).round() as usize;
    let height = ((h + 2.0 * margin) * scale).round() as usize;
    if width == 0 || height == 0 || width * height > 16_000_000 {
        return None;
    }
    // Coverage of the rounded rectangle, in device pixels, from its signed distance.
    let (bw, bh) = (w * scale, h * scale);
    let r = (corner_radius * scale).min(bw / 2.0).min(bh / 2.0);
    let origin = margin * scale;
    let coverage = |px_x: f32, px_y: f32| -> f32 {
        let qx = (px_x - origin - bw / 2.0).abs() - (bw / 2.0 - r);
        let qy = (px_y - origin - bh / 2.0).abs() - (bh / 2.0 - r);
        let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
        let distance = outside + qx.max(qy).min(0.0) - r;
        (0.5 - distance).clamp(0.0, 1.0)
    };
    let mut mask = vec![0f32; width * height];
    for y in 0..height {
        for x in 0..width {
            mask[y * width + x] = coverage(x as f32 + 0.5, y as f32 + 0.5);
        }
    }
    // Gaussian blur, separable.
    let sigma_px = (sigma * scale).max(0.01);
    let reach = (3.0 * sigma_px).ceil() as isize;
    let kernel: Vec<f32> = (-reach..=reach).map(|i| (-(i as f32).powi(2) / (2.0 * sigma_px * sigma_px)).exp()).collect();
    let total: f32 = kernel.iter().sum();
    let mut pass = vec![0f32; width * height];
    for y in 0..height {
        for x in 0..width {
            let mut sum = 0.0;
            for (k, weight) in kernel.iter().enumerate() {
                let sx = x as isize + k as isize - reach;
                if sx >= 0 && (sx as usize) < width {
                    sum += mask[y * width + sx as usize] * weight;
                }
            }
            pass[y * width + x] = sum / total;
        }
    }
    let mut blurred = vec![0f32; width * height];
    for y in 0..height {
        for x in 0..width {
            let mut sum = 0.0;
            for (k, weight) in kernel.iter().enumerate() {
                let sy = y as isize + k as isize - reach;
                if sy >= 0 && (sy as usize) < height {
                    sum += pass[sy as usize * width + x] * weight;
                }
            }
            blurred[y * width + x] = sum / total;
        }
    }
    let (shift_x, shift_y) = ((dx * scale).round() as isize, (dy * scale).round() as isize);
    let (blue, green, red) =
        ((color.b * 255.0).round() as u8, (color.g * 255.0).round() as u8, (color.r * 255.0).round() as u8);
    let mut pixels = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for x in 0..width {
            let (sx, sy) = (x as isize - shift_x, y as isize - shift_y);
            let shadow = if sx >= 0 && sy >= 0 && (sx as usize) < width && (sy as usize) < height {
                blurred[sy as usize * width + sx as usize]
            } else {
                0.0
            };
            let alpha = shadow * (1.0 - mask[y * width + x]) * color.a;
            pixels.extend_from_slice(&[blue, green, red, (alpha * 255.0).round() as u8]);
        }
    }
    super::bitmap::render_image(width, height, &pixels, cx)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The CSS angle that stands for SwiftUI's start and end points.
    #[test]
    fn gradient_angles() {
        // top → bottom is 180° in CSS; topLeading → bottomTrailing of a square is 135°.
        let vertical = swift_linear_gradient(crate::design::WHITE, crate::design::BLACK, UnitPoint::Top, UnitPoint::Bottom, 10.0, 30.0);
        let diagonal =
            swift_linear_gradient(crate::design::WHITE, crate::design::BLACK, UnitPoint::TopLeading, UnitPoint::BottomTrailing, 24.0, 24.0);
        assert_eq!(format!("{vertical:?}"), format!("{:?}", linear_gradient(180.0, linear_color_stop(to_hsla(crate::design::WHITE), 0.0), linear_color_stop(to_hsla(crate::design::BLACK), 1.0))));
        assert_eq!(format!("{diagonal:?}"), format!("{:?}", linear_gradient(135.0, linear_color_stop(to_hsla(crate::design::WHITE), 0.0), linear_color_stop(to_hsla(crate::design::BLACK), 1.0))));
    }

    #[test]
    fn mix_is_linear() {
        let mixed = mix(crate::design::BLACK, crate::design::WHITE, 0.25);
        assert_eq!((mixed.r, mixed.g, mixed.b, mixed.a), (0.25, 0.25, 0.25, 1.0));
    }
}
