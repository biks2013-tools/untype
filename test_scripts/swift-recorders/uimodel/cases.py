import json,random
C=[]
def case(name,steps,**k): C.append(dict(name=name,steps=steps,**k))
def o(op,**k): return dict(op=op,**k)
def adv(s): return o("advance",s=s)
L=o("state",state="listening"); ST=lambda r=None:o("state",state="stopped",reason=r)
cfg=lambda **k:o("cfg",set={a.replace("__","."):b for a,b in k.items()})
def setc(d): return o("cfg",set=d)
P=o("press",source="event-tap"); R=o("release",source="event-tap")
warm=[o("configure"),o("state",state="starting"),o("ready",text="[untype] UI session ready."),L]
hold=[P,adv(1.0)]
say=[o("partial",text="hello"),o("partial",text="hello there"),o("final",text="hello there"),o("boundary")]
# --- push-to-talk in every setting
for ax in ["unsupported","nothing","selected:picked words"]:
  for sel in [None,"material","context"]:
    st={"refine":True}
    if sel: st.update(selection=True,selectionRole=sel,experimentalOperators=True)
    case(f"hold {ax} {sel}",warm+hold+say+[o("captured"),R,o("process",text="hello there"),o("processed",text="Hello there."),o("deliver",text="Hello there."),adv(2),L,adv(3)],settings=st,cfg={"ax":ax,"auto.copy":"copied","auto.stop":None})
case("cold press",[P,L,adv(1)]+say+[R,adv(1),L])
case("press before listening",[P,adv(1),R,adv(1),L])
case("stop held open, press queued",warm+[setc({}),*hold,*say],cfg={})
def gated(extra=None):
    d={"auto.start":None}
    return d
# gates: a cfg key set to the string "GATE" is removed by the driver -> we use names without auto
G=["start","stop","copy","screenshot"]
def nog(steps,name,g,**k):
    k.setdefault("cfg",{}); k["cfg"]["gated"]=g; case(name,steps,**k)
Op=lambda g,v=None:o("open",gate=g,value=v)
nog([o("configure"),P,adv(.1),R,adv(.1),P,adv(1),R,Op("start"),Op("start"),L,adv(2),Op("start")],"release during start",["start"])
nog([o("configure"),P,adv(1),R,Op("start",{"fail":"network","message":"no way"}),adv(1),adv(5),Op("start"),L],"start fails after release",["start"])
nog(warm+hold+say+[R,P,adv(.1),R,Op("stop"),L,adv(1)],"queued press released before delivery",["stop"])
nog(warm+hold+say+[R,P,adv(1),Op("stop"),L]+say+[R,Op("stop"),L],"queued press starts its turn",["stop"])
nog(warm+hold+say+[R,P,adv(.1),R,P,adv(.1),R,P,Op("stop"),L,adv(1),R,Op("stop")],"rapid presses while delivering",["stop"])
nog(warm+hold+say+[R,o("selection",source="x"),o("toggle",key="refine"),Op("stop",{"fail":"network","message":"late"}),adv(3)],"runtime fails after release",["stop"])
nog(warm+hold+[R,P,Op("stop",{"fail":"auth","message":"bad key"}),L,adv(1),R,Op("stop")],"failure after release with a queued press",["stop"])
nog(warm+[o("prompts",names=["refine.md","ask.md"]),P,adv(1),Op("stop"),L,R,Op("stop"),L,o("prompts",names=["ask.md"]),Op("stop"),L],"prompts change",["stop"])
nog([o("configure"),o("prompts",names=["a.md"]),Op("start"),o("manual"),Op("start"),L],"start waits",["start"])
for f in ["config","auth","billing","network","microphone","other"]:
    case(f"start fails {f}",[P,adv(1),R,adv(3),P,adv(3),R,adv(70)],cfg={"auto.start":{"fail":f,"message":"The start failed."}})
    case(f"make fails {f}",[o("configure"),adv(10),P,adv(1),R],cfg={"make":{"fail":f,"message":"No session."}})
    case(f"runtime ends {f}",warm+hold+[o("fails",fail=f,message="The stream ended."),ST("transcriber-error"),R,adv(40),L,adv(35),o("fails",fail=f,message="Again."),ST("transcriber-error"),adv(5)])
    case(f"warm ends {f}",warm+[o("fails",fail=f,message="Idle."),ST("transcriber-error"),adv(1),P,adv(1),R,adv(2),ST(None),ST("ui-x"),ST("startup-error"),adv(400)])
case("backoff",[o("configure")]+[adv(70)]*7,cfg={"auto.start":{"fail":"network"}})
case("recycle",warm+[adv(299),adv(2),L,adv(301),P,L,adv(301),R,L,adv(301)])
case("no key",[o("configure"),P,adv(1),R],env="")
case("hotkey off",[o("configure"),P,adv(1),R,o("learn"),o("teach",text="Untype"),o("manual"),L]+say+[o("manualStop"),P,o("manual"),o("primaryStop")],settings={"hotkeyEnabled":False})
case("manual while warm",warm+[o("manual"),L,P,R,o("selection"),o("prompts",names=["x.md"]),o("learn"),o("teach",text="a")]+say+[o("primaryStop"),o("configure"),L,o("primaryStop"),P])
case("quit",warm+hold+[o("quit")]); case("quit idle",[o("quit")])
# --- hands-free
for user,pause in [(None,None),(True,None),(True,True)]:
  for fin in ["enter","esc","tap"]:
    for fi in [True,False]:
      end={"enter":[o("enter")],"esc":[o("esc")],"tap":[P,adv(.1),R]}[fin]
      case(f"hands-free {user} {pause} {fin} {fi}",warm+[P,adv(.2),R,L]+say+[o("keystroke",text="."),o("keystroke",text="move"),adv(2)]+end+[o("keystroke",text="x"),o("deliver",text="Hello."),adv(2),L,adv(1)],settings={"focusedInput":fi,"handsFree":{"user":user,"pause":pause}},cfg={"field":"text field"})
