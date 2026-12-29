import json, random, copy, sys
R=random.Random(42)
S={}
strf=lambda *v:list(v)
B=[True,False]
fields={
 "provider":strf("soniox","elevenlabs","google"," Soniox ","GOOGLE\n"),
 "model":strf("stt-rt-v5","stt-rt-v6","scribe_v2_realtime"," custom/model ","scribe_v3_live","μοντέλο"),
 "languages":[["el","en"],["auto"],[" en ","","de"],["fr"]],
 "sampleRate":[8000,16000,24000,44100,48000],
 "endpointDetection":B,"quickClose":B,
 "protocolMode":strf("dictation","agent-protocol","hybrid"," Hybrid "),
 "refine":B,"translate":B,"clipboard":B,"focusedInput":B,"ask":B,"followup":B,"selection":B,"alternative":B,"screenshot":B,"windowText":B,
 "selectionRole":strf("material","context","CONTEXT "),
 "perTurnOperators":[[],["ask"],["windowtext","refine"],["ask","followup","selection"],["input","clipboard","alternative","screenshot","translate"]],
 "translationPolicy":strf("opposite","to-en","to-el","TO-EL"),
 "llmEnabled":B,
 "llmProvider":strf("azure-openai","openai","anthropic","azure-anthropic","google","deepseek","azure-ai-inference","ollama","litellm","openai-compat"),
 "llmModel":strf("gpt-5.4"," claude/x ","quote\"back\\slash"),
 "llmStreaming":B,"voiceCommands":B,
 "altLlmProvider":strf("","google"," DeepSeek "),"altLlmModel":strf("","gemini-3"," m\t"),
 "alt2LlmProvider":strf("","anthropic"),"alt2LlmModel":strf("","claude-x","\u200bz\u00a0"),
 "hotkeyEnabled":B,"hotkey":strf("Control+`","F16","ctrl-Backquote","Command+Shift+K","CommandOrControl+Space"),
 "selectionHotkeyEnabled":B,"selectionHotkey":strf("Control+Option+`","ctrl+shift+space","Option+F5"),
 "windowWidth":[860,1180,1440.5,1e21,1234.1],"windowHeight":[620,760,900.25,0.1+700],
 "monitorSidebarExpanded":B,"settingsExpanded":B,
 "selectedMonitorTab":strf("history","events","transcript"," Events"),
 "selectedEventsFilter":strf("all","warnings","provider","audio","hotkey","protocol","ALL "),
 "compactWindow":B,"appearance":strf("system","light","dark","Dark "),"overlayAlwaysVisible":B,
 "pushToAct":[{"refine":True,"translate":False,"ask":False,"followup":True,"clipboard":False,"screenshot":True,"model":"alternative2","translationPolicy":"to-el"},{"refine":False,"translate":True,"ask":True,"followup":False,"clipboard":True,"screenshot":False,"model":"nope","translationPolicy":"???"}],
 "overlayPosition":[{"x":120,"y":640},{"x":-12.5,"y":0.1},{"x":-0.0,"y":1e-7}],
 "resetOverlayPosition":B,"experimentalOperators":B,
 "meeting":[{"language":"original","silenceMinutes":5,"folder":"~/Calls"},{"language":"en","silenceMinutes":0,"calendarCommand":"/bin/cal --from {from} --to {to}","audioSources":"none","audioLayout":"mixed","muteWhileDictating":False,"echoCancellation":True,"onlyMyVoice":True,"appleNotes":False},{"language":"xx","silenceMinutes":-1,"folder":""}],
 "pinnedOperators":[[],["I","r","T"],["x","w","L","f","S"]],
 "handsFree":[{},{"userPunctuates":True},{"userPunctuates":False,"periodAfterPause":True}],
 "voiceFilter":[{},{"enabled":True},{"enabled":False}],
 "balanceAlert":[{},{"thresholdUsd":7.5},{"thresholdUsd":0}],
}
bad={"provider":["","nope","ſoniox"],"model":[""," \n"],"languages":[[],[" ","\u00a0"]],"sampleRate":[7999,48001,-1,0],"protocolMode":["","x"],
 "translationPolicy":["to-xx"],"llmProvider":["nope",""],"llmModel":["  "],"hotkey":["","Control","A+B","Control+`+"],"selectionHotkey":["Control+`","Control+Control+A",""],
 "windowWidth":[859.99,0,-3.5,859],"windowHeight":[619.5,100],"selectedMonitorTab":["diagnostics",""],"selectedEventsFilter":["x"],"appearance":["blue"],
 "selectionRole":["both"],"perTurnOperators":[["nope"],["ask","Refine"]],"pinnedOperators":[["Q"],["z","b","R"],["ß"]],"altLlmProvider":["zip"],"alt2LlmProvider":["zip "]}
