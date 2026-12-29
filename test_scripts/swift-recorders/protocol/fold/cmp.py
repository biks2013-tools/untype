import unicodedata as U,collections
un=lambda s:''.join(chr(int(x,16)) for x in s.split())
def f(c): return U.normalize('NFD',c.casefold())
seen=set();L=[]
for l in open('cmp.tsv'):
    if l in seen: continue
    seen.add(l); a,b,r=l.rstrip('\n').split('\t'); a,b=(U.normalize('NFC',un(x)) for x in(a,b)); L.append((a,b,int(r)))
def true(a,b): return f(a)==f(b)
ex=[(a,b,r) for a,b,r in L if bool(r)!=true(a,b)]
print(len(L),len(ex)); print(collections.Counter(r for *_,r in ex))
print([(a,b) for a,b,r in ex if r==1][:70]); print([(a,b) for a,b,r in ex if r==0][:40])
def st(s): return [(x,i) for c in s for i,x in enumerate(f(c) if len(U.normalize('NFD',c))==1 or c=='é' else f(c))]
def expand(s):
    o=[]
    for c in s:
        cf=c.casefold(); o+=[(x,i) for i,x in enumerate(cf)]
    return o
for v in range(3):
    bad=[]
    for a,b,r in L:
        x,y=expand(a),expand(b); ok=len(x)==len(y)
        if ok:
            for (p,i),(q,j) in zip(x,y):
                if p!=q and not (j>0 and (v==0 or i==0 or (v==2 and j>0 and False))): ok=False;break
        if ok!=bool(r): bad.append((a,b,r))
    print(v,len(bad),bad[:12])
    if v==1: break