nog(warm+[P,adv(.2),R,o("enter"),o("deliver",text="Hi",ok=False),adv(2),Op("stop"),o("enter"),o("esc")],"enter, delivery fails",["stop"])
nog(warm+[P,adv(.1),R,o("enter"),P,adv(.1),R,Op("stop"),L,o("esc"),Op("stop")],"tap while delivering",["stop"])
nog(warm+[P,adv(.1),R,o("enter"),P,adv(.1),o("front",app="Mail"),o("deliver",text="Hi"),adv(2),Op("stop"),R,adv(1),o("enter"),Op("stop")],"queued tap held, then released",["stop"])
case("keys not allowed",warm+[P,adv(.3),R,o("selection"),P,R],cfg={"keys.allowed":False})
case("threshold of a tap",warm+[P,adv(.39),R,P,R,L,P,adv(.4),R,L,P,adv(.41),R])
case("session dies hands-free",warm+[P,adv(.1),R,o("fails",fail="network"),ST("transcriber-error"),o("enter"),adv(3),L])
case("disable while hands-free",warm+[P,adv(.1),R,o("update",patch={"hotkeyEnabled":False}),o("esc"),adv(2)])
# --- delivery
for app in ["Notes","Mail","UTM","untype","nameless",None]:
  case(f"front {app}",[o("configure"),L,o("front",app=app),P,adv(1)]+say+[R,o("deliver",text="Done."),adv(3)],cfg={})
  case(f"moved to {app}",warm+hold+say+[o("front",app=app),R,o("process",text="hello there"),adv(1),o("deliver",text="Done."),adv(3),L])
  case(f"moved to {app}, stuck",warm+[P,adv(.1),R,o("front",app=app),o("enter"),o("deliver",text="Done."),adv(3)],cfg={"activate.moves":False})
case("cannot bring back",warm+hold+[o("front",app="Mail"),R,o("deliver",text="x"),adv(2)],cfg={"activate.Notes":False})
case("origin quits",warm+hold+[o("front",app="Mail"),o("terminate",app="Notes"),R,o("deliver",text="x"),adv(2)])
case("return app quits",warm+hold+[o("front",app="Mail"),R,o("deliver",text="x"),adv(.2),o("terminate",app="Mail"),adv(2)])
case("manual delivery",[o("configure"),o("front",app="untype"),o("manual"),L,o("deliver",text="x"),adv(2),o("front",app="Mail"),o("deliver",text="y"),adv(2),o("front",app=None),o("deliver",text="z"),adv(1)])
case("activation is remembered",[o("activated",app="Mail"),o("activated",app="untype"),o("manual"),L,o("deliver",text="x"),adv(2)],settings={"hotkeyEnabled":False},front="untype")
case("no target",[o("manual"),L,o("deliver",text="x"),adv(2)],settings={"hotkeyEnabled":False},front="untype")
edit=[{"edited":"hello their"}]
for name,c in {"typed":{"field.replace":"typed"},"paste":{"field.replace":"paste:rest\nmore"},"fail":{"field.replace":"the prompt was not read"},"select":{}}.items():
  case(f"edited {name}",warm+hold+say+[R,o("process",text="hello there"),adv(2),o("deliver",text="Hello their."),adv(2),L],settings={"refine":True},cfg=dict({"field":"terminal prompt","field.readings":edit,"touched":True},**c))
for name,c in {"settles":{"field.readings":[{"edited":"a"},{"edited":"b"},"x"]},"not followed":{"field.readings":[{"not":"another control has the focus"}],"keys.reading":{"edited":"typed over"}},"not at all":{"field.readings":[{"not":"no"}]},"no anchor":{"field":None,"keys.reading":{"edited":"over"}},"changes":{"field.readings":[{"edited":str(i)} for i in range(20)]}}.items():
  case(f"reading {name}",warm+hold+say+[R,o("process",text="hello there"),adv(3),o("deliver",text="Hello."),adv(3)],cfg=dict({"field":"text field"},**c))
for rec in ["notLive","paste:x\ny","the cursor was moved"]:
  for pr in [True,False]:
    case(f"reconcile {rec} {pr}",warm+hold+say+[R]+([o("process",text="hello there"),adv(2)] if pr else [])+[o("deliver",text="Hello."),adv(3)],cfg={"reconcile":rec,"field":"text field"})
sent={"location":3,"before":"I think that ","after":" is fine."}
for sel in ["accessibility","keys","another control has the focus at delivery"]:
  for t in ["I think that hello there is fine.","Something else."]:
    case(f"sentence {sel} {t}",warm+hold+say+[R,o("process",text="hello there"),adv(1),o("deliver",text=t),adv(3)],settings={"refine":True},cfg={"ax":"nothing","sentence":sent,"sentence.select":sel,"sentence.lengths":[10,12,14,14]})
