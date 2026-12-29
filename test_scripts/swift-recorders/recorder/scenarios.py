import json
def tok(text,start=None,end=None,final=True,speaker=None,lang=None):
    t={"text":text,"is_final":final}
    if start is not None: t["start_ms"]=start
    if end is not None: t["end_ms"]=end
    if speaker is not None: t["speaker"]=speaker
    if lang: t["language"]=lang
    return t
def frame(*t,**k): return json.dumps({"tokens":list(t),**k},ensure_ascii=False)
END=tok("<end>")
FIN='{"tokens":[],"finished":true}'
def say(s,text): return {"op":"say","socket":s,"text":text}
def mic(n=1600,step=7): return {"op":"mic","samples":n,"step":step}
def sys(n=1600,step=11): return {"op":"sys","samples":n,"step":step}
def adv(s): return {"op":"advance","seconds":s}
def op(o,**k): return {"op":o,**k}
def stop(*socks):
    return [op("stop")]+[say(s,FIN) for s in socks]
S=[]
def sc(name,steps,**o): S.append({"name":name,"options":o,"steps":steps})
you=lambda a,t="Hello",l="en": frame(tok(t,a,a+400,lang=l),tok(".",a+400,a+450,lang=l),END)
sc("both sides",[
 op("start"),mic(),sys(),adv(0.1),mic(800,3),op("micUntimed",samples=320,step=5),
 say(0,frame(tok("Καλη",100,300,False,lang="el"))),
 say(0,frame(tok("Καλη",100,300,True,lang="el"),tok("μέρα/",300,600,False,lang="el"))),
 say(0,frame(tok("μέρα/",300,600,lang="el"),tok(".",600,650,lang="el"),END)),
 say(1,frame(tok("Hello ",50,300,speaker="1",lang="en"),tok("there",300,500,speaker="1",lang="en"),tok(" Yes",700,900,speaker="2",lang="en"))),
 op("files"),
 say(1,frame(tok(" \"quoted\"",1000,1200,speaker=2,lang="en"),tok(". And",1200,1500,speaker=2,lang="en"),tok(" more",1500,1600,False,speaker=2))),
 op("cut"),op("cut"),op("files"),
 say(1,"not json"),say(1,'{"tokens":[1]}'),say(1,'{"tokens":[],"other":1}'),say(1,frame(tok("  ",1700,1800))),
 op("remove",index=1),op("remove",index=99),op("files"),adv(11),
 *stop(0,1),op("files"),op("stop"),mic()],language="original")
sc("no answer at the end",[op("start"),say(0,frame(tok("Left over",10,500,lang="en"))),say(1,you(5)),op("stop"),adv(8),adv(8),op("files")],language="original")
lines=[]
for i in range(60): lines.append(say(i%2,frame(tok(f"γραμμή {i}",i*1000,i*1000+500,speaker=str(i%3+1),lang="el" if i%5 else "en"),END)))
ok=lambda n:"\n".join(f"{i+1}. line {i}" for i in range(n))
sc("english in chunks",[op("start"),*lines,op("files"),*stop(0,1),op("files")],language="en",llm=["<echo>",{"fail":"The model is away."},"1. just one"])
sc("english without a model",[op("start"),say(0,you(0,"Γεια","el")),*stop(0,1),op("files")],language="en",llm=None)
sc("english with a wrong model",[op("start"),say(0,you(0,"Γεια","el")),*stop(0,1),op("files")],language="en",llm="bad")
sc("english only",[op("start"),say(0,you(0)),*stop(0,1),op("files")],language="en",llm=[])
sc("pause and mute",[op("pause",side="you",on=True),op("mute",on=True),op("mute",on=False),op("start"),mic(),op("pause",side="you",on=True),op("pause",side="you",on=True),mic(),sys(),
 op("mute",on=True),op("mute",on=True),mic(),op("pause",side="you",on=False),mic(),adv(2.5),op("mute",on=False),mic(),op("pause",side="call",on=True),sys(),mic(),op("pause",side="call",on=False),sys(),
 op("pause",side="call",on=True),*stop(0,1),op("pause",side="call",on=False),op("start"),sys(),*stop(2,3)],language="original")
