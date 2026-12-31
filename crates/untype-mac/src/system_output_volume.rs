//! Port of Sources/UntypeMac/SystemOutputVolume.swift

use std::ffi::c_void;
use std::ptr::{self, NonNull};

use objc2_audio_toolbox::kAudioHardwareServiceDeviceProperty_VirtualMainVolume;
use objc2_core_audio::{
    AudioObjectGetPropertyData, AudioObjectHasProperty, AudioObjectID, AudioObjectIsPropertySettable,
    AudioObjectPropertyAddress, AudioObjectSetPropertyData, kAudioDevicePropertyScopeOutput,
    kAudioHardwarePropertyDefaultOutputDevice, kAudioObjectPropertyElementMain, kAudioObjectPropertyScopeGlobal,
    kAudioObjectSystemObject, kAudioObjectUnknown,
};

/// The volume of the Mac's sound output (the device the system plays on),
/// 0…1. `None` / false when that device has no volume untype can read or set
/// (some displays and audio interfaces).
pub enum SystemOutputVolume {}

/// `AudioObjectGetPropertyData` without a qualifier, for a value of a fixed size.
fn property<T: Copy>(object: AudioObjectID, address: &mut AudioObjectPropertyAddress, initial: T) -> Option<T> {
    let mut value = initial;
    let mut size = size_of::<T>() as u32;
    // SAFETY: the pointers are to live variables and `size` is the room at `value`.
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            NonNull::from(address),
            0,
            ptr::null(),
            NonNull::from(&mut size),
            NonNull::from(&mut value).cast::<c_void>(),
        )
    };
    (status == 0).then_some(value)
}

impl SystemOutputVolume {
    fn default_output_device() -> Option<AudioObjectID> {
        let mut address = AudioObjectPropertyAddress {
            mSelector: kAudioHardwarePropertyDefaultOutputDevice,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain,
        };
        property(kAudioObjectSystemObject as AudioObjectID, &mut address, kAudioObjectUnknown)
            .filter(|device| *device != kAudioObjectUnknown)
    }

    /// The device's one volume, as the volume keys and the menu bar set it.
    fn volume_address() -> AudioObjectPropertyAddress {
        AudioObjectPropertyAddress {
            mSelector: kAudioHardwareServiceDeviceProperty_VirtualMainVolume,
            mScope: kAudioDevicePropertyScopeOutput,
            mElement: kAudioObjectPropertyElementMain,
        }
    }

    pub fn get() -> Option<f32> {
        let device = Self::default_output_device()?;
        let mut address = Self::volume_address();
        // SAFETY: the address is a live variable.
        if !unsafe { AudioObjectHasProperty(device, NonNull::from(&mut address)) } {
            return None;
        }
        property(device, &mut address, 0_f32)
    }

    pub fn set(volume: f32) -> bool {
        let Some(device) = Self::default_output_device() else {
            return false;
        };
        let mut address = Self::volume_address();
        let mut settable = 0;
        // SAFETY: the pointers are to live variables.
        let can_set = unsafe {
            AudioObjectHasProperty(device, NonNull::from(&mut address))
                && AudioObjectIsPropertySettable(device, NonNull::from(&mut address), NonNull::from(&mut settable)) == 0
                && settable != 0
        };
        if !can_set {
            return false;
        }
        let mut value = volume.clamp(0.0, 1.0);
        // SAFETY: `value` is the 32-bit float the property takes.
        unsafe {
            AudioObjectSetPropertyData(
                device,
                NonNull::from(&mut address),
                0,
                ptr::null(),
                size_of::<f32>() as u32,
                NonNull::from(&mut value).cast::<c_void>(),
            ) == 0
        }
    }
}

/// Lowers the Mac's sound while the user dictates to the meeting assistant
/// (plan-078): the call playing from the loudspeakers is then not louder
/// than the user at the microphone. Loud sound is lowered to `QUIET`; sound
/// already at or below it is left alone. When the dictation ends the volume
/// goes back, unless the user changed it meanwhile.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OutputVolumeDuck {
    previous: Option<f32>,
    /// What it was lowered to.
    quiet: f32,
}

impl OutputVolumeDuck {
    /// The volume during the dictation, of 1.
    pub const QUIET: f32 = 0.15;

    pub fn new() -> Self {
        Self::default()
    }

    /// The volume before the dictation (`None`: nothing was lowered).
    pub fn previous(&self) -> Option<f32> {
        self.previous
    }

    /// What to set the volume to at the start of a dictation, given the
    /// volume now (`None`: leave it).
    pub fn begin(&mut self, current: Option<f32>) -> Option<f32> {
        self.begin_at(current, Self::QUIET)
    }

    /// The same, down to `quiet` (0: silence).
    pub fn begin_at(&mut self, current: Option<f32>, quiet: f32) -> Option<f32> {
        if self.previous.is_some() {
            return None;
        }
        let current = current.filter(|current| *current > quiet + 0.01)?;
        *self = Self { previous: Some(current), quiet };
        Some(quiet)
    }

    /// What to set the volume to at the end, given the volume now (`None`:
    /// leave it, nothing was lowered or the user changed it meanwhile).
    pub fn end(&mut self, current: Option<f32>) -> Option<f32> {
        let previous = self.previous.take()?;
        current.filter(|current| (current - self.quiet).abs() < 0.02)?;
        Some(previous)
    }
}