case("sentence never settles",warm+hold+say+[R,o("process",text="a"),adv(1),o("deliver",text="b"),adv(3)],cfg={"ax":"nothing","sentence":sent,"sentence.lengths":[1,2,3,4,5,6,7,8,9]})
case("sentence is not kept for a manual session",warm+hold+[R,o("update",patch={"hotkeyEnabled":False}),o("manual"),L,o("process",text="a")],cfg={"ax":"nothing","sentence":sent})
# --- operators
x={"experimentalOperators":True}
nog(warm+hold+[o("toggle",key="screenshot"),o("captured"),Op("copy","from the clipboard"),Op("screenshot"),o("toggle",key="screenshot"),o("toggle",key="screenshot"),R,adv(1)],"screenshot waits for the copy",["copy","screenshot"],settings=dict(x,selection=True))
nog(warm+hold+[o("captured"),Op("screenshot",{"fail":"other","message":"no window"}),R],"screenshot fails",["screenshot"],settings=dict(x,screenshot=True))
case("window text fails",warm+hold+[o("captured"),R],settings=dict(x,windowText=True),cfg={"windowText":"fail:no Accessibility"})
case("window text",warm+hold+[o("captured"),o("toggle",key="windowtext"),o("toggle",key="windowtext"),R,L],settings=dict(x,windowText=True,perTurnOperators=["windowtext"]),cfg={"windowText.cut":True})
case("captures with nothing in front",warm+hold+[o("captured"),R],settings=dict(x,windowText=True,screenshot=True,selection=True),front="untype")
case("clipboard refused",warm+hold+[R],settings=dict(x,screenshot=True),cfg={"clipboard":False,"auto.screenshot":None})
for k in ["refine","translate","clipboard","input","ask","followup","selection","alternative","screenshot","windowtext"]:
  case(f"toggle {k}",[o("toggle",key=k)]+warm+hold+[o("toggle",key=k),o("perTurn",key=k,value=True),adv(1),o("toggle",key=k),R,o("processed",text="Out."),adv(1),L,o("toggle",key=k),setc({"toggle.fails":True}),o("toggle",key=k)],settings=x,cfg={"auto.copy":None,"auto.screenshot":None})
  case(f"toggle {k} not experimental",warm+[o("toggle",key=k),L]+hold+[o("toggle",key=k),R])
for a in [0,1]:
  for t in [0,1]:
    for r in [0,1]:
      case(f"status {a}{t}{r}",warm+hold+[o("processed",text="Out.")],settings={"ask":bool(a),"translate":bool(t),"refine":bool(r)})
# --- settings during a session
for i,p in enumerate([{"provider":"elevenlabs"},{"model":"stt-rt-v9"},{"languages":["en"]},{"sampleRate":8000},{"sampleRate":44100},{"quickClose":True},{"llmProvider":"openai"},{"llmProvider":"nonsense"},{"llmModel":"other"},{"hotkey":"Control+Option+Space"},{"hotkey":"Nope+Nope"},{"hotkeyEnabled":False},{"selectionHotkeyEnabled":False},{"translationPolicy":"el"},{"translationPolicy":"en"},{"altLlmProvider":"google","altLlmModel":"gemini-x"},{"altLlmProvider":"azure-openai","altLlmModel":"d","alternative":True},{"focusedInput":False},{"selectionRole":"context"},{"selectionRole":"bad"},{"llmEnabled":False},{"overlayAlwaysVisible":True},{"perTurnOperators":["refine","ask"]}]):
  case(f"update idle {i}",[o("update",patch=p),L,adv(1)])
  case(f"update warm {i}",warm+[o("update",patch=p),L,adv(1),P,adv(1),R,L])
  case(f"update pressed {i}",warm+hold+[o("update",patch=p),adv(1),L,R,adv(1),L])
case("layout",warm+[o("layout",patch=p) for p in [{"windowWidth":900.5},{"selectedMonitorTab":"events"},{"compactWindow":True},{"appearance":"dark"},{"appearance":"pink"},{"overlayAlwaysVisible":True},{"overlayAlwaysVisible":False}]])
case("small settings",warm+[o("pin",text="R"),o("pin",text="T"),o("pin",text="R"),o("pin",text="Z"),o("handsFree",user=True,pause=True),o("position",x=10.7,y=-20.2),o("resetPosition"),o("position"),o("voiceFilter",value=True),L,o("voiceFilter",value=False),L,o("meetingPrefs",mute=True),P,adv(1),R])
case("credentials",warm+[o("credentials",values={"SONIOX_API_KEY":"sk-new","ANTHROPIC_API_KEY":" ","OTHER":"x"}),L,P,adv(1),o("credentials",values={"GOOGLE_API_KEY":"g","DEEPSEEK_API_KEY":"d"}),R,o("credentials",values={}),o("credentials",values={"SONIOX_API_KEY":""}),adv(3)])
case("events",warm+[o("diag",text="[untype] WARNING: failed to submit pending utterance: x",warning=True),o("diag",text="Push-to-talk release late",warning=True),o("diag",text="clipboard operator failed"),o("diag",text="other",warning=True),o("diag",text="other",warning=True),o("audio",peak=0,muted=True),o("audio",peak=0,muted=True),adv(1),o("audio",peak=0.005),o("audio",peak=0.5),o("audio",peak=0.6),adv(2),o("audio",peak=0.6),o("protocol",text='{"a":1}'),o("progress",text="x"),o("copySection",text=" raw text "),o("copySection",text=" ",raw=False),o("copySection",text="out",raw=False),o("copyTranscript")]+say+[o("copyTranscript"),o("copyEvents"),o("saveTranscript"),setc({"save":"out.txt"}),o("saveTranscript"),setc({"save":"no/such/out.txt"}),o("saveEvents"),setc({"clipboard":False}),o("copyTranscript"),o("copySection",text="x"),o("clear"),o("copyTranscript"),o("processed",text="late"),o("newAsk")])
case("many events",warm+[o("diag",text=f"line {i}") for i in range(310)])
# --- language models
for c in ["key","model","timeout","notConfigured","notConfigured2","none","unknown"]:
  case(f"llm {c}",warm+hold+say+[o("llm",cause=c),R,adv(1),L]+hold+[o("llm",cause=c),R,adv(31)]+hold+[o("llm",cause=c),P,R],settings={"refine":True,"altLlmProvider":"openai","altLlmModel":"gpt-9"})
