//! Port of Tests/UntypeMacTests/MeetingEchoReplayTests.swift
//!
//! Replays a saved recording through the meeting's own echo cancellation
//! (the aligner and WebRTC's canceller, plan-072), as the two streams would
//! have arrived. It runs only when asked:
//!
//!   UNTYPE_AEC_REPLAY=/path/to/recording-2026-11-19-16-11 [UNTYPE_AEC_CALL_LATE=1.956] \
//!     cargo test -p untype-mac --features audio --test meeting_echo_replay_tests -- --ignored --nocapture
//!
//! Reads <base>.mic.wav and <base>.system.wav (16 kHz mono PCM16; made from a
//! recording's .m4a files; test_scripts/aec-eval/replay.py does it and runs this) and writes
//! <base>.untype-aec.wav, in step with the microphone's file.
//! UNTYPE_AEC_CALL_LATE: by how many seconds the system audio is late in the
//! saved files (recordings made before plan-072 step 2 placed it by arrival;
//! test_scripts/aec-eval/lagscan.py measures it). The system audio is then
//! taken as captured that much earlier and as arriving that much late.
#![cfg(feature = "audio")]

mod audio_support;

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use audio_support::{file_url, open, read_pcm16};
use objc2::AnyThread;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2_avf_audio::{
    AVAudioCommonFormat, AVAudioFile, AVAudioFormat, AVAudioPCMBuffer, AVFormatIDKey, AVLinearPCMBitDepthKey,
    AVLinearPCMIsFloatKey, AVNumberOfChannelsKey, AVSampleRateKey,
};
use objc2_core_audio_types::kAudioFormatLinearPCM;
use objc2_foundation::{NSDictionary, NSNumber};
use untype_mac::meeting_echo_canceller::{MeetingEchoAligner, MeetingEchoChunk, WebRTCEchoCanceller};

fn samples(path: &str) -> Vec<i16> {
    let (rate, samples) = read_pcm16(Path::new(path));
    assert_eq!(rate, 16_000.0, "16 kHz mono expected: {path}");
    samples
}

fn write(samples: &[i16], path: &str) {
    let _ = std::fs::remove_file(path);
    // The file is complete only once the last reference to it is gone.
    autoreleasepool(|_| unsafe {
        let format = AVAudioFormat::initWithCommonFormat_sampleRate_channels_interleaved(
            AVAudioFormat::alloc(),
            AVAudioCommonFormat::PCMFormatInt16,
            16_000.0,
            1,
            false,
        )
        .unwrap();
        let count = samples.len() as u32;
        let buffer =
            AVAudioPCMBuffer::initWithPCMFormat_frameCapacity(AVAudioPCMBuffer::alloc(), &format, count).unwrap();
        buffer.setFrameLength(count);
        std::slice::from_raw_parts_mut((*buffer.int16ChannelData()).as_ptr(), samples.len()).copy_from_slice(samples);
        let keys = [
            AVFormatIDKey, AVSampleRateKey, AVNumberOfChannelsKey, AVLinearPCMBitDepthKey, AVLinearPCMIsFloatKey,
        ]
        .map(Option::unwrap);
        let values: [Retained<AnyObject>; 5] = [
            NSNumber::new_u32(kAudioFormatLinearPCM).into(),
            NSNumber::new_i64(16_000).into(),
            NSNumber::new_i64(1).into(),
            NSNumber::new_i64(16).into(),
            NSNumber::new_bool(false).into(),
        ];
        let file = AVAudioFile::initForWriting_settings_commonFormat_interleaved_error(
            AVAudioFile::alloc(),
            &file_url(Path::new(path)),
            &NSDictionary::from_retained_objects(&keys, &values),
            AVAudioCommonFormat::PCMFormatInt16,
            false,
        )
        .unwrap();
        file.writeFromBuffer_error(&buffer).unwrap();
    });
}

struct Arrival {
    at: f64,
    is_call: bool,
    captured_at: f64,
    samples: Vec<i16>,
}

