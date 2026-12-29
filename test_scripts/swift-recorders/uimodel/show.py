import json,sys
a=json.load(open(sys.argv[1]));c=json.load(open('cases.json'))
for n in sys.argv[2:]:
    i=next(i for i,x in enumerate(c) if x["name"]==n)
    print("#####",i,n)
    for s,r in zip([None]+c[i]["steps"],a[i]):
        print(json.dumps(s,ensure_ascii=False)); 
        for l in r["log"]: print("     ",l[:210])
        if s: print("     ",{k:v[:60] for k,v in r["state"].items()})
