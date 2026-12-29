//! Port of Tests/UntypeMacTests/MeetingEchoCancellerTests.swift
#![cfg(feature = "audio")]

mod audio_support;

use std::ops::{Range, RangeInclusive};
use std::sync::{Arc, Mutex};

use audio_support::{data, level};
use untype_core::swift_json::{self, Options};
use untype_mac::av_foundation_audio_source::system_uptime;
use untype_mac::meeting_audio::MeetingAudioRecorder;
use untype_mac::meeting_echo_canceller::{
    EchoCancelling, MeetingEchoAligner, MeetingEchoCanceller, MeetingEchoChunk, MeetingEchoStatistics,
    WebRTCEchoCanceller,
};
use untype_mac::untype_ui_settings::MeetingPreferences;

const RATE: usize = 16_000;

/// Noise with a speech-like rhythm (bursts), repeatable.
fn voice(seed: u64, seconds: f64, level: f64) -> Vec<f64> {
    let mut state = seed;
    let mut next = move || {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((state >> 11) as i64 % 2_000_001) as f64 / 1_000_000.0 - 1.0
    };
    let count = (seconds * RATE as f64) as usize;
    let mut previous = 0.0;
    (0..count)
        .map(|index| {
            // Syllables of about 200 ms with short gaps.
            let phase = (index % (RATE / 4)) as f64 / (RATE / 4) as f64;
            let envelope = if phase < 0.8 { (phase / 0.8 * std::f64::consts::PI).sin() } else { 0.0 };
            // A one-pole low-pass keeps the energy where speech has it.
            previous = 0.7 * previous + 0.3 * next();
            previous * envelope * level
        })
        .collect()
}

/// The loudspeakers' sound as the microphone hears it: later, quieter, with a short room response.
fn echo(reference: &[f64], delay_samples: usize) -> Vec<f64> {
    let mut result = vec![0.0; reference.len()];
    for (offset, gain) in [(0, 0.5), (23, 0.2), (61, -0.12), (140, 0.06)] {
        let shift = delay_samples + offset;
        for index in shift..reference.len() {
            result[index] += reference[index - shift] * gain;
        }
    }
    result
}

fn pcm(samples: &[f64]) -> Vec<i16> {
    samples.iter().map(|sample| (sample * 32_767.0).clamp(-32_767.0, 32_767.0) as i16).collect()
}

/// `first`, then `second`.
fn joined(first: Vec<f64>, second: Vec<f64>) -> Vec<f64> {
    [first, second].concat()
}

fn sum(left: &[f64], right: &[f64]) -> Vec<f64> {
    left.iter().zip(right).map(|(left, right)| left + right).collect()
}

/// How far down (dB) `signal` is in `output` over `part`, at the lag (in
/// samples, `output` later) where it is strongest. Unlike the level, this
/// does not count the soft noise the canceller puts where it removed sound.
fn left(signal: &[i16], output: &[i16], part: Range<usize>, lags: RangeInclusive<i64>) -> (f64, i64) {
    let floats = |samples: &[i16]| samples.iter().map(|sample| f32::from(*sample)).collect::<Vec<f32>>();
    let wanted = floats(&signal[part.clone()]);
    let first = part.start as i64 + lags.start();
    let last = part.end as i64 + lags.end();
    let heard = floats(&output[first as usize..last as usize]);
    let own: f32 = wanted.iter().map(|sample| sample * sample).sum();
    let mut best = (0_f32, 0);
    for (shift, lag) in lags.enumerate() {
        let cross: f32 = heard[shift..shift + wanted.len()].iter().zip(&wanted).map(|(heard, wanted)| heard * wanted).sum();
        if (cross / own).abs() > best.0 {
            best = ((cross / own).abs(), lag);
        }
    }
    (f64::from(-20.0 * (best.0 + 1e-12).log10()), best.1)
}

fn run(canceller: &dyn EchoCancelling, reference: &[i16], microphone: &[i16]) -> Vec<i16> {
    let frame = canceller.frame_samples() as usize;
    microphone
        .chunks_exact(frame)
        .zip(reference.chunks_exact(frame))
        .flat_map(|(microphone, reference)| canceller.process(reference, microphone))
        .collect()
}