sc("a lost call connection",[op("start"),adv(70),say(1,frame(tok("Hello ",0,300,speaker="1",lang="en"),tok("there",300,600,speaker="1",lang="en"))),
 op("refuse",messages=[f"no network {i}" for i in range(11)]),
 op("socketError",socket=1,message="Socket is not connected"),op("socketClose",socket=1),op("socketError",socket=1,message="again"),
 sys(),mic(),op("files"),adv(1),adv(2),adv(4),sys(),adv(8),adv(16),adv(30),adv(150),adv(30),sys(),adv(3),sys(),
 say(13,you(100,"back")),adv(5),op("socketClose",socket=13),adv(20),adv(15),say(14,you(100,"again")),op("files"),*stop(0,14),op("files")],language="original")
sc("refused just after connecting",[op("start"),adv(1.5),say(0,'{"error_code":401,"error_message":"Invalid API key."}'),op("socketClose",socket=0),
 adv(0.5),say(2,'{"error_code":402,"error_message":"Organization balance exhausted."}'),adv(2.5),adv(1),op("socketClose",socket=3),adv(3),adv(2),adv(3),mic(),say(4,you(0,"Fine")),*stop(4,1),op("files")],language="original")
sc("both sides lost",[op("start"),adv(61),op("socketError",socket=0,message="gone"),op("socketError",socket=1,message="gone too"),mic(),sys(),adv(3),
 say(2,FIN),adv(3),say(3,FIN),*[adv(1)]*4,*stop(4,5),adv(8),adv(8),op("files")],language="original")
sc("stopped while waiting",[op("start"),op("refuse",messages=["no","no"]),op("socketClose",socket=0),adv(1),adv(0.5),op("stop"),say(1,FIN),adv(8),adv(8),op("files")],language="original")
sc("stopped while settling",[op("start"),op("socketClose",socket=0),adv(1),mic(),op("stop"),say(2,FIN),say(1,FIN),adv(8),op("files")],language="original")
sc("silence",[op("start"),adv(30),say(0,frame(tok("Hm",0,100,False))),adv(30),adv(20),op("pause",side="call",on=True),adv(20),op("pause",side="call",on=False),adv(55),adv(5),say(0,FIN),say(1,FIN)],language="original",silence=1)
sc("no silence while lost",[op("start"),op("refuse",messages=["x"]*8),op("socketClose",socket=0),adv(80),adv(10),adv(70),adv(8),adv(8)],language="original",silence=1)
sc("system audio fails",[op("start"),op("sysError",message="The stream was interrupted"),op("micError",message="late"),say(0,FIN),say(1,FIN),op("files")],language="original")
sc("microphone fails",[op("start"),op("micError",message="unplugged"),say(0,FIN),say(1,FIN)],language="original")
sc("no access",[op("noAccess"),op("start"),op("files")])
sc("no system audio",[op("failSystem"),op("start"),op("files"),adv(8),adv(8),op("files")],audio="both",layout="separate")
sc("no microphone",[op("failMicrophone"),op("start"),adv(8),adv(8),op("files"),op("start"),*stop(2,3)],language="original")
sc("no connection",[op("refuse",messages=["offline"]),op("start"),adv(8),adv(8),op("files")])
sc("no connection for either",[op("refuse",messages=["offline","offline too"]),op("start"),adv(8),adv(8),op("files")])
vs=dict(voice=64000)
sc("only my voice",[op("start"),mic(),say(0,frame(tok(" my",100,300,speaker="2"),tok(" voice",600,800,speaker="2"),tok(".",speaker="2"),tok("<fin>"))),
 say(0,frame(tok(" Hello",5000,5200,speaker="1"),tok(" all",5300,5500,speaker="1"),tok(".",speaker="1"),tok(" Yes",6200,6400,speaker="2"),tok(" agreed",6500,6700,speaker="2"),tok(".",speaker="2"),END)),op("socketClose",socket=0),adv(4),say(2,frame(tok(" x",5000,5100,speaker="4"),END)),*stop(2,1),op("files")],language="original",**vs)
