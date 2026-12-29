import AVFoundation
func go() {
let f = try! AVAudioFile(forReading: URL(fileURLWithPath: "w1/f3/x.m4a"), commonFormat: .pcmFormatInt16, interleaved: false)
let b = AVAudioPCMBuffer(pcmFormat: f.processingFormat, frameCapacity: UInt32(f.length))!
try! f.read(into: b)
try! Data(bytes: b.int16ChannelData![0], count: Int(b.frameLength) * 2).write(to: URL(fileURLWithPath: CommandLine.arguments[1])) }
if CommandLine.arguments.count > 2 { let t = Thread { go(); exit(0) }; t.start(); sleep(5) } else { go() }
