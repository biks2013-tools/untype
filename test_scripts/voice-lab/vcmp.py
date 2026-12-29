import numpy as np,pickle,itertools,warnings,os,sys; warnings.filterwarnings('ignore')
from sklearn.linear_model import LogisticRegression
A={k:pickle.load(open(f'O_{k}.pkl','rb')) for k in 'erv' if os.path.exists(f'O_{k}.pkl')}
def model(kinds,mode,closest=20,C=1.0):
    parts=[]
    for k in kinds:
        O=A[k]; p=O['en'].mean(0); p/=np.linalg.norm(p); G=O['co']
        if mode=='cos':
            def f(X,own=None,p=p,G=G):
                s=X@G.T
                if own is not None: s[own]=-1; s[s>.75]=-1
                return np.c_[X@p,np.sort(s,1)[:,-closest:].mean(1)]
            parts.append(f)
        else:
            lr=LogisticRegression(class_weight='balanced',C=C,max_iter=3000).fit(np.r_[O['en'],G],np.r_[np.ones(len(O['en'])),np.zeros(len(G))]); parts.append(lambda X,own=None,lr=lr: lr.decision_function(X)[:,None])
    if mode=='cos':
        a=np.hstack([f(A[k]['en']) for f,k in zip(parts,kinds)]); b=np.hstack([f(A[k]['co'],np.diag_indices(len(A[k]['co']))) for f,k in zip(parts,kinds)])
        lr=LogisticRegression(class_weight='balanced',C=10).fit(np.r_[a,b],np.r_[np.ones(len(a)),np.zeros(len(b))]); return lambda Xs: lr.decision_function(np.hstack([f(X) for f,X in zip(parts,Xs)]))
    return lambda Xs: np.mean([f(X)[:,0] for f,X in zip(parts,Xs)],0)
def units_s(s,own,n): return np.array([s[own==i].mean() for i in range(n)])
def dia(sc,kinds,th,lab=.5,win=20,cap=3,sel=lambda n:True):
    a=b=n=m=0
    for ri,r in enumerate(A[kinds[0]]['R']):
        if not sel(r['name']): continue
        s=np.clip(units_s(sc([A[k]['R'][ri]['e'] for k in kinds]),r['own'],len(r['U']))-th,-6,6); tk=r['tk']; H=[]; y=r['y']
        for q,v in zip(r['U'],s):
            w=np.clip((tk[q[-1]]['end_ms']-tk[q[0]]['start_ms'])/1000,.3,3); L=tk[q[0]]['speaker']; num=den=0
            for l,vv,ww in reversed(H):
                if l==L and den<win: num+=vv*ww; den+=ww
            pw=min(den,cap)*lab if den else 0; ok=(v*w+(num/den*pw if den else 0))/(w+pw)>0; H.append((L,v,w)); yy=y[q]; a+=((yy==1)&(not ok)).sum(); b+=((yy==0)&ok).sum(); n+=(yy==1).sum(); m+=(yy==0).sum()
    return 100*a/n,100*b/m
if __name__=='__main__':
    R=A['e']['R']; a=b=n=m=0
    for v in('now','good'):
        a=b=n=m=0
        for r in R:
            if r['name'].endswith(v): k=np.array([r['user'] is None or t['speaker'] in(None,r['user']) for t in r['tk']]); a+=((r['y']==1)&~k).sum(); b+=((r['y']==0)&k).sum(); n+=(r['y']==1).sum(); m+=(r['y']==0).sum()
        print("today's filter, sample",v,': lost %.1f let in %.1f'%(100*a/n,100*b/m),'words',n+m)
    ks=[c for l in(1,2,3) for c in itertools.combinations(A,l)]
    for mode,C in(('cos',0),('lin',.3),('lin',3),('lin',30)):
        for kinds in ks:
            sc=model(kinds,mode,C=C or 1); s={d:units_s(sc([A[k][d][0] for k in kinds]),*A[kinds[0]][d][1:]) for d in A['e'] if d[:3] in('col','you','nig')}
            best=None
            for th in np.arange(-3,4,.1):
                L=np.mean([(s['you%d'%d]<=th).mean() for d in(1,2,3)])*100; I=np.mean([(s['col%d'%d]>th).mean() for d in(1,2,3)])*100
                if best is None or abs(L-I)<best[0]: best=(abs(L-I),th,L,I)
            th=best[1]; print('%-4s C%-4s %-10s limit %+.1f | pieces lost %4.1f let in %4.1f | hard dialogues lost %4.1f let in %4.1f | night kept %3.0f'%(mode,C,'+'.join(kinds),th,best[2],best[3],*dia(sc,kinds,th),100*(s['night']>th).mean()))