sc("room speakers",[op("start"),say(0,frame(tok(" my",100,300,speaker="1"),tok(" voice",600,800,speaker="1"),tok("<fin>"))),
 say(0,frame(tok(" Hello",5000,5200,speaker="1"),tok(" all",5300,5500,speaker="2"),tok(" ok",6000,6100,speaker="3"),END)),*stop(0,1),op("files")],language="original",room=True,**vs)
sc("room speakers, one other",[op("start"),say(0,frame(tok(" my",100,300,speaker="1"),tok("<fin>"),tok(" all",5300,5500,speaker="2"),END)),*stop(0,1)],language="original",room=True,**vs)
sc("room speakers unknown",[op("start"),say(0,frame(tok(" Hello",5000,5200,speaker="1"),END)),*stop(0,1)],language="original",room=True,**vs)
sc("room without a sample",[op("start"),say(0,frame(tok(" Hello",500,700,speaker="1"),tok(" you",800,900,speaker="2"),END)),*stop(0,1),op("files")],language="original",room=True)
sc("voice sample cannot be sent",[op("failBinary"),op("start"),adv(8),adv(8)],language="original",**vs)
au=[]
for i in range(20): au+= [mic(),sys(),adv(0.1)]
for a,l in (("both","separate"),("both","mixed"),("microphone","separate"),("system","mixed")):
    sc(f"audio {a} {l}",[op("start"),*au,*stop(0,1),op("files")],language="original",audio=a,layout=l)
sc("echo cancellation",[op("start"),*[sys(1600,11) for _ in range(10)],*[mic(1600,7) for _ in range(5)],*stop(0,1)],language="original",echo=True)
sc("attachments",[op("attach",text="early"),op("start"),adv(65.5),op("attach",text="σημείωση / note"),op("attach",text="two"),op("attach",text=""),op("detach",id=1),op("detach",id=9),op("files"),*stop(0,1),op("attach",text="late"),op("detach",id=2),op("files")],language="original")
for i,e in enumerate(['{"error_code":401}','{"error_code":"abc"}','{"error_code":1.5}','{"error_code":2.0,"error_message":7}','{"error_code":null}','{"error_code":true}','{"error_code":false,"tokens":[]}','{"finished":1}','{"finished":true,"tokens":[{"text":"last","is_final":true,"start_ms":1,"end_ms":2}]}']):
    sc(f"error frame {i}",[op("start"),say(1,e),op("stop"),adv(8),adv(8)],language="original")
# the namer
sc("namer pause",[op("namerStart"),mic(),say(0,frame(tok("Budget ",0,300),tok("review",300,500,False))),adv(1),say(0,frame(tok("review",300,500),END)),say(0,frame(tok("with Maria ",800,1000))),adv(3.5),adv(1),say(0,FIN),op("namerStart"),op("namerCancel"),say(1,FIN)])
sc("namer nothing",[op("namerStart"),adv(59.75),adv(0.5),say(0,FIN),mic()])
sc("namer lost",[op("namerStart"),say(0,frame(tok(" One ",0,300))),op("socketError",socket=0,message="gone"),adv(8)])
sc("namer finish",[op("namerFinish"),op("namerStart"),op("namerStart"),say(0,frame(tok("One",0,300),END,tok("  Two  ",400,500))),op("namerFinish"),say(0,frame(tok("late",600,700))),say(0,FIN),adv(1)])
sc("namer no microphone",[op("failMicrophone"),op("namerStart"),adv(8),op("namerFinish")])
sc("namer no connection",[op("refuse",messages=["offline"]),op("namerStart"),adv(8)])
sc("titles",[op("title",spoken="  budget: review/with Maria ",llm=a) for a in (None,"bad",["Budget Review – Maria\nmore"],["\n\nSecond line"],[""],["\n"],["a\r\nb"],[{"fail":"no"}],["///"])])
json.dump(S,open("scenarios.json","w"),ensure_ascii=False)
print(len(S))