#[test]
fn the_echo_canceller_library_is_linked() {
    assert_eq!(WebRTCEchoCanceller::library(), "webrtc-audio-processing 2.1");
    let canceller = WebRTCEchoCanceller::new(RATE as i64).unwrap();
    assert_eq!(canceller.frame_samples(), 160);
    assert!(WebRTCEchoCanceller::new(44_100).is_none());
}

#[test]
fn the_echo_is_removed_and_the_users_voice_kept() {
    let canceller = WebRTCEchoCanceller::new(RATE as i64).unwrap();
    // 0 to 12 s: only the call talks. 12 to 16 s: only the user talks.
    let call = joined(voice(1, 12.0, 0.5), vec![0.0; 4 * RATE]);
    let user = joined(vec![0.0; 12 * RATE], voice(2, 4.0, 0.3));
    let reference = pcm(&call);
    let microphone = pcm(&sum(&echo(&call, 640), &user));

    let cleaned = run(&canceller, &reference, &microphone);

    // After the first seconds (the canceller learns the room), the echo is far down:
    // in what is left of it, and in the level (which the canceller's soft noise bounds).
    let echo_part = 9 * RATE..10 * RATE;
    let (down, _) = left(&microphone, &cleaned, echo_part.clone(), -200..=200);
    assert!(down > 30.0, "echo left {down} dB down");
    assert!(level(&cleaned[echo_part.clone()]) < level(&microphone[echo_part]) - 15.0);

    // The user's own voice comes through, later by the canceller's own delay.
    let (down, lag) = left(&microphone, &cleaned, 13 * RATE..14 * RATE, 100..=160);
    assert!(down < 3.0, "user {down} dB down");
    assert_eq!(lag, canceller.delay_samples());
}

#[test]
fn the_echo_cancellers_own_delay_is_the_one_written_down() {
    for sample_rate in [8_000, 16_000, 32_000, 48_000] {
        let canceller = WebRTCEchoCanceller::new(sample_rate as i64).unwrap();
        // Two seconds of noise with a silent reference come back unchanged but late.
        let noise: Vec<f64> = voice(7, 2.0, 0.3)
            .iter()
            .enumerate()
            .map(|(index, sample)| sample + 0.05 * (index as f64).sin())
            .collect();
        let noise = pcm(&noise);
        let input: Vec<i16> = if sample_rate == RATE {
            noise
        } else {
            (0..2 * sample_rate).map(|index| noise[index * RATE / sample_rate]).collect()
        };
        let output = run(&canceller, &vec![0; input.len()], &input);
        let (_, lag) =
            left(&input, &output, sample_rate..sample_rate + sample_rate / 4, 0..=(sample_rate / 50) as i64);
        assert_eq!(lag, canceller.delay_samples());
        assert!(WebRTCEchoCanceller::DELAYS.contains(&(sample_rate as i64, canceller.delay_samples())));
    }
}

#[test]
fn a_frame_of_the_wrong_length_goes_through_the_echo_canceller() {
    let canceller = WebRTCEchoCanceller::new(RATE as i64).unwrap();
    let odd = [100; 50];
    assert_eq!(canceller.process(&odd, &odd), odd);
}

// MARK: - The aligner (which call audio goes with which microphone audio)

/// The capture time of sample 0 in these tests.
const START: f64 = 1_000.0;
const ADVANCE: i64 = 640;

/// Call and microphone samples that say which sample they are: the call's
/// are 1...15,000, the microphone's -1...-15,000 (silence is 0).
fn call_signal(range: Range<usize>) -> Vec<i16> {
    range.map(|index| (index % 15_000) as i16 + 1).collect()
}

fn voice_signal(range: Range<usize>) -> Vec<i16> {
    range.map(|index| -((index % 15_000) as i16 + 1)).collect()
}

/// A reference frame and the microphone frame given with it.
type Pair = (Vec<i16>, Vec<i16>);

/// Keeps what it is given, frame by frame, and gives the microphone back.
struct PairRecorder {
    delay_samples: i64,
    pairs: Mutex<Vec<Pair>>,
    /// What went in and has not come back yet.
    held: Mutex<Vec<i16>>,
}

impl PairRecorder {
    fn new() -> Arc<Self> {
        Self::with_delay(0)
    }

