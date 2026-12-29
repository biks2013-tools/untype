//! Bitmaps computed on the CPU, shown as GPUI images (SF Symbols, knocked-out shadows).

use std::sync::Arc;

use gpui_kit::{App, Image, ImageFormat, RenderImage};

/// A GPUI image from `width` × `height` pixels of straight-alpha BGRA, top row first.
///
/// `RenderImage::new` takes frames of the `image` crate, which is not a dependency of this
/// workspace; the pixels are therefore wrapped in a 32-bit top-down BMP (BITMAPV4HEADER with
/// channel masks), which GPUI's decoder reads without resampling or colour conversion.
pub fn render_image(width: usize, height: usize, bgra: &[u8], cx: &App) -> Option<Arc<RenderImage>> {
    debug_assert_eq!(bgra.len(), width * height * 4);
    let pixel_bytes = (width * height * 4) as u32;
    let mut bmp = Vec::with_capacity(14 + 108 + bgra.len());
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&(14 + 108 + pixel_bytes).to_le_bytes());
    bmp.extend_from_slice(&[0; 4]);
    bmp.extend_from_slice(&(14u32 + 108).to_le_bytes());
    bmp.extend_from_slice(&108u32.to_le_bytes()); // BITMAPV4HEADER
    bmp.extend_from_slice(&(width as i32).to_le_bytes());
    bmp.extend_from_slice(&(-(height as i32)).to_le_bytes()); // top-down
    bmp.extend_from_slice(&1u16.to_le_bytes());
    bmp.extend_from_slice(&32u16.to_le_bytes());
    bmp.extend_from_slice(&3u32.to_le_bytes()); // BI_BITFIELDS
    bmp.extend_from_slice(&pixel_bytes.to_le_bytes());
    bmp.extend_from_slice(&2835u32.to_le_bytes());
    bmp.extend_from_slice(&2835u32.to_le_bytes());
    bmp.extend_from_slice(&[0; 8]);
    bmp.extend_from_slice(&0x00FF_0000u32.to_le_bytes());
    bmp.extend_from_slice(&0x0000_FF00u32.to_le_bytes());
    bmp.extend_from_slice(&0x0000_00FFu32.to_le_bytes());
    bmp.extend_from_slice(&0xFF00_0000u32.to_le_bytes());
    bmp.extend_from_slice(b"BGRs"); // LCS_sRGB
    bmp.extend_from_slice(&[0; 48]);
    bmp.extend_from_slice(bgra);
    Image::from_bytes(ImageFormat::Bmp, bmp).to_image_data(cx.svg_renderer()).ok()
}