cases=[[{}]]
for k,vs in fields.items():
    for v in vs: cases.append([{k:v}])
for k,vs in bad.items():
    for v in vs: cases.append([{k:v}])
for _ in range(130):
    seq=[]
    for _ in range(R.choice([1,1,2,3])):
        ks=R.sample(list(fields),R.randint(2,20))
        seq.append({k:R.choice(fields[k]) for k in ks})
    cases.append(seq)
for _ in range(40):
    p={k:R.choice(fields[k]) for k in fields}
    k=R.choice(list(bad)); p[k]=R.choice(bad[k]); 
    k=R.choice(list(bad)); p[k]=R.choice(bad[k]); cases.append([p])
S["patches"]=cases
# hotkeys
hk=["Control+`","ctrl-Backquote","Command+Shift+K","a","A","é","ß","λ","ς","F1","f9","F19","F24","F25","F0","f10","F20","home","END","Home","end","PageUp","pagedown","pageDown","page up","ArrowUp","up","Down","LEFT","arrowright",
"space","Spacebar"," ","+","-","Control+-","Control--","Control+ ","esc","ESCAPE","return","Enter","Tab","del","Delete","backspace","grave","'","apostrophe","quote","singleQuote","\u1fef","Control+\u1fef","\u037e",";","1","0","/","\\","ctrl+ctrl+a","ctrl+control+a","cmd+meta+a","super+a","alt+option+a","alt+a",
"CommandOrControl+a","cmdorctrl+a","commandorctrl-a","CommandOrControl+ctrl+a","commandorcontrol+cmd+a","CommandOrControl+shift+a","shift+control+a","a+shift","a+b","shift"," shift + a ","Control + F5","ﬁ","👩‍👩‍👧","e\u0301","control\u200b+a","\u200b","F1\nF2","Insert","fn","ŉ","İ","ı","Ǆ","+\u0301a","a\r\n","Control+\ta","\u212a","ctrl–a","Option-Shift-F3","shift-ctrl+a","CONTROL+ESC","","  ","++","a++b"]
S["hotkeys"]=hk
S["hotkey_pairs"]=[[a,b,e] for a,b in [("Control+Option+`","Option+Control+`"),("a","a"),("Shift+a","shift+A"),("CommandOrControl+a","Command+a"),("Control+Shift+Option+x","Option+Shift+Control+X"),("Control+`","ctrl+\u1fef")] for e in B]
# state files
base={"provider":"soniox","model":"stt-rt-v5","languages":["el","en"],"sampleRate":16000,"endpointDetection":True,"quickClose":True,"protocolMode":"dictation","refine":True,"translate":False,"clipboard":False,"focusedInput":True,"ask":True,"followup":True,"selection":True,"alternative":True,"screenshot":True,"windowText":True,"selectionRole":"context","perTurnOperators":["ask"],"translationPolicy":"to-en","llmEnabled":True,"llmProvider":"google","llmModel":"gemini","llmStreaming":True,"voiceCommands":False,"altLlmProvider":"google","altLlmModel":"g","alt2LlmProvider":"anthropic","alt2LlmModel":"c","hotkeyEnabled":True,"hotkey":"F16","selectionHotkeyEnabled":False,"selectionHotkey":"Option+F5","windowWidth":1300.5,"windowHeight":800,"monitorSidebarExpanded":False,"settingsExpanded":False,"selectedMonitorTab":"events","selectedEventsFilter":"audio","compactWindow":True,"appearance":"dark","overlayAlwaysVisible":True,"pushToAct":fields["pushToAct"][0],"overlayPosition":{"x":1,"y":2.5},"experimentalOperators":True,"meeting":fields["meeting"][1],"handsFree":{"userPunctuates":True,"periodAfterPause":False},"voiceFilter":{"enabled":True},"balanceAlert":{"thresholdUsd":3},"pinnedOperators":["R","I"]}
def f(s,**kw):
    d={"version":1,"saved_at":"2026-05-26T10:00:00Z","settings":s,"push_to_talk":{"enabled":True,"hotkey":"F15"}}
    d.update(kw); return json.dumps(d,ensure_ascii=False)