    /// With a delay it gives the microphone back that many samples late, as WebRTC's canceller does.
    fn with_delay(delay_samples: usize) -> Arc<Self> {
        Arc::new(Self {
            delay_samples: delay_samples as i64,
            pairs: Mutex::default(),
            held: Mutex::new(vec![0; delay_samples]),
        })
    }

    fn pairs(&self) -> Vec<Pair> {
        self.pairs.lock().unwrap().clone()
    }

    /// Of the microphone samples given with a call sample: how many, and how
    /// many with another call sample than the one of `ADVANCE` samples later.
    fn pairing(&self) -> (usize, usize) {
        let (mut checked, mut wrong) = (0, 0);
        for (reference, microphone) in self.pairs() {
            for (call, voice) in reference.iter().zip(&microphone) {
                if *call > 0 && *voice < 0 {
                    checked += 1;
                    let difference = (i64::from(*call) - 1) - (-i64::from(*voice) - 1) - ADVANCE;
                    wrong += usize::from(difference.rem_euclid(15_000) != 0);
                }
            }
        }
        (checked, wrong)
    }
}

impl EchoCancelling for PairRecorder {
    fn frame_samples(&self) -> i64 {
        160
    }

    fn delay_samples(&self) -> i64 {
        self.delay_samples
    }

    fn process(&self, reference: &[i16], microphone: &[i16]) -> Vec<i16> {
        self.pairs.lock().unwrap().push((reference.to_vec(), microphone.to_vec()));
        let mut held = self.held.lock().unwrap();
        held.extend_from_slice(microphone);
        held.drain(..microphone.len()).collect()
    }
}

#[derive(Clone)]
struct Arrival {
    at: f64,
    is_reference: bool,
    captured_at: f64,
    samples: Vec<i16>,
}

/// `signal` (its first sample is sample `first`) in chunks of `size`, each
/// arriving `delay` after its last sample was captured.
fn arrivals(signal: &[i16], first: usize, size: usize, is_reference: bool, delay: f64) -> Vec<Arrival> {
    signal
        .chunks(size)
        .enumerate()
        .map(|(number, chunk)| {
            let captured_at = START + (first + number * size) as f64 / RATE as f64;
            let at = captured_at + chunk.len() as f64 / RATE as f64 + delay;
            Arrival { at, is_reference, captured_at, samples: chunk.to_vec() }
        })
        .collect()
}

fn call_arrivals(signal: &[i16]) -> Vec<Arrival> {
    call_arrivals_late(signal, 0.05)
}

fn call_arrivals_late(signal: &[i16], delay: f64) -> Vec<Arrival> {
    arrivals(signal, 0, 320, true, delay)
}

fn voice_arrivals(signal: &[i16]) -> Vec<Arrival> {
    voice_arrivals_from(signal, 0)
}

fn voice_arrivals_from(signal: &[i16], first: usize) -> Vec<Arrival> {
    arrivals(signal, first, 1_600, false, 0.005)
}

struct Given {
    chunk: MeetingEchoChunk,
    at: f64,
}

/// Gives the aligner everything in the order it arrives, then ends.
fn feed(aligner: &mut MeetingEchoAligner, arrivals: &[&[Arrival]], finish_at: f64) -> Vec<Given> {
    let mut ordered = arrivals.concat();
    ordered.sort_by(|left, right| left.at.total_cmp(&right.at));
    let mut given = Vec::new();
    for Arrival { at, is_reference, captured_at, samples } in ordered {
        let chunks = if is_reference {
            aligner.push_reference(&samples, captured_at, at)
        } else {
            aligner.push_microphone(&samples, captured_at, at)
        };
        given.extend(chunks.into_iter().map(|chunk| Given { chunk, at }));
    }
    given.extend(aligner.finish(finish_at).into_iter().map(|chunk| Given { chunk, at: finish_at }));
    given
}

/// All samples given back, in a row.
fn samples_of(given: &[Given]) -> Vec<i16> {
    given.iter().flat_map(|item| item.chunk.samples.iter().copied()).collect()
}

/// What was given back, every chunk at the place its capture time says.
fn timeline(given: &[Given], count: usize) -> Vec<i16> {
    let mut result = vec![0; count];
    for item in given {
        let index = ((item.chunk.captured_at - START) * RATE as f64).round() as i64;
        for (offset, sample) in item.chunk.samples.iter().enumerate() {
            let place = index + offset as i64;
            if (0..count as i64).contains(&place) {
                result[place as usize] = *sample;
            }
        }
    }
    result
}

