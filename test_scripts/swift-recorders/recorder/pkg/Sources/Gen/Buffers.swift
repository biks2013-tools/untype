import AVFoundation
import CoreMedia
import ScreenCaptureKit
import Foundation

enum Buffers {
    /// Sample buffers as ScreenCaptureKit gives them, through the real capture's output method.
    static func run() -> [[String: Any]] {
        var out: [[String: Any]] = []
        let stream = SCStream(filter: SCContentFilter(), configuration: SCStreamConfiguration(), delegate: nil)
        // rate, channels, float, interleaved, frames of each chunk
        let runs: [[(Double, Int, Bool, Bool, Int)]] = [
            Array(repeating: (48_000, 2, true, false, 960), count: 6),
            Array(repeating: (48_000, 2, true, true, 960), count: 3),
            Array(repeating: (44_100, 1, true, true, 1_024), count: 4),
            [(48_000, 2, true, false, 960), (48_000, 2, true, false, 7), (16_000, 1, false, true, 320), (16_000, 1, false, true, 320), (48_000, 2, true, false, 960)]
        ]
        for (index, chunks) in runs.enumerated() {
            var got: [[Any]] = []
            let capture = MeetingSystemAudioCapture(sampleRate: 16_000, onPCM: { got.append([$0.count, fnv($0), $1]) }, onError: { got.append(["error", $0.localizedDescription]) })
            var phase = 0
            for (n, chunk) in chunks.enumerated() {
                let b = make(chunk, phase: phase, time: CMTime(value: CMTimeValue(48_000 * 100 + n * 960), timescale: 48_000))
                phase += chunk.4
                capture.stream(stream, didOutputSampleBuffer: b, of: .audio)
                capture.stream(stream, didOutputSampleBuffer: b, of: .screen)
            }
            out.append(["chunks": chunks.map { [$0.0, $0.1, $0.2, $0.3, $0.4] as [Any] }, "got": got])
            _ = index
        }
        return out
    }
    static func make(_ c: (Double, Int, Bool, Bool, Int), phase: Int, time: CMTime) -> CMSampleBuffer {
        let (rate, channels, isFloat, interleaved, frames) = c
        let size = isFloat ? 4 : 2
        var flags: AudioFormatFlags = isFloat ? kAudioFormatFlagIsFloat : kAudioFormatFlagIsSignedInteger
        flags |= kAudioFormatFlagIsPacked
        if !interleaved { flags |= kAudioFormatFlagIsNonInterleaved }
        let per = UInt32(interleaved ? size * channels : size)
        var d = AudioStreamBasicDescription(mSampleRate: rate, mFormatID: kAudioFormatLinearPCM, mFormatFlags: flags, mBytesPerPacket: per, mFramesPerPacket: 1, mBytesPerFrame: per, mChannelsPerFrame: UInt32(channels), mBitsPerChannel: UInt32(size * 8), mReserved: 0)
        var format: CMFormatDescription?
        precondition(CMAudioFormatDescriptionCreate(allocator: nil, asbd: &d, layoutSize: 0, layout: nil, magicCookieSize: 0, magicCookie: nil, extensions: nil, formatDescriptionOut: &format) == 0)
        var data = Data()
        func put(_ frame: Int, _ channel: Int) {
            let v = ((frame + phase) * (7 + 4 * channel)) % 2000 - 1000
            if isFloat { withUnsafeBytes(of: Float(v) / 2000) { data.append(contentsOf: $0) } } else { withUnsafeBytes(of: Int16(v)) { data.append(contentsOf: $0) } }
        }
        if interleaved { for f in 0..<frames { for c in 0..<channels { put(f, c) } } } else { for c in 0..<channels { for f in 0..<frames { put(f, c) } } }
        var block: CMBlockBuffer?
        precondition(CMBlockBufferCreateWithMemoryBlock(allocator: nil, memoryBlock: nil, blockLength: data.count, blockAllocator: nil, customBlockSource: nil, offsetToData: 0, dataLength: data.count, flags: 0, blockBufferOut: &block) == 0)
        _ = data.withUnsafeBytes { CMBlockBufferReplaceDataBytes(with: $0.baseAddress!, blockBuffer: block!, offsetIntoDestination: 0, dataLength: data.count) }
        var sample: CMSampleBuffer?
        precondition(CMAudioSampleBufferCreateReadyWithPacketDescriptions(allocator: nil, dataBuffer: block!, formatDescription: format!, sampleCount: frames, presentationTimeStamp: time, packetDescriptions: nil, sampleBufferOut: &sample) == 0)
        return sample!
    }
}