files=[f(base)]
for k,v in base.items():
    d=dict(base); del d[k]; files.append(f(d))
    for w in [None,"str",5,True,1.5,[],{}, [1], ["a",None]]:
        if type(w)==type(v) and not isinstance(w,(list,dict)): continue
        if R.random()<0.55 and w is not None: continue
        d=dict(base); d[k]=w; files.append(f(d))
for k in ["pushToAct","meeting","overlayPosition","handsFree","voiceFilter","balanceAlert"]:
    for kk in base[k]:
        d=copy.deepcopy(base); del d[k][kk]; files.append(f(d))
        for w in [None,"str",7,2.5,False]:
            d=copy.deepcopy(base); d[k][kk]=w; files.append(f(d))
    d=copy.deepcopy(base); d[k]["unknown"]=[1]; files.append(f(d))
for k,vs in bad.items():
    for v in vs:
        d=dict(base); d[k]=v; files.append(f(d))
minimal={k:base[k] for k in ["provider","model","languages","sampleRate","endpointDetection","protocolMode","refine","translate","clipboard","focusedInput","translationPolicy","llmEnabled","llmProvider","llmModel","hotkeyEnabled","hotkey"]}
files+= [f(minimal), f({}), f(None), f(minimal,version=2), f(minimal,version=1.0), f(minimal,version="1"), f(minimal,version=None), f(minimal,saved_at=None), f(minimal,saved_at=5), f([]), f("x"),
 f(None,push_to_talk=None), f(None,push_to_talk={"enabled":True}), f(None,push_to_talk={"enabled":"x","hotkey":"a"}), f(None,push_to_talk={"enabled":False,"hotkey":"A+B"}), f(None,push_to_talk={"enabled":True,"hotkey":"ctrl+a"}), f(None,push_to_talk={"enabled":True,"hotkey":"ctrl+alt+`"}), f(minimal,push_to_talk={"enabled":1}), f(minimal,push_to_talk=None), f(minimal,extra=1),
 '{"version":1,"saved_at":"x"}','{"version":1}','{"version":3}','{}','[]','null','5','"x"','','   ','{','not json','{"version":1,}','{"version":2,"saved_at":"x","settings":{}}',
 '{"version":1,"saved_at":"x","push_to_talk":{"enabled":true,"hotkey":"F3",},}',
 '{"version":1,"version":2,"saved_at":"x","push_to_talk":{"enabled":true,"hotkey":"F3"}}','\ufeff'+f(minimal),
 f(minimal).replace("16000","1.6e4"),f(minimal).replace("16000","16000.0"),f(minimal).replace("16000","16000.5"),f(minimal).replace("16000","1e99"),f(minimal).replace("16000","99999999999999999999"),
 f(base).replace("1300.5","1e999"),f(base).replace("1300.5","1300.50000000000000000001"),f(base).replace("1300.5","-1e400"),f(base).replace('"x": 1','"x": 1e-400'),f(base).replace('"x": 1','"x": 123456789012345678901234567890'),
 f(minimal).replace('"soniox"','"\\u0073oniox"'),f(minimal).replace('"stt-rt-v5"','"a\\u0000b\\n\\ud83d\\ude00"'),f(minimal).replace('"stt-rt-v5"','"\\ud83d"')]