fn aligner(recorder: &Arc<PairRecorder>) -> MeetingEchoAligner {
    MeetingEchoAligner::new(RATE as i64, recorder.clone())
}

#[test]
fn the_microphone_is_given_the_calls_audio_of_its_own_time() {
    let recorder = PairRecorder::new();
    let mut aligner = aligner(&recorder);
    let voice = voice_signal(0..32_000);
    let given =
        feed(&mut aligner, &[&call_arrivals(&call_signal(0..35_200)), &voice_arrivals(&voice)], START + 3.0);

    // Every microphone sample went to the canceller with the call's sample of 40 ms later.
    assert_eq!(recorder.pairing(), (32_000, 0));
    // The microphone comes back whole, in order, at its own times, soon after it was captured.
    assert_eq!(samples_of(&given), voice);
    let mut position = 0;
    for item in &given {
        assert!((item.chunk.captured_at - (START + position as f64 / RATE as f64)).abs() < 0.0001);
        position += item.chunk.samples.len();
        assert!(item.at - (START + position as f64 / RATE as f64) < 0.3);
    }
    assert_eq!(aligner.statistics().frames, 200);
    assert_eq!(aligner.statistics().frames_without_reference, 0);
    assert!(aligner.statistics().longest_hold < 0.3);
}

#[test]
fn a_call_two_seconds_late_is_waited_for() {
    let recorder = PairRecorder::new();
    let mut aligner = aligner(&recorder);
    let voice = voice_signal(0..32_000);
    let call = call_arrivals_late(&call_signal(0..35_200), 2.0);
    let given = feed(&mut aligner, &[&call, &voice_arrivals(&voice)], START + 5.0);

    // Nothing goes on before the call's audio is there, and then all of it with the right audio.
    assert!(given.iter().all(|item| item.at >= START + 2.0));
    assert_eq!(recorder.pairing(), (32_000, 0));
    assert_eq!(samples_of(&given), voice);
    assert_eq!(aligner.statistics().frames_without_reference, 0);
    assert!(aligner.statistics().longest_hold > 1.9 && aligner.statistics().longest_hold < 2.3);
}

#[test]
fn without_the_calls_audio_the_microphone_goes_on_after_the_limit() {
    let recorder = PairRecorder::new();
    let mut aligner = aligner(&recorder);
    let voice = voice_signal(0..80_000);
    let given = feed(&mut aligner, &[&voice_arrivals(&voice)], START + 5.2);

    // Three seconds, not more: at the end two seconds have gone on by themselves.
    assert!(given.iter().all(|item| item.at >= START + 3.0));
    let by_themselves: usize =
        given.iter().filter(|item| item.at < START + 5.2).map(|item| item.chunk.samples.len()).sum();
    assert_eq!(by_themselves, 32_000);
    assert_eq!(samples_of(&given), voice);
    assert!(recorder.pairs().iter().all(|(reference, _)| reference.iter().all(|sample| *sample == 0)));
    assert!(aligner.statistics().frames == 500 && aligner.statistics().frames_without_reference == 500);
}

#[test]
fn a_call_arriving_in_bursts_is_used_whole() {
    let recorder = PairRecorder::new();
    let mut aligner = aligner(&recorder);
    let voice = voice_signal(0..64_000);
    // The call's audio arrives once a second, a second's worth at a time.
    let mut call = call_arrivals(&call_signal(0..72_000));
    for arrival in &mut call {
        let end = arrival.captured_at - START + 0.02;
        arrival.at = START + (end - 1e-6).ceil() + 0.05;
    }
    let given = feed(&mut aligner, &[&call, &voice_arrivals(&voice)], START + 6.0);

    assert_eq!(recorder.pairing(), (64_000, 0));
    assert_eq!(samples_of(&given), voice);
    assert_eq!(aligner.statistics().frames_without_reference, 0);
    assert!(aligner.statistics().longest_hold < 1.2);
}