case("setup problems",warm+[P,adv(1),R,L,o("update",patch={"llmProvider":"google"}),L,o("update",patch={"llmProvider":"anthropic"}),L],settings={"refine":True,"llmProvider":"openai","altLlmProvider":"deepseek","altLlmModel":"m","alternative":True,"alt2LlmProvider":"google","alt2LlmModel":"g"})
for v in ["works","failed","notSetUp","notConfigured"]:
  nog([o("check",slot="primary"),o("check",slot="primary"),Op("check",v),o("check",slot="alternative"),o("update",patch={"altLlmModel":"q"}),Op("check",v),o("check",slot="primary"),o("credentials",values={"SONIOX_API_KEY":"k"}),Op("check",v)],f"check {v}",["check"],settings={"hotkeyEnabled":False})
case("deployment",[o("deployment")],env="SONIOX_API_KEY=a\nAZURE_OPENAI_API_KEY=k\nAZURE_OPENAI_ENDPOINT=https://x.openai.azure.com\nAZURE_OPENAI_DEPLOYMENT=dep-1\n",settings={"llmProvider":"azure-openai","llmModel":"gpt-5.4"})
case("deployment same",[o("deployment")])
# --- push-to-act
act=[o("selection",source="event-tap")]
for ax,c in [("selected:picked",{"anchor":True}),("selected:picked",{"anchor":True,"anchor.replaces":False}),("selected:picked",{}),("nothing",{"whole":"all of it","anchor":True}),("nothing",{}),("unsupported",{"auto.copy":"copied"}),("unsupported",{"auto.copy":None}),("unsupported",{"auto.copy":None,"prompt":"fix it","prompt.now":["fix it","fix i",None]}),("unsupported",{"auto.copy":None,"prompt":"fix it","prompt.now":["fix it"]})]:
  case(f"act {ax} {sorted(c)}",act+[o("panel",keys=["r"]),adv(3),o("panel",cancel=True)],cfg=dict({"ax":ax,"auto.selection.run":{"text":"Fixed.","protocol":"p","diagnostic":"d"}},**c))
  case(f"act cancelled {ax} {sorted(c)}",act+[o("front",app="Mail"),o("panel",cancel=True)]+act,cfg=dict({"ax":ax},**c))
case("act in every way",sum([act+[o("panel",keys=k,model=mo),adv(1)] for k,mo in [(["r"],None),(["t","c"],"alternative"),(["a","f"],"alternative2"),(["l"],None),(["r","t","a"],None)]],[]),settings={"altLlmProvider":"google","altLlmModel":"g","alt2LlmProvider":"deepseek","alt2LlmModel":"d"},env="SONIOX_API_KEY=a\nANTHROPIC_API_KEY=b\nGOOGLE_API_KEY=c\nDEEPSEEK_API_KEY=d\n",cfg={"ax":"selected:x","auto.selection.run":{}})
nog(act+act+[P,adv(1),o("panel",keys=["r"]),R]+act+[o("panel",keys=["r"]),P,adv(1),Op("selection.run",{"llm":True and "key"}),R,L],"act and push-to-talk",["selection.run"],cfg={"ax":"selected:x"})
nog(act+[o("panel",keys=["r","w"]),Op("screenshot"),Op("selection.run",{"text":"t","llm":"key"}),adv(1)]+act+[o("panel",keys=[]),Op("screenshot",{"fail":"other"})]+act+[o("panel",cancel=True)],"act with a screenshot",["screenshot","selection.run"],cfg={"ax":"selected:x"})
nog(act+[o("panel",keys=["r"]),Op("selection.run",{"fail":"network","message":"gone"})]+act,"act fails",["selection.run"],cfg={"ax":"selected:x"})
case("act not possible",act+[o("front",app="untype")]+act+[o("front",app="Notes"),P]+act+[o("update",patch={"selectionHotkeyEnabled":False})]+act,settings={},front=None)
case("act without a key",act+[o("panel",keys=["r"])],env="",cfg={"ax":"selected:x"})
case("act without operators",act+[o("panel",keys=[]),setc({"panel.force":True}),o("panel",keys=[])]+act,cfg={"ax":"selected:x"})
# --- voice, dictionary, balance
for v in [{"learned":7},{"notLearned":3},{"notLearned":0},None]:
  case(f"learn {v}",warm+[o("learn"),adv(.3),L,adv(.5),L,o("learn"),adv(8.2)]+([o("voice",**v)] if v else [])+[adv(6),L,o("voice",text="kept 3 of 4"),adv(2),L],settings={"voiceFilter":True})
