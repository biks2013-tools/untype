//! The audio group against what the real Swift code gave for the same input
//! (`fixtures/audio_group.json`, written by a Swift program that calls
//! `UntypeMac` and `UntypeCore` of untype-s; macOS 27.3.1).
//!
//! The input is made here again, from the same integers; of the output the
//! fixture holds counts, exact `Double` bits and a hash of the samples. The
//! sections `convert`, `files` and `scripts` depend on Apple's converter,
//! AAC encoder and AppleScript: after a macOS update they may have to be
//! recorded again.
#![cfg(feature = "audio")]

mod audio_support;

use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};

use audio_support::{data, read_pcm16};
use objc2::AnyThread;
use objc2_avf_audio::{AVAudioCommonFormat, AVAudioFormat, AVAudioPCMBuffer};
use serde::Deserialize;
use serde_json::{Value, json};
use untype_core::meeting_transcript::{MeetingFileNames, MeetingSide};
use untype_mac::apple_notes_writer::AppleNotesWriter;
use untype_mac::av_foundation_audio_source::PCM16MonoConverter;
use untype_mac::live_voice_reference_timeline::LiveVoiceReferenceTimeline;
use untype_mac::meeting_audio::{
    MeetingAudioLayout, MeetingAudioMixer, MeetingAudioRecorder, MeetingAudioSettings, MeetingAudioSources,
    MeetingAudioTimeline,
};
use untype_mac::meeting_echo_canceller::{
    EchoCancelling, MeetingEchoAligner, MeetingEchoAlignerSettings, MeetingEchoChunk, WebRTCEchoCanceller,
};
use untype_mac::system_output_volume::OutputVolumeDuck;

static FIXTURE: LazyLock<Value> = LazyLock::new(|| {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/audio_group.json");
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
});

fn section(name: &str) -> &'static Vec<Value> {
    FIXTURE[name].as_array().unwrap()
}

/// The generator's random numbers.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> i64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as i64
    }

    fn below(&mut self, n: i64) -> i64 {
        self.next() % n
    }

    fn around(&mut self, n: i64) -> i64 {
        if n == 0 { 0 } else { self.below(2 * n + 1) - n }
    }
}

fn clamp(value: i64) -> i16 {
    value.clamp(-32_768, 32_767) as i16
}

fn noise(seed: i64, rate: i64, count: i64, amp: i64) -> Vec<i64> {
    let mut random = Lcg(seed as u64);
    let mut previous = 0;
    let (syllable, sound) = (rate / 4, rate / 5);
    (0..count)
        .map(|index| {
            previous = (previous * 7 + (random.below(65_536) - 32_768) * 3) / 10;
            let phase = index % syllable;
            let envelope = if phase < sound { 256 - (2 * phase - sound).abs() * 256 / sound } else { 0 };
            previous * envelope / 256 * amp / 32_768
        })
        .collect()
}

fn hash_bytes(bytes: impl IntoIterator<Item = u8>) -> String {
    let hash = bytes
        .into_iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3));
    format!("{hash:x}")
}

fn hash(samples: &[i16]) -> String {
    hash_bytes(samples.iter().flat_map(|sample| sample.to_le_bytes()))
}