#[test]
fn audio_missing_from_the_call_counts_as_silence() {
    let recorder = PairRecorder::new();
    let mut aligner = aligner(&recorder);
    let voice = voice_signal(0..48_000);
    // 0.76 s of the call's audio never arrive (ScreenCaptureKit dropped it); its times show the hole.
    let missing = 16_000..28_160;
    let mut call = call_arrivals(&call_signal(0..51_200));
    call.retain(|arrival| {
        !missing.contains(&(((arrival.captured_at - START) * RATE as f64).round() as i64))
    });
    let given = feed(&mut aligner, &[&call, &voice_arrivals(&voice)], START + 4.0);

    assert_eq!(recorder.pairing(), (48_000 - 12_160, 0));
    // The microphone audio that went with silence is the audio of the hole, and only that.
    let mut misplaced = 0;
    for (number, (reference, _)) in recorder.pairs().iter().enumerate() {
        for (offset, call) in reference.iter().enumerate() {
            let sample = (number * 160 + offset) as i64 + ADVANCE;
            misplaced += usize::from((*call == 0) != missing.contains(&sample));
        }
    }
    assert_eq!(misplaced, 0);
    assert_eq!(samples_of(&given), voice);
    assert_eq!(aligner.statistics().frames_without_reference, 0);
}

#[test]
fn microphone_chunks_arriving_out_of_order_are_sorted() {
    let recorder = PairRecorder::new();
    let mut aligner = aligner(&recorder);
    let voice = voice_signal(0..16_000);
    let mut microphone = voice_arrivals(&voice);
    // The fourth chunk arrives 10 ms after the fifth.
    microphone[3].at = microphone[4].at + 0.01;
    let given = feed(&mut aligner, &[&call_arrivals(&call_signal(0..19_200)), &microphone], START + 2.0);

    assert_eq!(samples_of(&given), voice);
    assert_eq!(recorder.pairing().1, 0);
    assert!(aligner.statistics().filled_samples == 0 && aligner.statistics().late_chunks == 0);
}

#[test]
fn a_microphone_chunk_arriving_after_its_place_was_taken_is_left_out() {
    let recorder = PairRecorder::new();
    let mut aligner = aligner(&recorder);
    let voice = voice_signal(0..16_000);
    let mut microphone = voice_arrivals(&voice);
    // The fourth chunk arrives 200 ms after the fifth: silence already stands where it belonged.
    microphone[3].at = microphone[4].at + 0.2;
    let given = feed(&mut aligner, &[&call_arrivals(&call_signal(0..19_200)), &microphone], START + 2.0);

    let mut expected = voice;
    expected[4_800..6_400].fill(0);
    assert_eq!(samples_of(&given), expected);
    assert_eq!(recorder.pairing().1, 0);
    assert!(aligner.statistics().filled_samples == 1_600 && aligner.statistics().late_chunks == 1);
}

#[test]
fn a_short_gap_in_the_microphone_becomes_silence() {
    let recorder = PairRecorder::new();
    let mut aligner = aligner(&recorder);
    let voice = voice_signal(0..16_000);
    let mut microphone = voice_arrivals(&voice);
    microphone.remove(3);
    let given = feed(&mut aligner, &[&call_arrivals(&call_signal(0..19_200)), &microphone], START + 2.0);

    let mut expected = voice;
    expected[4_800..6_400].fill(0);
    assert_eq!(samples_of(&given), expected);
    // What follows the gap still gets the call's audio of its own time.
    assert_eq!(recorder.pairing(), (14_400, 0));
    assert_eq!(aligner.statistics().filled_samples, 1_600);
}

#[test]
fn after_a_long_gap_the_microphone_starts_again_at_its_own_time() {
    let recorder = PairRecorder::new();
    let mut aligner = aligner(&recorder);
    // One second of microphone, three seconds of nothing, one more second.
    let before = voice_signal(0..16_000);
    let after = voice_signal(64_000..80_000);
    let given = feed(
        &mut aligner,
        &[&call_arrivals(&call_signal(0..83_200)), &voice_arrivals(&before), &voice_arrivals_from(&after, 64_000)],
        START + 6.0,
    );

    // No three seconds of silence are made up; the second part carries its own time.
    assert_eq!(samples_of(&given).len(), 32_000);
    assert_eq!(aligner.statistics().filled_samples, 0);
    let placed = timeline(&given, 80_000);
    assert_eq!(placed[..16_000], before);
    assert!(placed[16_000..64_000].iter().all(|sample| *sample == 0));
    assert_eq!(placed[64_000..], after);
    assert_eq!(recorder.pairing(), (32_000, 0));
}