case("learn never starts",[o("learn"),adv(11)]); case("learn cold",[o("learn"),adv(1),L,adv(20)])
case("learn while dictating",warm+hold+[o("learn"),o("teach",text="x"),R])
case("voice sample",warm+hold+[R,L],voice=16000,settings={"voiceFilter":True})
case("voice sample, other provider",warm,voice=16000,settings={"voiceFilter":True,"provider":"elevenlabs"},env="ELEVENLABS_API_KEY=x\nANTHROPIC_API_KEY=y")
case("voice filter during a turn",warm+hold+[o("voiceFilter",value=True),adv(2),R,adv(2),L,adv(2)],voice=16000)
case("dictionary",warm+[o("dictAdd",text=" Untype "),L,o("dictAdd",text="untype"),o("dictAdd",text=""),o("dictAdd",text="NBG"),L,o("dictForget",text="x",of="NBG"),L,o("dictRemove",text="Untype"),L,P,adv(1),o("dictAdd",text="Soniox"),adv(3),R,adv(1),L,adv(2)])
for h in ["on type","Untype","","a whole lot of words were said here","on typed"]:
  case(f"teach {h}",warm+[o("dictAdd",text="Untype"),L,o("dictAdd",text="NBG"),L,o("teach",text="Untype"),o("teach",text="NBG"),o("learn"),adv(.3),o("partial",text=h),adv(2),o("final",text=h),adv(4),adv(1),L,o("teach",text="Untype"),adv(.3),o("final",text=h),adv(6)])
case("teach never starts",[o("dictAdd",text="a"),o("teach",text="a"),adv(12)]); case("broken dictionary",warm+[o("dictAdd",text="a"),o("dictRemove",text="b")],files={".tool-agents/untype/dictionary.json":"{nope"})
case("broken settings",[o("configure")],raw=True,files={".tool-agents/untype/ui-settings.json":"{nope"}); case("defaults",[o("configure"),P,o("manual"),L],raw=True)
org="SONIOX_API_KEY=a\nANTHROPIC_API_KEY=b\nSONIOX_ORGANIZATION_API_KEY=org\n"
nog([o("threshold",value=5),o("balance"),Op("balance",3.2),o("balance"),adv(301),o("balance"),Op("balance",3.1),o("balance",force=True),Op("balance",0),o("balance",force=True),Op("balance",0),o("balance",force=True),Op("balance",{"fail":"network","message":"offline"}),o("threshold",value=None),o("threshold",value=-1),o("balance")],"balance",["balance"],env=org)
nog([o("balanceWatch"),Op("balance",9),adv(900),Op("balance",9),adv(1800),Op("balance",1),o("balanceWatch"),Op("balance",1),adv(900),Op("balance",1)],"balance watch",["balance"],env=org,settings={"balance":5})
case("balance without a key",[o("threshold",value=2),o("balanceWatch")])
# --- meetings
M=o("meeting"); tr="meetings/2026-03-10 11.00/recording-2026-03-10-11-00.transcript.txt"
save=[o("mkfile",path=tr,text="[00:00:01] You: hello\n")]
nog([M,M,Op("recorder.start"),o("segment",side="you",text="Hello."),o("inProgress",side="call",text="and"),o("meetingEvent",text="diagnostic.info: x"),o("lost",side="call",value=True),o("lost",side="you",value=False),o("pause",side="call"),o("pause",side="call"),o("cut"),setc({"cut":1}),o("cut"),o("beforeAsk"),setc({"cut":2}),o("cut"),o("delete"),setc({"removes":False}),o("segment",side="call",text="Bye."),o("delete"),*save,M,M,Op("recorder.stop"),o("click"),o("rename")],"meeting",["recorder.start","recorder.stop"])
for f in ["permission","other","network"]: nog([M,Op("recorder.start",{"fail":f,"message":"no"}),M,Op("recorder.start")],f"meeting start fails {f}",["recorder.start"])
case("meeting not possible",[M],settings={"provider":"elevenlabs"},env="ELEVENLABS_API_KEY=x\nANTHROPIC_API_KEY=y"); case("meeting without keys",[M],env="")
for i,(e,s) in enumerate([({"silence":3},True),({"failure":"Meeting transcription failed: Organization balance exhausted"},True),({"failure":"x"},False),({},False),({},True)]):
  case(f"meeting ends {i}",[M]+(save if s else [])+[o("meetingEnds",**e),adv(1),Op("balance",1),o("click"),o("assistantMeeting"),o("openMeetings"),adv(31),M,o("meetingEnds",**e)],cfg={"auto.recorder.start":None},env=org,settings={"balance":3,"meeting":{"notes":True}})
case("meeting not saved",[M,o("meetingEnds"),o("assistantMeeting"),o("openMeetings")],cfg={"auto.recorder.start":None,"meeting.saved":False})
for mute in [None,False,True]:
  nog(warm+[M]+[Op("recorder.start")]+hold+say+[R,L,P,adv(.1),R,M,o("esc"),P,Op("recorder.stop"),adv(1),R,o("meetingPrefs",mute=not mute)],f"dictating in a meeting {mute}",["recorder.start","recorder.stop"],settings={"meeting":{"mute":mute}})
