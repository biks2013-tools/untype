import json,sys
S="/private/tmp/claude-501/s/411994933016/scratchpad/mac-data"
d=json.load(open(S+"/data_group.json")); o=d["outputs"]; i=d["inputs"]=json.load(open(S+"/inputs.json"))
cwd,home=o.pop("cwd"),o.pop("home")
sub=lambda s:s.replace(cwd,"<CWD>").replace(home,"<HOME>")
o["folders"]=[sub(x) for x in o["folders"]]
k=[n for n,p in enumerate(i["paths"]) if p!=""]; i["paths"]=[i["paths"][n] for n in k]; o["paths"]=[sub(o["paths"][n]) for n in k]
t=json.dumps(d,ensure_ascii=False,separators=(",",":"),sort_keys=True)
assert home not in t and "claude-501" not in t, [t[t.index(x)-100:t.index(x)+100] for x in (home,"claude-501") if x in t]
open("tests/fixtures/data_group.json","w").write(t)
