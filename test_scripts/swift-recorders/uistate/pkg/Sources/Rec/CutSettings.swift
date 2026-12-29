import AppKit
import Combine
import Foundation
import SwiftUI
@testable import UntypeCore
@testable import UntypeMac

extension SE {
@MainActor struct Rules {
 var model: UntypeUIModel
    var meetingAudioSources: String {
        model.settings.meeting.audioSources ?? MeetingAudioSources.both.rawValue
    }
    var speechProvider: STTProvider {
        STTProvider(rawValue: model.settings.provider) ?? .soniox
    }

    var speechProviderCaption: String {
        switch speechProvider {
        case .soniox:
            return "Uses SONIOX_API_KEY. Meeting recording always uses Soniox."
        case .elevenlabs:
            return "Uses ELEVENLABS_API_KEY. One language or “auto”. Meeting recording needs Soniox as the provider."
        case .google:
            return "Uses GOOGLE_API_KEY (the same key as the Google LLM provider). Sample rate must be 16000 Hz. Meeting recording needs Soniox as the provider."
        }
    }
    func languageModelCheckTone(_ outcome: LLMConnectionCheck.Outcome) -> UntypeStatusTone {
        switch outcome {
        case .works: return .ok
        case .notConfigured: return .off
        case .failed, .notSetUp: return .warn
        }
    }
    var selectionHotkeyCaption: String {
        if !model.settings.hotkeyEnabled {
            return "Needs the push-to-talk hotkey listener: enable Push to talk."
        }
        return "Select text in any app and press the hotkey: a pop-up shows the model (primary, Alternative, Alternative 2), the operators and the translation direction (L switches model, letters toggle, 1–3 translate to a language and turn Translate on). Enter runs and the result replaces the selection; Esc cancels. Push-to-Act remembers its own choices for next time, separately from the push-to-talk operators. No recording."
    }

    var hotkeyStatus: String {
        if !model.settings.hotkeyEnabled {
            return "Disabled"
        }
        if model.hotkeyMonitorStatus != "disabled" {
            return model.hotkeyMonitorStatus
        }
        return "Accessibility/Input Monitoring may be required for release detection"
    }

    var languagesBinding: Binding<String> {
        Binding(
            get: { model.settings.languages.joined(separator: ", ") },
            set: { value in
                model.update(UntypeUISettingsPatch(languages: value.split(separator: ",").map { String($0) }))
            }
        )
    }

    var alternativeLLMCaption: String {
        let settings = model.settings
        if settings.altLlmProvider.isEmpty {
            return "Not configured. With the Alternative operator (L) on, refine, translate and Ask then do not call any LLM."
        }
        if settings.altLlmModel.isEmpty {
            return "Set the model to use the alternative LLM (for azure-openai, the deployment name)."
        }
        return "With the Alternative operator (L) on, refine, translate and Ask use \(settings.altLlmProvider) / \(settings.altLlmModel), with the same prompts and the provider's keys from Permissions & Keys."
    }