att=lambda a,f=[]:{"added":a,"failures":f}
nog([o("attach"),M,o("attach"),setc({"clipboard.text":"notes"}),o("attach"),Op("attach",att(["text"])),o("feedAttach"),Op("attach",att(["image","file"],["too big"])),o("attachFiles",files=["a.pdf","b"]),Op("attach",att([],["x","y"])),o("feedAttach"),Op("attach"),o("delete"),Op("attachment.remove",False),o("delete"),Op("attachment.remove",{"fail":"other"}),o("delete"),Op("attachment.remove",True),o("meetingEnds"),o("attach"),o("delete")],"attachments",["attach","attachment.remove"],cfg={"auto.recorder.start":None})
for vs in [None,16000,8000]:
  for me in [True,False]: case(f"meeting voice {vs} {me}",[M],settings={"meeting":{"onlyMe":me,"language":"original","silence":7}},**({"voice":vs} if vs else {}),cfg={"auto.recorder.start":None})
for t in ["Budget review",""," / "]:
  nog([M]+save+[o("meetingEnds"),o("rename"),Op("namer.start"),o("rename"),o("heard",text="the budget"),o("namingFinish"),o("named",text="the budget review"),Op("title",t),o("click"),o("rename"),Op("namer.start",{"fail":"other"}),o("rename"),Op("namer.start"),o("namingCancel"),o("named"),o("assistantMeeting"),o("openMeetings")],f"naming {t}",["namer.start","title"],cfg={"auto.recorder.start":None})
case("notes fail",[M]+save+[o("meetingEnds"),adv(1)],settings={"meeting":{"notes":True}},cfg={"auto.recorder.start":None,"auto.note":{"fail":"other","message":"Not allowed."}}); case("notes empty",[M,o("mkfile",path=tr,text=" \n"),o("meetingEnds")],settings={"meeting":{"notes":True}},cfg={"auto.recorder.start":None})
nog([M]+save+[o("meetingEnds"),o("rename"),Op("namer.start"),o("named",text="x"),o("gone",path="meetings"),Op("title","T")],"naming, folder gone",["namer.start","title"],cfg={"auto.recorder.start":None})
# --- calendar
cal={"meeting":{"calendar":"cal --from {from} --to {to}"}}
ev=lambda id,s,a,b,**k:dict(id=id,subject=s,start=a,end=b,**k)
D={"meetings":[ev("1","Weekly sync",60,1800),ev("2","RE: Budget 📈",120,900),ev("3","Declined",30,90,response="declined"),ev("4","Later",7200,9000)]}
case("reminders",[o("calendarWatch"),adv(61),adv(30),adv(60),o("remindDismiss"),adv(15),o("remindRecord"),adv(15),o("meetingEnds"),o("remindRecord"),o("remindDismiss"),adv(3600),adv(5000)],settings=cal,cfg={"auto.calendar":D,"auto.recorder.start":None})
case("reminder waits for a dictation",warm+[o("calendarWatch"),adv(46),P,adv(30),R,adv(20),L,o("calendarCommand",text=""),adv(20)],settings=cal,cfg={"auto.calendar":D})
case("reminder without an overlay",[o("calendarWatch"),adv(100),o("remindRecord"),o("remindDismiss")],settings=cal,cfg={"auto.calendar":D},overlay=False)
case("no overlay",warm+hold+say+[R,L,P,adv(.1),R,o("esc"),M]+act,overlay=False,cfg={"auto.recorder.start":None,"ax":"selected:x"})
nog([o("calendarWatch"),adv(20),Op("calendar",{"fail":"config","message":"The calendar command failed."}),adv(299),adv(20),Op("calendar",{"fail":"config","message":"The calendar command failed."}),adv(301),Op("calendar",{"fail":"network","message":"n"}),adv(330),Op("calendar",{"meetings":[]}),adv(320),Op("calendar",{"meetings":D["meetings"][:1]})],"calendar errors",["calendar"],settings=cal)
nog([o("calendarCommand",text="cal"),o("calendarCommand",text=" cal {from} {to} "),o("calendarCommand",text="cal {from} {to}"),o("calendarCommand",text="other {from} {to}"),Op("calendar",D),Op("calendar",D),o("calendarCommand",text="  "),adv(20)],"calendar command",["calendar"])
case("over midnight",[o("calendarWatch"),adv(46790),adv(15),adv(15)],settings=cal,cfg={"auto.calendar":D})
for t in ["Weekly sync with Nikos\nmore","",None,{"fail":"network"}]:
  for ch in [True,False]:
    s=[o("calendarWatch"),adv(61)]+([o("remindRecord")] if ch else [M])+save+[adv(100),o("meetingEnds"),adv(1),o("cat",path=tr),*[o("cat",path=f"meetings/{n}-recording-2026-03-10-11-00/{f}") for n in ["Weekly-sync-Maria-Papadaki,-Nikos-Ioannou","Weekly-sync-with-Nikos"] for f in ["meeting.json","recording-2026-03-10-11-00.transcript.txt"]],o("click"),o("assistantMeeting")]
    case(f"named from the calendar {t} {ch}",s,settings={"meeting":dict(cal["meeting"],notes=True)},cfg={"auto.calendar":D,"auto.recorder.start":None,"auto.translator":t,"auto.note":None})
