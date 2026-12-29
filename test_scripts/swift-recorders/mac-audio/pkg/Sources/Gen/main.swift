import AVFoundation
import Foundation
@testable import UntypeCore
@testable import UntypeMac

// Everything is made from integers, so that the Rust test makes the very same input.
struct LCG {
    var state: UInt64
    mutating func next() -> Int {
        state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
        return Int(state >> 33)
    }
    mutating func below(_ n: Int) -> Int { next() % n }
    mutating func around(_ n: Int) -> Int { n == 0 ? 0 : below(2 * n + 1) - n }
}
func clamp(_ v: Int) -> Int16 { Int16(max(-32_768, min(32_767, v))) }
func noise(seed: Int, rate: Int, count: Int, amp: Int) -> [Int] {
    var r = LCG(state: UInt64(seed)), previous = 0
    let syllable = rate / 4, sound = rate / 5
    return (0..<count).map { i in
        previous = (previous * 7 + (r.below(65_536) - 32_768) * 3) / 10
        let phase = i % syllable
        let envelope = phase < sound ? 256 - abs(2 * phase - sound) * 256 / sound : 0
        return previous * envelope / 256 * amp / 32_768
    }
}
func fnv(_ s: [Int16]) -> String {
    var h: UInt64 = 0xcbf29ce484222325
    for v in s { for b in [UInt8(truncatingIfNeeded: v), UInt8(truncatingIfNeeded: v >> 8)] { h = (h ^ UInt64(b)) &* 0x100000001b3 } }
    return String(h, radix: 16)
}
func fnv(_ d: Data) -> String {
    var h: UInt64 = 0xcbf29ce484222325
    for b in d { h = (h ^ UInt64(b)) &* 0x100000001b3 }
    return String(h, radix: 16)
}
func bits(_ d: Double) -> String { String(d.bitPattern, radix: 16) }
func data(_ s: [Int16]) -> Data { s.withUnsafeBufferPointer { Data(buffer: $0) } }

struct Case: Codable {
    var name: String
    var rate = 16_000, ms = 4_000, seed = 1
    var callAmp = 60_000, micAmp = 20_000, echoDelay = 640, echoGain = 256
    var callChunk = 320, micChunk = 1_600, odd = false
    var callDelayUs = 50_000, micDelayUs = 5_000, captureJitterUs = 0, arrivalJitterUs = 0
    var dropCall = 0, dropMic = 0
    var gapStartMs = 0, gapMs = 0, callStartMs = 0, driftPpm = 0
    /// -1: WebRTC's canceller; else a made-up one with this delay.
    var delay = -1
    /// [advance, tolerance, hold, fill, reorder, output, history] in microseconds; empty: the defaults.
    var settings: [Int] = []
}
final class MadeUp: EchoCancelling {
    let frameSamples: Int, delaySamples: Int
    var held: [Int16]
    init(rate: Int, delay: Int) { frameSamples = rate / 100; delaySamples = delay; held = [Int16](repeating: 0, count: delay) }
    func process(reference: [Int16], microphone: [Int16]) -> [Int16] {
        for i in microphone.indices { held.append(clamp(Int(microphone[i]) - Int(reference[i]) / 2)) }
        let out = Array(held.prefix(microphone.count)); held.removeFirst(microphone.count); return out
    }
}
struct Event { var at: Double; var ref: Bool; var cap: Double; var samples: [Int16] }
func events(_ c: Case) -> [Event] {
    let count = c.rate * c.ms / 1000
    let call = noise(seed: c.seed, rate: c.rate, count: count, amp: c.callAmp)
    var mic = noise(seed: c.seed + 1_000, rate: c.rate, count: count, amp: c.micAmp)
    for (offset, gain) in [(0, 128), (23, 51), (61, -31), (140, 15)] {
        let shift = c.echoDelay + offset
        for i in max(0, shift)..<max(max(0, shift), min(count, count + shift)) { mic[i] += call[i - shift] * gain * c.echoGain / 65_536 }
    }
    var r = LCG(state: UInt64(c.seed + 77)), result: [Event] = []
    for ref in [true, false] {
        var offset = ref ? c.rate * c.callStartMs / 1000 : 0
        let signal = (ref ? call : mic).map(clamp), chunk = ref ? c.callChunk : c.micChunk
        while offset < count {
            let size = min(count - offset, c.odd ? 1 + r.below(2 * chunk) : chunk)
            let jitter = r.around(c.captureJitterUs), late = r.around(c.arrivalJitterUs), drop = r.below(1000)
            var time = Double(offset) / Double(c.rate)
            if !ref {
                time = time * (1 + Double(c.driftPpm) / 1e6)
                if c.gapMs > 0, offset >= c.rate * c.gapStartMs / 1000 { time += Double(c.gapMs) / 1000 }
            }
            let cap = 1_000 + time + Double(jitter) / 1e6
            let at = cap + Double(size) / Double(c.rate) + Double((ref ? c.callDelayUs : c.micDelayUs) + late) / 1e6
            if drop >= (ref ? c.dropCall : c.dropMic) {
                result.append(Event(at: at, ref: ref, cap: cap, samples: Array(signal[offset..<offset + size])))
            }
            offset += size
        }
    }
    return result.enumerated().sorted { ($0.element.at, $0.offset) < ($1.element.at, $1.offset) }.map(\.element)
}
func json<T: Encodable>(_ v: T) -> Any { try! JSONSerialization.jsonObject(with: JSONEncoder().encode(v), options: .fragmentsAllowed) }

