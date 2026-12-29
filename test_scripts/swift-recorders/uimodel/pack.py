import json
a=json.load(open('out1.json'));c=json.load(open('cases.json'))
import re
# A toggled operator reaches the runtime in a task of its own, beside the window's capture.
for x in a:
    for st in x:
        t=[l for l in st["log"] if re.match(r"rt\d+ toggle",l)]
        st["log"]=[l for l in st["log"] if l not in t]+t
json.dump(a,open("norm.json","w"))
for x,k in zip(a,c):
    for st,step in zip(x[1:],k["steps"]):
        if step["op"]=="burst": st["log"].sort(key=lambda l:l.encode())
json.dump(a,open("norm.json","w"))
S={};
def s(x): return S.setdefault(x,len(S))
r=[[[[s(l) for l in st["log"]],{k:s(v) for k,v in sorted(st["state"].items())}] for st in x] for x in a]
steps={}
def t(x): return steps.setdefault(json.dumps(x,ensure_ascii=False),len(steps))
cc=[dict({k:v for k,v in x.items() if k!="steps"},steps=[t(y) for y in x["steps"]]) for x in c]
out={"strings":list(S),"steps":[json.loads(x) for x in steps],"cases":cc,"results":r}
p="/Volumes/My Shared Files/aiwork/tools/Untype-2/crates/untype-mac/tests/fixtures/ui_model.json"
json.dump(out,open(p,"w"),ensure_ascii=False,separators=(",",":"))
import os;print(os.path.getsize(p))