case("no calendar meeting then",[o("calendarWatch"),adv(5000),M]+save+[adv(10),o("meetingEnds"),adv(1)],settings=cal,cfg={"auto.calendar":D,"auto.recorder.start":None}); case("no title model",[o("calendarWatch"),adv(61),M]+save+[o("meetingEnds")],settings=cal,cfg={"auto.calendar":D,"auto.recorder.start":None,"translator":False})
# --- the assistant window
for v,s in [(0.8,True),(0.1,True),(None,True),(0.8,False)]:
  case(f"volume {v} {s}",warm+hold+[R,L,P,adv(1),setc({"volume":0.5}),R,o("restoreVolume"),L,P,o("restoreVolume"),R],front="untype",cfg={"assistant.key":True,"volume":v,"volume.settable":s})
case("dictating to the assistant",warm+hold+say+[R,o("process",text="hello there"),o("deliver",text="Hello."),adv(2)],front="untype",cfg={"assistant.key":True})
# --- while the turn is being delivered (the stop of the runtime is what delivers it)
D2=lambda t,s=3,**k:[o("deliver",text=t,**k),adv(s)]
for app in ["Notes","Mail","UTM","untype","nameless",None]:
  nog(warm+hold+say+[o("front",app=app),R,o("process",text="hello there"),adv(1)]+D2("Done.")+[Op("stop"),L],f"delivering, moved to {app}",["stop"])
  nog(warm+[P,adv(.1),R,o("front",app=app),o("enter")]+D2("Done.")+[Op("stop"),L],f"delivering, moved to {app}, stuck, enter",["stop"],cfg={"activate.moves":False})
  nog(warm+[P,adv(.1),R]+say+[o("front",app=app),o("enter")]+D2("Done.")+[Op("stop"),L],f"delivering, moved to {app}, enter",["stop"])
nog(warm+[P,adv(.1),R,o("enter")]+D2("x",ok=False)+[Op("stop")],"delivering fails, enter",["stop"])
nog(warm+hold+[o("front",app="Mail"),R]+D2("x")+[Op("stop")],"delivering, cannot bring back",["stop"],cfg={"activate.Notes":False})
nog(warm+hold+[o("front",app="Mail"),o("terminate",app="Notes"),R]+D2("x")+[Op("stop")],"delivering, origin quit",["stop"])
nog(warm+hold+[o("front",app="Mail"),R,o("deliver",text="x"),adv(.2),o("terminate",app="Mail"),adv(2),Op("stop")],"delivering, return app quits",["stop"])
nog(warm+hold+[o("front",app="Mail"),R]+D2("x")+[Op("stop")],"delivering, focus not given back",["stop"],cfg={"activate.Mail":False})
nog([o("configure"),L,o("front",app="untype")]+hold+[R,o("terminate",app="Notes")]+D2("x")+[Op("stop")],"delivering, only app quit",["stop"])
nog([o("configure"),L,o("front",app="untype")]+hold+[R]+D2("x")+[Op("stop")],"delivering, own window in front",["stop"],cfg={"activate.Notes":False})
nog([o("configure"),o("front",app="untype"),o("primaryStop"),Op("stop"),o("manual"),L]+D2("x"),"manual, cannot restore",["stop"],cfg={"activate.Notes":False})
nog(warm+hold+say+[R,o("process",text="hello there"),adv(2)]+D2("Hello their.")+[Op("stop"),L]+hold+[R,o("process",text="x")]+D2("Y")+[Op("stop")],"delivering edited text twice",["stop"],settings={"refine":True},cfg={"field":"text field","field.readings":edit})
nog(warm+hold+say+[R,o("process",text="hello there"),P,adv(1)]+D2("Hello.")+[Op("stop"),L,R]+D2("z")+[Op("stop")],"a press while delivering keeps the turn",["stop"],settings={"refine":True},cfg={"ax":"nothing","sentence":sent,"field":"text field"})
nog(warm+hold+say+[R,o("progress",text="a"),o("progress",text="b"),o("update",patch={"focusedInput":False})]+D2("Hello.")+[Op("stop"),L],"focused input switched off while delivering",["stop"])
case("stopped but not told",warm+[ST("ui-odd"),P,adv(1),L,R,L]); case("stopped but not told, act",warm+[ST("ui-odd")]+act+[P],cfg={"ax":"selected:x"})
case("window text switched on in a turn",warm+hold+[o("toggle",key="windowtext"),o("captured"),R,L],settings=x)
case("expired key",[o("configure"),L],env="SONIOX_API_KEY=a\nSONIOX_API_KEY_EXPIRES_AT=2020-01-01\nANTHROPIC_API_KEY=b\n",settings={"refine":True})
case("getters",[o("getters"),o("check",slot="primary"),o("getters"),o("update",patch={"llmModel":"z"}),o("getters")]+say+[o("configure")]+say+[o("getters")],cfg={"auto.check":None}); case("getters without keys",[o("getters")],env="")
T=lambda t,h:[o("teach",text=t),adv(.3),o("final",text=h),adv(6),L]
case("teach again",warm+[o("dictAdd",text="Untype"),L,o("dictAdd",text="NBG"),L]+T("Untype","on type")+T("Untype","On Type.")+T("NBG","on type")+T("NBG","untype"))
bad=lambda f:[o("gone",path=f".tool-agents/untype/{f}"),o("mkfile",path=f".tool-agents/untype/{f}/x",text="")]
case("dictionary cannot be saved",warm+bad("dictionary.json")+[o("dictAdd",text="a")])
case("voice cannot be saved",warm+[o("learn"),adv(.3),L,adv(.5)]+bad("voice-sample.wav")+[o("voice",learned=5),adv(9),L])
case("settings cannot be saved",warm+bad("ui-settings.json")+[o("update",patch={"refine":True}),o("layout",patch={"appearance":"dark"}),o("pin",text="R"),o("handsFree",user=True),o("meetingPrefs",mute=True),o("position",x=1,y=2),o("voiceFilter",value=True),o("threshold",value=2),L]+act+[o("panel",keys=["t"])],cfg={"ax":"selected:x"})
case("bad meeting settings",[o("meetingPrefs",language="xx"),o("meetingPrefs",silence=-1),M,o("meetingPrefs",silence=0)])
for px in [{"ax":"selected:x","anchor":True,"anchor.replaces":False},{"ax":"selected:x"},{"ax":"unsupported","auto.copy":None,"prompt":"fix it","prompt.now":[None]}]:
  case(f"act, moved away {sorted(px)}",act+[o("front",app="Mail"),o("panel",keys=["r"]),adv(3)],cfg=dict({"auto.selection.run":{"text":"Fixed."}},**px))
