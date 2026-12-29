import json,random,sys
R=random.Random(7); I={}
D=["1","0","9","12","٣","007"]
def tag():
    if R.random()<.5: return R.choice(["v",""])+".".join(R.choice(D[:4]) for _ in range(R.randint(1,4)))+"-b"+str(R.randint(0,300))
    return "".join(R.choice(["v","V","1","0",".","-b","-","b","2","٣","\n"," ","rc"]) for _ in range(R.randint(0,8)))
I["tag"]=[tag() for _ in range(300)]+["v0.1.0-b90","v1.2-b3\n","v1.2-b99999999999999999999","v1.2-b9223372036854775807","v1.2-b٣","1.2-b0003","","pre-meeting-agent"]
NL=["\n","\r\n","\r","\u2028","\u0085","\u000b","\n\n"]
def notes():
    n=R.choice(NL[:2]) if R.random()<.7 else None
    p=["## Changes in build 9","## Changes in build 112  ","## Changes in build","## Changes in build x","## Install","##Install","## ","- **One.** First.","- Δύο","text","","  ","### Sub"," ## Changes in build 4","## Changes in build ٣","## Changes in build 9 b","e\u0301","## Changes in build 1\t"]
    return "".join(R.choice(p)+(n or R.choice(NL)) for _ in range(R.randint(0,9)))+R.choice(["","## End"," "])
I["changes"]=[notes() for _ in range(500)]
def latest():
    n=notes()
    o={"tag_name":R.choice(["v0.1.0-b90","v1.2.3-b112","deck-1"]) if R.random()<.8 else R.choice([None,5]),"html_url":R.choice(["https://example.invalid/r/x","https://EXAMPLE.invalid/a b","","rel","https://exa mple/","http://[::1","https://παράδειγμα.gr/α"]) if R.random()<.5 else "https://example.invalid/p",
       "draft":R.choice([False,False,False,True,0,1,"true",None]),"prerelease":R.choice([False,False,False,False,True,1,0,2]),"body":R.choice([n,n,n,None,3])}
    a=[]
    for _ in range(R.randint(0,5)):
        x={"name":R.choice(["SHA256SUMS","SHA256SUMS","untype-0.1.0-notarized.zip","b-notarized.zip","-notarized.zip","x.dmg",None,"sha256sums"]),"browser_download_url":R.choice(["https://example.invalid/f","https://example.invalid/f%20g","",None,"https://a b/"]) if R.random()<.5 else "https://example.invalid/%d"%R.randint(0,99)}
        if R.random()<.05: del x["name"]
        a.append(x)
    if R.random()<.05: a.append(R.choice([1,"x",None,[]]))
    o["assets"]=a if R.random()<.95 else R.choice([None,{}])
    for k in list(o):
        if R.random()<.02: del o[k]
    return json.dumps(o,ensure_ascii=R.random()<.5)
I["latest"]=[latest() for _ in range(600)]+["","[]","{","{\"message\":\"rate limit\"}","null"]
H="cb3d5ebcc3c5430b80f0f06f904d1e9d94307aa87907adbc1fc848d03db5b82d"
def sums():
    return "".join(R.choice([H,H.upper(),H[:-1],H+"0","ab"])+R.choice(["  "," "," *","\t","  *","   "])+R.choice(["a.zip","b c.zip","*a.zip","a.zip*","β.zip"," a.zip"])+R.choice(["\n","\r\n","\n\n",""," \n"]) for _ in range(R.randint(0,4)))
