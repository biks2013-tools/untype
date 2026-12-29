import json, random
R=random.Random(20261227)
MK={
 "en":dict(command="command",end="command send",aliases=["τέλος εντολής"],cancel="command cancel",literal="literal phrase"),
 "el":dict(command="εντολή",end="τέλος εντολής",aliases=["στείλε το"],cancel="ακύρωση εντολής",literal="κυριολεκτικά"),
 "slash":dict(command="/cmd",end="/send",aliases=["/go"],cancel="/cancel",literal="/literal"),
 "off":dict(command="command",end="command send",aliases=[],cancel="command cancel",literal="literal phrase",disabled=True)}
ALL=["refine","translate","clipboard","input","ask","followup","selection","alternative","screenshot","windowtext"]
POL=["opposite","to-en","to-el"]
WORDS=["hello","γράψε αυτό","write this down","η αναφορά είναι έτοιμη","the three teams","ok.","Καλημέρα;","naïve café 👩‍👩‍👧","{text} {app}","a  b\tc","first\nsecond","ἀρχή","<end>","x<fin>"]
ERR=["llm:auth:bad key","llm:network:network down","llm:timeout:too late","llm:server:oops","llm:shape:bad shape","http:401:denied","http:404:no deployment","http:429:slow","http:500:","untype:soniox_network:lost","plain::plain failure"]
def cmds(m):
    k=MK[m]
    c=k["command"]
    out=[k["end"],k["cancel"],k["literal"]+" "+k["end"],k["literal"]+" "+c+" refine",c+" status",c+" refine on",c+" translate off",c+" ask",c+" Clipboard ON.",c+" nope on",c+" input maybe",c,c+" status on",c+" screenshot on", k["end"].upper(), c+" windowtext on, "]
    return out+k["aliases"]
def ph(m,n=None):
    parts=[]
    for _ in range(n or R.randint(1,4)):
        parts.append(R.choice(WORDS) if R.random()<.55 else R.choice(cmds(m)))
    return " ".join(parts)
def ref(p=.8,kinds=("plain","stream","image","both")):
    if R.random()>p: return None
    d=dict(kind=R.choice(kinds),reply=R.choice(["clean: {in}","fixed text","","απάντηση {in}","  spaced  "]))
    if R.random()<.5: d["chunks"]=R.choice([["a","a b"],["γειά","γειά σου 👩‍👩‍👧"],["{\"x\""]])
    if R.random()<.22: d["error"]=R.choice(ERR)
    return d
def comp(p=.6):
    if R.random()>p: return None
    d=dict(kind=R.choice(["plain","stream"]),reply=R.choice(["translated","μετάφραση",""]),refined=R.choice(["refined","καθαρό",""]))
    if R.random()<.5: d["chunks"]=["p","p q"]
    if R.random()<.22: d["error"]=R.choice(ERR)
    return d
def base(m="en",ops=(),**k):
    c=dict(markers=MK[m],mode="hybrid",operators=list(ops),policy="opposite",renderer=dict(mode="append",tty=False),steps=[])
    c.update(k); return {a:b for a,b in c.items() if b is not None}
def context():
    if R.random()<.15: return None
    x=dict(role=R.choice(["material","context"]))
    if R.random()<.5: x["selection"]=R.choice(["selected words","Επιλεγμένο κείμενο","line 1\nline 2 {text}"])
    if R.random()<.55: x["screenshot"]=R.choice(["Mail","Σημειώσεις"])
    if R.random()<.55: x["window"]=R.choice(["the whole email","όλο το κείμενο {app}"])
    if R.random()<.4: x["sentence"]=R.choice([dict(location=4,before="I want ",after="to go home."),dict(location=0,before="Η τιμή είναι ",after="ευρώ.")])
    if R.random()<.4:
        x["reader"]=True
        if R.random()<.6: x["edited"]=R.choice(["edited text","το κείμενο που άλλαξε","👩‍👩‍👧é",""])
    return x
INPUTS=[dict(),dict(),dict(error="plain::cannot type"),dict(error="delivery:accessibility_not_trusted:Grant Accessibility permission."),dict(error="delivery::No code."),
 dict(ok=True,method="ax-value",role="AXTextArea",trusted=True),dict(ok=True),dict(ok=False),dict(ok=False,code="focused_element_unavailable",message="Could not read the focused UI element."),
 dict(ok=False,message="Only a message."),dict(ok=True,method="paste-keycode",target_kind="keystroke-forwarding"),dict(ok=True,error="delivery:helper_timeout:Timed out.")]
