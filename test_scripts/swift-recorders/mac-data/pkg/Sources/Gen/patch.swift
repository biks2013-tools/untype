import Foundation
@testable import UntypeCore
@testable import UntypeMac
func patch(_ o:[String:Any])->UntypeUISettingsPatch{
 var p=UntypeUISettingsPatch()
 if let v=o["provider"] { p.provider = dec(v,String.self) }
 if let v=o["model"] { p.model = dec(v,String.self) }
 if let v=o["languages"] { p.languages = dec(v,[String].self) }
 if let v=o["sampleRate"] { p.sampleRate = (v as! NSNumber).intValue }
 if let v=o["endpointDetection"] { p.endpointDetection = dec(v,Bool.self) }
 if let v=o["quickClose"] { p.quickClose = dec(v,Bool.self) }
 if let v=o["protocolMode"] { p.protocolMode = dec(v,String.self) }
 if let v=o["refine"] { p.refine = dec(v,Bool.self) }
 if let v=o["translate"] { p.translate = dec(v,Bool.self) }
 if let v=o["clipboard"] { p.clipboard = dec(v,Bool.self) }
 if let v=o["focusedInput"] { p.focusedInput = dec(v,Bool.self) }
 if let v=o["ask"] { p.ask = dec(v,Bool.self) }
 if let v=o["followup"] { p.followup = dec(v,Bool.self) }
 if let v=o["selection"] { p.selection = dec(v,Bool.self) }
 if let v=o["alternative"] { p.alternative = dec(v,Bool.self) }
 if let v=o["screenshot"] { p.screenshot = dec(v,Bool.self) }
 if let v=o["windowText"] { p.windowText = dec(v,Bool.self) }
 if let v=o["selectionRole"] { p.selectionRole = dec(v,String.self) }
 if let v=o["perTurnOperators"] { p.perTurnOperators = dec(v,[String].self) }
 if let v=o["translationPolicy"] { p.translationPolicy = dec(v,String.self) }
 if let v=o["llmEnabled"] { p.llmEnabled = dec(v,Bool.self) }
 if let v=o["llmProvider"] { p.llmProvider = dec(v,String.self) }
 if let v=o["llmModel"] { p.llmModel = dec(v,String.self) }
 if let v=o["llmStreaming"] { p.llmStreaming = dec(v,Bool.self) }
 if let v=o["voiceCommands"] { p.voiceCommands = dec(v,Bool.self) }
 if let v=o["altLlmProvider"] { p.altLlmProvider = dec(v,String.self) }
 if let v=o["altLlmModel"] { p.altLlmModel = dec(v,String.self) }
 if let v=o["alt2LlmProvider"] { p.alt2LlmProvider = dec(v,String.self) }
 if let v=o["alt2LlmModel"] { p.alt2LlmModel = dec(v,String.self) }
 if let v=o["hotkeyEnabled"] { p.hotkeyEnabled = dec(v,Bool.self) }
 if let v=o["hotkey"] { p.hotkey = dec(v,String.self) }
 if let v=o["selectionHotkeyEnabled"] { p.selectionHotkeyEnabled = dec(v,Bool.self) }
 if let v=o["selectionHotkey"] { p.selectionHotkey = dec(v,String.self) }
 if let v=o["windowWidth"] { p.windowWidth = (v as! NSNumber).doubleValue }
 if let v=o["windowHeight"] { p.windowHeight = (v as! NSNumber).doubleValue }
 if let v=o["monitorSidebarExpanded"] { p.monitorSidebarExpanded = dec(v,Bool.self) }
 if let v=o["settingsExpanded"] { p.settingsExpanded = dec(v,Bool.self) }
 if let v=o["selectedMonitorTab"] { p.selectedMonitorTab = dec(v,String.self) }
 if let v=o["selectedEventsFilter"] { p.selectedEventsFilter = dec(v,String.self) }
 if let v=o["compactWindow"] { p.compactWindow = dec(v,Bool.self) }
 if let v=o["appearance"] { p.appearance = dec(v,String.self) }
 if let v=o["overlayAlwaysVisible"] { p.overlayAlwaysVisible = dec(v,Bool.self) }
 if let v=o["pushToAct"] { p.pushToAct = dec(v,PushToActPreferences.self) }
 if let v=o["overlayPosition"] { p.overlayPosition = dec(v,UntypeOverlayPosition.self) }
 if let v=o["resetOverlayPosition"] { p.resetOverlayPosition = dec(v,Bool.self) }
 if let v=o["experimentalOperators"] { p.experimentalOperators = dec(v,Bool.self) }
 if let v=o["meeting"] { p.meeting = dec(v,MeetingPreferences.self) }
 if let v=o["pinnedOperators"] { p.pinnedOperators = dec(v,[String].self) }
 if let v=o["handsFree"] { p.handsFree = dec(v,HandsFreePreferences.self) }
 if let v=o["voiceFilter"] { p.voiceFilter = dec(v,VoiceFilterPreferences.self) }
 if let v=o["balanceAlert"] { p.balanceAlert = dec(v,BalanceAlertPreferences.self) }
 return p
}
func dec<T:Decodable>(_ v:Any,_ t:T.Type)->T{ try! JSONDecoder().decode(T.self,from:JSONSerialization.data(withJSONObject:v,options:.fragmentsAllowed)) }
