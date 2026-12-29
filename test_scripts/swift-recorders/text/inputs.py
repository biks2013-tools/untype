import json, random, sys
R = random.Random(71)
NFD = "ε\u0301τοιμο"
WORDS = ["the","plan","is","ready","I","I'm","I’ll","API","GPT-5","Βγαίνει","το","σχέδιο","είναι","Έτοιμο",NFD,"Τέλος","ΟΔΟΣ","café","cafe\u0301","3.5","Dr","ὅτι","Ἀθήνα","ﬁne","ßen","ǅ","İstanbul","mañana","三","五つ","Москва","مرحبا","👍🏽","👩‍👩‍👧‍👦","🇬🇷","é","e","x"]
SPACES = [" "]*12 + ["  ","\t","\u00a0","\n","\r\n","\r","\u2028","\u2029","\u200b","\u3000","\u0085","\u000b",""]
PUNCT = [""]*10 + [".",".",".",",","!","?",";","\u037e","…","...","..",".)",".\"",".»",".”","?’","]","}","·",":","\u0301","\u0308","\ufffc","\u200d","\ufe0f"]
OPEN = [""]*14 + ["(","[","{","«","“","‘","\"","'"]
def text(lo=0, hi=9):
    out = ""
    for _ in range(R.randint(lo, hi)):
        out += R.choice(OPEN) + R.choice(WORDS) + R.choice(PUNCT) + R.choice(SPACES)
    r = R.random()
    if r < .15: out = R.choice(SPACES) + out
    if r > .7: out = out.strip()
    return out
def u16(t): return len(t.encode("utf-16-le"))//2
def cut(t):
    "splits between scalars"
    k = R.randint(0, len(t)); return t[:k], t[k:]
def variant(t):
    import unicodedata
    r = R.random()
    if r < .3: return unicodedata.normalize("NFD", t)
    if r < .5: return unicodedata.normalize("NFC", t)
    if r < .6: return t + R.choice(PUNCT)
    if r < .7: return t[1:]
    return t
I = {}
a = []
for _ in range(1500):
    t = text(0, 14); a.append({"text": t, "caret": R.randint(-1 if R.random()<.05 else 0, u16(t) + (1 if R.random()<.05 else 0))})
for k in (1499,1500,1501):
    a.append({"text": "a"*k, "caret": k}); a.append({"text": "a"*k, "caret": 0}); a.append({"text": "α"*k+"β"*k, "caret": k})
I["around"] = a
def parts():
    b, c = cut(text(1, 8)); return b, c
I["compose"] = [dict(zip(("before","after"), parts()), text=text(0,4)) for _ in range(500)]
d = []
for _ in range(600):
    b, c = parts(); r = R.random()
    m = text(0,3)
    p = variant(b) + m + variant(c) if r < .85 else text()
    d.append({"before": b, "after": c, "text": p})
I["dictation_only"] = d
f = []
for _ in range(600):
    b, c = cut(text(0,6)); f.append({"before": b, "after": c, "value": variant(b)+text(0,3)+variant(c) if R.random()<.8 else text()})
I["in_field"] = f
I["in_prompt"] = [(lambda p: {"press": p, "now": variant(p)+text(0,3) if R.random()<.8 else text()})(text(0,4)) for _ in range(400)]
def key():
    r = R.random()
    if r < .5: return {"key":"text","text":R.choice([" ",".","\n","a","x","\u0301","😀",". ","!",";",text(1,2)])}
    if r < .7: return {"key":"erase"}
    if r < .88: return {"key":"eraseWord"}
    return {"key":"move"}
I["tail"] = [{"text": text(0,3), "ops": [key() if R.random()<.6 else {"delete": R.randint(0,6), "insert": text(0,2)} for _ in range(R.randint(1,8))]} for _ in range(500)]
rule = "─"
def ruleline():
    r = R.random(); w = R.choice([9,10,20,30,40])
    x = rule*w
    if r < .15: x += " .label ─"
    if r < .05: x += "x"
    if r > .9: x = R.choice(["\0\0"," ","\t","\u200b"]) + x + R.choice(["\0"," ",""])
    return x
