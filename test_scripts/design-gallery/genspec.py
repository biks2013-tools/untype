import sys
rows=[]
def row(h,cells): rows.append((h,cells))
cols="amber amberStrong recordingRed recordingRedDeep successGreen warnGold toneOff primary secondary tertiary quaternary accent red orange windowBackground textBackground white black primary04 primary06 primary10 white20 separator".split()
row(52,[(50,"color|"+c) for c in cols])
row(72,[(96,f"shape|{r}|{st}") for r,st in [(16,"continuous"),(10,"continuous"),(6,"continuous"),(999,"continuous"),(14,"continuous"),(5,"continuous"),(3,"continuous"),(16,"circular"),(10,"circular"),(6,"circular"),(999,"circular")]])
row(96,[(64,"brand|20"),(64,"brand|24"),(64,"brand|26"),(72,"brand|32"),(96,"brand|52")]+[(40,f"dot|{t}|{s}") for t in ["ok","warn","recording","accent","off"] for s in [5,6,7]])
row(56,[(230,"pill|mic.fill|Microphone|Granted|ok"),(230,"pill|lock.shield|Accessibility|Missing|warn"),(230,"pill|waveform|Audio|Active|recording"),(230,"pill|key.fill|Soniox|Configured|accent"),(230,"pill|power|Session|Stopped|off")])
chips=[("P","Punctuate",1,0,0,1,"normal"),("P","Punctuate",0,0,0,1,"normal"),("T","Translate",1,1,0,1,"normal"),("R","Refine",1,0,1,1,"normal"),("R","Refine",0,0,1,1,"normal"),("D","Dictionary",1,0,0,0,"normal"),("D","Dictionary",0,0,0,0,"normal"),("P","Punctuate",1,0,0,1,"pressed"),("P","Punctuate",0,0,0,1,"pressed"),("P","Punctuate",1,0,0,1,"disabled"),("P","Punctuate",0,0,0,1,"disabled")]
row(60,[(150 if c[5] else 76,"chip|"+"|".join(str(x) for x in c)) for c in chips[:7]])
row(60,[(150,"chip|"+"|".join(str(x) for x in c)) for c in chips[7:]])
row(72,[(190,"record|0|normal"),(190,"record|1|normal"),(190,"record|0|pressed"),(190,"record|1|pressed"),(190,"record|0|disabled"),(190,"record|1|disabled")])
row(56,[(170,"wave|0|28|22|0"),(170,"wave|1|28|22|0"),(130,"wave|0|18|20|0"),(130,"wave|1|18|20|3"),(70,"kbd|⌥Space"),(70,"kbd|⌘⇧U"),(60,"kbd|F19"),(60,"kbd|Esc"),(110,"header|Monitor"),(110,"header|Status"),(190,"header|Push-to-talk hotkey")])
row(44,[(150,f"style|{s}|Ag untype 0123") for s in ["body","callout","caption","caption2","headline","caption2.semibold","caption.medium","callout.semibold"]])
fonts=[("default","regular",s) for s in [10.5,11,11.5,12,12.5,13,22]]+[("default","medium",12),("default","medium",13)]+[("default","semibold",s) for s in [9.5,10,11,11.5,12,13,14,15,18,20,26]]+[("default","bold",6.5),("default","bold",7),("default","heavy",7.5),("default","heavy",9.5)]
fonts+=[("rounded","regular",9.5),("rounded","medium",9.5)]+[("rounded","semibold",s) for s in [8,9,9.5,10,10.5,11]]+[("rounded","bold",s) for s in [9.5,10,15]]+[("rounded","heavy",10)]
fonts+=[("monospaced","regular",s) for s in [10,10.5,11,11.5,12,12.5]]+[("monospaced","medium",9.5),("monospaced","medium",10.5)]+[("monospaced","semibold",s) for s in [9,10,11,11.5]]+[("monospaced","bold",s) for s in [9,9.5,10,10.5,11,12]]
big=[f for f in fonts if f[2]>=18]; fonts=[f for f in fonts if f[2]<18]
per=8
for i in range(0,len(fonts),per):
    row(44,[(150,f"text|{d}|{w}|{s}|Ag untype 0123") for d,w,s in fonts[i:i+per]])
row(64,[(260,f"text|{d}|{w}|{s}|Ag untype 0123") for d,w,s in big])
row(44,[(300,"text|default|regular|13|The quick brown fox jumps over the lazy dog"),(300,"text|default|semibold|13|Ελληνικά κείμενο με τόνους"),(300,"text|monospaced|regular|11|let x = [1, 2, 3].map { $0 * 2 }"),(300,"text|rounded|semibold|11|Rounded 0123456789")])
syms="paperclip exclamationmark.triangle.fill trash exclamationmark.triangle doc.on.doc xmark waveform.and.mic square.and.arrow.down sparkles lock.shield gearshape folder clock.arrow.circlepath checkmark.circle.fill arrow.clockwise xmark.circle.fill waveform sun.max stop.circle.fill rectangle.expand.vertical rectangle.compress.vertical power play.rectangle moon.fill lock.fill list.bullet.indent key.fill gearshape.fill eraser doc.badge.plus cpu circle.lefthalf.filled captions.bubble.fill captions.bubble bubble.left.and.bubble.right arrow.up.circle.fill arrow.turn.down.left arrow.down.circle.fill mic.fill".split()
row(48,[(32,f"symbol|{s}|12|regular|primary") for s in syms])
row(52,[(32,f"symbol|{s}|15|semibold|secondary") for s in syms])
row(56,[(48,f"symbol|gearshape|{s}|{w}|{c}") for s,w,c in [(9,"regular","primary"),(10,"semibold","amber"),(11,"regular","secondary"),(13,"regular","primary"),(13,"bold","red"),(16,"medium","orange"),(18,"semibold","accent"),(22,"regular","primary")]]+[(48,f"symbolstyle|trash|{st}|{c}") for st,c in [("body","primary"),("callout","secondary"),("caption","primary"),("caption2.semibold","warnGold"),("headline","primary")]]+[(170,"label|Copy transcript|doc.on.doc|body"),(170,"label|Attach file|paperclip|callout"),(170,"label|Delete|trash|caption")])
row(72,[(130,f"material|{m}|{sh}|{b}") for m in ["thin","regular"] for sh,b in [("capsule","window"),("rr10","window"),("rr10","amber"),("rr10","stripes")]])
row(48,[(150,f"mattext|{m}|{st}") for m in ["thin","regular"] for st in ["primary","secondary","tertiary","quaternary"]])
row(24,[])
out=["# Shared gallery description for examples/design_gallery.rs and the Swift counterpart.","# row <height> ; cell <width> <kind>|<args…>   (points; content is placed 16 pt from the cell's top-left corner)"]
for h,cells in rows:
    assert sum(w for w,_ in cells)<=1280,(h,sum(w for w,_ in cells))
    out.append(f"row {h}")
    for w,k in cells: out.append(f"cell {w} {k}")
open(sys.argv[1],"w").write("\n".join(out)+"\n")
print(len(rows), sum(h for h,_ in rows), max(sum(w for w,_ in c) for _,c in rows))