S["files"]=files
# load for ui
az="AZURE_OPENAI_API_KEY=k\nAZURE_OPENAI_ENDPOINT=https://example.openai.azure.com\nAZURE_OPENAI_DEPLOYMENT=dep\n"
azs={"AZURE_OPENAI_API_KEY":"k","AZURE_OPENAI_ENDPOINT":"https://e.openai.azure.com"}
P='{"protocol":{"operators":{"clipboard":true,"input":true,"refine":true,"translate":true,"ask":true,"screenshot":true,"windowText":true},"translation_policy":"to-el"},"saved_at":"x","version":1}'
ui=[dict(shell={}),dict(shell={"SONIOX_API_KEY":"s"}),dict(shell={"SONIOX_API_KEY":"s",**azs}),dict(shell={},cwd_env="SONIOX_API_KEY=s\nSONIOX_API_KEY_EXPIRES_AT=2026-06-01\n"+az),
 dict(shell={},user_env="ELEVENLABS_API_KEY=x\nUNTYPE_STT_PROVIDER=elevenlabs\nUNTYPE_LANGUAGES=en\nUNTYPE_REFINE=false\n",protocol=P),
 dict(shell={"SONIOX_API_KEY":"s","UNTYPE_REFINE":"false"},protocol=P),dict(shell={"SONIOX_API_KEY":"s"},protocol="{bad"),dict(shell={"SONIOX_API_KEY":"s",**azs},protocol='{"version":2}'),
 dict(shell={"SONIOX_API_KEY":"s"},state="{bad"),dict(shell={},state=f(minimal,version=2)),dict(shell={"SONIOX_API_KEY":"s"},cwd_env="BAD LINE"),dict(shell={"SONIOX_API_KEY":"s"},cwd_env="A='unterminated"),
 dict(shell={"UNTYPE_SAMPLE_RATE":"x","SONIOX_API_KEY":"s"}),dict(shell={"UNTYPE_LLM_PROVIDER":"openai","SONIOX_API_KEY":"s","OPENAI_API_KEY":"o"}),
 dict(shell={"SONIOX_API_KEY":"s","GOOGLE_API_KEY":"g","UNTYPE_ALT_LLM_PROVIDER":"google","UNTYPE_ALT_LLM_MODEL":"gem","UNTYPE_ALT2_LLM_PROVIDER":"deepseek","UNTYPE_ALT2_LLM_MODEL":"d","DEEPSEEK_API_KEY":"d",**azs}),
 dict(shell={"SONIOX_API_KEY":"s","UNTYPE_ALT_LLM_PROVIDER":"google","UNTYPE_ALT_LLM_MODEL":"gem"}),
 dict(shell={"SONIOX_API_KEY":"s",**azs},cwd_env=" SONIOX_API_KEY = \n",user_env="SONIOX_API_KEY=u\nSONIOX_API_KEY_EXPIRES_AT=2020-01-01\n")]
for st in [f(minimal),f(base),f(None),files[1]]:
    for sh in [{}, {"SONIOX_API_KEY":"s","GOOGLE_API_KEY":"g"}, {"SONIOX_API_KEY":"s","GOOGLE_API_KEY":"g","ANTHROPIC_API_KEY":"a"}]:
        ui.append(dict(shell=sh,state=st)); ui.append(dict(shell=sh,state=st,protocol=P))
