import AVFoundation
for p in CommandLine.arguments.dropFirst() {
 let f = try! AVAudioFile(forReading: URL(fileURLWithPath: p), commonFormat: .pcmFormatInt16, interleaved: false)
 let b = AVAudioPCMBuffer(pcmFormat: f.processingFormat, frameCapacity: UInt32(f.length))!
 try! f.read(into: b)
 var h: UInt64 = 0xcbf29ce484222325
 for i in 0..<Int(b.frameLength) { let v = b.int16ChannelData![0][i]; for x in [UInt8(truncatingIfNeeded: v), UInt8(truncatingIfNeeded: v >> 8)] { h = (h ^ UInt64(x)) &* 0x100000001b3 } }
 print(p, b.frameLength, String(h, radix: 16))
}
