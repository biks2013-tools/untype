import AVFoundation
func go(_ n: Int) {
 let u = URL(fileURLWithPath: "rw.wav"); try? FileManager.default.removeItem(at: u)
 let fmt = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: 16_000, channels: 1, interleaved: false)!
 autoreleasepool {
  let b = AVAudioPCMBuffer(pcmFormat: fmt, frameCapacity: UInt32(n))!; b.frameLength = UInt32(n)
  for i in 0..<n { b.int16ChannelData![0][i] = Int16(i % 1000) }
  let f = try! AVAudioFile(forWriting: u, settings: [AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: 16_000, AVNumberOfChannelsKey: 1, AVLinearPCMBitDepthKey: 16, AVLinearPCMIsFloatKey: false], commonFormat: .pcmFormatInt16, interleaved: false)
  try! f.write(from: b)
 }
 let size = try! Data(contentsOf: u).count
 let r = try! AVAudioFile(forReading: u, commonFormat: .pcmFormatInt16, interleaved: false)
 let b = AVAudioPCMBuffer(pcmFormat: r.processingFormat, frameCapacity: UInt32(r.length))!
 try! r.read(into: b)
 print(n, "file bytes", size, "length", r.length, "read", b.frameLength)
}
for n in [32_050, 32_000, 33_000, 160_000, 1_000_123] { go(n) }