for seq in cases[250:330:2]:
    ui.append(dict(shell={"SONIOX_API_KEY":"s","GOOGLE_API_KEY":"g","ELEVENLABS_API_KEY":"e","ANTHROPIC_API_KEY":"a","DEEPSEEK_API_KEY":"d","ANTHROPIC_FOUNDRY_API_KEY":"f","ANTHROPIC_FOUNDRY_RESOURCE":"r",**azs},patches=seq))
S["load_for_ui"]=ui
pa=[]
for _ in range(120):
    ks=["refine","translate","ask","followup","clipboard","screenshot","alternative","translationPolicy"]+(["pushToAct"] if R.random()<.5 else [])
    p={"experimentalOperators":True,**{k:R.choice(fields[k]) for k in ks}}
    if "pushToAct" in p: p["pushToAct"]={**{k:R.choice(B) for k in ["refine","translate","ask","followup","clipboard","screenshot"]},"model":R.choice(["primary","alternative","alternative2","x",""]),"translationPolicy":R.choice(["opposite","to-en","to-el","y"])}
    pa.append(dict(patch=p,alt=R.choice(B),alt2=R.choice(B),keys="".join(R.choice(list("rtafcwlRTAFCWLxλé1pq")) for _ in range(R.randint(0,12)))))
S["push_to_act"]=pa
S["per_turn"]=[{"experimentalOperators":True,**{k:R.choice(B) for k in ["refine","translate","clipboard","focusedInput","ask","followup","selection","alternative","screenshot","windowText"]},"perTurnOperators":R.sample(["refine","translate","clipboard","input","ask","followup","selection","alternative","screenshot","windowtext"],R.randint(0,10))} for _ in range(40)]
S["folders"]=[None,"","~","~/Calls","~/","/tmp/x/","relative/dir","~root/x","~nobodyhere/x","/a/../b","~/ά","/a//b","a b"]
S["prefs"]=[{"language":l,"silenceMinutes":3,"audioSources":s,"audioLayout":y,"calendarCommand":c} for l,s,y,c in [("en",None,None,None),("original","none","mixed",""),("fr","both","separate"," x \n"),("","microphone",None,"  "),("EN","system","stereo","a"),("en","everything","q",None),("en","both","mixed",None)]]
# calendar
ev=lambda **k:{"id":"A1","subject":"Weekly","start":"2026-11-11T10:00:00+02:00","end":"2026-11-11T11:00:00+02:00",**k}
D=lambda evs,owner={"address":"alex.doe@example.com"}:json.dumps({"owner":owner,"events":evs},ensure_ascii=False)
at=[{"name":"ΠΑΠΑΔΟΠΟΥΛΟΣ ΓΙΑΝΝΗΣ","address":"g@example.com","type":"required","response":"accepted"},{"address":"Alex.Doe@Example.com","type":"required","response":"tentativelyAccepted"},{"name":"Room","address":"r@x","type":"resource"},{"name":"No address"},{"name":"","address":"e@x","type":"optional","response":""}]
subj=["📊 QUARTERLY PLANNING | internal call","Canceled: x","ΑΚΥΡΏΘΗΚΕ: Σύσκεψη","ακυρωμένη: y","FW: Re: plan","fwd: FW: THE BIG THING","RE: ΣΥΝΕΔΡΙΑΣΗ ΤΜΗΜΑΤΟΣ","","  – — |","HR check","one/two: three","1️⃣ first ™ © thing","👩‍💻 DEV","ΟΜΑΔΑ ΕΡΓΟΥ-Α' ΦΑΣΗ","ÉCOLE NORMALE","ß test","ﬁrst thing","A.B.C.D.E. MEETING2026"]
docs=[D([]),D([ev()]),D([ev(attendees=at,organizer={"name":"BOSS MAN","address":"boss@example.com"},onlineMeeting={"joinUrl":"https://t"})]),D([ev(attendees=at,organizer={"name":"ALEX DOE","address":"ALEX.DOE@example.com"})]),
 D([ev(allDay=True),ev(allDay=1),ev(allDay="yes"),ev(allDay=False),ev(allDay=0),ev(allDay=None)]),D([ev(id=None,iCalUId="U"),ev(id=""),ev(id=5,start="2026-11-11T10:00:00.750+02:00")]),D([ev(start="tomorrow")]),D([ev(),ev(end=None,subject="S")]),D([5]),D([ev(),[]]),
 D([ev(attendees=at+["x"])]),D([ev(attendees={}),ev(organizer=5),ev(teamsMeeting=True),ev(teamsMeeting=1),ev(teamsMeeting="true"),ev(onlineMeeting={"joinUrl":""}),ev(onlineMeeting=[])]),
 D([ev(myResponse=r) for r in ["organizer","accepted","tentativelyAccepted","declined","notResponded","none","",5]]),D([],None),D([],{}),D([],{"address":""}),D([],{"address":4}),D({}),'[]','{"owner":{"address":"a"}}','5','"x"','null','','not json','{"events":[],"owner":{"address":"a"},}',"λ"*200,"x"*300,
 D([ev(subject=s,attendees=at,organizer={"name":"BOSS","address":"b@x"}) for s in subj])]
