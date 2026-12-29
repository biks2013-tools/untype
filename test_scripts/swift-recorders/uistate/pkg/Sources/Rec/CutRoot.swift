import AppKit
import Combine
import Foundation
import SwiftUI
@testable import UntypeCore
@testable import UntypeMac

extension RO {
@MainActor struct Root {
 var model: UntypeUIModel
 var showOnboarding = false
 mutating func evaluateOnboarding() {
        if model.settings.compactWindow {
            showOnboarding = false
            return
        }
        if UntypeOnboardingView.recentlySkipped() {
            return
        }
        let micOK = UntypeStatusToneMap.microphone(model.settings.microphoneStatus) == .ok
        let axOK = UntypeStatusToneMap.accessibility(model.settings.accessibilityStatus) == .ok
        let credOK = UntypeStatusToneMap.credential(model.settings.apiKeyStatus) == .ok
        if !(micOK && axOK && credOK) {
            showOnboarding = true
        }
    }
    var appearanceIcon: String {
        switch model.settings.appearance {
        case "light": return "sun.max"
        case "dark": return "moon.fill"
        default: return "circle.lefthalf.filled"
        }
    }
    var outputSymbol: String {
        switch (model.settings.clipboard, model.settings.focusedInput) {
        case (true, true): return "doc.on.clipboard"
        case (true, false): return "doc.on.doc"
        case (false, true): return "keyboard"
        default: return "circle.slash"
        }
    }

    var outputLabel: String {
        switch (model.settings.clipboard, model.settings.focusedInput) {
        case (true, true): return "clipboard + input"
        case (true, false): return "clipboard"
        case (false, true): return "focused input"
        default: return "off"
        }
    }

    var outputTone: UntypeStatusTone {
        (model.settings.clipboard || model.settings.focusedInput) ? .accent : .off
    }

    var permissionLabel: String {
        let micOK = model.settings.microphoneStatus.lowercased().contains("grant") || model.settings.microphoneStatus.lowercased().contains("ok") || model.settings.microphoneStatus.lowercased().contains("authorized")
        let axOK = UntypeStatusToneMap.accessibility(model.settings.accessibilityStatus) == .ok
        if !micOK { return "needs mic" }
        if !axOK { return "needs ax" }
        return "ok"
    }

    var permissionTone: UntypeStatusTone {
        permissionLabel == "ok" ? .ok : .warn
    }
    static let eventsFilterChoices: [(label: String, value: String)] = [
        ("All", "all"),
        ("Warnings", "warnings"),
        ("Provider", "provider"),
        ("Audio", "audio"),
        ("Hotkey", "hotkey"),
        ("Protocol", "protocol")
    ]
    func filteredEvents(_ events: [String], filter: String) -> [String] {
        switch filter {
        case "warnings":
            return events.filter { $0.localizedCaseInsensitiveContains("warning") || $0.localizedCaseInsensitiveContains("error") }
        case "provider":
            return events.filter {
                let lower = $0.lowercased()
                return lower.contains("soniox") || lower.contains("elevenlabs") || lower.contains("google") || lower.contains("llm") || lower.contains("provider") || lower.contains("stt")
            }
        case "audio":
            return events.filter { $0.localizedCaseInsensitiveContains("audio") || $0.localizedCaseInsensitiveContains("capture") || $0.localizedCaseInsensitiveContains("mic") }
        case "hotkey":
            return events.filter { $0.localizedCaseInsensitiveContains("hotkey") || $0.localizedCaseInsensitiveContains("ptt") || $0.localizedCaseInsensitiveContains("push") }
        case "protocol":
            return events.filter { $0.localizedCaseInsensitiveContains("protocol") || $0.localizedCaseInsensitiveContains("operator") || $0.localizedCaseInsensitiveContains("section") }
        default:
            return events
        }
    }

    func eventLineColor(_ line: String) -> Color {
        let lower = line.lowercased()
        if lower.contains("error") { return UntypeDesignTokens.recordingRed }
        if lower.contains("warning") { return UntypeDesignTokens.warnGold }
        return .primary
    }
    func historyStatusColor(_ status: String) -> Color {
        let lower = status.lowercased()
        if lower.contains("warn") || lower.contains("issue") || lower.contains("error") { return UntypeDesignTokens.warnGold }
        if lower.contains("closed") || lower.contains("done") || lower.contains("recorded") { return UntypeDesignTokens.accentAmber }
        return .secondary
    }
}
@MainActor struct Mini {
 var model: UntypeUIModel
}
@MainActor struct Onboarding {
 var model: UntypeUIModel
    var hotkeyTokens: [String] {
        let separator: Character = model.settings.hotkey.contains("+") ? "+" : "-"
        return model.settings.hotkey.split(separator: separator).map { String($0) }
    }

    var needsMic: Bool {
        UntypeStatusToneMap.microphone(model.settings.microphoneStatus) != .ok
    }

    var needsAccessibility: Bool {
        UntypeStatusToneMap.accessibility(model.settings.accessibilityStatus) != .ok
    }