fn replay(base: &str, late: f64) {
    let microphone = samples(&format!("{base}.mic.wav"));
    let call = samples(&format!("{base}.system.wav"));
    let rate = 16_000.0;

    let mut arrivals = Vec::new();
    // The microphone: 100 ms at a time, there 5 ms after its last sample.
    for (number, chunk) in microphone.chunks(1_600).enumerate() {
        let captured_at = (number * 1_600) as f64 / rate;
        let at = captured_at + chunk.len() as f64 / rate + 0.005;
        arrivals.push(Arrival { at, is_call: false, captured_at, samples: chunk.to_vec() });
    }
    // The call: 20 ms at a time, there 50 ms after its last sample, and `late` later than that.
    for (number, chunk) in call.chunks(320).enumerate() {
        let captured_at = (number * 320) as f64 / rate - late;
        let at = captured_at + chunk.len() as f64 / rate + 0.05 + late;
        arrivals.push(Arrival { at, is_call: true, captured_at, samples: chunk.to_vec() });
    }
    arrivals.sort_by(|left, right| left.at.total_cmp(&right.at));

    let mut aligner = MeetingEchoAligner::new(16_000, Arc::new(WebRTCEchoCanceller::new(16_000).unwrap()));
    let mut cleaned = vec![0_i16; microphone.len()];
    let mut given = 0;
    let mut place = |chunks: Vec<MeetingEchoChunk>| {
        for chunk in chunks {
            let index = (chunk.captured_at * rate).round() as i64;
            for (offset, sample) in chunk.samples.iter().enumerate() {
                if let Some(place) = usize::try_from(index + offset as i64).ok().and_then(|at| cleaned.get_mut(at)) {
                    *place = *sample;
                }
            }
            given += chunk.samples.len();
        }
    };
    let started = Instant::now();
    for arrival in &arrivals {
        place(if arrival.is_call {
            aligner.push_reference(&arrival.samples, arrival.captured_at, arrival.at)
        } else {
            aligner.push_microphone(&arrival.samples, arrival.captured_at, arrival.at)
        });
    }
    place(aligner.finish(arrivals.last().map_or(0.0, |arrival| arrival.at)));
    let took = started.elapsed().as_secs_f64();

    let output = format!("{base}.untype-aec.wav");
    write(&cleaned, &output);
    let statistics = aligner.statistics();
    let seconds = microphone.len() as f64 / rate;
    println!("replay: {seconds:.0} s of microphone in {took:.1} s ({:.0} times real time); {} samples in, {given} given back", seconds / took, microphone.len());
    println!("replay: {} frames, {} without their reference, {} samples of silence put in, {} late chunks; held {:.0} ms on average, {:.0} ms at most", statistics.frames, statistics.frames_without_reference, statistics.filled_samples, statistics.late_chunks, statistics.average_hold() * 1000.0, statistics.longest_hold * 1000.0);
    println!("replay: while the call has sound ({:.0} s) the microphone is {:.1} dB quieter", statistics.frames_with_call as f64 / 100.0, statistics.reduction().unwrap_or(0.0));
    println!("replay: written {output}");
    assert_eq!(given, microphone.len());
}

#[test]
#[ignore = "replays a recording given by UNTYPE_AEC_REPLAY"]
fn meeting_echo_replay() {
    let Ok(base) = std::env::var("UNTYPE_AEC_REPLAY") else {
        return;
    };
    let late = std::env::var("UNTYPE_AEC_CALL_LATE").ok().and_then(|late| late.parse().ok()).unwrap_or(0.0);
    replay(&base, late);
}

// Not in the Swift tests: the replay itself works, on a made-up recording.
#[test]
fn a_replay_gives_a_file_as_long_as_the_microphones() {
    let folder = tempfile::tempdir().unwrap();
    let base = folder.path().join("made-up").to_str().unwrap().to_string();
    let wave = |length: usize, period: usize| -> Vec<i16> {
        (0..length).map(|index| ((index % period) * 8_000 / period) as i16 - 4_000).collect()
    };
    write(&wave(32_050, 73), &format!("{base}.mic.wav"));
    write(&wave(33_000, 91), &format!("{base}.system.wav"));
    replay(&base, 0.5);
    // One read of an AVAudioFile leaves out the last part of a WAV file (in
    // Swift too), so the replay works on what `samples` gives.
    let written = open(Path::new(&format!("{base}.untype-aec.wav")));
    assert_eq!(unsafe { written.length() } as usize, samples(&format!("{base}.mic.wav")).len());
}
