import json,sys
a={e['case']['name']:e['expected'] for e in json.load(open(sys.argv[1]))}
b={e['case']['name']:e['expected'] for e in json.load(open(sys.argv[2]))}
for n in b:
    if a.get(n)!=b[n]:
        print('##',n)
        for p in b[n]:
            if a.get(n,{}).get(p)!=b[n][p]: print(p,'\n  1:',json.dumps(a.get(n,{}).get(p),ensure_ascii=False)[:900],'\n  2:',json.dumps(b[n][p],ensure_ascii=False)[:900])
