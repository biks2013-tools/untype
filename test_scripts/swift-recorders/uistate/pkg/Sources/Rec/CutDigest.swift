import AppKit
import Combine
import Foundation
import SwiftUI
@testable import UntypeCore
@testable import UntypeMac

extension DI {
@MainActor
final class VideoDigestModel: ObservableObject {
    static let languages = ["English", "Greek", "French", "German", "Spanish", "Italian"]

    @Published var address = ""
    /// "" = the language spoken in the video.
    @Published var language = ""
    @Published var docx = false
    /// What a request makes (FR-88).
    @Published var output: VideoDigestOutput = .digest
    @Published var running: String?
    @Published var progress = ""
    @Published var waiting = 0
    @Published var problem: String?
    @Published var entries: [VideoDigestEntry] = []

    /// The analysis model: the model of Refine, set by the app.
    var llmConfig: (() throws -> LLMConfig)?
    var onEvent: (String) -> Void = { _ in }

    /// `adding`: an output to add to the folder being resumed (`request.docx`: with a Word document).
    var queue: [(VideoDigestRequest, inbox: (VideoDigestInboxRequest, URL)?, resume: URL?, adding: VideoDigestOutput?)] = []
    var timer: Timer?
    /// The window where a video is talked about (FR-90), made when first used.
    var talkWindow: VideoConversationWindowController?

    init() {}

    /// Opens the conversation window on a video.
    func talk(about entry: VideoDigestEntry) {
        conversationWindow().show(entry)
    }

    /// Opens the conversation window on the video agent (FR-91): new videos,
    /// a chosen one transcribed and talked about, followed and muted channels.
    func talkToAgent() {
        do {
            conversationWindow().showAgent(library: try settings().library)
        } catch {
            problem = error.localizedDescription
        }
    }

    func conversationWindow() -> VideoConversationWindowController {
        let window = talkWindow ?? VideoConversationWindowController()
        talkWindow = window
        window.model.onEvent = onEvent
        window.model.dictating = dictating
        window.model.llm = llmConfig
        window.model.wantsDocx = { [weak self] in self?.docx ?? false }
        window.model.transcribe = { [weak self] url in
            guard let self else { throw VideoDigestError.configuration("untype is closing.") }
            return try await self.transcribe(url)
        }
        window.model.changed = { [weak self] in
            Task { @MainActor in self?.refresh() }
        }
        return window
    }

    /// The library's folder, for the channels sheet; nil (with the reason shown) when it is not set.
    func library() -> URL? {
        do {
            return try settings().library
        } catch {
            problem = error.localizedDescription
            return nil
        }
    }

    /// Only a video's transcript, from its captions, for the agent: through
    /// this model, so the list shows it being made and nothing else starts meanwhile.
    func transcribe(_ url: String) async throws -> URL {
        guard running == nil else {
            throw VideoDigestError.configuration("untype is making another video now. Try again when it is done.")
        }
        running = url
        progress = "Reading the captions"
        defer {
            running = nil
            progress = ""
            if let settings = try? settings() {
                entries = VideoDigestEntry.all(in: settings.library)
            }
            if !queue.isEmpty {
                Task { await runNext() }
            }
        }
        let settings = try settings()
        guard let llmConfig else {
            throw VideoDigestError.configuration("No language model is set for the digest.")
        }
        let pipeline = VideoDigestPipeline(
            media: YtDlpMediaSource(settings: settings),
            analyzer: VideoDigestAnalyzer(llm: try llmConfig()),
            transcriber: nil,
            device: "mac",
            onEvent: { [weak self] line in Task { @MainActor in self?.onEvent("diagnostic.info: [untype] \(line)") } }
        )
        try FileManager.default.createDirectory(at: settings.library, withIntermediateDirectories: true)
        return try await pipeline.transcribe(VideoDigestRequest(url: url, language: language.isEmpty ? nil : language, docx: docx, output: output), library: settings.library, progress: { _ in }).url
    }

    /// The user is dictating with untype: a conversation's model must not hear it.
    var dictating = false {
        didSet { talkWindow?.model.dictating = dictating }
    }

    func settings() throws -> VideoDigestMacSettings {
        try VideoDigestMacSettings.load(MeetingAssistantSettings.environment())
    }

    /// Looks at the library and the iCloud requests now and every 30 s.
    func start() {
        guard timer == nil else { return }
        refresh()
        let timer = Timer(timeInterval: 30, repeats: true) { [weak self] _ in
            Task { @MainActor in self?.refresh() }
        }
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
    }

    func refresh() {
        guard let settings = try? settings() else { return }
        entries = VideoDigestEntry.all(in: settings.library)
        for file in VideoDigestInbox.waiting(settings.library) {
            guard let claimed = VideoDigestInbox.claim(file) else { continue }
            onEvent("diagnostic.info: [untype] video digest: a request from the \(claimed.0.from) was picked up")
            enqueue(claimed.0.request, inbox: claimed, resume: nil)
        }
    }