S["calendar_docs"]=docs
S["names"]=subj+["ALEX DOE","Jane Smith","ΠΑΠΑΔΟΠΟΥΛΟΣ ΓΙΑΝΝΗΣ","  a   b ","","ΣΑΣ Σ","123","O'NEIL JEAN-LUC","McDONALD","\u00a0A\u2003B\n","ΆΣΟΣ ΌΣ","ǅ X","I\u0307STANBUL","STRASSE","STRAßE","日本","A\u0301BC","fw:","fw:re: fw: x","FW:RE:X","©®‼⁉ ok","🇬🇷 GREECE TRIP","#1 *star* 5","⌚ WATCH ⏰","↔ arrows ↩","(ABCDE)","ABCDE","ABCD","aBCDEF","ABCDE1","·:-x-:·"]
S["dates"]=["2026-11-11T10:00:00+02:00","2026-11-11T10:00:00Z","2026-11-11T10:00:00.5Z","2026-11-11T10:00:00.123456789+02:00","2026-11-11T10:00:00.1234+02:00","2026-11-11T10:00:00","2026-11-11","2026-11-11T10:00Z","2026-11-11T10:00:00+0200","2026-11-11T10:00:00+02","2026-11-11t10:00:00z","2026-11-11 10:00:00Z","2026-11-11T10:00:00 Z"," 2026-11-11T10:00:00Z","2026-11-11T10:00:00Z ","2026-11-11T10:00:00Zx","2026-13-11T10:00:00Z","2026-02-30T10:00:00Z","2026-11-11T24:00:00Z","2026-11-11T25:00:00Z","2026-11-11T10:60:00Z","2026-11-11T10:00:60Z","2026-1-1T1:2:3Z","26-11-11T10:00:00Z","2026-11-11T10:00:00-05:30","2026-11-11T10:00:00.Z","2026-11-11T10:00:00,5Z","20261111T100000Z","2026-11-11T10:00:00GMT","2026-11-11T10:00:00+02:00:30","2026-11-11T10:00:00.9999Z","2026-11-11T10:00:00.0005Z","1969-12-31T23:59:59Z","12026-11-11T10:00:00Z","0001-01-01T00:00:00Z","2026-11-11T10:00:00−02:00","2026-11-11T10:00:00+24:00","2026-11-11T10:00:00+99:99","2026-00-01T00:00:00Z","2026-01-00T00:00:00Z","2026-01-32T00:00:00Z","","Z","2026-11-11T10:00:00.12Z","2026-11-11T10:00:00.001Z","2026-11-11T10:00:00.7506Z","2026-11-11T10:00:00GMT+2","2026-11-11T10:00:00UTC","2026-11-11T10:00:00EST","2024-02-29T00:00:00Z","2026-02-29T00:00:00Z","2026-11-11T10:00:00.000+02:00"]
S["templates"]=[""," ","cal --from {from}","cal {to}"," cal {from} {to} {from} \n","{to}{from}","{ from}{to}"]
S["commands"]=[["printf hello",10],["echo out; echo err >&2",10],["echo oops >&2; exit 3",10],["exit 7",10],["printf '  a\\n b \\n' >&2; false",10],["kill -9 $$",10],["kill -TERM $$",10],["no_such_program_zz",10],["head -c 300000 /dev/zero | tr '\\0' x | wc -c",10],["printf 'λ%.0s' $(seq 1 400) >&2; exit 1",10],["sleep 5",0.3],["sleep 3 & echo a",0.5],["cat",5],["printf '\\377\\376' >&2; exit 2",5],["head -c 200000 /dev/zero",10]]
S["apps"]=[None,"","com.vmware.fusion","COM.VMware.Fusion","com.parallels.desktop.console","com.parallels","org.virtualbox.app.VirtualBoxVM","com.utmapp.UTM","com.utmapp.x","com.apple.Safari","com.microsoft.rdc.macos","com.microsoft.windowsapp","com.citrix.receiver.icaviewer.mac","com.apple.ScreenSharing","xcom.parallels.a"]
S["paths"]=["/tmp/a/../b.jsonl","/private/tmp/x","/tmp/x","rel/x.jsonl","./x","/a//b/./c","~/x","/var/folders/x","/private/var/y","/a/..","/../x","/a/b/","/private/etc/hosts","/private/nothere/x","/ά/x",""]
fl=lambda:R.choice([None,0,1,12.5,0.1,3.0000001,1e-7,123456.789,R.random()*1000])
S["latency"]=[]
for i in range(60):
    S["latency"].append(dict(turnId=R.choice(["turn-1","a/b\"c","λ"]),releaseTimestamp="2026-05-26T20:00:00.000Z",trigger="ui-hotkey-release",sttProvider="soniox",quickClose=R.choice(B),textSource="provider_final",outcome=R.choice(["x","delivered"]),totalMs=R.choice([0,20,12.5,R.random()*1e4,1e16,-0.0]),sectionsProcessed=R.randint(0,4),
      durations=[fl() for _ in range(10)],focused=[R.choice(B),R.choice([None,True,False]),R.choice([None,"ax/value"]),R.choice([None,"c"]),R.choice([None,True,False]),R.choice([None,True,False]),R.choice([None,"AXTextArea"]),R.choice([None,"s"]),R.choice([None,"keystroke-forwarding"])],errorCode=R.choice([None,"e"]),errorMessage=R.choice([None,"line\nbreak"])))