func runCase(_ c: Case) -> [String: Any] {
    let canceller: EchoCancelling = c.delay < 0 ? WebRTCEchoCanceller(sampleRate: c.rate)! : MadeUp(rate: c.rate, delay: c.delay)
    var s = MeetingEchoAligner.Settings()
    if !c.settings.isEmpty {
        let v = c.settings.map { Double($0) / 1e6 }
        s.referenceAdvance = v[0]; s.tolerance = v[1]; s.maximumHold = v[2]; s.maximumFill = v[3]
        s.reorderWindow = v[4]; s.outputChunk = v[5]; s.referenceHistory = v[6]
    }
    var a = MeetingEchoAligner(sampleRate: c.rate, canceller: canceller, settings: s)
    var out: [[Any]] = []
    let ev = events(c)
    func take(_ n: Int, _ chunks: [MeetingEchoAligner.Chunk]) { for k in chunks { out.append([n, bits(k.capturedAt), k.samples.count, fnv(k.samples)]) } }
    for (n, e) in ev.enumerated() {
        take(n, e.ref ? a.pushReference(e.samples, capturedAt: e.cap, now: e.at) : a.pushMicrophone(e.samples, capturedAt: e.cap, now: e.at))
    }
    take(ev.count, a.finish(now: (ev.last?.at ?? 0) + 0.25))
    let t = a.statistics
    return ["case": json(c), "events": ev.count, "chunks": out,
            "ints": [t.frames, t.framesWithoutReference, t.filledSamples, t.lateChunks, t.framesWithCall],
            "doubles": [t.longestHold, t.totalHold, t.powerBefore, t.powerAfter, t.averageHold, t.reduction ?? -1].map(bits)]
}