    var canStart: Bool {
        YouTubeVideo.videoID(from: address) != nil
    }

    func startFromWindow() {
        guard canStart else {
            problem = "This is not a YouTube address."
            return
        }
        problem = nil
        enqueue(VideoDigestRequest(url: address.trimmingCharacters(in: .whitespacesAndNewlines), language: language.isEmpty ? nil : language, docx: docx, output: output), inbox: nil, resume: nil)
        address = ""
    }

    func resume(_ entry: VideoDigestEntry) {
        guard let job = try? VideoDigestPipeline.job(VideoDigestFolder(url: entry.folder)) else { return }
        enqueue(job.request, inbox: nil, resume: entry.folder)
    }

    /// Removes a video from the library (to the Trash).
    func delete(_ entry: VideoDigestEntry) {
        // A conversation about it would write into the deleted folder.
        if talkWindow?.model.entry?.id == entry.id {
            talkWindow?.model.end()
        }
        do {
            try entry.delete()
            onEvent("diagnostic.info: [untype] video digest: a video was moved to the Trash")
        } catch {
            problem = error.localizedDescription
        }
        if let settings = try? settings() {
            entries = VideoDigestEntry.all(in: settings.library)
        }
    }

    /// Opens the page of a video that has only its transcript (made anew, with its conversations).
    func openTranscript(_ entry: VideoDigestEntry) {
        do {
            NSWorkspace.shared.open(try VideoTranscriptPage.write(for: entry.folder))
        } catch {
            problem = error.localizedDescription
        }
    }

    /// Makes the full transcript of a digested video, or the digest of a transcribed one.
    func add(_ output: VideoDigestOutput, to entry: VideoDigestEntry) {
        guard var request = try? VideoDigestPipeline.job(VideoDigestFolder(url: entry.folder)).request else { return }
        request.docx = docx
        enqueue(request, inbox: nil, resume: entry.folder, adding: output)
    }

    func enqueue(_ request: VideoDigestRequest, inbox: (VideoDigestInboxRequest, URL)?, resume: URL?, adding: VideoDigestOutput? = nil) {
        queue.append((request, inbox, resume, adding))
        waiting = queue.count
        if running == nil {
            Task { await runNext() }
        }
    }

    func runNext() async {
        guard !queue.isEmpty else {
            running = nil
            waiting = 0
            return
        }
        let (request, inbox, resume, adding) = queue.removeFirst()
        waiting = queue.count
        running = request.url
        progress = "Starting"
        var made: URL?
        var failure: String?
        do {
            let settings = try settings()
            guard let llmConfig else {
                throw VideoDigestError.configuration("No language model is set for the digest.")
            }
            let environment = try MeetingAssistantSettings.environment()
            let soniox = environment["SONIOX_API_KEY"].flatMap { $0.isEmpty ? nil : SonioxFileTranscriber(apiKey: $0, languageHints: []) }
            let pipeline = VideoDigestPipeline(
                media: YtDlpMediaSource(settings: settings),
                analyzer: VideoDigestAnalyzer(llm: try llmConfig()),
                transcriber: soniox,
                device: "mac",
                onEvent: { [weak self] line in Task { @MainActor in self?.onEvent("diagnostic.info: [untype] \(line)") } }
            )
            let report: @Sendable (String) -> Void = { [weak self] line in
                Task { @MainActor in self?.progress = line }
            }
            try FileManager.default.createDirectory(at: settings.library, withIntermediateDirectories: true)
            let folder: VideoDigestFolder
            if let resume, let adding {
                folder = try await pipeline.add(adding, to: VideoDigestFolder(url: resume), docx: request.docx, progress: report)
            } else if let resume {
                folder = try await pipeline.resume(VideoDigestFolder(url: resume), progress: report)
            } else {
                folder = try await pipeline.run(request, library: settings.library, progress: report)
            }
            made = folder.url
            if inbox == nil {
                let page = adding == .transcript ? folder.transcriptHTML : (adding == .digest ? folder.html : folder.page)
                if let page, FileManager.default.fileExists(atPath: page.path) {
                    NSWorkspace.shared.open(page)
                }
            }
        } catch {
            failure = error.localizedDescription
            if inbox == nil {
                problem = error.localizedDescription
            }
        }
        if let (request, claimed) = inbox {
            VideoDigestInbox.finish(request, claimed: claimed, folder: made, error: failure)
        }
        if let settings = try? settings() {
            entries = VideoDigestEntry.all(in: settings.library)
        }
        running = nil
        progress = ""
        await runNext()
    }
}
@MainActor struct Rules {
 var model: VideoDigestModel
    func status(_ entry: VideoDigestEntry) -> String {
        let date = "DATE"
        if let error = entry.error {
            return "Stopped: \(error)"
        }
        if entry.transcriptOnly {
            return "Transcript, for talking about it · \(date)"
        }
        return entry.stage == .done ? date : "\(entry.stage.rawValue) · \(date)"
    }
 var progress: String { model.progress + (model.waiting > 0 ? " · \(model.waiting) waiting" : "") }
}
}
