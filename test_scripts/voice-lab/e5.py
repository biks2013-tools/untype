from lab import *
from sklearn.linear_model import LogisticRegression
rng=np.random.default_rng(5); W=1.5
ms=[M(S+'models/'+n+'.onnx') for n in('wespeaker_en_voxceleb_resnet34_LM','3dspeaker_speech_eres2net_base_200k_sv_zh-cn_16k-common')]
idx=json.load(open('idx.json'))
def spks(w,side): return sorted({q.get('speaker') for q in (json.loads(l) for l in open(idx[w]) if l.strip().endswith('}')) if q['side']==side and q.get('speaker')},key=str)
def emb(xs):
    with ThreadPoolExecutor(14) as e: return [np.stack(list(e.map(m,xs))) for m in ms]
u=lambda v:v/np.linalg.norm(v)
sample=sf.read(os.path.expanduser('~/.tool-agents/untype/voice-sample.wav'),dtype='float32')[0]
en=sum((crops(w,'mic',segs(w,'you'),W,60,rng) for w in(D['a'],D['f'])),[])
co=sum((crops(w,'system',segs(w,'call',k,1.5),W,20,rng) for w in(D['a'],D['e'],D['g']) for k in spks(w,'call')),[])
E,C=emb(en),emb(co); prof=[u(a.mean(0)) for a in E]; old=[u(m(sample)) for m in ms]
def feats(X): # cosine to the user and the closest of the strangers, for each model
    return np.c_[tuple(np.c_[X[i]@prof[i],np.sort(X[i]@C[i].T,1)[:,-8:].mean(1)] for i in range(2))]
# strangers must not be compared with themselves in training
def feC(): 
    o=[]
    for i in range(2):
        G=C[i]@C[i].T; G[G>.6]=-1; o.append(np.c_[C[i]@prof[i],np.sort(G,1)[:,-8:].mean(1)])
    return np.c_[tuple(o)]
lr=LogisticRegression(class_weight='balanced',C=10).fit(np.r_[feats(E),feC()],np.r_[np.ones(len(en)),np.zeros(len(co))])
U=sum((crops(w,'mic',segs(w,'you',None,2),d,14,rng) for w in(D['d'],D['h']) for d in(1,2,3,5)),[])
O=sum((crops(w,'system',segs(w,'call',k,1.5),d,5,rng) for w in(D['b'],D['d'],D['f'],D['h']) for k in spks(w,'call') for d in(1,2,3,5)),[])
O+=sum((crops(D['c'],'mic',segs(D['c'],'you',k),d,8,rng) for k in(None,'3','4') for d in(1,2,3,5)),[])
def stream():
    a=[];y=[]
    who=rng.random()<.5
    for _ in range(14):
        L=U if who else O; x=L[rng.integers(len(L))]; x=x/np.sqrt((x*x).mean())*.03; a+=[x,np.random.randn(int(16000*rng.uniform(.1,.6)))*1e-4]; y+=[np.full(len(a[-2]),int(who)),np.full(len(a[-1]),-1)]; who=not who
    return np.concatenate(a),np.concatenate(y)
H=4000; R=[]
for _ in range(40):
    a,y=stream(); cs=np.arange(int(W*8000),len(a)-int(W*8000),H); X=emb([a[c-int(W*8000):c+int(W*8000)] for c in cs])
    R.append((y[cs],lr.decision_function(feats(X)),X[0]@old[0]))
def vit(l,pen,look): # two states, decision for t uses the future only up to `look` steps
    n=len(l); out=np.zeros(n,int)
    F=np.zeros((n,2)); p=np.zeros(2)
    for t in range(n): p=np.maximum(p,p[::-1]-pen)+np.array([-l[t]/2,l[t]/2]); F[t]=p
    for t in range(n):
        b=np.zeros(2)
        for k in range(min(n-1,t+look),t,-1): b=np.maximum(b+np.array([-l[k]/2,l[k]/2]),(b+np.array([-l[k]/2,l[k]/2]))[::-1]-pen)
        out[t]=int(np.argmax(F[t]+b))
    return out

import itertools
def runs(y): # pieces between pauses: what a voice detector or the provider's turns give
    b=[];s=None
    for t in range(len(y)+1):
        v=t<len(y) and y[t]>=0
        if v and (s is None or y[t]!=y[s]):
            if s is not None: b.append((s,t))
            s=t
        if not v and s is not None: b.append((s,t)); s=None
    return b
def pooled(y,s,bias,know):
    d=np.zeros(len(s),int)
    for a,b in runs(y):
        for t in range(a,b): d[t]=int(s[a:min(b,t+1+know)].mean()+bias>0)
    return d
def score(RS,f):
    lost=let=nu=no=0
    for y,s,o in RS:
        d=f(y,s,o); lost+=((d==0)&(y==1)).sum(); let+=((d==1)&(y==0)).sum(); nu+=(y==1).sum(); no+=(y==0).sum()
    return 100*lost/nu,100*let/no
A,B=R[:20],R[20:]
def best(name,make,grid):
    g=min(grid,key=lambda g:(lambda r:max(r)+.2*sum(r))(score(A,make(*g)))); r=score(B,make(*g)); print('%-56s lost %4.1f%%  let in %4.1f%%  %s'%(name,*r,tuple(np.round(g,2))))
bs=np.arange(-4,2.1,.5)
best("today's sample, one model, per window",lambda th:(lambda y,s,o:(o>th).astype(int)),[(t,) for t in np.arange(.1,.8,.02)])
best('new profile, per window',lambda b:(lambda y,s,o:(s+b>0).astype(int)),[(b,) for b in bs])
for lk,n in((0,'no wait'),(2,'0.5 s'),(4,'1 s'),(8,'2 s')):
    best('new profile, over time, wait '+n,lambda b,k,p:(lambda y,s,o:vit(np.clip((s+b)*k,-4,4),p,lk)),list(itertools.product(bs,(.3,.6,1),(.5,1,2,3))))
for kn,n in((0,'as it comes'),(2,'0.5 s'),(4,'1 s'),(99,'phrase ended')):
    best('new profile, per phrase, wait '+n,lambda b:(lambda y,s,o:pooled(y,s,b,kn)),[(b,) for b in bs])
np.save('R.npy',np.array(R,dtype=object),allow_pickle=True)