S["file_names"]=[[1,"00:12:34","text.txt"],[12,"00:00:00","a/b:c.pdf"],[1234,"10:00:01","ά é.txt"],[7,"00:00:01",""]]
S["index_files"]=['{"version":1,"recording":"r","startedAt":"2027-01-15T08:00:00Z","attachments":[]}','{"recording":"r","startedAt":"2027-01-15T08:00:00Z","attachments":[]}','{"version":1,"recording":"r","startedAt":"2027-01-15T08:00:00Z"}','{"version":1,"recording":"r","startedAt":"x","attachments":[]}','{"version":1,"recording":"r","startedAt":5,"attachments":[]}',
 '{"version":2,"recording":"r","startedAt":"2027-01-15T08:00:00.5+02:00","attachments":[{"id":1,"clip":1,"offsetMs":0,"time":"t","attachedAt":"2027-01-15T08:00:00Z","kind":"folder","file":"f"}]}','{"version":1,"recording":"r","startedAt":"2027-01-15T08:00:00Z","attachments":[{"id":1,"clip":1,"offsetMs":0,"time":"t","attachedAt":"2027-01-15T08:00:00Z","kind":"zip","file":"f"}]}','{"version":1,"recording":"r","startedAt":"2027-01-15T08:00:00Z","attachments":[{"id":1,"clip":1,"offsetMs":0,"time":"t","attachedAt":"2027-01-15T08:00:00Z","kind":"text","file":"f","bytes":null,"width":2.0,"height":"x"}]}','nope','[]']
