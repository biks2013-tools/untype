//! Port of Tests/UntypeCoreTests/AVFoundationAudioSourceTests.swift
#![cfg(feature = "audio")]

use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_avf_audio::{AVAudioFormat, AVAudioPCMBuffer};
use untype_core::untype_error::UntypeError;
use untype_mac::av_foundation_audio_source::PCM16MonoConverter;

fn input_format() -> Retained<AVAudioFormat> {
    unsafe { AVAudioFormat::initStandardFormatWithSampleRate_channels(AVAudioFormat::alloc(), 16_000.0, 1) }.unwrap()
}

fn input_buffer(format: &AVAudioFormat, samples: &[f32]) -> Retained<AVAudioPCMBuffer> {
    unsafe {
        let buffer =
            AVAudioPCMBuffer::initWithPCMFormat_frameCapacity(AVAudioPCMBuffer::alloc(), format, 4).unwrap();
        buffer.setFrameLength(samples.len() as u32);
        let channel = (*buffer.floatChannelData()).as_ptr();
        std::slice::from_raw_parts_mut(channel, samples.len()).copy_from_slice(samples);
        buffer
    }
}

#[test]
fn pcm16_mono_converter_rejects_invalid_sample_rate() {
    let error = PCM16MonoConverter::new(&input_format(), 0).err().unwrap();
    assert_eq!(error, UntypeError::microphone_capture("Audio sample rate must be positive. Got: 0."));
}

#[test]
fn pcm16_mono_converter_converts_synthetic_float_buffer_to_int16_data() {
    let format = input_format();
    let buffer = input_buffer(&format, &[-1.0, 0.0, 0.5, 1.0]);
    let converter = PCM16MonoConverter::new(&format, 16_000).unwrap();
    let data = converter.convert(&buffer).unwrap();
    assert_eq!(data.len(), 8);
    assert_ne!(data[..], [0; 8]);
}

#[test]
fn pcm16_mono_converter_returns_empty_data_for_empty_input_buffer() {
    let format = input_format();
    let converter = PCM16MonoConverter::new(&format, 16_000).unwrap();
    assert!(converter.convert(&input_buffer(&format, &[])).unwrap().is_empty());
}
