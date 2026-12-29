import json,sys
a,b=[json.load(open(p)) for p in sys.argv[1:3]]
for s,x,y in zip(a["scenarios"],a["results"],b["results"]):
    if x!=y:
        print("##",s["name"])
        for k in x:
            if x[k]!=y[k]:
                for i,(p,q) in enumerate(zip(x[k],y[k])):
                    if p!=q: print(k,i,"\n A",str(p)[:1500],"\n B",str(q)[:1500]); break
                else: print(k,"len",len(x[k]),len(y[k]), (x[k]+y[k])[-1:])