I["checksum"]=[{"name":R.choice(["a.zip","b c.zip","β.zip","c.zip"]),"sums":sums()} for _ in range(300)]
def o(v): return v if R.random()<.7 else None
I["policy"]=[{"now":1000000+R.choice([0,3600,21599,21600,21601,-50000,99999]),"last":o(1000000),"skipped":o(R.randint(88,91)),"offered":o(R.randint(88,91)),"build":R.randint(88,91),"current":o(R.randint(87,91)),"busy":R.random()<.3} for _ in range(300)]
P=["/Applications/untype.app","/tmp/it's here/untype.app","/a b/'x'/n.app","/ά/ñ/z","/x/$HOME/`y`"]
I["swap"]=[{"pid":R.randint(1,99999),"new":R.choice(P),"installed":R.choice(P),"backup":R.choice(P),"log":R.choice(P)} for _ in range(30)]
T=["Γειά","x","a\nb","","👍🏽 \"q\"","aborted","read_transcript","azure"]
V=T+[None,1,0,True,False,2.5,[],{}]
def event():
    t=R.choice(["ready","opened","run_start","tool","text","run_end","error","fatal","extract","something else",None,3])
    e={"type":t}
    for k in ["provider","model","key","name","delta","reset","failure","message","id","path"]:
        if R.random()<.6: e[k]=R.choice(T) if R.random()<.7 else R.choice(V)
    if R.random()<.4: e["reset"]=R.choice([True,False,1,0,2])
    if R.random()<.7:
        e["history"]=[({"role":R.choice(["user","assistant","note","system",None]),"text":R.choice(T+[4,None])} if R.random()<.97 else R.choice([1,"x",None])) for _ in range(R.randint(0,5))]
    s=json.dumps(e,ensure_ascii=R.random()<.5)
    if R.random()<.05: s=s[:-1]
    if R.random()<.05: s=R.choice([" ","\r","\ufeff"])+s+R.choice(["\r"," ","x"])
    return s
I["event"]=[event() for _ in range(900)]+["","not json","[]","\"type\"","{}"]
def cat():
    ps=[]
    for _ in range(R.randint(0,3)):
        p={"id":R.choice(T),"name":R.choice(T),"configured":R.choice([True,False]),"models":[{"id":R.choice(T),"name":R.choice(T)} for _ in range(R.randint(0,3))],"extra":1}
        if R.random()<.15: p[R.choice(["id","name","configured","models"])]=R.choice([None,1,"x",True])
        if R.random()<.08: del p[R.choice(["id","name","configured","models"])]
        ps.append(p)
    c={"providers":ps}
    if R.random()<.04: c={}
    return json.dumps(c)
I["catalog"]=[cat() for _ in range(200)]+["","[]","null","{\"providers\":null}","x"]
N=["recording-2026-11-20-10-10","Budget-review-Maria-recording-2026-11-20-10-10","2026-11-01 10.00 – Old","m","recording-2026-11-20-10-10-x","a recording-2025-01-01-00-00 recording-2026-11-20-10-10","Σύσκεψη-recording-2026-11-20-10-10"]
X=[""," (2)"," (12)"," (2) (3)","(2)"," (a)"," (٣)"," (2) "," ()"," (2)\n"," (2)x","  (4)"]
I["key"]=["/r/"+n+x for n in N for x in X]+["/","/a/b/"]
I["activity"]=["read_transcript","search_transcript","read_attachment","meeting_overview","","other","Read_transcript"]
def envf():
    return "".join(R.choice(["","# ","export "])+R.choice(["UNTYPE_AGENT_LLM_PROVIDER","UNTYPE_AGENT_LLM_MODEL","SONIOX_API_KEY","PATH","UNTYPE_AGENT_HOME"])+"="+R.choice(["azure","\"gpt-5.1\"","' '","","  spaced  ","a#b"])+"\n" for _ in range(R.randint(0,6)))