var cases: [Case] = []
for rate in [8_000, 16_000, 32_000, 48_000] {
    let k = rate / 8_000
    for (i, d) in [-20, 0, 40, 120].enumerated() {
        cases.append(Case(name: "rate \(rate) echo \(d) ms", rate: rate, ms: 5_000, seed: 10 + i, echoDelay: d * rate / 1000, callChunk: 160 * k, micChunk: 800 * k))
    }
    cases.append(Case(name: "rate \(rate) clipped", rate: rate, seed: 20, callAmp: 400_000, micAmp: 300_000, echoGain: 700, callChunk: 160 * k, micChunk: 800 * k))
    cases.append(Case(name: "rate \(rate) silence", rate: rate, ms: 2_000, seed: 21, callAmp: 0, micAmp: 0, callChunk: 160 * k, micChunk: 800 * k))
    cases.append(Case(name: "rate \(rate) silent call", rate: rate, ms: 3_000, seed: 22, callAmp: 0, callChunk: 160 * k, micChunk: 800 * k))
}
cases.append(Case(name: "call two seconds late", ms: 6_000, seed: 30, callDelayUs: 2_000_000))
cases.append(Case(name: "call beyond the limit", ms: 6_000, seed: 31, callDelayUs: 3_400_000))
cases.append(Case(name: "one sample chunks", ms: 60, seed: 32, callChunk: 1, micChunk: 1))
cases.append(Case(name: "long microphone gap", ms: 5_000, seed: 33, gapStartMs: 2_000, gapMs: 3_500))
cases.append(Case(name: "short microphone gap", ms: 5_000, seed: 34, gapStartMs: 2_000, gapMs: 700))
cases.append(Case(name: "call starts later", ms: 5_000, seed: 35, callStartMs: 1_700))
var pick = LCG(state: 4_242)
for n in 0..<90 {
    let rate = [8_000, 16_000, 16_000, 16_000, 32_000, 48_000][pick.below(6)]
    var c = Case(name: "random \(n)", rate: rate, ms: 300 + pick.below(4_200), seed: 100 + n)
    c.callAmp = [0, 3_000, 30_000, 60_000, 250_000][pick.below(5)]
    c.micAmp = [0, 200, 20_000, 60_000, 300_000][pick.below(5)]
    c.echoDelay = pick.around(rate / 10); c.echoGain = pick.below(600)
    c.callChunk = 1 + pick.below(rate / 20); c.micChunk = 1 + pick.below(rate / 5); c.odd = pick.below(2) == 0
    c.callDelayUs = [20_000, 50_000, 400_000, 1_500_000, 3_200_000][pick.below(5)]
    c.micDelayUs = pick.below(20_000)
    c.captureJitterUs = [0, 0, 2_000, 14_000, 20_000, 60_000][pick.below(6)]
    c.arrivalJitterUs = [0, 1_000, 20_000, 80_000][pick.below(4)]
    c.dropCall = [0, 0, 20, 200][pick.below(4)]; c.dropMic = [0, 0, 20, 200][pick.below(4)]
    if pick.below(3) == 0 { c.gapStartMs = pick.below(c.ms); c.gapMs = pick.below(3_500) }
    if pick.below(4) == 0 { c.callStartMs = pick.below(c.ms) }
    c.driftPpm = [0, 0, 5_000, -5_000, 300][pick.below(5)]
    if n % 2 == 0 { c.delay = [0, 1, 88, 128, 160, 260, 430, 1_000][pick.below(8)] }
    if pick.below(3) == 0 {
        c.settings = [pick.below(120_000), pick.below(40_000), pick.below(2_000_000), pick.below(1_500_000), pick.below(80_000), pick.below(300_000), pick.below(1_000_000)]
    }
    cases.append(c)
}
var root: [String: Any] = ["system": ProcessInfo.processInfo.operatingSystemVersionString]
root["echo"] = cases.map(runCase)

// The canceller by itself, frame by frame.
root["frames"] = [8_000, 16_000, 32_000, 48_000].map { rate -> [String: Any] in
    let c = WebRTCEchoCanceller(sampleRate: rate)!
    let call = noise(seed: 5, rate: rate, count: rate * 3, amp: 90_000).map(clamp), mic = noise(seed: 6, rate: rate, count: rate * 3, amp: 40_000).map(clamp)
    let f = c.frameSamples
    return ["rate": rate, "frame": f, "delay": c.delaySamples, "hashes": stride(from: 0, to: call.count - f + 1, by: f).map { fnv(c.process(reference: Array(call[$0..<$0 + f]), microphone: Array(mic[$0..<$0 + f]))) }]
}