/// Microphone chunks of 100 ms of samples whose capture times are `spacing`
/// apart: a microphone whose clock is not the system's.
fn drifting_voice(voice: &[i16], spacing: f64) -> Vec<Arrival> {
    voice
        .chunks(1_600)
        .enumerate()
        .map(|(number, chunk)| {
            let captured_at = START + number as f64 * spacing;
            Arrival { at: captured_at + 0.105, is_reference: false, captured_at, samples: chunk.to_vec() }
        })
        .collect()
}

/// The largest difference (seconds) between the time a sample is given
/// back with and the time it was captured, for the samples of `voice`
/// (silence that was put in is skipped).
fn largest_time_error(given: &[Given], spacing: f64) -> f64 {
    let mut worst = 0_f64;
    let mut number = 0;
    for item in given {
        for (offset, sample) in item.chunk.samples.iter().enumerate() {
            if *sample != 0 {
                let labelled = item.chunk.captured_at + offset as f64 / RATE as f64;
                let captured = START + (number / 1_600) as f64 * spacing + (number % 1_600) as f64 / RATE as f64;
                worst = worst.max((labelled - captured).abs());
                number += 1;
            }
        }
    }
    worst
}

#[test]
fn a_microphone_clock_slower_than_the_systems_is_followed_with_silence() {
    let mut aligner = aligner(&PairRecorder::new());
    let voice = voice_signal(0..160_000);
    // Every 100 ms of samples takes 100.5 ms: the times run ahead of the samples counted.
    let given = feed(
        &mut aligner,
        &[&call_arrivals(&call_signal(0..176_000)), &drifting_voice(&voice, 0.1005)],
        START + 12.0,
    );

    let samples = samples_of(&given);
    assert!(samples.iter().filter(|sample| **sample != 0).eq(voice.iter()));
    let filled = aligner.statistics().filled_samples;
    assert!(filled == (samples.len() - voice.len()) as i64 && filled > 0);
    assert!(largest_time_error(&given, 0.1005) <= 0.0155);
}

#[test]
fn a_microphone_clock_faster_than_the_systems_loses_no_audio() {
    let mut aligner = aligner(&PairRecorder::new());
    let voice = voice_signal(0..160_000);
    // Every 100 ms of samples takes 99.5 ms: the samples counted run ahead of the times.
    let given = feed(
        &mut aligner,
        &[&call_arrivals(&call_signal(0..176_000)), &drifting_voice(&voice, 0.0995)],
        START + 12.0,
    );

    assert_eq!(samples_of(&given), voice);
    assert!(aligner.statistics().filled_samples == 0 && aligner.statistics().late_chunks == 0);
    assert!(largest_time_error(&given, 0.0995) <= 0.0155);
}

#[test]
fn a_canceller_that_answers_late_still_gives_every_sample_at_its_own_time() {
    let recorder = PairRecorder::with_delay(128);
    let mut aligner = aligner(&recorder);
    // Not a whole number of frames: the last 100 samples are part of one.
    let voice = voice_signal(0..32_100);
    let given =
        feed(&mut aligner, &[&call_arrivals(&call_signal(0..35_200)), &voice_arrivals(&voice)], START + 3.0);

    assert_eq!(samples_of(&given), voice);
    assert_eq!(timeline(&given, 32_100), voice);
    assert_eq!(recorder.pairing().1, 0);
}

#[test]
fn a_canceller_that_answers_late_loses_nothing_around_a_long_gap() {
    let recorder = PairRecorder::with_delay(128);
    let mut aligner = aligner(&recorder);
    let before = voice_signal(0..16_050);
    let after = voice_signal(64_000..80_000);
    let given = feed(
        &mut aligner,
        &[&call_arrivals(&call_signal(0..83_200)), &voice_arrivals(&before), &voice_arrivals_from(&after, 64_000)],
        START + 6.0,
    );

    assert_eq!(samples_of(&given), [before.clone(), after.clone()].concat());
    let placed = timeline(&given, 80_000);
    assert_eq!(placed[..16_050], before);
    assert!(placed[16_050..64_000].iter().all(|sample| *sample == 0));
    assert_eq!(placed[64_000..], after);
}