I["environment"]=[{"file":(envf() if R.random()<.9 else None),"shell":{k:R.choice(["s1",""," "]) for k in ["PATH","SONIOX_API_KEY","UNTYPE_AGENT_LLM_PROVIDER","UNTYPE_AGENT_LLM_MODEL","UNTYPE_AGENT_HOME"] if R.random()<.4}} for _ in range(200)]+[{"file":"BAD LINE\n","shell":{}},{"file":"=x\n","shell":{}},{"file":"A=\"x\n","shell":{}}]
W=["hello","so the","  yes  ","","\n "," καλά ","e\u0301","three"]
def ops():
    out=[]; aid=0
    for _ in range(R.randint(5,45)):
        s=R.choice(["you","call"]); k=R.random()
        if k<.33: out.append({"op":"add","side":s,"text":R.choice(W),"ms":R.randint(0,9999999),"speaker":R.choice([None,"1","2","","spk:3"]),"english":R.choice([None,None,"en"])})
        elif k<.45: out.append({"op":"progress","side":s,"text":R.choice(W)})
        elif k<.53: out.append({"op":"begin","name":R.choice(["m","","n"])})
        elif k<.56: out.append({"op":"end"})
        elif k<.61: out.append({"op":"clear"})
        elif k<.70:
            n=R.randint(0,3); out.append({"op":"attach","ids":list(range(aid+1,aid+1+n)),"note":R.choice(["Attached","x"])}); aid+=n
        elif k<.75: out.append({"op":"paused","side":s,"on":R.random()<.6})
        elif k<.80: out.append({"op":"toggle","side":s})
        elif k<.85: out.append({"op":"delete","index":R.randint(0,9)})
        elif k<.91: out.append({"op":"removed","index":R.randint(0,9)})
        elif k<.93: out.append({"op":"warning","text":R.choice(["low","lower",None])})
        elif k<.95: out.append({"op":"dismiss"})
        elif k<.965: out.append({"op":"folder","path":R.choice([None,"/tmp/m","/tmp/ά x"])})
        elif k<.98: out.append({"op":"rename","old":R.choice(["/tmp/m","/tmp/./m","/tmp/q/../m","/x"]),"new":"/tmp/named"})
        elif k<.985: out.append({"op":"name","text":"z"})
        elif k<.99: out.append({"op":"cut"})
        elif k<.995: out.append({"op":"clip"})
        else: out.append({"op":"files","urls":R.choice([["file:///tmp/a.pdf","https://example.com/x"],["https://example.com/x"],[],["file:///tmp/%CE%B1%20b"]])})
    return [{"op":"begin","name":"start"}]*(R.random()<.8)+out
