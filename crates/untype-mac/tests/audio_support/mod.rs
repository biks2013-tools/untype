//! What the tests of the audio group share.
#![allow(dead_code)]

use std::path::Path;

use bytes::Bytes;
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_avf_audio::{AVAudioCommonFormat, AVAudioFile, AVAudioPCMBuffer};
use objc2_foundation::{NSString, NSURL};

/// PCM16 mono audio as bytes.
pub fn data(samples: &[i16]) -> Bytes {
    samples.iter().flat_map(|sample| sample.to_le_bytes()).collect::<Vec<u8>>().into()
}

pub fn file_url(path: &Path) -> Retained<NSURL> {
    NSURL::fileURLWithPath(&NSString::from_str(path.to_str().unwrap()))
}

/// `AVAudioFile(forReading:)`.
pub fn open(path: &Path) -> Retained<AVAudioFile> {
    unsafe { AVAudioFile::initForReading_error(AVAudioFile::alloc(), &file_url(path)) }.unwrap()
}

/// `AVAudioFile(forReading:commonFormat:interleaved:)` with PCM16, read to
/// its end: the sample rate and the first channel.
pub fn read_pcm16(path: &Path) -> (f64, Vec<i16>) {
    unsafe {
        let file = AVAudioFile::initForReading_commonFormat_interleaved_error(
            AVAudioFile::alloc(),
            &file_url(path),
            AVAudioCommonFormat::PCMFormatInt16,
            false,
        )
        .unwrap();
        let format = file.processingFormat();
        assert_eq!(format.channelCount(), 1);
        let buffer = whole(&file);
        let channel = (*buffer.int16ChannelData()).as_ptr();
        (format.sampleRate(), std::slice::from_raw_parts(channel, buffer.frameLength() as usize).to_vec())
    }
}

/// A buffer with the whole of `file`.
pub fn whole(file: &AVAudioFile) -> Retained<AVAudioPCMBuffer> {
    unsafe {
        let buffer = AVAudioPCMBuffer::initWithPCMFormat_frameCapacity(
            AVAudioPCMBuffer::alloc(),
            &file.processingFormat(),
            file.length() as u32,
        )
        .unwrap();
        file.readIntoBuffer_error(&buffer).unwrap();
        buffer
    }
}

/// The level (dBFS) of PCM16 audio.
pub fn level(samples: &[i16]) -> f64 {
    let power = samples.iter().map(|sample| f64::from(*sample) * f64::from(*sample)).sum::<f64>()
        / samples.len().max(1) as f64;
    10.0 * (power / (32_768.0 * 32_768.0) + 1e-12).log10()
}