#[test]
fn a_canceller_that_answers_late_gives_back_a_very_short_recording_whole() {
    for count in [1, 100, 160, 200, 288, 320] {
        let mut aligner = aligner(&PairRecorder::with_delay(128));
        let voice = voice_signal(0..count);
        let given = feed(&mut aligner, &[&voice_arrivals(&voice)], START + 1.0);
        assert_eq!(samples_of(&given), voice, "{count}");
        assert!((given[0].chunk.captured_at - START).abs() < 0.0001, "{count}");
    }
}

#[test]
fn nothing_comes_out_of_a_recording_without_microphone_audio() {
    let mut aligner = aligner(&PairRecorder::with_delay(128));
    assert!(feed(&mut aligner, &[&call_arrivals(&call_signal(0..16_000))], START + 2.0).is_empty());
    assert_eq!(aligner.statistics(), MeetingEchoStatistics::default());
}

// MARK: - The aligner with WebRTC's canceller

/// Runs a call and what the microphone heard through the aligner with the
/// real canceller; the call's audio arrives `call_delay` later than usual.
fn clean(call: &[i16], heard: &[i16], call_delay: f64) -> (Vec<i16>, MeetingEchoStatistics) {
    let canceller = WebRTCEchoCanceller::new(RATE as i64).unwrap();
    let mut aligner = MeetingEchoAligner::new(RATE as i64, Arc::new(canceller));
    // The call's audio goes on a little longer than the microphone's, as it does until a recording stops.
    let call = [call, &[0; 1_600]].concat();
    let given = feed(
        &mut aligner,
        &[&call_arrivals_late(&call, 0.05 + call_delay), &voice_arrivals(heard)],
        START + heard.len() as f64 / RATE as f64 + call_delay + 1.0,
    );
    (timeline(&given, heard.len()), aligner.statistics())
}

/// 12 s of call, then 4 s of the user alone; the microphone hears the call
/// `echo_delay` samples after it was played (negative: before, as when the
/// streams' times are off).
fn meeting(echo_delay: i64) -> (Vec<i16>, Vec<i16>) {
    let call = joined(voice(1, 12.0, 0.5), vec![0.0; 4 * RATE]);
    let user = joined(vec![0.0; 12 * RATE], voice(2, 4.0, 0.3));
    let early = (-echo_delay).max(0) as usize;
    let played = joined(call[early..].to_vec(), vec![0.0; early]);
    let heard = sum(&echo(&played, echo_delay.max(0) as usize), &user);
    (pcm(&call), pcm(&heard))
}

fn expect_the_call_gone_and_the_user_kept(heard: &[i16], cleaned: &[i16]) {
    // Until 12 s the microphone hears only the call.
    let call_part = 9 * RATE..10 * RATE;
    let (down, _) = left(heard, cleaned, call_part.clone(), -200..=200);
    assert!(down > 30.0, "call left {down} dB down");
    assert!(level(&cleaned[call_part.clone()]) < level(&heard[call_part]) - 15.0);
    // From 12 s only the user: kept, and at its own time (the canceller's delay is taken out).
    let (down, lag) = left(heard, cleaned, 13 * RATE..14 * RATE, -30..=30);
    assert!(down < 3.0, "user {down} dB down");
    assert_eq!(lag, 0);
}

#[test]
fn the_call_is_removed_when_its_audio_arrives_two_seconds_late() {
    let (call, heard) = meeting(640);
    let (cleaned, statistics) = clean(&call, &heard, 2.0);
    expect_the_call_gone_and_the_user_kept(&heard, &cleaned);
    assert!(statistics.longest_hold > 1.9 && statistics.longest_hold < 2.3);
    assert_eq!(statistics.frames_without_reference, 0);
    assert!(statistics.reduction().unwrap_or(0.0) > 10.0);
}

#[test]
fn the_call_is_removed_when_its_echo_has_no_delay() {
    let (call, heard) = meeting(0);
    expect_the_call_gone_and_the_user_kept(&heard, &clean(&call, &heard, 0.0).0);
}

#[test]
fn the_call_is_removed_when_the_streams_times_are_off_by_twenty_milliseconds() {
    // The microphone hears the call 20 ms before the call's audio says it was played.
    let (call, heard) = meeting(-320);
    expect_the_call_gone_and_the_user_kept(&heard, &clean(&call, &heard, 0.0).0);
}

