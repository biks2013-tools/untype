import AppKit
import Combine
import Foundation
import SwiftUI
@testable import UntypeCore
@testable import UntypeMac

extension OT {
@MainActor struct Assistant {
 var model: AssistantStub
    var headerText: String {
        guard model.hasMeeting else {
            return "No meeting"
        }
        return (model.isRecording ? "Recording · " : "Ended · ") + model.meetingName
    }
    var emptyText: String {
        if !model.hasMeeting {
            return "Start a meeting recording, then ask about it here."
        }
        return model.isRecording
            ? "Ask about the meeting while it goes on: what was said, what was decided, what an attachment shows."
            : "Ask about this meeting: what was said, what was decided, what an attachment shows."
    }
}
@MainActor struct Picker {
 var model: PickerStub
    @ViewState var provider = ""
    @ViewState var modelID = ""
    var isCurrent: Bool {
        model.choice == MeetingAssistantSettings.Choice(provider: provider, model: modelID)
    }

    func syncFromChoice() {
        if let choice = model.choice {
            provider = choice.provider
            modelID = choice.model
        }
    }
 func providerChanged() { let new = provider
            if model.catalog?.providers.first(where: { $0.id == new })?.models.contains(where: { $0.id == modelID }) != true {
                modelID = ""
            }
}
}
@MainActor struct Transcript {
 var feed: MeetingTranscriptFeed
 var channelValue: String
 var pendingDelete: TranscriptionRow?
    var channel: TranscriptionChannel {
        TranscriptionChannel(rawValue: channelValue) ?? .both
    }
    var deleteTitle: String {
        if case .attachment = pendingDelete {
            return "Delete this attachment from the meeting?"
        }
        return "Delete this line from the meeting?"
    }

    var deleteMessage: String {
        if case .attachment = pendingDelete {
            return "Its copy in the meeting folder is deleted and it leaves the list of attachments. The original is not touched."
        }
        return "It leaves the transcript and its files. The audio recording is not changed."
    }
    var emptyText: String {
        if feed.isRecording {
            if feed.clearedBefore > 0 {
                return "Cleared. New text will appear here; the meeting's files keep everything."
            }
            if let side = pausableSide, feed.paused.contains(side) {
                return "The \(Self.name(of: side)) is paused. Press Resume to capture it again."
            }
            return channel == .both ? "Listening…" : "Nothing from this side yet."
        }
        return feed.meetingName.isEmpty
            ? "Start a meeting recording to see its transcript here."
            : "Nothing from this side in the last recording."
    }
    /// The side the Pause button of the chosen tab acts on; none on Both.
    var pausableSide: MeetingSide? {
        switch channel {
        case .both: return nil
        case .microphone: return .you
        case .system: return .call
        }
    }

    static func name(of side: MeetingSide) -> String {
        side == .you ? "microphone" : "system audio"
    }

    var statusText: String {
        if let note = feed.attachNote {
            return note
        }
        let attached = feed.attachmentCount == 0 ? "" : " · \(feed.attachmentCount) attached"
        if feed.isRecording {
            let paused = [MeetingSide.you, .call].filter { feed.paused.contains($0) }.map { Self.name(of: $0) }
            if !paused.isEmpty {
                return "Recording · \(paused.joined(separator: " and ")) paused\(attached) · \(feed.meetingName)"
            }
            return "Recording\(attached) · \(feed.meetingName)"
        }
        return feed.meetingName.isEmpty ? "Not recording" : "Ended\(attached) · \(feed.meetingName)"
    }
}
struct Attachment {
 let attachment: MeetingAttachment
    var title: String {
        switch attachment.kind {
        case .image: return "Picture · \(attachment.width ?? 0)×\(attachment.height ?? 0)"
        case .text: return "Text · \(attachment.characters ?? 0) characters"
        case .file: return "File"
        case .folder: return "Folder"
        }
    }
}
@MainActor struct Update {
 var model: UpdateStub
    var statusText: String {
        if !model.canUpdate {
            return "This copy of untype is not an installed app"
        }
        switch model.phase {
        case .checking: return "Looking…"
        case .available: return model.release.map { "Build \($0.build) is available" } ?? "A new version is available"
        case .installing(let message): return message
        case .failed(let message): return message
        case .upToDate: return "untype is up to date (\(UntypeAppVersion.current.label))"
        case .idle: return "untype \(UntypeAppVersion.current.label)"
        }
    }
}
struct Wave {
 var barCount: Int
 var seed: Int
    var bars: [CGFloat] {
        (0..<barCount).map { i in
            let x = Double(i + seed * 7) * 0.31
            let v = sin(x) * 0.4 + sin(x * 2.3) * 0.3 + sin(x * 0.5) * 0.3
            let normalized = max(0.10, min(1.0, v * 0.5 + 0.5))
            return CGFloat(normalized)
        }
    }
}
}