root["timeline"] = (0..<40).map { n -> [String: Any] in
    var r = LCG(state: UInt64(n + 1))
    let rate = [8_000, 16_000, 24_000, 44_100, 48_000][n % 5], start = 1_000 + Double(r.below(1_000_000)) / 1e6
    var t = MeetingAudioTimeline(sampleRate: rate, start: start), now = start - 0.3 + Double(r.below(2_000_000)) / 1e6
    var gaps: [Int] = []
    for _ in 0..<60 {
        let size = r.below(rate / 5)
        now += Double(size) / Double(rate) + (r.below(5) == 0 ? Double(r.below(2_000_000)) / 1e6 : Double(r.around(30_000)) / 1e6)
        gaps.append(t.place(sampleCount: size, at: now))
    }
    return ["gaps": gaps, "position": t.position]
}
root["mixer"] = (0..<60).map { n -> [String: Any] in
    var r = LCG(state: UInt64(n + 500))
    let lag = [0, 1, 100, 3_000, 32_000][n % 5]
    var m = MeetingAudioMixer(maxLag: lag), ends = [0, 0], out: [[Any]] = []
    for _ in 0..<50 {
        let source = n % 7 == 0 ? 0 : r.below(2), size = r.below(1_500)
        let samples = (0..<size).map { _ in clamp(r.around(50_000)) }
        let position = max(-20, ends[source] + (r.below(4) == 0 ? r.around(2_000) : 0))
        ends[source] = position + size
        let mixed = m.add(samples, at: position, source: source)
        out.append([mixed.count, fnv(mixed)])
    }
    let rest = m.finish()
    out.append([rest.count, fnv(rest)])
    return ["lag": lag, "out": out]
}
root["liveVoice"] = (0..<40).map { n -> [String: Any] in
    var r = LCG(state: UInt64(n + 900))
    let rate = [1_000, 16_000, 24_000, 48_000][n % 4]
    var t = LiveVoiceReferenceTimeline(sampleRate: rate), now = 50.0, out: [[Any]] = []
    for _ in 0..<60 {
        switch r.below(5) {
        case 0, 1:
            let size = r.below(rate / 4), at = now + Double(r.around(300_000)) / 1e6
            t.schedule((0..<size).map { _ in clamp(r.around(32_768)) }, at: at)
        case 2, 3:
            now += Double(r.below(120_000)) / 1e6
            if let got = t.take(upTo: now) { out.append([bits(got.start), got.samples.count, fnv(got.samples)]) } else { out.append([]) }
        default:
            t.drop(after: now + Double(r.around(200_000)) / 1e6)
        }
    }
    return ["rate": rate, "out": out]
}
root["resample"] = (0..<30).map { n -> [String] in
    var r = LCG(state: UInt64(n + 7_000))
    let s = (0..<n * 7).map { _ in clamp(r.around(40_000)) }
    return [fnv(LiveVoiceReferenceTimeline.doubled(s)), fnv(LiveVoiceReferenceTimeline.halved(s))]
}
root["duck"] = (0..<20).map { n -> [Any] in
    var r = LCG(state: UInt64(n + 300)), d = OutputVolumeDuck()
    return (0..<40).map { _ in
        let k = r.below(6)
        let v: Float? = k == 0 ? nil : k < 3 ? Float(r.below(1_001)) / 1_000 : 0.15 + Float(r.around(30)) / 1_000
        let got = r.below(2) == 0 ? d.begin(current: v) : d.end(current: v)
        return [got.map { Int($0.bitPattern) } ?? -1, d.previous.map { Int($0.bitPattern) } ?? -1]
    }
}

// The microphone's conversion.
func pcmFormat(_ kind: Int, _ rate: Double, _ channels: UInt32) -> AVAudioFormat {
    AVAudioFormat(commonFormat: kind == 0 ? .pcmFormatFloat32 : .pcmFormatInt16, sampleRate: rate, channels: channels, interleaved: kind == 1)!
}
var conversions: [[String: Any]] = []
for (kind, inRate, channels, outRate) in [(0, 16_000, 1, 16_000), (0, 48_000, 1, 16_000), (0, 44_100, 1, 16_000), (0, 48_000, 2, 16_000), (0, 44_100, 2, 24_000), (0, 24_000, 1, 48_000), (0, 96_000, 1, 16_000), (1, 48_000, 2, 16_000), (1, 16_000, 1, 8_000), (0, 48_000, 1, 48_000)] {
    let format = pcmFormat(kind, Double(inRate), UInt32(channels))
    let converter = try! PCM16MonoConverter(inputFormat: format, sampleRate: outRate)
    var r = LCG(state: UInt64(inRate + outRate + channels)), out: [[Any]] = []
    for n in 0..<30 {
        let frames = n % 10 == 9 ? 0 : n < 15 ? 4_800 : 1 + r.below(5_000)
        let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 5_000)!
        buffer.frameLength = UInt32(frames)
        for f in 0..<frames { for c in 0..<channels {
            let v = clamp(r.around(36_000))
            if kind == 0 { buffer.floatChannelData![c][f] = Float(v) / 32_768 } else { buffer.int16ChannelData![0][f * channels + c] = v }
        } }
        let got = try! converter.convert(buffer)
        out.append([got.count, fnv(got)])
    }
    conversions.append(["kind": kind, "inRate": inRate, "channels": channels, "outRate": outRate, "out": out])
}
root["convert"] = conversions

