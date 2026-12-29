import AppKit
import SwiftUI
import UntypeCore

/// Which side of the meeting the transcription window shows.
public enum TranscriptionChannel: String, CaseIterable, Sendable {
    case both
    case microphone
    case system

    public var title: String {
        switch self {
        case .both: return "Both"
        case .microphone: return "Microphone"
        case .system: return "System"
        }
    }

    public func includes(_ side: MeetingSide) -> Bool {
        switch self {
        case .both: return true
        case .microphone: return side == .you
        case .system: return side == .call
        }
    }
}

/// One line of the transcription window.
public struct TranscriptionLine: Identifiable, Equatable, Sendable {
    public let id: Int
    public let segment: MeetingSegment
}

/// Something attached during the meeting, where the window shows it: after
/// the lines that were there when it was attached (plan-077).
public struct TranscriptionAttachment: Identifiable, Equatable, Sendable {
    public let attachment: MeetingAttachment
    /// How many lines the transcript had when it was attached.
    public let position: Int

    public var id: Int { attachment.id }
}

/// One row of the transcription window, in the order shown.
public enum TranscriptionRow: Identifiable, Equatable, Sendable {
    case line(TranscriptionLine)
    case attachment(TranscriptionAttachment)

    public var id: String {
        switch self {
        case .line(let line): return "line-\(line.id)"
        case .attachment(let attachment): return "attachment-\(attachment.id)"
        }
    }
}

/// The live transcript of the meeting being recorded (kept after it ends,
/// until the next one starts), for the transcription window. Finished
/// segments are only ever added at the end; the words still being spoken
/// are held per side and replaced as they change.
@MainActor
public final class MeetingTranscriptFeed: ObservableObject {
    @Published public private(set) var lines: [TranscriptionLine] = []
    /// The words of the sentence being spoken on each side.
    @Published public private(set) var inProgress: [MeetingSide: String] = [:]
    @Published public private(set) var isRecording = false
    /// The name of the meeting folder (empty before the first recording).
    @Published public private(set) var meetingName = ""
    /// Lines before this id were cleared from the window (they are still in
    /// the meeting's files).
    @Published public private(set) var clearedBefore = 0
    /// The sides whose capture the user has paused.
    @Published public private(set) var paused: Set<MeetingSide> = []
    /// Asks the recorder to pause or resume a side (set by the owner of
    /// the recorder); it answers with `setPaused`.
    public var onPauseRequest: ((_ side: MeetingSide, _ paused: Bool) -> Void)?
    /// What was attached to this meeting, in order (plan-077).
    @Published public private(set) var attachments: [TranscriptionAttachment] = []
    /// The meeting folder (it changes when the meeting is named).
    @Published public private(set) var meetingFolder: URL?
    public var attachmentCount: Int { attachments.count - removedAttachments.count }
    /// Attachments before this one were cleared from the window.
    @Published private var clearedAttachments = 0
    /// What the last attach action did, shown for a moment.
    @Published public private(set) var attachNote: String?
    /// A standing warning about the speech provider's account (low or used-up
    /// balance), shown as a banner above the transcript. It is about the
    /// account, not one meeting, so a new recording keeps it.
    @Published public private(set) var accountWarning: String?
    private var dismissedAccountWarning: String?
    /// Asks the owner of the recorder to attach what the clipboard holds.
    public var onAttachRequest: (() -> Void)?
    /// Asks the owner of the recorder to attach these files or folders
    /// (dropped on the window, or chosen with "Attach a file").
    public var onAttachFilesRequest: (([URL]) -> Void)?
    /// Asks the owner of the recorder to take a line or an attachment out
    /// of the meeting; it answers with `removed`.
    public var onDeleteRequest: ((TranscriptionRow) -> Void)?
    /// Lines and attachments taken out of the meeting.
    @Published private var removedLines: Set<Int> = []
    @Published private var removedAttachments: Set<Int> = []
    /// Asks the owner of the recorder to end the lines being spoken at
    /// their last full stop.
    public var onCutRequest: (() -> Void)?
    private var attachNoteNumber = 0

    public init() {}

    /// A row's Delete: take it out of the meeting (only while it is
    /// recorded: afterwards the files are final).
    public func delete(_ row: TranscriptionRow) {
        guard isRecording else {
            return
        }
        onDeleteRequest?(row)
    }

    /// The answer: the row is out of the meeting.
    public func removed(_ row: TranscriptionRow) {
        switch row {
        case .line(let line): removedLines.insert(line.id)
        case .attachment(let attachment): removedAttachments.insert(attachment.id)
        }
    }

    /// The window's button: what was said so far goes into the transcript.
    public func cutAtLastSentenceEnd() {
        guard isRecording else {
            return
        }
        onCutRequest?()
    }

    /// The window's button: attach the clipboard to this moment.
    public func attachClipboard() {
        guard isRecording else {
            return
        }
        onAttachRequest?()
    }

