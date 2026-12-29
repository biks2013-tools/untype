//! Pictures made ready for a model: upright, at most 2000×2000 and 4.5 MB of
//! base64, in a format every provider takes (ImageIO).

use agent_rustlib::entry::Picture;
use base64::Engine as _;
use objc2::rc::autoreleasepool;
use objc2_core_foundation::{CFBoolean, CFData, CFDictionary, CFMutableData, CFNumber, CFRetained, CFString, CFType};
use objc2_core_graphics::CGImage;
use objc2_image_io::{
    CGImageDestination, CGImageSource, kCGImageDestinationLossyCompressionQuality, kCGImagePropertyOrientation,
    kCGImageSourceCreateThumbnailFromImageAlways, kCGImageSourceCreateThumbnailWithTransform,
    kCGImageSourceThumbnailMaxPixelSize,
};

const MAX_SIDE: usize = 2000;
const MAX_BASE64: usize = 4_718_592;
/// Tried in order when the PNG is too large.
const JPEG_QUALITIES: [f64; 4] = [0.8, 0.7, 0.55, 0.4];

/// What the bytes are, whatever the file is called. Only the formats that
/// every provider takes as they are.
fn media_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

fn picture(media_type: &str, bytes: &[u8]) -> Option<Picture> {
    if bytes.len().div_ceil(3) * 4 > MAX_BASE64 {
        return None;
    }
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    Some(Picture { media_type: media_type.to_string(), data })
}

fn encoded(image: &CGImage, kind: &str, quality: Option<f64>) -> Option<Vec<u8>> {
    // SAFETY: the option's value is a number, as it must be; the data
    // outlives the destination.
    unsafe {
        let data = CFMutableData::new(None, 0)?;
        let destination = CGImageDestination::with_data(&data, &CFString::from_str(kind), 1, None)?;
        let options = quality.map(|quality| {
            let quality = CFNumber::new_f64(quality);
            CFDictionary::<CFString, CFType>::from_slices(&[kCGImageDestinationLossyCompressionQuality], &[&quality])
        });
        destination.add_image(image, options.as_ref().map(|options| options.as_opaque()));
        destination.finalize().then(|| data.to_vec())
    }
}

/// The picture upright and at most `side` pixels wide and high.
fn scaled(source: &CGImageSource, side: usize) -> Option<CFRetained<CGImage>> {
    let yes: &CFType = CFBoolean::new(true);
    let side = CFNumber::new_i64(side as i64);
    // SAFETY: each option has a value of the type it must have.
    unsafe {
        let options = CFDictionary::<CFString, CFType>::from_slices(
            &[
                kCGImageSourceCreateThumbnailFromImageAlways,
                kCGImageSourceCreateThumbnailWithTransform,
                kCGImageSourceThumbnailMaxPixelSize,
            ],
            &[yes, yes, &side],
        );
        source.thumbnail_at_index(0, Some(options.as_opaque()))
    }
}

/// `None` when the bytes are no picture the system can read.
pub fn prepare(bytes: &[u8]) -> Option<Picture> {
    autoreleasepool(|_| {
        // SAFETY: plain reads of a source made here and used on this thread.
        let (source, image, orientation) = unsafe {
            let source = CGImageSource::with_data(&CFData::from_bytes(bytes), None)?;
            // Decoded also when it is sent as it is: a damaged file is an
            // error here, not a picture the provider refuses for ever after.
            let image = source.image_at_index(0, None)?;
            let orientation = source
                .properties_at_index(0, None)
                .and_then(|properties| {
                    let properties = properties.cast_unchecked::<CFString, CFType>();
                    properties.get(kCGImagePropertyOrientation)?.downcast::<CFNumber>().ok()?.as_i64()
                })
                .unwrap_or(1);
            (source, image, orientation)
        };
        let (width, height) = (CGImage::width(Some(&image)), CGImage::height(Some(&image)));
        let kind = media_type(bytes);
        if let Some(kind) = kind
            && orientation == 1
            && width <= MAX_SIDE
            && height <= MAX_SIDE
            && let Some(picture) = picture(kind, bytes)
        {
            return Some(picture);
        }
        let png = |image: &CGImage| encoded(image, "public.png", None).and_then(|png| picture("image/png", &png));
        let jpeg = |image: &CGImage| {
            JPEG_QUALITIES
                .iter()
                .find_map(|quality| picture("image/jpeg", &encoded(image, "public.jpeg", Some(*quality))?))
        };
        let mut side = width.max(height).min(MAX_SIDE);
        while side > 0 {
            let image = scaled(&source, side)?;
            // A photograph stays one: its PNG would be many times larger.
            let found = if kind == Some("image/jpeg") {
                jpeg(&image).or_else(|| png(&image))
            } else {
                png(&image).or_else(|| jpeg(&image))
            };
            if found.is_some() {
                return found;
            }
            side = side * 3 / 4;
        }
        None
    })
}