// The files.
// The AAC packets. (Where AVAssetWriter ends a fragment differs from run to run and leaves its
// marks in the file, and single bits of Apple's decoder differ from thread to thread.)
func read(_ url: URL) -> [Any] {
    var id: AudioFileID?
    precondition(AudioFileOpenURL(url as CFURL, .readPermission, 0, &id) == noErr)
    var count: UInt64 = 0, size = UInt32(8), largest: UInt32 = 0
    precondition(AudioFileGetProperty(id!, kAudioFilePropertyAudioDataPacketCount, &size, &count) == noErr)
    size = 4
    precondition(AudioFileGetProperty(id!, kAudioFilePropertyMaximumPacketSize, &size, &largest) == noErr)
    var packets = UInt32(count), bytes = packets * largest
    var audio = [UInt8](repeating: 0, count: Int(bytes)), about = [AudioStreamPacketDescription](repeating: .init(), count: Int(packets))
    precondition(AudioFileReadPacketData(id!, false, &bytes, &about, 0, &packets, &audio) == noErr)
    AudioFileClose(id!)
    let file = try! AVAudioFile(forReading: url)
    return [url.lastPathComponent, Int(file.length), Int(file.fileFormat.sampleRate), Int(packets), Int(bytes), fnv(Data(audio.prefix(Int(bytes))))]
}
let work = URL(fileURLWithPath: CommandLine.arguments[2])
root["files"] = (0..<9).map { n -> [String: Any] in
    let rate = [16_000, 24_000, 48_000][n % 3]
    let settings = [MeetingAudioSettings(sources: .both, layout: .separate), MeetingAudioSettings(sources: .both, layout: .mixed), MeetingAudioSettings(sources: .system, layout: .mixed)][n / 3]
    let folder = work.appendingPathComponent("f\(n)")
    try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    let recorder = try! MeetingAudioRecorder(folder: folder, names: MeetingFileNames(stem: "x"), settings: settings, sampleRate: rate, startUptime: 100, onError: { fatalError($0) })
    var r = LCG(state: UInt64(n + 40)), times = [100.0, 100.4]
    let sound = noise(seed: n + 60, rate: rate, count: rate, amp: 90_000).map(clamp)
    for _ in 0..<80 {
        let side = r.below(2), size = 1 + r.below(rate / 5), from = r.below(rate - size)
        if r.below(12) == 0 { times[side] += Double(r.below(1_500_000)) / 1e6 }
        recorder.push(data(Array(sound[from..<from + size])), side: side == 0 ? .you : .call, capturedAt: times[side])
        times[side] += Double(size) / Double(rate)
    }
    return ["rate": rate, "out": recorder.finish().map(read)]
}

// Apple Notes: scripts that touch no app.
root["scripts"] = [
    ["on f(a)\nreturn a\nend f", "f", "x"], ["on f(a)\nreturn 42\nend f", "F", "x"], ["on f(a)\nreturn {1, 2}\nend f", "f", "x"],
    ["on f(a)\nreturn 1.5\nend f", "f", "x"], ["on f(a)\nend f", "f", "x"], ["on f(a\nend f", "f", "x"], ["on g(a)\nend g", "f", "x"],
    ["on f(a)\nerror a\nend f", "f", "λόγος"], ["on f(a)\nerror number -1743\nend f", "f", "x"], ["on f(a)\nerror a number -128\nend f", "f", "stop"], ["on f(a)\nreturn (a as integer)\nend f", "f", "abc"]
].map { s -> [Any] in
    do { return s + ["ok", try AppleNotesWriter.call(source: s[0], handler: s[1], parameters: [s[2]]) ?? NSNull()] as [Any] } catch { return s + ["error", error.localizedDescription] }
}
try! JSONSerialization.data(withJSONObject: root, options: [.sortedKeys, .withoutEscapingSlashes]).write(to: URL(fileURLWithPath: CommandLine.arguments[1]))
