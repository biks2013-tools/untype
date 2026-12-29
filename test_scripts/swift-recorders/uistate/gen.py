#!/usr/bin/env python3
"""Cuts the code under test out of the copied Swift sources into Sources/Rec/Cut*.swift,
where the AppKit types it names are the stand-ins of Fakes.swift."""
import re, os
R=os.path.dirname(os.path.abspath(__file__))+'/pkg/Sources/'
def src(f): return open(R+'UntypeMac/'+f+'.swift').read().split('\n')
N=src('NativeUntypeUILauncher'); P=src('PushToActPanel'); M=src('UntypeMenuBarController'); MP=src('UntypeMenuBarPanel')
PS=src('PaneScrollMemory'); SW=src('UntypeSettingsWindow'); PR=src('UntypePromptSettingsView'); C=src('CaretIndicator')
VD=src('VideoDigestWindow'); VC=src('VideoConversationWindow'); MA=src('MeetingAssistant'); TW=src('TranscriptionWindow')
UP=src('UntypeUpdater'); DS=src('UntypeDesignSystem')
def cut(L,*rs):
    out=[]
    for a,b in rs: out+=L[a-1:b]
    t='\n'.join(out)
    # @State has a macro of its own in SwiftUI, which a stand-in of the same name does not hide.
    return re.sub(r'\b(fileprivate|private)(\(set\))? ','',t).replace('@State ','@ViewState ')
def lit(L,n):  # the first string literal of a line, as an expression
    return re.search(r'"(?:[^"\\]|\\\((?:[^()]|\((?:[^()]|\([^()]*\))*\))*\)|\\.)*"',L[n-1]).group(0)
def write(name,text):
    open(R+'Rec/'+name,'w').write('import AppKit\nimport Combine\nimport Foundation\nimport SwiftUI\n@testable import UntypeCore\n@testable import UntypeMac\n\n'+text+'\n')
def conds(L,lines):
    r=[]
    for n,tag in lines:
        c=re.search(r'if (.*) \{\s*$',L[n-1]).group(1); r.append(f'if {c} {{ return "{tag}" }}')
    return '\n'.join(r)

write('CutOverlay.swift','extension OV {\n'+cut(N,(4438,5155),(5157,5207))+'\n@MainActor struct Rules {\n var controller: UntypeOverlayController\n'
  +cut(N,(5215,5215),(5220,5220),(5224,5273),(5277,5352),(5376,5399),(5489,5493))
  +'\nvar content: String {\n'+conds(N,[(5841,'naming'),(5843,'reminder'),(5845,'saved'),(5847,'notice'),(5870,'tray'),(5873,'meeting'),(5875,'invisible')])+'\nreturn "trace"\n}\n'
  +'}\n}\n'+cut(N,(7422,7449)))
write('CutPush.swift','extension PU {\n'+cut(P,(14,209),(350,391))+'\nstruct Labels {\n static '+cut(P,(212,212)).strip().replace('static ','')+'\n'+cut(P,(302,308))
  +'\n@MainActor static func characterLine(_ state: PushToActPanelState) -> String {\n Text2'+cut(P,(222,223)).strip()[4:]+'.text\n}\n@MainActor static func footer(_ state: PushToActPanelState) -> String { '+cut(P,(281,281)).strip()[5:-1]+' }\n}\n}')
write('CutMenu.swift','extension MB {\n'+cut(M,(13,149))+'\n@MainActor struct Panel {\n var model: UntypeUIModel\n var selectedTab: Tab = .controls\n'
  +cut(MP,(18,21),(25,27),(118,135),(271,276),(286,318),(412,418))
  +'\n var providerLine: String { '+cut(MP,(99,99)).strip()[5:-1]+' }\n var overlayNote: String { '+cut(MP,(263,265)).strip()[5:-1]+' }\n'
  +' var summary: String { let active = operatorEntries.filter(\\.isOn); return '+cut(MP,(342,342)).strip()[5:-1]+' }\n}\n}\n'+cut(M,(151,163)).replace('extension NSWindow','extension NSWindow'))
write('CutPane.swift','extension PA {\n'+cut(PS,(9,28))+'\nstruct UntypePaneScrollMemory {\n'+cut(PS,(63,140))+'\n}\n'+cut(SW,(8,61))+'\n}\nextension PA.UntypeSettingsWindowController: NSWindowDelegate {\n'+cut(SW,(1427,1431)).replace('UntypePaneScrollMemory.','PA.UntypePaneScrollMemory.')+'\n}')
cap=lambda n: 'static var c%d: String { %s }'%(n,lit(SW,n))
write('CutSettings.swift','extension SE {\n@MainActor struct Rules {\n var model: UntypeUIModel\n'+cut(SW,(501,503),(774,787),(1172,1178),(1285,1331),(1349,1418)).replace('model.update(','model.update(')
  +'\n'+cap(869)+'\n'+cap(935)+'\n'+cap(965)
  +'\nvar mute: String { '+cut(SW,(599,601)).strip()[8:-1]+' }\nvar vc: String { '+cut(SW,(978,980)).strip()[8:-1]+' }\nvar ex: String { '+cut(SW,(1031,1033)).strip()[8:-1]+' }\n'
  +'var folder: String { '+cut(SW,(607,607)).strip()[5:-1]+' }\nvar silence: String { '+cut(SW,(636,636)).strip()[5:-1]+' }\nvar position: String { '+cut(SW,(446,446)).strip()[5:-1]+' }\n'
  +'}\nstatic func options(_ current: String) -> [[String]] { LLMProvider.selectable(current: current).map { provider in\n'+cut(SW,(1139,1139))+'\n return [runs ? provider : "\\(provider) (not available)", provider] } }\n'
  +'}')
