import json,sys,collections
d=json.load(open(sys.argv[1])); i=d["inputs"]; o=d["outputs"]
def z(k):
    print("==",k)
    for a,b in zip(i[k],o[k]): print(repr(a)[:110],"->",repr(b)[:260])
for k in ["hotkeys","hotkey_pairs","folders","prefs","names","dates","templates","commands","apps","paths","file_names","index_files"]: z(k)
print(o["errors"]); print(o["attachment_store"]); print(o["frame"],o["emoji"][:5],len(o["emoji"]),o["timestamps"],o["cwd"],o["home"])
c=collections.Counter(type(x).__name__+(x["error"] if isinstance(x,dict) else "") for x in o["files"]); print(c.most_common(80))
print(collections.Counter(str(x.get("reloads"))+x.get("error","")[:90] for x in o["patches"]))
for a in o["load_for_ui"]: print(a and a["error"])