def pline():
    l = text(0,6).replace("\n"," ").replace("\r\n"," ")
    if R.random()<.4: l = l.replace(" ","\0")
    return l + R.choice(["","","   ","\0\0","\u00a0","\r","\u0301","\u2028","\u0085","\u200b"])
t = []
for _ in range(1000):
    ls = [pline() for _ in range(R.randint(0,3))]
    for _ in range(R.randint(1,2)):
        ls.append(ruleline())
        ls.append(R.choice(["❯ ","❯\u00a0","❯","❯","❯  ","> ","❯\0","❯\u0301 "]) + pline())
        for _ in range(R.randint(0,3)): ls.append(R.choice(["  ","  ","","   ","\0\0"," "]) + pline())
        ls.append(ruleline())
        if R.random()<.5: ls.append("  status")
    t.append(R.choice(["\n"]*9+["\r\n"]).join(ls))
t += ["─"*40+"\n❯ ab  \n\u0301c d\n"+"─"*40, "─"*40+"\n❯ ab\0\u0301c\n"+"─"*40]
I["terminal"] = t
e = []
for _ in range(600):
    x = text(0,6); y = variant(cut(x)[0]) + text(0,3) if R.random()<.8 else text(); e.append({"typed": x, "target": y})
I["edit"] = e
I["chunks"] = [text(0,12) for _ in range(300)] + ["e" + "\u0301"*30 + "abc", "👩‍👩‍👧‍👦"*5, "a"*41, "\r\n"*15]
I["transcript"] = [[[R.random()<.4, text(0,4)] for _ in range(R.randint(1,6))] for _ in range(200)]
w = []
for _ in range(300):
    x = text(0,5); y = " ".join(x.split()) if R.random()<.5 else variant(x); w.append({"a": x, "b": y})
I["same_words"] = w
def context():
    if R.random() < .25: return None
    c = {"before": text(0,4)}
    r = R.random()
    if r < .5: c["endsLine"] = True
    elif r < .8: c["endsLine"] = False
    return c
I["shape"] = [{"text": text(0,4), "context": context(), "period": R.random()<.2} for _ in range(1200)] + [{"text": w0+" x.", "context": {"before": b}, "period": False} for w0 in WORDS for b in ["and ","Done. ","Τι; ","Τι\u037e","(", ""]]
I["period"] = [text(0,4) for _ in range(300)]
I["erase_word"] = [text(0,4) for _ in range(300)]
I["trail"] = [{"written": text(0,3), "ops": [key() for _ in range(R.randint(1,8))]} for _ in range(500)]
fl = []
for _ in range(700):
    now = 0; ops = []; said = ""
    for _ in range(R.randint(2,9)):
        if R.random() < .35: ops.append(key()); continue
        now += R.choice([.2, 1, 2.9, 3, 5]); tx = text(0,3); fin = R.random() < .6
        c = context()
        if R.random() < .4: c = {"before": said, "endsLine": True}
        ops.append({"text": tx, "final": fin, "now": now, "context": c})
        if fin: said = (said + " " + tx.strip().rstrip(".")).strip()
    fl.append({"pause": R.choice([None, 3]), "ops": ops})
# long pauses that do close the sentence
for a0, b0 in [("The plan is ready.","Next we test."),("Το σχέδιο είναι έτοιμο.","Μετά δοκιμάζουμε."),("Version 5.","ok"),("三","x"),("Done!","x")]:
    for before in [a0.rstrip("."), "Dear all, "+a0.rstrip("."), a0, a0.rstrip(".")+" "]:
        fl.append({"pause": 3, "ops": [{"text":a0,"final":True,"now":1,"context":{"before":""}},{"text":b0,"final":True,"now":4,"context":{"before":before,"endsLine":True}}]})
I["flow"] = fl
ROLES = ["AXStaticText"]*6+["AXTextArea","AXTextField","AXComboBox","AXHeading","AXGroup","AXGroup","AXWebArea","AXToolbar","AXMenuBar","AXMenu","AXScrollBar","AXButton",""]
def tree(depth):
    n = {"role": R.choice(ROLES if depth<3 else ROLES+["AXGroup"]*4), "children": [tree(depth-1) for _ in range(R.randint(0,4))] if depth else []}
    if R.random()<.8: n["value"] = R.choice([text(0,4), "Same", "Same\0text", "\ufffc", "a\ufffcb", " "])
    if R.random()<.06: n["subrole"] = R.choice(["AXSecureTextField","AXOther"])
    return n
