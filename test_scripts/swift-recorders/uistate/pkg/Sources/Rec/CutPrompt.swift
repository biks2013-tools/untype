import AppKit
import Combine
import Foundation
import SwiftUI
@testable import UntypeCore
@testable import UntypeMac

extension PE {
@MainActor struct Editor {
    var model: UntypeUIModel
    @ViewState var selection = PromptFileStore.descriptors[0].name
    /// Contents on disk, as last read.
    @ViewState var saved: [String: String] = [:]
    /// Editor contents; differs from `saved` while there are unsaved edits.
    @ViewState var drafts: [String: String] = [:]
    @ViewState var loadError: String?
    @ViewState var saveError: String?
    @ViewState var lastSavedName: String?
    var store: PromptFileStore { model.promptStore }

    var descriptor: PromptFileDescriptor {
        PromptFileStore.descriptor(named: selection) ?? PromptFileStore.descriptors[0]
    }
    func shortTitle(_ file: PromptFileDescriptor) -> String {
        file.title.components(separatedBy: " — ").last ?? file.title
    }
    
    func statusText(file: PromptFileDescriptor, problem: String?) -> (String, String) {
        if let loadError {
            return ("exclamationmark.triangle.fill", loadError)
        } else if let saveError {
            return ("exclamationmark.triangle.fill", saveError)
        } else if let problem {
            return ("exclamationmark.triangle", problem)
        } else if isDirty(file.name) {
            return ("text", "Unsaved changes · \(drafts[file.name]?.count ?? 0) characters")
        } else if lastSavedName == file.name {
            return ("checkmark.circle.fill", "Saved — the next push-to-talk turn uses it")
        } else {
            return ("text", "\(drafts[file.name]?.count ?? 0) characters · hot-reloaded on save")
        }
    }
    func constraintNote(_ file: PromptFileDescriptor) -> String {
        var parts: [String] = []
        if !file.placeholders.isEmpty {
            parts.append("required placeholders")
        }
        if !file.required {
            parts.append("optional — leave empty to send nothing")
        }
        if let maxCharacters = file.maxCharacters {
            parts.append("max \(maxCharacters) characters")
        }
        if let maxLines = file.maxLines, let maxLineCharacters = file.maxLineCharacters {
            parts.append("max \(maxLines) lines of \(maxLineCharacters) characters")
        }
        return parts.joined(separator: " · ")
    }
    func draftBinding(_ name: String) -> Binding<String> {
        Binding(
            get: { drafts[name] ?? "" },
            set: { value in
                drafts[name] = value
                saveError = nil
                if lastSavedName == name {
                    lastSavedName = nil
                }
            }
        )
    }

    func isDirty(_ name: String) -> Bool {
        (drafts[name] ?? "") != (saved[name] ?? "")
    }

    func loadAll() {
        do {
            try store.provisionMissing()
            loadError = nil
        } catch {
            loadError = error.localizedDescription
        }
        var nextSaved: [String: String] = [:]
        for file in PromptFileStore.descriptors {
            nextSaved[file.name] = (try? store.read(file)) ?? ""
        }
        // Keep unsaved edits from an earlier visit to the tab.
        for file in PromptFileStore.descriptors where drafts[file.name] == nil || drafts[file.name] == saved[file.name] {
            drafts[file.name] = nextSaved[file.name]
        }
        saved = nextSaved
    }

    /// A file changed on disk: take the new contents, except where the editor
    /// holds unsaved edits.
    func reloadFromDisk() {
        var nextSaved: [String: String] = [:]
        for file in PromptFileStore.descriptors {
            nextSaved[file.name] = (try? store.read(file)) ?? ""
        }
        for file in PromptFileStore.descriptors where !isDirty(file.name) {
            drafts[file.name] = nextSaved[file.name]
        }
        saved = nextSaved
    }

    func save(_ file: PromptFileDescriptor) {
        let content = drafts[file.name] ?? ""
        do {
            try store.write(content, for: file)
            saved[file.name] = content
            saveError = nil
            lastSavedName = file.name
        } catch {
            saveError = error.localizedDescription
        }
    }
func reset() { let file = descriptor
                    drafts[file.name] = file.defaultContent
                    saveError = nil
}
func revert() { let file = descriptor
                    drafts[file.name] = saved[file.name] ?? ""
                    saveError = nil
}
func saveIt() { save(descriptor) }
var flags: [Bool] { let file = descriptor; let draft = drafts[file.name] ?? ""; let problem = PromptFileStore.validationError(draft, for: file)
 return [!file.placeholders.isEmpty || !file.required || file.maxCharacters != nil || file.maxLines != nil, !(draft == file.defaultContent), !(!isDirty(file.name) || problem != nil)] }
}
}