I["feed"]=[ops() for _ in range(60)]
K=["UNTYPE_VIDEO_LIBRARY","UNTYPE_YTDLP_PATH","UNTYPE_FFMPEG_PATH","UNTYPE_DENO_PATH"]
I["video_settings"]=[{k:R.choice(["/bin/sh","/usr/bin/true"," /bin/ls ","/bin/sh","/nowhere/x","/etc/hosts",""," ","~/v","/usr/bin","/bin/../bin/sh","/bin/sh/"][:R.choice([4,12])]) for k in K if R.random()<.93} for _ in range(200)]
I["ytdlp"]=[{"url":"https://youtu.be/"+u,"duration":d,"seconds":s} for u in ["ok","fail","silent","kill","empty","noframes","crlf"] for d,s in [(0,3),(600,90),(95,90),(90,90),(80,90),(4000,3700)]]
I["ytdlp_tool"]=r'''#!/bin/sh
here=$(dirname "$0")
name=$(basename "$0")
{ echo "tool $name"; echo "path $PATH"; for a in "$@"; do printf '%s\n' "arg $a"; done; } >> "$here/log"
for last in "$@"; do :; done
if [ "$name" = ffmpeg ]; then
  work=$(dirname "$last")
  clip=$(cat "$work"/clip.mp4)
  case "$clip" in *noframes*) exit 0;; esac
  printf two > "$work/frame-02.jpg"; printf one > "$work/frame-01.jpg"; printf ten > "$work/frame-10.jpg"
  exit 0
fi
out=
prev=
for a in "$@"; do [ "$prev" = -o ] && out=$a; prev=$a; done
case "$last" in
  *fail) printf 'WARNING: a\nERROR: video unavailable\n' >&2; exit 1;;
  *silent) exit 7;;
  *kill) kill -9 $$;;
  *crlf) printf 'one\r\ntwo\nthree\r\nfour' >&2; exit 2;;
  *empty) exit 0;;
esac
case "$out" in
  *audio*) printf '%s' "$last" > "$(dirname "$out")/audio.m4a";;
  *) printf '%s' "$last" > "$(dirname "$out")/clip.mp4";;
esac
'''
I["node"]=r'''#!/bin/sh
dir=$(dirname "$2")
{ echo "args $1 $(basename "$2") $3"; echo "cwd $(basename "$PWD")"; echo "home $UNTYPE_AGENT_HOME"; echo "model $UNTYPE_AGENT_LLM_PROVIDER $UNTYPE_AGENT_LLM_MODEL"; } >> "$dir/log"
if [ "$3" = catalog ]; then cat "$dir/catalog"; exit 0; fi
[ -f "$dir/start.err" ] && cat "$dir/start.err" >&2
[ -f "$dir/start" ] && cat "$dir/start"
[ -f "$dir/exit" ] && { sleep 0.3; exit "$(cat "$dir/exit")"; }
while IFS= read -r line; do
  printf 'in %s\n' "$line" >> "$dir/log"
  for kind in open ask abort meeting extracted; do
    case "$line" in *"\"type\":\"$kind\""*) [ -f "$dir/on-$kind" ] && cat "$dir/on-$kind";; esac
  done
done
echo eof >> "$dir/log"
'''
ready='{"type":"ready","provider":"azure","model":"gpt-5.1"}\n'
opened='{"type":"opened","key":"recording-2026-11-20-10-10","history":[{"role":"user","text":"old q"},{"role":"bad","text":"x"},{"role":"assistant","text":"old a"}]}\n'
answer='{"type":"run_start"}\n{"type":"tool","name":"read_transcript"}\n{"type":"text","delta":"draft"}\n{"type":"text","delta":" Το ","reset":true}\nnoise\n{"type":"text","delta":"ναι. "}\n{"type":"run_end"}\n'
F="/r/recording-2026-11-20-10-10"
I["conversation"]=[
 {"files":{"start":ready,"on-open":opened,"on-ask":answer,"on-abort":'{"type":"text","delta":"half"}\n{"type":"run_end","failure":"aborted"}\n'},
  "steps":[["ask","nothing"],["meeting","REC",True],["ask","  What was decided? / \"q\"  "],["ask","And then?"],["stop"],["rename","REC","REC2"],["choose","google","gemini-3.5-flash"],["meeting","REC2",False],["meeting","/r/other",True],["ask","new one"],["shutdown"],["meeting",None,False]]},
 {"files":{"start":ready,"on-open":opened,"on-ask":answer},"steps":[["meeting","REC",False],["start"],["ask","q1"],["start"],["meeting","REC",True]]},
 {"files":{"start":'{"type":"fatal","message":"UNTYPE_AGENT_HOME is not set"}\n',"start.err":"warn\nlast line\n","exit":"1"},"steps":[["meeting","REC",True],["ask","q"]]},
 {"files":{"start":ready,"start.err":"x"*700+"\nboom: Δ\n\n","exit":"3"},"steps":[["meeting","REC",True],["ask","q"],["start"]]},
 {"files":{"start":ready,"exit":"0"},"steps":[["meeting","REC",True],["ask","q"]]},
 {"files":{"start":ready,"on-open":opened+'{"type":"extract","id":"x1","path":"/etc/hosts"}\n{"type":"extract","id":"x2","path":"REC/../../../../etc/hosts"}\n{"type":"extract","id":"x3","path":"REC/note.rtf"}\n{"type":"extract","id":"x4","path":"REC/archive.ZIP"}\n{"type":"extract","id":"x5","path":"REC/missing.pdf"}\n{"type":"extract","id":"x6","path":"REC/missing.rtf"}\n{"type":"extract","id":"x7","path":"RECx/note.rtf"}\n'},"steps":[["meeting","REC",True],["start"]]},
 {"files":{"start":ready,"on-open":opened,"on-ask":'{"type":"error","message":"no meeting is open"}\n{"type":"run_end","failure":"quota"}\n'},"steps":[["meeting","REC",True],["ask","q"]]},
]
I["rtf"]=r"{\rtf1\ansi Agreed: ship on \b Friday\b0\par second /line}"
json.dump(I,open(sys.argv[1],"w"),ensure_ascii=True); print({k:len(v) for k,v in I.items()})
