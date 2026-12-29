from vcmp import *
import json,collections
O=A['e']; c=collections.Counter(); g=[]
for r in O['R']:
    tk=r['tk']
    for a,b in zip(r['U'],r['U'][1:]):
        x,y=tk[a[-1]],tk[b[0]]; gap=y['start_ms']-x['end_ms']; same=r['y'][a[-1]]==r['y'][b[0]]
        c[('same person' if same else 'other person','label' if x['speaker']!=y['speaker'] else 'pause' if gap>=300 else 'length')]+=1
        if same and x['speaker']==y['speaker']: g.append(gap)
print(c,'pauses within one person',np.percentile(g,[25,50,75,90]))
r=O['R'][6]; print([(t['text'],t['start_ms'],t['end_ms'],t['speaker']) for t in r['tk'][:14]] and [(t['start_ms'],t['end_ms'],t['speaker']) for t in r['tk'][:22]])
# prints are per phrase of the old cut; try joining the evidence of neighbours in time
sc=model(('e',),'lin',C=30)
def run(th,lab,cap,near,gapmax,look,sel=lambda n:True):
    a=b=n=m=0
    for r in O['R']:
        if not sel(r['name']): continue
        s=np.clip(units_s(sc([r['e']]),r['own'],len(r['U']))-th,-6,6); tk=r['tk']; U=r['U']; S_=[tk[q[0]]['start_ms'] for q in U]; E_=[tk[q[-1]]['end_ms'] for q in U]; w=np.clip((np.array(E_)-S_)/1000,.1,3); L=[tk[q[0]]['speaker'] for q in U]
        w=np.minimum(w,3)*np.where(w<.6,w/.6,1) # a short sound tells little
        for i,q in enumerate(U):
            num=s[i]*w[i]; den=w[i]
            pn=pd=0
            for j in range(i-1,-1,-1):
                if L[j]==L[i] and pd<20: pn+=s[j]*w[j]; pd+=w[j]
            if pd: k=min(pd,cap)*lab; num+=pn/pd*k; den+=k
            for st in((-1,1) if look else (-1,)):
                j=i+st; left=1.5
                while 0<=j<len(U) and left>0 and (S_[max(i,j)]-E_[min(i,j)]<gapmax+0 if abs(i-j)==1 else max(S_[j]-E_[j-1] if j>i else S_[j+1]-E_[j],0)<gapmax): k=min(left,w[j])*near; num+=s[j]*k; den+=k; left-=w[j]; j+=st
            ok=num>0; y=r['y'][q]; a+=((y==1)&(not ok)).sum(); b+=((y==0)&ok).sum(); n+=(y==1).sum(); m+=(y==0).sum()
    return 100*a/n,100*b/m
import itertools
d1=lambda n:'12-08' in n; d2=lambda n:'12-17' in n
G=[(p,run(*p,sel=d1),run(*p,sel=d2)) for p in itertools.product((-1,-.5,0,.5),(.3,.6),(3,),(0,.5,1),(250,500),(0,1))]
co=lambda r:r[0]+r[1]
for i,j,n in((1,2,'tuned 8/12, measured 17/12'),(2,1,'tuned 17/12, measured 8/12')):
    g=min(G,key=lambda g:co(g[i])); print(n,g[0],'-> %.1f/%.1f'%g[j])
for g in sorted(G,key=lambda g:co(g[1])+co(g[2]))[:6]: print(g[0],'%.1f/%.1f  %.1f/%.1f'%(g[1]+g[2]))
b=min((g for g in G if g[0][3]==0),key=lambda g:co(g[1])+co(g[2])); print('without neighbours',b[0],'%.1f/%.1f  %.1f/%.1f'%(b[1]+b[2]))