def rnd(m=None):
    m=m or R.choices(["en","el","slash","off"],[5,3,1,1])[0]
    p=R.choice([.15,.35,.6])
    ops=[o for o in ALL if R.random()<p]
    c=base(m,ops,mode=R.choices(["hybrid","dictation","agent-protocol"],[5,2,2])[0],policy=R.choice(POL),
      renderer=dict(mode=R.choices(["append","overwrite","final-only"],[5,2,1])[0],tty=R.random()<.5),
      verbose=R.random()<.35,visible=R.random()<.5,progress=R.random()<.6,no_writer=R.random()<.07 or None,no_llm_sink=R.random()<.1 or None,
      primary=R.random()<.8,default_templates=R.random()<.15 or None,
      refiner=ref(),translator=ref(),asker=ref(),composite=comp(),context=context(),input=R.choice(INPUTS))
    if R.random()<.7: c["conversation"]=R.choice([[],[["q1","a1"]],[["ερώτηση","απάντηση"],["q2","a2"]]])
    if R.random()<.6: c["alternative"]={k:v for k,v in dict(refiner=ref(.7),translator=ref(.7),asker=ref(.7),composite=comp(.4),identity=R.random()<.7).items() if v is not None}
    if R.random()<.2: c["clipboard_error"]=R.choice(["plain::clipboard unavailable","delivery:x:pasteboard"])
    return m,c
cases=[]
for n in range(900):
    m,c=rnd(); s=[["start"]]
    if R.random()<.1: s=[]
    for _ in range(R.randint(1,6)):
        r=R.random()
        if r<.18: s.append(["partial",ph(m)])
        elif r<.62: s.append(["final",ph(m)+(" "+MK[m]["end"] if R.random()<.5 else "")])
        elif r<.7: s.append(["submit"])
        elif r<.82: s.append(["submit_without"])
        elif r<.9: s.append(["toggle",R.choice(ALL)])
        elif r<.93: s.append(["pending"])
        elif r<.95: s.append(["start"])
        elif r<.97: s.append(["dispose"])
        else: s.append(["end","mid",R.random()<.5])
    s+=[["conversation"],["delivery"],["pending"],["snapshot"]]
    if R.random()<.8: s+=[["end",R.choice(["test","ui-quit"]),R.random()<.5],["submit_without"],["end","again",False],["dispose"],["final","late "+MK[m]["end"]],["partial","late"],["dispose"]]
    c["steps"]=s; cases.append(c)
# partialContainsActionableCommand
for m in MK:
    texts=[ph(m) for _ in range(120)]
    k=MK[m]; c=k["command"]
    texts+=[c+x for x in [""," "," status"," Status;"," status\u037e x"," refine\u037eon"," refine\u037emaybe"," refine on"," refine o"," refine off."," refine onx"," nope"," ,ask ON"," ask\u00a0off"," ΑSK"," refine\u0301 on"," windowtext","?ask?on?"," ask o\u0301n"," ask on\u200b","\nstatus"]]
    texts+=[k["literal"],k["literal"]+" "+k["end"],"x "+k["cancel"],""]
    cases.append(base(m,[],steps=[["actionable",t] for t in texts]))
nctl=len(cases)
# runtime
def rbase(steps,rt=None,m="en",ops=(),**k):
    d=dict(wait_ms=250,submission=True,logger=True,label="soniox"); d.update(rt or {})
    return base(m,ops,runtime=d,steps=steps+[["failure"]],visible=True,**k)
