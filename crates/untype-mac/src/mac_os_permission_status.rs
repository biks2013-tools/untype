//! Port of Sources/UntypeMac/MacOSPermissionStatus.swift

use objc2_application_services::AXIsProcessTrusted;
use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeAudio};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UntypePermissionStatus {
    pub microphone: String,
    pub accessibility: String,
}

impl UntypePermissionStatus {
    pub fn new(microphone: impl Into<String>, accessibility: impl Into<String>) -> Self {
        Self { microphone: microphone.into(), accessibility: accessibility.into() }
    }

    pub fn current() -> Self {
        // SAFETY: both calls only read the state of the permissions; the
        // media type is AVFoundation's own constant for audio.
        let (status, trusted) = unsafe {
            let status = AVMediaTypeAudio.map(|audio| AVCaptureDevice::authorizationStatusForMediaType(audio));
            (status, AXIsProcessTrusted())
        };
        Self::new(
            status.map_or("unknown", Self::microphone_label),
            if trusted { "trusted" } else { "not trusted" },
        )
    }

    fn microphone_label(status: AVAuthorizationStatus) -> &'static str {
        match status {
            AVAuthorizationStatus::Authorized => "authorized",
            AVAuthorizationStatus::NotDetermined => "not determined",
            AVAuthorizationStatus::Denied => "denied",
            AVAuthorizationStatus::Restricted => "restricted",
            _ => "unknown",
        }
    }
}