st=cut(PR,(152,179)).replace('@ViewBuilder','').replace('some View','(String, String)')
st=re.sub(r'\n\s*\.\w+\(.*\)','',st); st=re.sub(r'Label\((.*), systemImage: (".*?")\)',r'return (\2, \1)',st); st=re.sub(r'(?m)^(\s*)Text\((.*)\)$',r'\1return ("text", \2)',st)
write('CutPrompt.swift','extension PE {\n@MainActor struct Editor {\n'+cut(PR,(12,20),(36,40),(69,71)).replace('@ObservedObject ','')+'\n'+st+'\n'+cut(PR,(181,196),(200,258))
  +'\nfunc reset() { let file = descriptor\n'+cut(PR,(129,130))+'\n}\nfunc revert() { let file = descriptor\n'+cut(PR,(135,136))+'\n}\nfunc saveIt() { save(descriptor) }\n'
  +'var flags: [Bool] { let file = descriptor; let draft = drafts[file.name] ?? ""; let problem = PromptFileStore.validationError(draft, for: file)\n return ['
  +cut(PR,(103,103)).strip()[3:-2]+', !'+re.search(r'disabled(\(.*\))$',PR[131].strip()).group(1)+', !'+re.search(r'disabled(\(.*\))$',PR[144].strip()).group(1)+'] }\n}\n}')
write('CutCaret.swift','extension CA {\n'+cut(C,(193,295))+'\n}\n')
write('CutDigest.swift','extension DI {\n'+cut(VD,(8,262)).replace('public ','')+'\n@MainActor struct Rules {\n var model: VideoDigestModel\n'
  +cut(VD,(410,419)).replace('entry.updated.formatted(date: .abbreviated, time: .shortened)','"DATE"')
  +'\n var progress: String { '+re.search(r'Text\((model\.progress.*?)\)\.font',VD[304]).group(1)+' }\n}\n}')
write('CutTalk.swift','extension TA {\n'+cut(VC,(8,180))+'\n@MainActor struct Turns {\n var conversation: Convo\n let level: Float\n let removesEcho: Bool\n'+cut(VC,(353,371))+'\n}\n}')
on=cut(N,(6487,6523))
write('CutRoot.swift','extension RO {\n@MainActor struct Root {\n var model: UntypeUIModel\n var showOnboarding = false\n mutating '+cut(N,(3766,3780)).strip()+'\n'+cut(N,(3913,3919),(3971,4003),(4168,4175),(4200,4225),(4410,4415))
  +'\n}\n@MainActor struct Mini {\n var model: UntypeUIModel\n}\n@MainActor struct Onboarding {\n var model: UntypeUIModel\n'+on+'\n}\n'
  +'@MainActor struct Credentials {\n var model: UntypeUIModel\n var onDismiss: () -> Void\n'+cut(N,(6033,6035),(6038,6061),(6161,6196))
  +'\n func setValue(_ k: String, _ v: String) { values[k] = v }\n}\n@MainActor static func needsSetup'+cut(N,(219,227)).strip()[len('static func needsSetup'):].replace('_ settings','_ settings')
  +'\n}')
write('CutOther.swift','extension OT {\n@MainActor struct Assistant {\n var model: AssistantStub\n'+cut(MA,(857,862),(912,919))+'\n}\n'
  +'@MainActor struct Picker {\n var model: PickerStub\n'+cut(MA,(738,739),(795,804))+'\n func providerChanged() { let new = provider\n'+cut(MA,(789,791))+'\n}\n}\n'
  +'@MainActor struct Transcript {\n var feed: MeetingTranscriptFeed\n var channelValue: String\n var pendingDelete: TranscriptionRow?\n'+cut(TW,(363,365),(426,438),(676,689),(708,734))+'\n}\n'
  +'struct Attachment {\n let attachment: MeetingAttachment\n'+cut(TW,(822,829))+'\n}\n'
  +'@MainActor struct Update {\n var model: UpdateStub\n'+cut(UP,(681,693))+'\n}\n'
  +'struct Wave {\n var barCount: Int\n var seed: Int\n'+cut(DS,(272,279))+'\n}\n}')
