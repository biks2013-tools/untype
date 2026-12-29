import AppKit
import SwiftUI
@testable import UntypeCore
@testable import UntypeMac

extension Scenes {
    static let mixed = "Plain **bold** and *italic* and ***both*** with `code here` and ~~struck out~~ and a [link to a page](https://example.invalid). Then a longer sentence in which **several bold words** and `a_code_word` make the lines wrap at other places.\n\n1. first\n2. second with `code`"
    static let longText = "This is a long question that the user typed or dictated: what did the others say about the release, and is there anything that I promised to do before Thursday, apart from the list?"
    static func entryAt(_ name: String, _ stage: VideoDigestJob.Stage, _ output: VideoDigestOutput, html: Bool, transcript: Bool, talk: Bool, title: String) -> VideoDigestEntry {
        let folder = library().appendingPathComponent(name)
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        if talk, let f = try? VideoDigestFolder(url: folder) {
            try? FileManager.default.createDirectory(at: f.segments.deletingLastPathComponent(), withIntermediateDirectories: true)
            try? Data("{}".utf8).write(to: f.segments)
        }
        return VideoDigestEntry(folder: folder, title: title, stage: stage, error: nil, updated: fixedDate, html: html ? folder.appendingPathComponent("digest.html") : nil, transcriptHTML: transcript ? folder.appendingPathComponent("t.html") : nil, output: output)
    }
    static func channelsModel(_ change: (VideoChannelsModel) -> Void) {
        let model = VideoChannelsModel(library: library())
        change(model)
        ReferenceExtra.channels = model
        ReferenceHooks.values["digest.channelsLibrary"] = library().path
    }
    static func saved(_ turns: Int) -> VideoConversationRecord.Saved {
        let all = conversation(state: .listening)!.turns
        return VideoConversationRecord.Saved(file: library().appendingPathComponent("conversations/a.json"), record: VideoConversationRecord(provider: .gemini, model: "m", started: fixedDate, turns: Array(all.prefix(turns))))
    }
    static let extra: [Scene] = [
        transcriptionScene("x-tr-paused", "microphone channel, paused") { feed in
            UserDefaults.standard.set("microphone", forKey: "untype.transcriptionWindow.channel")
            UserDefaults.standard.set(false, forKey: "untype.transcriptionWindow.follow")
            feed.meetingName = "2026-12-27 10.30 Weekly sync"; feed.isRecording = true; feed.lines = transcriptLines(); feed.paused = [.you]
        },
        transcriptionScene("x-tr-mic", "microphone channel, running, long warning") { feed in
            UserDefaults.standard.set("microphone", forKey: "untype.transcriptionWindow.channel")
            feed.meetingName = "2026-12-27 10.30 Weekly sync with a very long name that does not fit into the status line at all"; feed.isRecording = true
            feed.accountWarning = "The Soniox balance is used up: the transcription has stopped. Add credit to your account at the provider's page, then start the recording again."
        },
        transcriptionScene("x-tr-many", "sixty lines") { feed in
            feed.meetingName = "2026-12-27 10.30 Weekly sync"; feed.isRecording = true
            feed.lines = (0..<60).map { i in var l = transcriptLines()[i % 5]; l = TranscriptionLine(id: i, segment: MeetingSegment(startMs: i * 9000, endMs: i * 9000 + 6500, side: l.segment.side, speaker: l.segment.speaker, language: "en", text: l.segment.text, english: nil)); return l }
        },
        assistantScene("x-as-md", "markdown") { model in
            model.hasMeeting = true; model.meetingName = "2026-12-27 10.30 Weekly sync with a very long name that does not fit"
            model.messages = [AssistantMessage(id: 1, role: .user, text: longText), AssistantMessage(id: 2, role: .assistant, text: mixed), AssistantMessage(id: 3, role: .note, text: "A note that is so long that it takes more than one line of the window when it is shown at its first size, which is what is wanted here.")]
            ReferenceHooks.values["assistant.draft"] = longText
        },
        assistantScene("x-as-many", "many messages") { model in
            model.hasMeeting = true; model.meetingName = "M"
            model.messages = (0..<14).map { AssistantMessage(id: $0, role: $0 % 2 == 0 ? .user : .assistant, text: $0 % 2 == 0 ? "Question \($0)" : longText) }
        },
        assistantScene("x-as-recproblem", "a problem with a choice, recording") { model in
            model.hasMeeting = true; model.isRecording = true; model.meetingName = "M"
            model.problem = "The assistant could not be started: the helper ended with an error that is explained in the log of the app."
            model.messages = [AssistantMessage(id: 1, role: .user, text: "Question")]
        },
        digestScene("x-di-mix", "transcript only, talk, long title") { model in
            model.output = .transcript
            model.address = "https://www.youtube.com/watch?v=dQw4w9WgXcQ"
            model.entries = [
                entryAt("a", .transcribed, .digest, html: false, transcript: false, talk: true, title: "A transcript that was read only for talking about it, with a long title that wraps over more than two lines of the row"),
                entryAt("b", .done, .both, html: true, transcript: true, talk: true, title: "Both, with talk"),
                entryAt("c", .done, .transcript, html: false, transcript: true, talk: true, title: "Only the full transcript"),
            ]
            model.problem = "A long problem that takes more than one line: the video could not be downloaded because the network connection was lost while it was being read."
        },
        digestScene("x-di-many", "many entries") { model in
            model.entries = (0..<14).map { entryAt("n\($0)", .done, .digest, html: true, transcript: false, talk: false, title: "Video number \($0)") }
        },
        digestScene("x-ch-lists", "channels, lists filled", settle: 2.0) { model in
            model.entries = []
            channelsModel { m in
                m.channels.follow(VideoChannel(id: "UC1", name: "First channel")); m.channels.follow(VideoChannel(id: "UC2", name: "Second channel"))
                m.channels.mute(VideoChannel(id: "UC3", name: "A muted channel")); m.channels.addTopic("echo cancellation"); m.channels.addTopic("gpui")
                m.problem = "No YouTube channel was found at @nothing."
            }
        },
        digestScene("x-ch-text", "channels, from a text, open", settle: 2.0) { model in
            model.entries = []; ReferenceHooks.flags.insert("channels.fromText")
            channelsModel { m in m.working = true }
        },
        digestScene("x-ch-found", "channels, found", settle: 2.0) { model in
            model.entries = []; ReferenceHooks.flags.insert("channels.fromText"); ReferenceHooks.values["channels.text"] = "https://youtu.be/dQw4w9WgXcQ and more\nsecond line"
            channelsModel { m in
                m.channels.follow(VideoChannel(id: "UC1", name: "First channel")); m.channels.mute(VideoChannel(id: "UC3", name: "A muted channel"))
                var f = YouTubeChannels.Found(); f.channels = [.init(channel: VideoChannel(id: "UC1", name: "First channel"), mentions: 3), .init(channel: VideoChannel(id: "UC3", name: "A muted channel"), mentions: 2), .init(channel: VideoChannel(id: "UC9", name: "A new channel"), mentions: 1)]; f.unread = 2; f.skipped = 0
                m.found = f; m.chosen = ["UC9"]
            }
        },
        digestScene("x-ch-foundmany", "channels, many found", settle: 2.0) { model in
            model.entries = []; ReferenceHooks.flags.insert("channels.fromText"); ReferenceHooks.values["channels.text"] = "text"
            channelsModel { m in
                var f = YouTubeChannels.Found(); f.channels = (0..<12).map { .init(channel: VideoChannel(id: "UD\($0)", name: "Channel \($0)"), mentions: 1) }
                m.found = f
            }
        },
        conversationScene("x-co-reading", "reading an earlier one") { model in
            model.provider = .gemini; model.reading = saved(3)
        },
        conversationScene("x-co-earlier", "earlier conversations and documents, a problem") { model in
            model.provider = .gemini; model.earlier = [saved(3), saved(2)]; model.earlierDocuments = [library().appendingPathComponent("doc.html")]
            model.problem = "The key of the provider is missing."
        },
        conversationScene("x-co-speak", "on demand, closed") { model in
            model.provider = .gemini; model.onDemand = true; model.removesEcho = false
            let c = conversation(state: .listening)!; c.onDemand = true; c.notice = "The connection was lost for a moment."; model.conversation = c
        },
        conversationScene("x-co-send", "on demand, speaking") { model in
            model.provider = .gemini; model.onDemand = true
            let c = conversation(state: .listening)!; c.onDemand = true; c.speaking = true; model.conversation = c
        },
        conversationScene("x-co-muted", "muted") { model in
            model.provider = .gemini; let c = conversation(state: .listening)!; c.muted = true; model.conversation = c
        },
        conversationScene("x-co-connecting", "connecting on demand") { model in
            model.provider = .gemini; model.onDemand = true; let c = conversation(state: .connecting)!; c.onDemand = true; c.turns = []; model.conversation = c
        },
        updateScene("x-up-long", "long notes, long failure") { model in
            model.release = UntypeRelease(tag: "v0.1.0-b113", version: "0.1.0", build: 113, notes: (0..<24).map { "- Change **number** \($0) of `this` build, described in a sentence that is long enough to wrap." }.joined(separator: "\n"), page: URL(string: "https://example.invalid/release")!, archive: URL(string: "https://example.invalid/untype.zip")!, archiveName: "a.zip", checksums: URL(string: "https://example.invalid/c")!)
            model.phase = .failed("The update could not be installed: the signature of the downloaded app does not match the requirement of this one, and nothing was replaced.")
        },
    ]
}
