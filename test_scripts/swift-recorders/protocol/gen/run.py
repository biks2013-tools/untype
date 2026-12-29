import subprocess,json,sys,concurrent.futures as f,os
n,a,b,dst=int(sys.argv[1]),int(sys.argv[2]),int(sys.argv[3]),sys.argv[4]
def go(s):
    p=f'out/{n}_{s}.json'
    r=subprocess.run(['./gen',str(n),str(s),p,'x'],capture_output=True)
    if r.returncode: return s,None,r.stderr.decode().splitlines()[-2:]
    d=json.load(open(p)); os.remove(p); return s,d,None
root={};bad=[]
with f.ThreadPoolExecutor(6) as ex:
    for s,d,e in ex.map(go,range(a,b)):
        if d is None: bad.append(e); continue
        for k,v in d.items():
            if k in('states','dictionaryFiles','events','stateFile'): root[k]=v
            else: root.setdefault(k,[]).extend(v)
st=root.pop('stale',[]); print('stale',len(st)); [print('  ',x) for x in st[:5]]
root['stale']=sorted(st,key=lambda x:len(x[1]))[:6]
json.dump(root,open(dst,'w'),ensure_ascii=False,sort_keys=True,separators=(',',':'))
print(dst,{k:len(v) for k,v in root.items()},'crashed batches',len(bad))
from collections import Counter
print(Counter(e[0].split(' ')[0]+' set '+(e[0].split(' ')[1] if e else '') for e in bad)); 
for e in bad[:6]: print(e[0].encode('unicode_escape').decode()[:160],'|',e[-1][-60:])