OK=dict(ok=True,method="ax-value",role="AXTextArea",trusted=True)
rel=["stop","ui-hotkey-release",True,True]
A=cases.append
for q in (False,True):
  for ver in (False,True):
    r=dict(quick=q,verbose=ver)
    for stop in (rel,["submit"],["stop","ui-hotkey-release",True],["stop","other",True],["stop","ui-quit",False]):
        A(rbase([["start"],["partial","draft wo"],["final","final words"],stop,["stop","test",False]],r,ops=["input"],input=OK))
        A(rbase([["start"],["partial","only partial <end>"],stop,["partial","late p"],["final","late f"],["stop","test",False]],dict(r,wait_ms=3),ops=["input"],input=OK))
        A(rbase([["start"],stop,["stop","test",False]],dict(r,wait_ms=3)))
        A(rbase([["start"],["partial"," <end> <fin> "],stop,["stop","test",False]],dict(r,wait_ms=3)))
        A(rbase([["start"],["partial","par"],stop,["stop","test",False]],dict(r,stt=dict(final_after_commit="final after release",final_delay=15)),ops=["input","clipboard"],input=OK))
        A(rbase([["start"],["partial","par"],stop,["wait",80],["stop","test",False]],dict(r,wait_ms=3,stt=dict(final_after_commit="too late final",final_delay=50,partial_after_commit="too late partial",partial_delay=40)),ops=["input"],input=OK))
        A(rbase([["start"],["partial","par"],stop,["stop","test",False]],dict(r,wait_ms=80,stt=dict(partial_after_commit="newer partial words",partial_delay=10)),ops=["input"],input=OK))
        A(rbase([["start"],["partial","par"],stop,["stop","test",False]],dict(r,stt=dict(commit_error="untype:soniox_network:commit lost"))))
        A(rbase([["start"],["final","pending"],stop,["stop","test",False]],dict(r,stt=dict(commit_error="delivery::strange"))))
        A(rbase([["start"],["partial","par"],stop,["stop","test",False]],dict(r,wait_ms=60,stt=dict(error_after_commit="untype:soniox_network:socket closed",final_delay=10))))
        A(rbase([["start"],["final","   "],stop,["stop","test",False]],dict(r,wait_ms=3)))
        A(rbase([["start"],stop,["stop","test",False]],dict(r,stt=dict(final_after_commit="command cancel",final_delay=10))))
        A(rbase([["start"],stop,["stop","test",False]],dict(r,stt=dict(final_after_commit="write this command send",final_delay=10)),ops=["refine","input"],refiner=dict(kind="stream",reply="R {in}",chunks=["R"]),input=OK))
        for inp in (dict(ok=False,code="focused_element_unavailable",message="No."),dict(error="delivery:accessibility_not_trusted:Grant it."),dict()):
            A(rbase([["start"],["final","text"],stop,["stop","test",False]],r,ops=["input","refine","translate"],refiner=dict(kind="plain",reply="r",error="http:401:denied"),translator=dict(kind="plain",reply="t"),primary=True,input=inp))
        # selection only
        A(rbase([["start"],stop,["stop","test",False]],dict(r,wait_ms=3),ops=["selection","translate","input"],translator=dict(kind="plain",reply="Hello"),context=dict(selection="Γεια σου"),input=OK))
        A(rbase([["start"],stop,["stop","test",False]],dict(r,stt=dict(final_after_commit=" ",final_delay=5)),ops=["ask","screenshot"],asker=dict(kind="image",reply="seen"),context=dict(screenshot="Mail")))
        # not started / logger failing
        A(rbase([stop,["start"]],r))
        A(rbase([["start"],["final","text"],stop,["stop","test",False]],dict(r,logger_error="plain::disk full")))
        A(rbase([["start"],["final","text"],stop,["stop","test",False]],dict(r,logger=False,submission=False,label=None)))
# partial command commit
for ver in (False,True):
  for m in ("en","el"):
    e=MK[m]["end"]; c=MK[m]["command"]
    A(rbase([["start"],["partial","draft "+e],["wait",15],["partial","draft  "+e],["wait",15],["partial","draft more "+e],["wait",15],["final","draft "+e],["stop","test",False]],dict(verbose=ver),m=m))
    A(rbase([["start"],["partial",c],["wait",10],["partial",c+" refine"],["wait",10],["partial",c+" refine o"],["wait",10],["partial",c+" refine on"],["wait",10],["final",c+" refine on"],["toggle","input"],["stop","test",False]],dict(verbose=ver),m=m))
    A(rbase([["start"],["partial","draft "+e],["wait",40]],dict(verbose=ver,stt=dict(commit_error="untype:soniox_network:commit lost")),m=m))
    A(rbase([["start"],["partial","draft "+e],["wait",40],["submit"],["stop","test",False]],dict(verbose=ver,stt=dict(final_after_commit="draft "+e,final_delay=10)),m=m))
# start failures, cancelled start, provider errors
for ver in (False,True):
    r=dict(verbose=ver)
    A(rbase([["start"],["stop","again",True]],dict(r,audio=dict(start_error="untype:microphone_permission:no mic"))))
    A(rbase([["start"],["start"]],dict(r,stt=dict(start_error="untype:soniox_auth:bad key"))))
    A(rbase([["start"]],dict(r,stt=dict(start_error="untype:soniox_auth:bad key",stop_error="plain::stop1"),audio=dict(stop_error="plain::stop2"),save_error="plain::save")))
    A(rbase([["start"],["stop","test",False]],dict(r,stt=dict(stop_error="plain::stop1"),audio=dict(stop_error="plain::stop2"),save_error="plain::save")))
    A(rbase([["start"],["stop","test",False]],dict(r,save_error="untype:x:save")))
    A(rbase([["start"],["final","buffered"],["stt_error","untype:soniox_network:lost"],["stt_error","plain::second"],["final","after"],["submit"]],r))
    A(rbase([["start"],["mic_error","untype:microphone_capture:gone"],["mic_end"]],r))
    A(rbase([["start"],["mic_end"],["audio","0040"]],r))
    A(rbase([["start"],["audio","01"],["audio","0040"]],dict(r,stt=dict(push_error="plain::push failed"))))
    for which in ("audio","stt"):
        A(rbase([["spawn","s","start"],["wait",20],["stop","ui-start-cancelled",False],["join","s"],["submit"]],dict(r,**{which:dict(start_delay=60)})))
        A(rbase([["spawn","s","start"],["wait",20],rel,["join","s"]],dict(r,**{which:dict(start_delay=60)})))
        A(rbase([["spawn","s","start"],["wait",20],["final","early"],["partial","early p"],["submit"],["join","s"],["submit"],["stop","t",False]],dict(r,**{which:dict(start_delay=60)})))