#[test]
fn with_a_silent_call_the_microphone_comes_through() {
    // Headphones: nothing of the call reaches the microphone and there is nothing to remove.
    let user = pcm(&voice(3, 8.0, 0.3));
    let (cleaned, statistics) = clean(&vec![0; user.len()], &user, 0.0);
    let part = RATE..8 * RATE;
    let (before, after) = (level(&user[part.clone()]), level(&cleaned[part]));
    assert!((after - before).abs() < 1.0, "{before} dB -> {after} dB");
    assert_eq!(statistics.reduction(), None);
}

// MARK: - On its queue

#[test]
fn the_queued_canceller_takes_both_streams_from_their_own_threads() {
    let recorder = PairRecorder::new();
    let collected: Arc<Mutex<Vec<i16>>> = Arc::default();
    let output = collected.clone();
    let canceller = MeetingEchoCanceller::new(
        RATE as i64,
        recorder.clone(),
        Arc::new(move |pcm, _| output.lock().unwrap().extend(MeetingAudioRecorder::samples(&pcm))),
    );
    // Two seconds captured a moment ago.
    let base = system_uptime() - 2.5;
    let voice = voice_signal(0..32_000);
    let call = call_signal(0..35_200);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for (number, chunk) in call.chunks(320).enumerate() {
                canceller.push_reference(data(chunk), base + (number * 320) as f64 / RATE as f64);
            }
        });
        scope.spawn(|| {
            for (number, chunk) in voice.chunks(1_600).enumerate() {
                canceller.push_microphone(data(chunk), base + (number * 1_600) as f64 / RATE as f64);
            }
        });
    });
    let statistics = canceller.finish();

    assert_eq!(*collected.lock().unwrap(), voice);
    assert!(statistics.frames == 200 && statistics.frames_without_reference == 0);
    assert_eq!(recorder.pairing(), (32_000, 0));
    // After the end nothing more is taken.
    canceller.push_microphone(data(&voice), base + 3.0);
    assert_eq!(canceller.finish(), statistics);
    assert_eq!(collected.lock().unwrap().len(), 32_000);
}

#[test]
fn the_meetings_canceller_is_made_for_the_rates_the_library_takes() {
    assert!(MeetingEchoCanceller::make(16_000, Arc::new(|_, _| {})).is_some());
    assert!(MeetingEchoCanceller::make(44_100, Arc::new(|_, _| {})).is_none());
}

// MARK: - In the recorder

#[test]
fn echo_cancellation_is_off_by_default_and_stored() {
    assert!(!MeetingPreferences::default().removes_speaker_sound());
    let old: MeetingPreferences = serde_json::from_str(r#"{"language":"en","silenceMinutes":3}"#).unwrap();
    assert!(old.echo_cancellation.is_none() && !old.removes_speaker_sound());
    let meeting = MeetingPreferences { echo_cancellation: Some(true), ..Default::default() };
    let stored: MeetingPreferences =
        serde_json::from_str(&swift_json::encode(&meeting, Options::NONE).unwrap()).unwrap();
    assert!(stored.removes_speaker_sound());
}

#[cfg(feature = "recorder")]
#[test]
fn the_echo_cancellations_log_line_says_what_it_did() {
    use untype_mac::meeting_recorder::MeetingRecorder;

    let mut statistics = MeetingEchoStatistics {
        frames: 30_000,
        total_hold: 30_000.0 * 0.107,
        longest_hold: 1.172,
        frames_with_call: 24_000,
        power_before: 400.0,
        power_after: 1.0,
        ..Default::default()
    };
    assert_eq!(
        MeetingRecorder::describe_echo(&statistics),
        "meeting echo cancellation: 300 s of microphone; 26 dB quieter while the call had sound (240 s); held 107 ms on average, 1172 ms at most"
    );

    statistics.frames_without_reference = 250;
    statistics.filled_samples = 8_000;
    statistics.late_chunks = 2;
    assert!(MeetingRecorder::describe_echo(&statistics).ends_with(
        "; 2.5 s without the call's audio; 0.5 s of silence put in; 2 microphone chunks too late"
    ));

    // Headphones: nothing of the call reached the microphone.
    let quiet = MeetingEchoStatistics { frames: 500, ..Default::default() };
    assert_eq!(
        MeetingRecorder::describe_echo(&quiet),
        "meeting echo cancellation: 5 s of microphone; the call had no sound (nothing to remove); held 0 ms on average, 0 ms at most"
    );
}
