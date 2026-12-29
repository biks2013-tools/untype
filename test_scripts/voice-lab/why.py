from vcmp import *
import json
O=A['e']; full=O['en'].copy(); T=np.load('T_e.npy') if False else None
sc=model(('e',),'lin',C=30); D=[]
for r in O['R']:
    d=json.load(open('dia/'+r['name']+'.json')); s=units_s(sc([r['e']]),r['own'],len(r['U']))
    for q,v in zip(r['U'],s):
        tk=r['tk']; a,b=tk[q[0]]['start_ms']/1000,tk[q[-1]]['end_ms']/1000; ov=[(max(0,min(b,y)-max(a,x)),o) for x,y,o in d['truth']]; me=sum(o_ for o_,o in ov if o<0); ot=sum(o_ for o_,o in ov if o>=0)
        D.append((r['name'],b-a,v,me/(me+ot+1e-9),len(q),tk[q[0]]['speaker'],a))
D=np.array([(x[1],x[2],x[3],x[4]) for x in D]),[x[0] for x in D],D
X,N,L=D
pure=(X[:,2]>.95)|(X[:,2]<.05); print('phrases',len(X),'mixed by the provider %.0f%% of words'%(100*X[~pure,3].sum()/X[:,3].sum()))
for lo,hi in((0,.6),(.6,1),(1,2),(2,3),(3,5)):
    k=(X[:,0]>=lo)&(X[:,0]<hi); me=k&(X[:,2]>.95); o=k&(X[:,2]<.05); print('%.1f-%.1f s: yours %3d, below -0.75 %4.0f%% median %+.1f | others %3d, above %4.0f%% median %+.1f'%(lo,hi,me.sum(),100*(X[me,1]<-.75).mean(),np.median(X[me,1]),o.sum(),100*(X[o,1]>-.75).mean(),np.median(X[o,1])))
print('words lost by dialogue, alone / with label')
for n in sorted(set(N)):
    k=np.array([a==n for a in N])&(X[:,2]>.5); print('  ',n,'%3.0f%%'%(100*X[k&(X[:,1]<-.75),3].sum()/max(1,X[k,3].sum())),end='')
print()
bad=[l for l in L if l[3]>.95 and l[2]<-1.5 and l[1]>1.2]; 
for b in bad[:14]: print(b[0][5:],'%.1fs at %.1f score %.1f'%(b[1],b[6],b[2]))