    /// Files dropped on the window or chosen in the file dialog: attach
    /// them to this moment. False when nothing was asked (not recording,
    /// or no file among them).
    @discardableResult
    public func attachFiles(_ urls: [URL]) -> Bool {
        let files = urls.filter(\.isFileURL)
        guard isRecording, !files.isEmpty else {
            return false
        }
        onAttachFilesRequest?(files)
        return true
    }

    /// Where the meeting's files are.
    public func setMeetingFolder(_ folder: URL?) {
        meetingFolder = folder
        meetingName = folder?.lastPathComponent ?? meetingName
    }

    /// The meeting was named: its folder moved.
    public func folderRenamed(from old: URL, to new: URL) {
        if meetingFolder?.standardizedFileURL == old.standardizedFileURL {
            setMeetingFolder(new)
        }
    }

    /// The file of an attachment (nil before the folder is known).
    public func url(of attachment: MeetingAttachment) -> URL? {
        meetingFolder?.appendingPathComponent(attachment.file)
    }

    /// The rows of `channel` the window shows: its lines, and every
    /// attachment at the place of the conversation it was attached.
    public func rows(for channel: TranscriptionChannel) -> [TranscriptionRow] {
        var rows: [TranscriptionRow] = []
        var pending = attachments.dropFirst(clearedAttachments).filter { !removedAttachments.contains($0.id) }[...]
        for line in lines(for: channel) {
            while let next = pending.first, next.position <= line.id {
                rows.append(.attachment(next))
                pending = pending.dropFirst()
            }
            rows.append(.line(line))
        }
        rows.append(contentsOf: pending.map(TranscriptionRow.attachment))
        return rows
    }

    /// nil clears the banner. A warning the user closed stays closed until
    /// its text changes (the balance in it moved).
    public func setAccountWarning(_ warning: String?) {
        if let warning, warning == dismissedAccountWarning {
            return
        }
        if warning == nil {
            dismissedAccountWarning = nil
        }
        accountWarning = warning
    }

    public func dismissAccountWarning() {
        dismissedAccountWarning = accountWarning
        accountWarning = nil
    }

    /// The answer: what was attached, and what to tell the user.
    public func noteAttach(added: [MeetingAttachment], note: String) {
        attachments.append(contentsOf: added.map { TranscriptionAttachment(attachment: $0, position: lines.count) })
        attachNote = note
        attachNoteNumber += 1
        let number = attachNoteNumber
        Task { @MainActor [weak self] in
            try? await Task.sleep(nanoseconds: 4_000_000_000)
            if self?.attachNoteNumber == number {
                self?.attachNote = nil
            }
        }
    }

    /// The window's button: pause the side, or resume it.
    public func togglePause(_ side: MeetingSide) {
        guard isRecording else {
            return
        }
        onPauseRequest?(side, !paused.contains(side))
    }

    /// The recorder's answer: `side` is paused, or runs.
    public func setPaused(_ isPaused: Bool, side: MeetingSide) {
        if isPaused {
            paused.insert(side)
        } else {
            paused.remove(side)
        }
    }

    /// Empties the window: the lines shown so far are no longer shown. The
    /// recording and its files are not touched; new text keeps coming.
    public func clear() {
        clearedBefore = lines.count
        clearedAttachments = attachments.count
    }

    /// A new recording: the previous transcript goes.
    public func begin(meetingName: String) {
        lines = []
        clearedBefore = 0
        inProgress = [:]
        paused = []
        attachments = []
        removedLines = []
        removedAttachments = []
        clearedAttachments = 0
        meetingFolder = nil
        attachNote = nil
        self.meetingName = meetingName
        isRecording = true
    }

    /// The meeting folder's name, known once the recording runs.
    public func setMeetingName(_ name: String) {
        meetingName = name
    }

    public func add(_ segment: MeetingSegment) {
        lines.append(TranscriptionLine(id: lines.count, segment: segment))
        // The sentence is finished: its words are in the line now.
        inProgress[segment.side] = nil
    }

    public func setInProgress(_ text: String, side: MeetingSide) {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        let next = trimmed.isEmpty ? nil : trimmed
        if inProgress[side] != next {
            inProgress[side] = next
        }
    }

    public func end() {
        inProgress = [:]
        paused = []
        isRecording = false
    }

    /// The finished lines of `channel` that the window shows (those added
    /// since the last clear), in the order they arrived.
    public func lines(for channel: TranscriptionChannel) -> [TranscriptionLine] {
        lines.dropFirst(clearedBefore).filter { !removedLines.contains($0.id) && channel.includes($0.segment.side) }
    }

    /// What has been transcribed so far on `channel`, one finished sentence
    /// per line (`[00:00:07] Speaker 1: text`), for copying.
    public func text(for channel: TranscriptionChannel) -> String {
        lines(for: channel)
            .map { MeetingTranscriptFormat.englishLine($0.segment) }
            .joined(separator: "\n")
    }

    /// The sides of `channel` that have words in progress, microphone first.
    public func inProgressSides(for channel: TranscriptionChannel) -> [MeetingSide] {
        [MeetingSide.you, .call].filter { channel.includes($0) && inProgress[$0] != nil }
    }
}
