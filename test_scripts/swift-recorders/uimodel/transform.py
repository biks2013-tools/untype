import re,sys
src=open('launcher.orig.swift').read().split('\n')
part=lambda a,b:'\n'.join(src[a-1:b])
model=part(341,3735)
subs=[
 (r'\bUntypeOverlayController\b','RecOverlay'),(r'\bUntypeHotkeyMonitor\b','RecHotkeyMonitor'),
 (r'\bPushToActPanelController\b','RecPanel'),(r'\bVideoDigestModel\(\)','RecVideoDigest()'),
 (r'\bMeetingRecorder\(\)','RecMeetingRecorder()'),(r'\bMeetingNamer\(\)','RecMeetingNamer()'),(r'\bMeetingNamer\.title\(','RecMeetingNamer.title('),
 (r'\bPromptFileWatcher\b','RecPromptWatcher'),(r'\bUntypeReturnEscapeKeyTap\b','RecKeys'),
 (r'\bNSWorkspace\b','RecWorkspace'),(r'\bNSRunningApplication\b','RecApp'),
 (r'\bSelectedTextReader\b','RecReader'),(r'\bSelectionAnchor\b','RecSelectionAnchor'),(r'\bWholeFieldSelection\b','RecWholeField'),
 (r'\bTerminalPromptAnchor\b','RecTerminalPrompt'),(r'\bSentenceAnchor\b','RecSentenceAnchor'),(r'\bTurnFieldAnchor\b','RecTurnField'),
 (r'\bLiveFocusedInputTyper\b','RecTyper'),(r'\bLiveKeyboardPoster\b','RecPoster'),
 (r'\bWindowTextCapture\b','RecWindowText'),(r'\bWindowScreenshotCapture\b','RecScreenshot'),
 (r'\bMacOSClipboardWriter\b','RecClipboard'),(r'\bMeetingClipboardContent\.read\(\)','RecClipboard.readContent()'),
 (r'\bSystemOutputVolume\b','RecVolume'),(r'\bUntypeUserNotifier\b','RecNotifier'),(r'\bUntypeRuntimeFactory\b','RecFactory'),
 (r'\bSonioxBalanceClient\.fetch\b','RecNet.fetch'),(r'\bLLMConnectionCheck\.run\b','RecNet.check'),
 (r'\bLLMRefinerFactory\.makeTranslator\b','RecNet.makeTranslator'),
 (r'\bCalendarCommand\(template: line\)\.meetings\(on: Date\(\)\)','RecNet.meetings(CalendarCommand(template: line), on: Date())'),
 (r'\bAppleNotesWriter\.createNote\b','RecNet.createNote'),(r'\bNSSavePanel\(\)','RecSavePanel()'),
 (r'shouldShow\(alert\.key\)','shouldShow(alert.key, now: Date())'),
 (r'(balanceWarningPolicy\.warning\(for: balance, thresholdUsd: settings\.balanceAlert\.thresholdUsd)\)',r'\1, now: Date())'),
 (r'\.transcript\(from: timeline\)','.transcript(from: timeline, generatedAt: Date())'),(r'\.events\(from: events\)','.events(from: events, generatedAt: Date())'),
 (r'friendlyDate\(of: name\)','friendlyDate(of: name, now: Date())'),
 (r'\bDate\(\)','RecClock.now()'),(r'ProcessInfo\.processInfo\.systemUptime','RecClock.uptime'),
 (r'ProcessInfo\.processInfo\.processIdentifier','RecWorkspace.ownPID'),
 (r'\bTask\.sleep\(','RecClock.sleep('),(r'\bTask\.detached \{','RecTask.detached {'),(r'\bTask \{','RecTask.main {'),
 (r'\bTimer\.scheduledTimer\b','RecTimer.scheduledTimer'),(r'\bTimer\(timeInterval','RecTimer(timeInterval'),(r'\bTimer\?','RecTimer?'),
 (r'RunLoop\.main\.add\(timer, forMode: \.common\)','timer.start()'),
]
for a,b in subs:
    # comments keep their words
    out=[];n=0
    for line in model.split('\n'):
        i=line.find('//')
        if i>=0 and line.lstrip().startswith('//'): out.append(line);continue
        l,k=re.subn(a,b,line);n+=k;out.append(l)
    model='\n'.join(out)
    print(n,a)
    assert n>0,a
i=next(k for k,l in enumerate(src) if l.startswith('private extension OperatorKey'))+1
j=next(k for k,l in enumerate(src) if l.startswith('private struct UntypeHotkeyDescriptor'))+1
body=part(45,51)+'\n\n'+model+'\n\n'+'\n'.join(src[i-1:])
body=re.sub(r'\bfileprivate\(set\) ','',body)
body=re.sub(r'\bprivate\(set\) ','',body)
body=re.sub(r'\b(fileprivate|private) ','',body)
head='import AppKit\nimport ApplicationServices\nimport Carbon.HIToolbox\nimport Combine\nimport Foundation\nimport SwiftUI\nimport UniformTypeIdentifiers\nimport UntypeCore\n\n'
open('pkg/Sources/UntypeMac/Model.swift','w').write(head+body+'\n')
