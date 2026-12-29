//! Port of Sources/UntypeMac/WindowScreenshotCapture.swift

use std::sync::Mutex;

use block2::RcBlock;
use libc::pid_t;
use objc2::rc::{Retained, autoreleasepool};
use objc2::AnyThread;
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSPasteboard, NSPasteboardTypePNG, NSPasteboardTypeTIFF,
};
use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFString, CFType, CGFloat};
use objc2_core_graphics::{
    CGImage, CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess, CGWindowID, CGWindowListCopyWindowInfo,
    CGWindowListOption, kCGNullWindowID, kCGWindowBounds, kCGWindowLayer, kCGWindowNumber, kCGWindowOwnerPID,
};
use objc2_foundation::{NSData, NSDictionary, NSError};
use objc2_screen_capture_kit::{
    SCContentFilter, SCScreenshotManager, SCShareableContent, SCStreamConfiguration, SCWindow,
};
use tokio::sync::oneshot;
use untype_core::llm_refiners::LLMImageAttachment;

use crate::untype_turn_context::WindowScreenshot;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct WindowScreenshotError {
    pub message: String,
}

impl WindowScreenshotError {
    pub fn new(message: impl Into<String>) -> Self {
        Self { message: message.into() }
    }
}

/// Captures the front window of an app (the Screenshot operator) with
/// ScreenCaptureKit. Only that window is captured, never what overlaps it
/// (untype's overlay or pop-up). Needs the Screen Recording permission.
pub enum WindowScreenshotCapture {}

/// An object handed from ScreenCaptureKit's queue to the task that waits.
struct Handed<T>(T);

// SAFETY: used for SCWindow and CGImage only, which do not change once they
// are made and are read by one thread at a time.
unsafe impl<T> Send for Handed<T> {}

impl<T> Handed<T> {
    fn into_inner(self) -> T {
        self.0
    }
}

/// What a completion handler gave: the value or the description of the error.
type Answer<T> = Result<T, String>;

/// Takes the one answer a completion handler gives.
struct Reply<T>(Mutex<Option<oneshot::Sender<Answer<T>>>>);

impl<T> Reply<T> {
    fn new() -> (Self, oneshot::Receiver<Answer<T>>) {
        let (sender, receiver) = oneshot::channel();
        (Self(Mutex::new(Some(sender))), receiver)
    }

    fn send(&self, answer: Answer<T>) {
        if let Some(sender) = self.0.lock().ok().and_then(|mut sender| sender.take()) {
            let _ = sender.send(answer);
        }
    }
}

async fn wait<T>(receiver: oneshot::Receiver<Answer<T>>) -> Answer<T> {
    receiver.await.unwrap_or_else(|_| Err("no answer".to_string()))
}

/// # Safety
/// `error` is null or a valid error.
unsafe fn describe(error: *mut NSError) -> String {
    // SAFETY: see above.
    unsafe { error.as_ref() }.map(|error| error.localizedDescription().to_string()).unwrap_or_default()
}

impl WindowScreenshotCapture {
    /// Longest side of the image sent, in pixels. Claude reads images up to
    /// this size without downscaling them; window text stays legible.
    pub const MAX_LONG_EDGE: i64 = 1568;

    pub async fn capture(pid: pid_t, app_name: &str) -> Result<WindowScreenshot, WindowScreenshotError> {
        if !CGPreflightScreenCaptureAccess() {
            // Shows the system prompt the first time; the grant takes effect
            // after untype is reopened.
            CGRequestScreenCaptureAccess();
            return Err(WindowScreenshotError::new(
                "Screen Recording permission is missing: allow untype in System Settings → Privacy & Security → Screen & System Audio Recording, then quit and reopen untype.",
            ));
        }
        let Some(window_id) = autoreleasepool(|_| front_window_id(pid)) else {
            return Err(WindowScreenshotError::new(format!("{app_name} has no window on screen to capture.")));
        };
        let window = wait(find_window(window_id)).await.map_err(|error| {
            WindowScreenshotError::new(format!("Could not list the windows on screen: {error}"))
        })?;
        let Some(window) = window else {
            return Err(WindowScreenshotError::new(format!(
                "The window of {app_name} is not available for capture."
            )));
        };
        let image = wait(capture_image(window)).await.map_err(|error| {
            WindowScreenshotError::new(format!("Could not capture the window of {app_name}: {error}"))
        })?;
        autoreleasepool(|_| {
            let image = image.into_inner();
            let rep = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &image);
            // SAFETY: no properties, so none of a wrong type.
            let png = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) };
            let Some(png) = png else {
                return Err(WindowScreenshotError::new(format!(
                    "Could not encode the screenshot of {app_name} as PNG."
                )));
            };
            Ok(WindowScreenshot::new(
                LLMImageAttachment::new(
                    png.to_vec(),
                    "image/png",
                    CGImage::width(Some(&image)) as i64,
                    CGImage::height(Some(&image)) as i64,
                ),
                app_name,
            ))
        })
    }

    /// Puts the screenshot on the clipboard (PNG and TIFF), so what was sent
    /// can be pasted and inspected.
    pub fn copy_to_clipboard(screenshot: &WindowScreenshot) -> Result<(), WindowScreenshotError> {
        autoreleasepool(|_| {
            let png = NSData::with_bytes(&screenshot.image.data);
            let tiff = NSBitmapImageRep::initWithData(NSBitmapImageRep::alloc(), &png)
                .and_then(|rep| rep.TIFFRepresentation())
                .ok_or_else(|| WindowScreenshotError::new("Could not decode the screenshot for the clipboard."))?;
            let pasteboard = NSPasteboard::generalPasteboard();
            pasteboard.clearContents();
            // SAFETY: two constants of AppKit.
            let (png_type, tiff_type) = unsafe { (NSPasteboardTypePNG, NSPasteboardTypeTIFF) };
            if !pasteboard.setData_forType(Some(&png), png_type) || !pasteboard.setData_forType(Some(&tiff), tiff_type)
            {
                return Err(WindowScreenshotError::new("Could not write the screenshot to the clipboard."));
            }
            Ok(())
        })
    }
}

