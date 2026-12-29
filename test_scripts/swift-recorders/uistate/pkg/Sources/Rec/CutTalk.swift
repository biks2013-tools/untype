import AppKit
import Combine
import Foundation
import SwiftUI
@testable import UntypeCore
@testable import UntypeMac

extension TA {
@MainActor
final class VideoTalkModel: ObservableObject {
    @Published var entry: VideoDigestEntry?
    /// The video agent's conversation, not about one video (FR-91): the library it works in.
    @Published var agentLibrary: URL?
    /// The conversations kept for this video (or for the agent), newest first.
    @Published var earlier: [VideoConversationRecord.Saved] = []
    /// An earlier conversation being read.
    @Published var reading: VideoConversationRecord.Saved?
    /// The host's way to transcribe a video for the agent, and to hear that lists changed.
    /// The documents written from them (FR-92), newest first.
    @Published var earlierDocuments: [URL] = []
    /// The text model that writes documents (the digest's), and whether a Word file is wanted too.
    var llm: (() throws -> LLMConfig)?
    var wantsDocx: () -> Bool = { false }
    var transcribe: VideoAgentTools.Transcribe?
    var changed: (@Sendable () -> Void)?

    var title: String { agentLibrary != nil ? "Video agent" : entry?.title ?? "" }
    /// nil until the user chooses one (none is assumed).
    @Published var provider: LiveVoiceProvider? {
        didSet {
            guard let provider, provider != oldValue, !loading else { return }
            // Remembered for the next conversation.
            do {
                try DotenvEditor.upsert([VideoConversationSettings.providerKey: provider.rawValue], into: DotenvEditor.userEnvURL())
            } catch {
                problem = "The choice could not be saved: \(error.localizedDescription)"
            }
        }
    }
    @Published var conversation: VideoConversation?
    @Published var problem: String?
    @Published var level: Float = 0
    @Published var removesEcho = true
    @Published var results = 0
    @Published var contents = 0
    @Published var characters = 0
    /// The microphone opens only on "Speak" (kept between conversations).
    @Published var onDemand = UserDefaults.standard.bool(forKey: "untype.videoTalk.onDemand") {
        didSet {
            UserDefaults.standard.set(onDemand, forKey: "untype.videoTalk.onDemand")
            conversation?.onDemand = onDemand
        }
    }

    var onEvent: (String) -> Void = { _ in }
    var dictating = false {
        didSet { conversation?.dictating = dictating }
    }
    var loading = false
    var watching: AnyCancellable?

    var isTalking: Bool {
        guard let state = conversation?.state else { return false }
        return state == .connecting || state == .listening
    }

    /// Opens on a video; a conversation about another one ends first.
    func open(_ entry: VideoDigestEntry) {
        if self.entry?.id != entry.id || agentLibrary != nil {
            end()
            conversation = nil
            problem = nil
        }
        self.entry = entry
        agentLibrary = nil
        prepare()
    }

    /// Opens on the video agent.
    func openAgent(library: URL) {
        if agentLibrary == nil {
            end()
            conversation = nil
            problem = nil
        }
        entry = nil
        agentLibrary = library
        prepare()
    }

    var conversationsFolder: URL? {
        if let agentLibrary { return VideoAgent.conversations(in: agentLibrary) }
        return entry.flatMap { try? VideoDigestFolder(url: $0.folder) }?.conversations
    }

    func loadEarlier() {
        earlier = conversationsFolder.map(VideoConversationRecord.all(in:)) ?? []
        earlierDocuments = conversationsFolder.map(VideoConversationRecord.documents(in:)) ?? []
    }

    func prepare() {
        reading = nil
        loadEarlier()
        guard let environment = try? MeetingAssistantSettings.environment() else { return }
        loading = true
        if !isTalking {
            provider = VideoConversationSettings.provider(in: environment)
        }
        var missing: [String] = []
        if let search = try? WebSearchSettings.load(environment, missing: &missing), !isTalking {
            (results, contents, characters) = (search.results, search.contents, search.characters)
        }
        loading = false
    }

    /// `continuing`: an earlier conversation to go on from (FR-95).
    func start(continuing: VideoConversationRecord.Saved? = nil) {
        guard entry != nil || agentLibrary != nil, !isTalking else { return }
        problem = nil
        reading = nil
        do {
            var settings = try VideoConversationSettings.load(try MeetingAssistantSettings.environment(), provider: provider)
            settings.search = try WebSearchSettings(results: results, contents: contents, characters: characters)
            let audio = LiveVoiceMacAudio()
            audio.onLevel = { [weak self] level in
                Task { @MainActor in self?.level = level }
            }
            // Without a text model the conversation goes on, without the document tool.
            var documents: VideoConversationDocuments?
            if let config = try? llm?() {
                let docx = wantsDocx()
                documents = VideoConversationDocuments(llm: { config }, docx: { docx }, written: { [weak self] file in
                    Task { @MainActor in
                        NSWorkspace.shared.open(file)
                        self?.loadEarlier()
                    }
                })
            }
            let conversation: VideoConversation
            if let agentLibrary {
                guard let transcribe else {
                    throw VideoDigestError.configuration("The agent cannot transcribe videos here.")
                }
                conversation = VideoAgent.conversation(library: agentLibrary, settings: settings, audio: audio, documents: documents, changed: changed, continuing: continuing, transcribe: transcribe)
            } else if let entry {
                conversation = try VideoConversation(folder: VideoDigestFolder(url: entry.folder), settings: settings, audio: audio, documents: documents, continuing: continuing)
            } else {
                return
            }
            conversation.onEvent = { [weak self] line in self?.onEvent("diagnostic.info: [untype] \(line)") }
            conversation.dictating = dictating
            conversation.onDemand = onDemand
            self.conversation = conversation
            // The buttons follow the conversation's state.
            watching = conversation.objectWillChange.sink { [weak self] _ in self?.objectWillChange.send() }
            Task {
                await conversation.start()
                removesEcho = audio.removesEcho
            }
        } catch {
            problem = error.localizedDescription
        }
    }

    func end() {
        conversation?.end()
        level = 0
        loadEarlier()
    }

    /// The search's numbers as typed, in force from the next search.
    func applySearch() {
        guard let conversation else { return }
        do {
            conversation.searchSettings = try WebSearchSettings(results: results, contents: contents, characters: characters)
            problem = nil
        } catch {
            problem = error.localizedDescription
        }
    }
}
@MainActor struct Turns {
 var conversation: Convo
 let level: Float
 let removesEcho: Bool
    var status: String {
        switch conversation.state {
        case .idle: return ""
        case .connecting: return "Connecting…"
        case .listening:
            if conversation.muted { return "Muted" }
            if conversation.onDemand { return conversation.speaking ? "Listening to you: press Send when done" : "Microphone closed: press Speak" }
            return "Listening"
        case .ended(let reason): return reason.map { "Ended: \($0)" } ?? "Ended. The conversation is saved in the video's folder."
        }
    }

    var color: Color {
        switch conversation.state {
        case .listening: return conversation.muted ? .orange : .green
        case .connecting: return .yellow
        default: return .secondary
        }
    }
}
}