# overlapping: release while a section is being processed; two stops
slow=dict(kind="plain",reply="slow {in}",delay=60)
A(rbase([["start"],["spawn","f","final","one command send"],["wait",20],rel,["join","f"]],dict(wait_ms=250),ops=["refine","input"],refiner=slow,input=OK))
A(rbase([["start"],["final","text"],["spawn","a"]+rel,["wait",20],["stop","ui-quit",False],["join","a"]],{},ops=["refine","input"],refiner=slow,input=OK))
A(rbase([["start"],["final","text"],["spawn","a"]+rel,["wait",20],["stt_error","untype:soniox_network:lost"],["join","a"]],{},ops=["refine","input"],refiner=slow,input=OK))
A(rbase([["start"],["final","one"],["spawn","a","submit"],["wait",20],["final","two"],["partial","x"],["join","a"],["submit"],["stop","t",False]],{},ops=["refine","input"],refiner=slow,input=OK))
# audio
def pcm(*v): return b"".join(int(x).to_bytes(2,"little",signed=True) for x in v).hex()
A(rbase([["start"],["audio",""],["audio","7f"],["audio",pcm(0,327,-327)],["audio",pcm(328)],["advance",249],["audio",pcm(400)],["advance",1],["audio",pcm(-32768)],["audio",pcm(32767)+"ff"],["gate_close"],["audio","010203"],["advance",300],["audio","0040"],["gate_open"],["audio","0405"],["stop","t",False]],dict(gate=True)))
A(rbase([["start"],["audio",pcm(100)],["audio",pcm(100)],["audio",pcm(16384)],["stop","t",False]],dict(interval=0.0)))
A(rbase([["start"],["audio",pcm(9000)],["audio",pcm(9000)],["advance",1100],["audio",pcm(9000)],["stop","t",False],["audio",pcm(1)]],dict(interval=1.0)))
# whole random turns
for n in range(330):
    m,c=rnd(R.choice(["en","en","el","off"]))
    if "delay" in str(c.get("refiner")): pass
    rt=dict(wait_ms=R.choice([2,250]),quick=R.random()<.3,verbose=R.random()<.3,submission=R.random()<.6,logger=R.random()<.85,label=R.choice(["soniox","elevenlabs"]),gate=R.random()<.3)
    if R.random()<.2: rt["corrector"]=["hello","BikS2013"]
    if R.random()<.05: rt["save_error"]="plain::save"
    st={}
    if rt["wait_ms"]==250:
        st=dict(final_after_commit=R.choice([ph(m),"last words","","   "]),final_delay=R.choice([20,30]))
    if R.random()<.05: st["commit_error"]=R.choice(["untype:soniox_network:x","plain::y"])
    rt["stt"]=st
    s=[["start"]]
    for _ in range(R.randint(0,4)):
        # partials here hold no command, so no commit runs beside the turn
        s.append(R.choice([["partial",R.choice(WORDS[:8])],["partial",R.choice(WORDS[:8])],["final",ph(m)],["toggle",R.choice(ALL)],["audio","0040"]]))
    s.append(R.choice([rel,rel,["submit"],["stop","other",True]]))
    s+=[["partial","late"],["wait",60],["final","late "+MK[m]["end"]],["stop","ui-quit",False]]
    c["runtime"]=rt; c["steps"]=s+[["failure"],["conversation"]]
    cases.append(c)
def clean(x):
    if isinstance(x,dict): return {k:clean(v) for k,v in x.items() if v is not None}
    if isinstance(x,list): return [clean(v) for v in x]
    return x
langs=["","hello","Ω","\u037e","\u036f","\u0370","\u03ff","\u0400","\u1eff","\u1f00","\u1fff","\u2000","e\u0301","mixed λ","日本"]
json.dump(dict(cases=clean(cases),languages=langs,controller_cases=nctl),open("inputs.json","w"),ensure_ascii=False)
print(nctl,len(cases))