    var needsCredential: Bool {
        UntypeStatusToneMap.credential(model.settings.apiKeyStatus) != .ok
    }

    var readyCount: Int {
        [!needsMic, !needsAccessibility, !needsCredential].filter { $0 }.count
    }

    var footerSummary: String {
        "\(readyCount) of 3 ready · macOS 14+ · Swift 6 · untype"
    }

    var primaryActionTitle: String {
        if needsAccessibility { return "Grant \(UntypeSettingsDeepLink.accessibilityPaneName)" }
        if needsMic { return "Grant Microphone" }
        if needsCredential { return "Set keys" }
        return "Get started"
    }

    var primaryActionURL: URL? {
        if needsAccessibility { return URL(string: UntypeSettingsDeepLink.url(for: .accessibility)) }
        if needsMic { return URL(string: UntypeSettingsDeepLink.url(for: .microphone)) }
        return nil
    }
}
@MainActor struct Credentials {
 var model: UntypeUIModel
 var onDismiss: () -> Void
    @ViewState var values: [String: String] = [:]
    @ViewState var original: [String: String] = [:]
    @ViewState var errorMessage: String?
    struct Field {
        let key: String
        let label: String
        let secret: Bool
        let hint: String
    }

    static let speechFields: [Field] = [
        Field(key: "SONIOX_API_KEY", label: "Soniox API key", secret: true, hint: "Required when the provider is Soniox (default)."),
        Field(key: "SONIOX_ORGANIZATION_API_KEY", label: "Soniox organization key", secret: true, hint: "Optional; reads the balance for the low-balance warning."),
        Field(key: "ELEVENLABS_API_KEY", label: "ElevenLabs API key", secret: true, hint: "Required when the provider is ElevenLabs."),
        Field(key: "GOOGLE_API_KEY", label: "Google Gemini API key", secret: true, hint: "Required when the provider is Google; also used for refinement with the google LLM provider.")
    ]

    static let llmFields: [Field] = [
        Field(key: "AZURE_OPENAI_API_KEY", label: "Azure OpenAI API key", secret: true, hint: "Required for refinement with the azure-openai provider."),
        Field(key: "AZURE_OPENAI_ENDPOINT", label: "Azure OpenAI endpoint", secret: false, hint: "https://<resource>.openai.azure.com"),
        Field(key: "AZURE_OPENAI_DEPLOYMENT", label: "Azure OpenAI deployment", secret: false, hint: "Deployment name, e.g. gpt-5.4"),
        Field(key: "AZURE_OPENAI_API_VERSION", label: "Azure OpenAI API version", secret: false, hint: "Leave empty to use the built-in default."),
        Field(key: "ANTHROPIC_FOUNDRY_API_KEY", label: "Claude on Azure Foundry key", secret: true, hint: "Foundry resource key; required with the azure-anthropic provider."),
        Field(key: "ANTHROPIC_FOUNDRY_RESOURCE", label: "Foundry resource name", secret: false, hint: "e.g. my-resource (https://my-resource.services.ai.azure.com)"),
        Field(key: "ANTHROPIC_API_KEY", label: "Anthropic API key", secret: true, hint: "Required with the anthropic provider (api.anthropic.com)."),
        Field(key: "DEEPSEEK_API_KEY", label: "DeepSeek API key", secret: true, hint: "Required with the deepseek provider (api.deepseek.com).")
    ]
    var hasChanges: Bool {
        Self.allKeys.contains { (values[$0] ?? "") != (original[$0] ?? "") }
    }

    var changedSummary: String {
        let changed = Self.allKeys.filter { (values[$0] ?? "") != (original[$0] ?? "") }
        if changed.isEmpty { return "No changes" }
        return "\(changed.count) change\(changed.count == 1 ? "" : "s") pending"
    }

    static var allKeys: [String] {
        (speechFields + llmFields).map(\.key)
    }

    func load() {
        let current = model.loadCredentialValues()
        original = current
        values = current
    }

    func save() {
        var changes: [String: String] = [:]
        for key in Self.allKeys where (values[key] ?? "") != (original[key] ?? "") {
            changes[key] = values[key] ?? ""
        }
        guard !changes.isEmpty else {
            onDismiss()
            return
        }
        do {
            try model.saveCredentials(changes)
            onDismiss()
        } catch {
            errorMessage = error.localizedDescription
        }
    }
 func setValue(_ k: String, _ v: String) { values[k] = v }
}
@MainActor static func needsSetup(_ settings: UntypeUISettings) -> Bool {
        if settings.compactWindow || UntypeOnboardingView.recentlySkipped() {
            return false
        }
        let micOK = UntypeStatusToneMap.microphone(settings.microphoneStatus) == .ok
        let axOK = UntypeStatusToneMap.accessibility(settings.accessibilityStatus) == .ok
        let credOK = UntypeStatusToneMap.credential(settings.apiKeyStatus) == .ok
        return !(micOK && axOK && credOK)
    }
}