case("naming impossible",[M]+save+[o("meetingEnds"),o("credentials",values={"SONIOX_API_KEY":""}),o("rename"),M,o("gone",path="meetings")],cfg={"auto.recorder.start":None})
case("saved, transcript gone",[M,o("assistantMeeting")]+save+[o("meetingEnds"),o("gone",path=tr),o("click")],cfg={"auto.recorder.start":None})
nog([o("calendarWatch"),adv(61),o("remindRecord")]+save+[o("meetingEnds"),o("gone",path="meetings"),Op("translator","T"),adv(1)],"calendar name, folder gone",["translator"],settings=cal,cfg={"auto.calendar":D,"auto.recorder.start":None})
case("calendar off while reminding",[o("calendarWatch"),adv(61),o("calendarCommand",text=""),adv(20)],settings=cal,cfg={"auto.calendar":D})
# --- press and release before the session's own task has got anywhere (their two
# tasks run beside each other: the lines of that step are compared without their order)
tick=o("clock",s=1.0)
for i,b in enumerate([[P,tick,R],[P,R,P],[P,tick,R,P]]):
  case(f"all at once {i}",[o("burst",ops=b),L,P,adv(1),R,adv(1),P,adv(.1),R,o("enter"),adv(3),o("configure"),L,P,adv(1),R])
case("all at once, warm",warm+[o("burst",ops=[P,tick,R])]+[L,o("burst",ops=[P,R]),o("enter"),L]+hold+[R])
# --- random walks
rnd=random.Random(20261227)
def walk(n,meet):
    s=[]
    pool=[(P,9),(R,9),(L,6),(o("enter"),2),(o("esc"),2),(o("partial",text="one two"),3),(o("final",text="one two three"),3),(o("process",text="one two three"),2),(o("deliver",text="One."),3),
      (adv(.1),7),(adv(1),6),(adv(3),3),(adv(70),1),(adv(301),1),(Op("start"),7),(Op("start",{"fail":"network"}),1),(Op("start",{"fail":"auth"}),1),(Op("stop"),9),(Op("stop",{"fail":"network"}),1),(ST("transcriber-error"),1),
      (o("fails",fail="billing"),1),(o("front",app="Mail"),1),(o("front",app="Notes"),1),(o("front",app="untype"),1),(o("selection"),3),(o("panel",keys=["r"]),2),(o("panel",cancel=True),1),(Op("selection.run",{"text":"X"}),2),
      (o("toggle",key="refine"),1),(o("toggle",key="clipboard"),1),(o("update",patch={"model":"m2"}),1),(o("update",patch={"hotkeyEnabled":False}),1),(o("update",patch={"hotkeyEnabled":True}),2),(o("prompts",names=["a.md"]),1),
      (o("llm",cause="key"),1),(o("manual"),1),(o("primaryStop"),1),(o("configure"),2),(o("credentials",values={"GOOGLE_API_KEY":"1"}),1),(o("dictAdd",text="Untype"),1)]
    if meet: pool+=[(M,4),(Op("recorder.start"),4),(Op("recorder.start",{"fail":"other"}),1),(Op("recorder.stop"),4),(o("meetingEnds",failure="x"),1),(o("meetingPrefs",mute=True),1),(o("attach"),1)]
    ops,w=zip(*pool)
    for _ in range(n): s.append(rnd.choices(ops,w)[0])
    return s
for i in range(260):
    nog(walk(28,i%3==0),f"walk {i}",["start","stop","selection.run","recorder.start","recorder.stop"] if i%2 else ["stop","selection.run","recorder.start","recorder.stop"],settings={"refine":rnd.random()<.3,"perTurnOperators":["refine"] if rnd.random()<.5 else []},cfg={"ax":rnd.choice(["selected:x","nothing","unsupported"]),"auto.copy":rnd.choice(["c",None]),"field":rnd.choice([None,"text field"])})
json.dump(C,open("cases.json","w"),ensure_ascii=False)
print(len(C),sum(len(c["steps"]) for c in C))