def rootnode():
    n = tree(3); n["role"] = "AXWindow"; return n
I["window"] = [{"root": rootnode(), "max": R.choice([30000,30000,5,10,50,0])} for _ in range(300)]
I["own_text"] = [{k:v for k,v in tree(0).items() if k!="children"} for _ in range(400)]
def rc(): return [R.choice([0,-5,100,1435,1440,2000,319.5,R.uniform(-2000,4000)]), R.choice([0,25,122,885,899,R.uniform(-500,1500)]), R.choice([0,1,1,7,-4]), R.choice([0,4,3.9,13,18,400,401,-13])]
SCR = [[0,0,1440,875],[1440,0,1920,1080],[-1280,-200,1280,720],[0,900,30,10]]
I["frame"] = [{"caret": rc(), "height": R.choice([900,1080]), "screens": R.sample(SCR, R.randint(0,4))} for _ in range(800)]
I["usable"] = [rc() for _ in range(400)]
KEYS = ["method","code","message","target_role","clipboard_restored","accessibility_trusted","target_kind","focused_element_available"]
def res():
    o = {"ok": R.random()<.6}
    for k in KEYS:
        if R.random()<.4: o[k] = R.random()<.5 if k in ("clipboard_restored","accessibility_trusted","focused_element_available") else (R.choice(["ax-value","unicode-events","paste-keycode","ax-value","auto","nope"]) if k=="method" else text(0,2))
    if R.random()<.05: del o["ok"]
    if R.random()<.05: o["clipboard_restored"] = 1
    if R.random()<.05: o["message"] = None
    return json.dumps(o, ensure_ascii=R.random()<.5)
I["parse_result"] = [R.choice(["","\n"," ","\r\n"])+res()+R.choice(["\n","","\r\n","\n\n"," \n \n"]) for _ in range(300)] + ["","\n","x\n","{}\n","[]\n","{\"ok\":true}\r\n{\"ok\":true}\r\n","{\"ok\":true}\n{\"ok\":true}\n"]
I["diagnostics"] = [text(0,5) for _ in range(100)] + ["é"*4100, " \n", "👍🏽"*4001]
P = ["/Applications/untype.app","/Applications/untype.app/","/Applications/untype.app/Contents/MacOS","/tmp/untype","/x/a.APP/contents/MacOS/y","/x/a.app","/x/a.App","/x/../y.app/Contents","/x.app/../Contents/z","/tmp/ά.app/Contents","/"]
I["bundled"] = [{"bundle": b, "executable": x} for b in P+[None] for x in P+[None]]
A = ["send","diagnose","--method","auto","ax-value","unicode-events","paste-keycode","bogus","--x","καλό"]
I["command"] = [[]]+[[x] for x in A]+[["send"]+[R.choice(A) for _ in range(R.randint(1,4))] for _ in range(150)]+[["diagnose","x"]]+[["send","--method",m] for m in A]
I["helper_path"] = ["/nowhere/untype","/nowhere/","/nowhere/a//b","/nowhere/../q/untype","/nowhere/ά/untype","/untype","/nowhere/cafe\u0301/x","/nowhere/./x"]
B = ["com.apple.Safari","com.apple.SafariTechnologyPreview","com.google.Chrome","com.google.Chrome.canary","com.google.chrome.beta","com.microsoft.edgemac","com.microsoft.edgemac.Dev","org.chromium.Chromium","org.mozilla.firefox","org.mozilla.nightly","com.brave.Browser.beta","com.vivaldi.Vivaldi","com.operasoftware.Opera","com.operasoftware.OperaGX","company.thebrowser.Browser","company.thebrowser.dia","com.apple.TextEdit","","ΣΑΣ.FIREFOX","com.BRAVE.x"]
I["browser"] = B
json.dump(I, open(sys.argv[1],"w"), ensure_ascii=True)
print({k: len(v) for k, v in I.items()})