wf=[]
for _ in range(30):
    ops=[]
    t=0
    for _ in range(R.randint(1,6)):
        t+=R.random()*0.1
        ops.append(["append",[R.randint(-32768,32767) for _ in range(R.randint(0,300))],t,R.choice(B)])
        ops.append(["window",R.choice([1,10,50,500,5000]),t+R.random()*0.05-0.01])
        if R.random()<.1: ops.append(["clear"])
    wf.append(dict(duration=R.choice([0,0.05,0.2,1]),rate=R.choice([8000,16000,44100,48000,500,3000]),ops=ops))
S["waveform"]=wf
S["gain"]=[0,0.001,0.0657,0.066,0.1,0.33,0.5,0.92,1,2,-1]
S["smooth"]=[[a,b,e] for a,b in [(10,1),(1,10),(3,9),(0.5,0.5),(14,0.92),(2.3,7.7)] for e in [0,1/60,1/120,0.1,5,-1,0.033]]
llm=[]
full={"SONIOX_API_KEY":"s","GOOGLE_API_KEY":"g","ANTHROPIC_API_KEY":"a",**azs,"AZURE_OPENAI_DEPLOYMENT":"gpt-4.1"}
for sh in [full,{"SONIOX_API_KEY":"s"},{},{"SONIOX_API_KEY":"s","GOOGLE_API_KEY":"g"}]:
    for p in ["azure-openai","openai","google","nope","anthropic"]:
        for a,am in [("",""),("google","g"),("ollama","o"),("google","")]:
            for a2,am2 in [("",""),("anthropic","c"),("litellm","l")]:
                if R.random()<0.45: llm.append(dict(shell=sh,llmEnabled=R.random()<.8,llmProvider=p,llmModel="m",altLlmProvider=a,altLlmModel=am,alt2LlmProvider=a2,alt2LlmModel=am2))
S["llm"]=llm
json.dump(S,open(sys.argv[1],"w"),ensure_ascii=False)
print({k:len(v) for k,v in S.items()})
types={"String":["provider","model","protocolMode","selectionRole","translationPolicy","llmProvider","llmModel","altLlmProvider","altLlmModel","alt2LlmProvider","alt2LlmModel","hotkey","selectionHotkey","selectedMonitorTab","selectedEventsFilter","appearance"],"[String]":["languages","perTurnOperators","pinnedOperators"],"Int":["sampleRate"],"Double":["windowWidth","windowHeight"],"PushToActPreferences":["pushToAct"],"UntypeOverlayPosition":["overlayPosition"],"MeetingPreferences":["meeting"],"HandsFreePreferences":["handsFree"],"VoiceFilterPreferences":["voiceFilter"],"BalanceAlertPreferences":["balanceAlert"]}
tm={k:t for t,ks in types.items() for k in ks}
out="func patch(_ o:[String:Any])->UntypeUISettingsPatch{\n var p=UntypeUISettingsPatch()\n"
for k in fields: 
    t=tm.get(k,"Bool"); out+=f' if let v=o["{k}"] {{ p.{k} = {"dec(v,"+t+".self)" if t not in("Double","Int") else ("(v as! NSNumber)."+("doubleValue" if t=="Double" else "intValue"))} }}\n'
out+=" return p\n}\nfunc dec<T:Decodable>(_ v:Any,_ t:T.Type)->T{ try! JSONDecoder().decode(T.self,from:JSONSerialization.data(withJSONObject:v,options:.fragmentsAllowed)) }\n"
open(sys.argv[2],"w").write("import Foundation\n@testable import UntypeCore\n@testable import UntypeMac\n"+out)