/// `SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)`
/// and the window with this identifier in it.
fn find_window(window_id: CGWindowID) -> oneshot::Receiver<Answer<Option<Handed<Retained<SCWindow>>>>> {
    let (reply, receiver) = Reply::new();
    let handler = RcBlock::new(move |content: *mut SCShareableContent, error: *mut NSError| {
        // SAFETY: ScreenCaptureKit gives a valid content or a valid error.
        reply.send(unsafe {
            match content.as_ref() {
                Some(content) => {
                    Ok(content.windows().iter().find(|window| window.windowID() == window_id).map(Handed))
                }
                None => Err(describe(error)),
            }
        });
    });
    // SAFETY: the handler takes what the method documents; the method copies it.
    unsafe {
        SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(
            true, true, &handler,
        );
    }
    receiver
}

/// `SCScreenshotManager.captureImage(contentFilter:configuration:)` of this
/// window alone, at most `MAX_LONG_EDGE` pixels long.
fn capture_image(window: Handed<Retained<SCWindow>>) -> oneshot::Receiver<Answer<Handed<CFRetained<CGImage>>>> {
    let (reply, receiver) = Reply::new();
    let handler = RcBlock::new(move |image: *mut CGImage, error: *mut NSError| {
        // SAFETY: ScreenCaptureKit gives a valid image or a valid error.
        reply.send(unsafe {
            match image.as_ref() {
                Some(image) => Ok(Handed(objc2_core_foundation::Type::retain(image))),
                None => Err(describe(error)),
            }
        });
    });
    autoreleasepool(|_| {
        // SAFETY: plain values on objects made here; the method copies the handler.
        unsafe {
            let filter =
                SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), &window.into_inner());
            let configuration = SCStreamConfiguration::new();
            let scale = CGFloat::from(filter.pointPixelScale());
            let content = filter.contentRect().size;
            let (width, height) = fitted_size(content.width.abs() * scale, content.height.abs() * scale);
            configuration.setWidth(width);
            configuration.setHeight(height);
            configuration.setShowsCursor(false);
            configuration.setIgnoreShadowsSingleWindow(true);
            SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(
                &filter,
                &configuration,
                Some(&handler),
            );
        }
    });
    receiver
}

/// The size in pixels scaled down, never up, so that the longer side is at
/// most `MAX_LONG_EDGE`.
#[doc(hidden)]
pub fn fitted_size(pixel_width: CGFloat, pixel_height: CGFloat) -> (usize, usize) {
    let fit = (WindowScreenshotCapture::MAX_LONG_EDGE as CGFloat / pixel_width.max(pixel_height).max(1.0)).min(1.0);
    (((pixel_width * fit).round() as usize).max(1), ((pixel_height * fit).round() as usize).max(1))
}

/// The front-most normal window of `pid` (the window list is ordered
/// front to back).
fn front_window_id(pid: pid_t) -> Option<CGWindowID> {
    let options = CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    let list = CGWindowListCopyWindowInfo(options, kCGNullWindowID)?;
    // SAFETY: the list holds one dictionary with string keys per window; the
    // keys are constants of CoreGraphics.
    let (list, owner_key, layer_key, number_key, bounds_key) = unsafe {
        (
            list.cast_unchecked::<CFDictionary<CFString, CFType>>(),
            kCGWindowOwnerPID,
            kCGWindowLayer,
            kCGWindowNumber,
            kCGWindowBounds,
        )
    };
    let integer = |info: &CFDictionary<CFString, CFType>, key: &CFString| {
        info.get(key)?.downcast_ref::<CFNumber>()?.as_i64()
    };
    for info in list.iter() {
        if integer(&info, owner_key) != Some(i64::from(pid)) || integer(&info, layer_key) != Some(0) {
            continue;
        }
        let Some(number) = integer(&info, number_key).and_then(|number| CGWindowID::try_from(number).ok()) else {
            continue;
        };
        if let Some(bounds) = info.get(bounds_key).and_then(|bounds| bounds.downcast::<CFDictionary>().ok()) {
            // SAFETY: the bounds are a dictionary of numbers by name.
            let bounds = unsafe { bounds.cast_unchecked::<CFString, CFType>() };
            let side = |name: &str| {
                bounds
                    .get(&CFString::from_str(name))
                    .and_then(|side| side.downcast_ref::<CFNumber>().and_then(CFNumber::as_f64))
                    .unwrap_or(0.0)
            };
            if side("Width") < 50.0 || side("Height") < 50.0 {
                continue;
            }
        }
        return Some(number);
    }
    None
}
