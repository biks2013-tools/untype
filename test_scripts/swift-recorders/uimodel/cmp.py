import json,sys
a,b=[json.load(open(f)) for f in sys.argv[1:3]]; c=json.load(open("cases.json"))
n=0
for i,(x,y) in enumerate(zip(a,b)):
    for j,(p,q) in enumerate(zip(x,y)):
        if p!=q:
            n+=1
            if n<=int(sys.argv[3]) if len(sys.argv)>3 else 8:
                print("==",i,c[i]["name"],j-1,json.dumps(c[i]["steps"][j-1],ensure_ascii=False) if j else "launch")
                pl,ql=p["log"],q["log"]
                k=next((k for k in range(max(len(pl),len(ql))) if pl[k:k+1]!=ql[k:k+1]),None)
                if k is not None: print("  A",pl[max(0,k-1):k+4]); print("  B",ql[max(0,k-1):k+4])
                for k in set(p["state"])|set(q["state"]):
                    if p["state"].get(k)!=q["state"].get(k): print("  ",k,repr(p["state"].get(k))[:500],"|",repr(q["state"].get(k))[:500])
            break
print(n,"differ of",len(a))