    var alternative2LLMCaption: String {
        let settings = model.settings
        if settings.alt2LlmProvider.isEmpty {
            return "Not configured. A second model the Push-to-Act pop-up can pick (L cycles the models)."
        }
        if settings.alt2LlmModel.isEmpty {
            return "Set the model to use the second alternative LLM (for azure-openai, the deployment name)."
        }
        return "The Push-to-Act pop-up can run refine, translate and Ask with \(settings.alt2LlmProvider) / \(settings.alt2LlmModel), with the same prompts and the provider's keys from Permissions & Keys."
    }
    func patch<T>(for keyPath: WritableKeyPath<UntypeUISettings, T>, value: T) -> UntypeUISettingsPatch {
        switch keyPath {
        case \UntypeUISettings.provider:
            // The model follows the provider: another provider's model would
            // be refused by this one.
            guard let raw = value as? String, let provider = STTProvider(rawValue: raw) else {
                return UntypeUISettingsPatch(provider: value as? String)
            }
            return UntypeUISettingsPatch(
                provider: raw,
                model: STTProvider.model(model.settings.model, movingTo: provider)
            )
        case \UntypeUISettings.model:
            return UntypeUISettingsPatch(model: value as? String)
        case \UntypeUISettings.endpointDetection:
            return UntypeUISettingsPatch(endpointDetection: value as? Bool)
        case \UntypeUISettings.quickClose:
            return UntypeUISettingsPatch(quickClose: value as? Bool)
        case \UntypeUISettings.protocolMode:
            return UntypeUISettingsPatch(protocolMode: value as? String)
        case \UntypeUISettings.refine:
            return UntypeUISettingsPatch(refine: value as? Bool)
        case \UntypeUISettings.translate:
            return UntypeUISettingsPatch(translate: value as? Bool)
        case \UntypeUISettings.clipboard:
            return UntypeUISettingsPatch(clipboard: value as? Bool)
        case \UntypeUISettings.focusedInput:
            return UntypeUISettingsPatch(focusedInput: value as? Bool)
        case \UntypeUISettings.ask:
            return UntypeUISettingsPatch(ask: value as? Bool)
        case \UntypeUISettings.selectionRole:
            return UntypeUISettingsPatch(selectionRole: value as? String)
        case \UntypeUISettings.translationPolicy:
            return UntypeUISettingsPatch(translationPolicy: value as? String)
        case \UntypeUISettings.llmEnabled:
            return UntypeUISettingsPatch(llmEnabled: value as? Bool)
        case \UntypeUISettings.llmProvider:
            return UntypeUISettingsPatch(llmProvider: value as? String)
        case \UntypeUISettings.llmModel:
            return UntypeUISettingsPatch(llmModel: value as? String)
        case \UntypeUISettings.altLlmProvider:
            return UntypeUISettingsPatch(altLlmProvider: value as? String)
        case \UntypeUISettings.altLlmModel:
            return UntypeUISettingsPatch(altLlmModel: value as? String)
        case \UntypeUISettings.alt2LlmProvider:
            return UntypeUISettingsPatch(alt2LlmProvider: value as? String)
        case \UntypeUISettings.alt2LlmModel:
            return UntypeUISettingsPatch(alt2LlmModel: value as? String)
        case \UntypeUISettings.alternative:
            return UntypeUISettingsPatch(alternative: value as? Bool)
        case \UntypeUISettings.screenshot:
            return UntypeUISettingsPatch(screenshot: value as? Bool)
        case \UntypeUISettings.windowText:
            return UntypeUISettingsPatch(windowText: value as? Bool)
        case \UntypeUISettings.experimentalOperators:
            return UntypeUISettingsPatch(experimentalOperators: value as? Bool)
        case \UntypeUISettings.voiceCommands:
            return UntypeUISettingsPatch(voiceCommands: value as? Bool)
        case \UntypeUISettings.hotkeyEnabled:
            return UntypeUISettingsPatch(hotkeyEnabled: value as? Bool)
        case \UntypeUISettings.hotkey:
            return UntypeUISettingsPatch(hotkey: value as? String)
        case \UntypeUISettings.selectionHotkeyEnabled:
            return UntypeUISettingsPatch(selectionHotkeyEnabled: value as? Bool)
        case \UntypeUISettings.selectionHotkey:
            return UntypeUISettingsPatch(selectionHotkey: value as? String)
        default:
            return UntypeUISettingsPatch()
        }
    }
static var c869: String { "When your Soniox credit drops below this amount, a warning appears in History (in the untype window) and above the meeting Transcription window: once in History, and again a day later if it is still low. A macOS notification is sent only when the balance is used up. untype reads the balance every 15 minutes and after each meeting. Soniox shows the balance only to an organization API key, not to the transcription key: an organization admin creates one at console.soniox.com (Settings → Organization API keys → Create API key), and you paste it as Soniox organization key in Permissions & Keys. Real-time transcription costs about $\(String(format: "%.2f", SonioxPricing.realtimeUsdPerHour)) per hour." }
static var c935: String { "Names, abbreviations and terms that are not heard right. Type the word exactly as it must be written and press Add: speech recognition is told to expect it (Soniox and ElevenLabs; ElevenLabs takes words of up to 20 characters). Then press Teach and say only that word, for \(UntypeUIModel.dictionaryTeachSeconds) seconds; nothing is typed. If it is still written differently, untype remembers that form (“Heard as”) and writes your word in its place in every dictation. Remove a heard form that is also an ordinary word you use. The dictionary is kept on this Mac (~/.tool-agents/untype/dictionary.json); the words are sent to the speech provider at the start of every dictation." }
static var c965: String { "On: when other people talk around you, only your words are written. Press Learn in a quiet moment and read a sentence aloud for \(UntypeUIModel.voiceLearnSeconds) seconds; nothing is typed. untype saves a few seconds of your voice on this Mac (~/.tool-agents/untype/voice-sample.wav) and sends them to Soniox at the start of every dictation, so Soniox can tell which speaker is you. While two people talk at the same moment some words can still be mixed up, and the first words after a cold start can arrive a little later. Works with Soniox." }
var mute: String { model.settings.meeting.mutesMicrophoneWhileDictating
                ? "Push-to-talk and Push-to-Act work while a meeting is recorded. On: during a push-to-talk turn the meeting gets silence from your microphone, so what you dictate stays out of the transcript, the transcription window and the saved audio. The call's side is still recorded. This does not mute you in the call itself: do that in Teams or Zoom."
                : "Push-to-talk and Push-to-Act work while a meeting is recorded. Off: what you dictate is also recorded in the meeting, as your side of the conversation." }
var vc: String { model.settings.voiceCommands
                ? "Spoken commands such as “command translate on” or “command send” are recognised."
                : "Spoken commands are ignored: everything you say is dictated text. Use the hotkey letters or the menu to change operators." }
var ex: String { model.settings.experimentalOperators
                ? "Follow-up, Selection, Screenshot and Window text are still being worked on and may change."
                : "Off: Follow-up (F), Selection (S), Screenshot (W) and Window text (X) are switched off and not shown in the overlay, the menu or the hotkey letters." }
var folder: String { model.settings.meeting.folderURL.path.replacingOccurrences(of: NSHomeDirectory(), with: "~") }
var silence: String { model.settings.meeting.silenceMinutes == 0 ? "Off" : "\(model.settings.meeting.silenceMinutes) min" }
var position: String { model.settings.overlayPosition == nil ? "Bottom centre" : "Custom" }
}
static func options(_ current: String) -> [[String]] { LLMProvider.selectable(current: current).map { provider in
            let runs = LLMProvider(rawValue: provider)?.isImplemented ?? false
 return [runs ? provider : "\(provider) (not available)", provider] } }
}