fn bits(value: f64) -> String {
    format!("{:x}", value.to_bits())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Case {
    name: String,
    rate: i64,
    ms: i64,
    seed: i64,
    call_amp: i64,
    mic_amp: i64,
    echo_delay: i64,
    echo_gain: i64,
    call_chunk: i64,
    mic_chunk: i64,
    odd: bool,
    call_delay_us: i64,
    mic_delay_us: i64,
    capture_jitter_us: i64,
    arrival_jitter_us: i64,
    drop_call: i64,
    drop_mic: i64,
    gap_start_ms: i64,
    gap_ms: i64,
    call_start_ms: i64,
    drift_ppm: i64,
    delay: i64,
    settings: Vec<i64>,
}

/// A canceller that shows in every sample which reference it was given.
struct MadeUp {
    frame: i64,
    delay: i64,
    held: Mutex<Vec<i16>>,
}

impl EchoCancelling for MadeUp {
    fn frame_samples(&self) -> i64 {
        self.frame
    }

    fn delay_samples(&self) -> i64 {
        self.delay
    }

    fn process(&self, reference: &[i16], microphone: &[i16]) -> Vec<i16> {
        let mut held = self.held.lock().unwrap();
        held.extend(microphone.iter().zip(reference).map(|(mic, call)| clamp(i64::from(*mic) - i64::from(*call) / 2)));
        held.drain(..microphone.len()).collect()
    }
}

struct Event {
    at: f64,
    is_reference: bool,
    captured_at: f64,
    samples: Vec<i16>,
}

fn events(case: &Case) -> Vec<Event> {
    let count = case.rate * case.ms / 1000;
    let rate = case.rate as f64;
    let call = noise(case.seed, case.rate, count, case.call_amp);
    let mut mic = noise(case.seed + 1_000, case.rate, count, case.mic_amp);
    for (offset, gain) in [(0, 128), (23, 51), (61, -31), (140, 15)] {
        let shift = case.echo_delay + offset;
        for index in shift.max(0)..count.min(count + shift) {
            mic[index as usize] += call[(index - shift) as usize] * gain * case.echo_gain / 65_536;
        }
    }
    let mut random = Lcg((case.seed + 77) as u64);
    let mut result = Vec::new();
    for is_reference in [true, false] {
        let mut offset = if is_reference { case.rate * case.call_start_ms / 1000 } else { 0 };
        let signal: Vec<i16> = if is_reference { &call } else { &mic }.iter().map(|value| clamp(*value)).collect();
        let chunk = if is_reference { case.call_chunk } else { case.mic_chunk };
        while offset < count {
            let size = (count - offset).min(if case.odd { 1 + random.below(2 * chunk) } else { chunk });
            let jitter = random.around(case.capture_jitter_us);
            let late = random.around(case.arrival_jitter_us);
            let drop = random.below(1000);
            let mut time = offset as f64 / rate;
            if !is_reference {
                time *= 1.0 + case.drift_ppm as f64 / 1e6;
                if case.gap_ms > 0 && offset >= case.rate * case.gap_start_ms / 1000 {
                    time += case.gap_ms as f64 / 1000.0;
                }
            }
            let captured_at = 1_000.0 + time + jitter as f64 / 1e6;
            let delay = if is_reference { case.call_delay_us } else { case.mic_delay_us };
            let at = captured_at + size as f64 / rate + (delay + late) as f64 / 1e6;
            if drop >= if is_reference { case.drop_call } else { case.drop_mic } {
                let samples = signal[offset as usize..(offset + size) as usize].to_vec();
                result.push(Event { at, is_reference, captured_at, samples });
            }
            offset += size;
        }
    }
    result.sort_by(|left, right| left.at.total_cmp(&right.at));
    result
}

fn run(case: &Case) -> Value {
    let canceller: Arc<dyn EchoCancelling> = if case.delay < 0 {
        Arc::new(WebRTCEchoCanceller::new(case.rate).unwrap())
    } else {
        Arc::new(MadeUp {
            frame: case.rate / 100,
            delay: case.delay,
            held: Mutex::new(vec![0; case.delay as usize]),
        })
    };
    let mut settings = MeetingEchoAlignerSettings::default();
    if let [advance, tolerance, hold, fill, reorder, output, history] = case.settings[..] {
        let seconds = |microseconds: i64| microseconds as f64 / 1e6;
        settings = MeetingEchoAlignerSettings {
            reference_advance: seconds(advance),
            tolerance: seconds(tolerance),
            maximum_hold: seconds(hold),
            maximum_fill: seconds(fill),
            reorder_window: seconds(reorder),
            output_chunk: seconds(output),
            reference_history: seconds(history),
        };
    }
    let mut aligner = MeetingEchoAligner::with_settings(case.rate, canceller, settings);
    let events = events(case);
    let mut given = Vec::new();
    let mut take = |number: usize, chunks: Vec<MeetingEchoChunk>| {
        for chunk in chunks {
            given.push(json!([number, bits(chunk.captured_at), chunk.samples.len(), hash(&chunk.samples)]));
        }
    };
    for (number, event) in events.iter().enumerate() {
        let chunks = if event.is_reference {
            aligner.push_reference(&event.samples, event.captured_at, event.at)
        } else {
            aligner.push_microphone(&event.samples, event.captured_at, event.at)
        };
        take(number, chunks);
    }
    take(events.len(), aligner.finish(events.last().map_or(0.0, |event| event.at) + 0.25));
    let s = aligner.statistics();
    let doubles =
        [s.longest_hold, s.total_hold, s.power_before, s.power_after, s.average_hold(), s.reduction().unwrap_or(-1.0)];
    json!({
        "events": events.len(),
        "chunks": given,
        "ints": [s.frames, s.frames_without_reference, s.filled_samples, s.late_chunks, s.frames_with_call],
        "doubles": doubles.map(bits),
    })
}

/// 124 meetings through the aligner, with WebRTC's canceller at every rate
/// or a made-up one: every sample, time and statistic as Swift gave it.
#[test]
fn the_aligner_gives_what_swift_gave() {
    let cases = section("echo");
    assert_eq!(cases.len(), 124);
    let mut wrong = Vec::new();
    for expected in cases {
        let case: Case = serde_json::from_value(expected["case"].clone()).unwrap();
        let got = run(&case);
        for key in ["events", "chunks", "ints", "doubles"] {
            if got[key] != expected[key] {
                wrong.push(format!("{}: {key}", case.name));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn every_frame_of_the_canceller_is_what_swift_gave() {
    for expected in section("frames") {
        let rate = expected["rate"].as_i64().unwrap();
        let canceller = WebRTCEchoCanceller::new(rate).unwrap();
        assert_eq!(canceller.frame_samples(), expected["frame"]);
        assert_eq!(canceller.delay_samples(), expected["delay"]);
        let signal = |seed, amp| noise(seed, rate, rate * 3, amp).into_iter().map(clamp).collect::<Vec<_>>();
        let (call, mic) = (signal(5, 90_000), signal(6, 40_000));
        let frame = canceller.frame_samples() as usize;
        let hashes: Vec<String> = call
            .chunks_exact(frame)
            .zip(mic.chunks_exact(frame))
            .map(|(call, mic)| hash(&canceller.process(call, mic)))
            .collect();
        assert_eq!(json!(hashes), expected["hashes"], "{rate}");
    }
}

#[test]
fn the_timeline_places_as_swift_did() {
    for (n, expected) in section("timeline").iter().enumerate() {
        let mut random = Lcg(n as u64 + 1);
        let rate = [8_000, 16_000, 24_000, 44_100, 48_000][n % 5];
        let start = 1_000.0 + random.below(1_000_000) as f64 / 1e6;
        let mut timeline = MeetingAudioTimeline::new(rate, start);
        let mut now = start - 0.3 + random.below(2_000_000) as f64 / 1e6;
        let mut gaps = Vec::new();
        for _ in 0..60 {
            let size = random.below(rate / 5);
            let extra = if random.below(5) == 0 { random.below(2_000_000) } else { random.around(30_000) };
            now += size as f64 / rate as f64 + extra as f64 / 1e6;
            gaps.push(timeline.place(size, now));
        }
        assert_eq!(json!({"gaps": gaps, "position": timeline.position()}), *expected, "{n}");
    }
}

#[test]
fn the_mixer_mixes_as_swift_did() {
    for (n, expected) in section("mixer").iter().enumerate() {
        let mut random = Lcg(n as u64 + 500);
        let mut mixer = MeetingAudioMixer::new(expected["lag"].as_i64().unwrap());
        let mut ends = [0, 0];
        let mut out = Vec::new();
        for _ in 0..50 {
            let source = if n % 7 == 0 { 0 } else { random.below(2) as usize };
            let size = random.below(1_500);
            let samples: Vec<i16> = (0..size).map(|_| clamp(random.around(50_000))).collect();
            let moved = if random.below(4) == 0 { random.around(2_000) } else { 0 };
            let position = (ends[source] + moved).max(-20);
            ends[source] = position + size;
            let mixed = mixer.add(&samples, position, source);
            out.push(json!([mixed.len(), hash(&mixed)]));
        }
        let rest = mixer.finish();
        out.push(json!([rest.len(), hash(&rest)]));
        assert_eq!(json!(out), expected["out"], "{n}");
    }
}

#[test]
fn the_live_voice_timeline_hands_out_what_swift_did() {
    for (n, expected) in section("liveVoice").iter().enumerate() {
        let mut random = Lcg(n as u64 + 900);
        let rate = [1_000, 16_000, 24_000, 48_000][n % 4];
        let mut timeline = LiveVoiceReferenceTimeline::new(rate);
        let mut now = 50.0;
        let mut out = Vec::new();
        for _ in 0..60 {
            match random.below(5) {
                0 | 1 => {
                    let size = random.below(rate / 4);
                    let at = now + random.around(300_000) as f64 / 1e6;
                    timeline.schedule((0..size).map(|_| clamp(random.around(32_768))).collect(), at);
                }
                2 | 3 => {
                    now += random.below(120_000) as f64 / 1e6;
                    out.push(match timeline.take(now) {
                        Some((start, samples)) => json!([bits(start), samples.len(), hash(&samples)]),
                        None => json!([]),
                    });
                }
                _ => timeline.drop_after(now + random.around(200_000) as f64 / 1e6),
            }
        }
        assert_eq!(json!({"rate": rate, "out": out}), *expected, "{n}");
    }
}

#[test]
fn doubling_and_halving_the_rate_is_as_in_swift() {
    for (n, expected) in section("resample").iter().enumerate() {
        let mut random = Lcg(n as u64 + 7_000);
        let samples: Vec<i16> = (0..n * 7).map(|_| clamp(random.around(40_000))).collect();
        let got = [LiveVoiceReferenceTimeline::doubled(&samples), LiveVoiceReferenceTimeline::halved(&samples)];
        assert_eq!(json!(got.map(|samples| hash(&samples))), *expected, "{n}");
    }
}

#[test]
fn the_volume_is_lowered_and_put_back_as_in_swift() {
    for (n, expected) in section("duck").iter().enumerate() {
        let mut random = Lcg(n as u64 + 300);
        let mut duck = OutputVolumeDuck::new();
        let number = |value: Option<f32>| value.map_or(-1, |value| i64::from(value.to_bits()));
        let got: Vec<[i64; 2]> = (0..40)
            .map(|_| {
                let current = match random.below(6) {
                    0 => None,
                    1 | 2 => Some(random.below(1_001) as f32 / 1_000.0),
                    _ => Some(0.15 + random.around(30) as f32 / 1_000.0),
                };
                let set = if random.below(2) == 0 { duck.begin(current) } else { duck.end(current) };
                [number(set), number(duck.previous())]
            })
            .collect();
        assert_eq!(json!(got), *expected, "{n}");
    }
}

#[test]
fn the_microphone_is_converted_to_the_bytes_swift_made() {
    for expected in section("convert") {
        let number = |key: &str| expected[key].as_i64().unwrap();
        let (is_float, in_rate, channels, out_rate) =
            (number("kind") == 0, number("inRate"), number("channels"), number("outRate"));
        let format = unsafe {
            AVAudioFormat::initWithCommonFormat_sampleRate_channels_interleaved(
                AVAudioFormat::alloc(),
                if is_float { AVAudioCommonFormat::PCMFormatFloat32 } else { AVAudioCommonFormat::PCMFormatInt16 },
                in_rate as f64,
                channels as u32,
                !is_float,
            )
        }
        .unwrap();
        let converter = PCM16MonoConverter::new(&format, out_rate).unwrap();
        let mut random = Lcg((in_rate + out_rate + channels) as u64);
        let mut out = Vec::new();
        for n in 0..30 {
            let frames = if n % 10 == 9 { 0 } else if n < 15 { 4_800 } else { 1 + random.below(5_000) } as usize;
            let buffer = unsafe {
                let buffer =
                    AVAudioPCMBuffer::initWithPCMFormat_frameCapacity(AVAudioPCMBuffer::alloc(), &format, 5_000)
                        .unwrap();
                buffer.setFrameLength(frames as u32);
                for frame in 0..frames {
                    for channel in 0..channels as usize {
                        let value = clamp(random.around(36_000));
                        if is_float {
                            let samples = (*buffer.floatChannelData().add(channel)).as_ptr();
                            *samples.add(frame) = f32::from(value) / 32_768.0;
                        } else {
                            *(*buffer.int16ChannelData()).as_ptr().add(frame * channels as usize + channel) = value;
                        }
                    }
                }
                buffer
            };
            let got = converter.convert(&buffer).unwrap();
            out.push(json!([got.len(), hash_bytes(got)]));
        }
        assert_eq!(json!(out), expected["out"], "{in_rate} Hz, {channels} channels, to {out_rate} Hz");
    }
}

/// The file without the times it was made (creation and modification in
/// mvhd, tkhd and mdhd).
fn without_times(path: &Path) -> Vec<u8> {
    let mut raw = std::fs::read(path).unwrap();
    for index in 0..raw.len() - 16 {
        if [b"mvhd", b"tkhd", b"mdhd"].iter().any(|name| raw[index..index + 4] == name[..]) {
            raw[index + 8..index + 16].fill(0);
        }
    }
    raw
}

#[test]
fn the_saved_files_hold_the_audio_swift_saved() {
    let mut files = 0;
    let mut same_bytes = 0;
    for (n, expected) in section("files").iter().enumerate() {
        let rate = [16_000, 24_000, 48_000][n % 3];
        let settings = [
            MeetingAudioSettings::new(MeetingAudioSources::Both, MeetingAudioLayout::Separate),
            MeetingAudioSettings::new(MeetingAudioSources::Both, MeetingAudioLayout::Mixed),
            MeetingAudioSettings::new(MeetingAudioSources::System, MeetingAudioLayout::Mixed),
        ][n / 3];
        let folder = tempfile::tempdir().unwrap();
        let errors: Arc<Mutex<Vec<String>>> = Arc::default();
        let on_error = errors.clone();
        let recorder = MeetingAudioRecorder::new(
            folder.path(),
            &MeetingFileNames::new("x"),
            settings,
            rate,
            100.0,
            Arc::new(move |message| on_error.lock().unwrap().push(message)),
        )
        .unwrap();
        let mut random = Lcg(n as u64 + 40);
        let mut times = [100.0, 100.4];
        let sound: Vec<i16> = noise(n as i64 + 60, rate, rate, 90_000).into_iter().map(clamp).collect();
        for _ in 0..80 {
            let side = random.below(2) as usize;
            let size = 1 + random.below(rate / 5);
            let from = random.below(rate - size) as usize;
            if random.below(12) == 0 {
                times[side] += random.below(1_500_000) as f64 / 1e6;
            }
            let chunk = data(&sound[from..from + size as usize]);
            recorder.push(chunk, [MeetingSide::You, MeetingSide::Call][side], times[side]);
            times[side] += size as f64 / rate as f64;
        }
        let urls = recorder.finish();
        assert!(errors.lock().unwrap().is_empty());
        let expected = expected["out"].as_array().unwrap();
        assert_eq!(urls.len(), expected.len());
        for (url, expected) in urls.iter().zip(expected) {
            let (file_rate, samples) = read_pcm16(url);
            let name = url.file_name().unwrap().to_str().unwrap();
            let got = json!([name, samples.len(), file_rate as i64, hash(&samples)]);
            assert_eq!(got.as_array().unwrap()[..], expected.as_array().unwrap()[..4], "case {n}");
            files += 1;
            same_bytes += usize::from(hash_bytes(without_times(url)) == expected[5]);
        }
    }
    // Not asserted: where AVAssetWriter ends a fragment can differ from run
    // to run (it did between two runs of the Swift program).
    println!("{same_bytes} of {files} files are the same byte for byte, apart from their times");
}

#[test]
fn scripts_answer_and_fail_with_the_texts_of_swift() {
    for case in section("scripts") {
        let text = |index: usize| case[index].as_str().unwrap();
        let got = match AppleNotesWriter::call(text(0), text(1), &[text(2)]) {
            Ok(answer) => json!(["ok", answer]),
            Err(failure) => json!(["error", failure.to_string()]),
        };
        assert_eq!(got, json!([case[3], case[4]]), "{}", text(0));
    }
}
