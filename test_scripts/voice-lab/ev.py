from dia import *
from sklearn.linear_model import LogisticRegression
import warnings,pickle; warnings.filterwarnings('ignore')
NM=['wespeaker_en_voxceleb_resnet34_LM','3dspeaker_speech_eres2net_base_200k_sv_zh-cn_16k-common']; ms=[M(S+'models/'+n+'.onnx') for n in NM]; W=1.5
u=lambda v:v/np.linalg.norm(v)
def emb(xs):
    with ThreadPoolExecutor(14) as e: return [np.stack(list(e.map(m,xs))) for m in ms]
def wins(x): # 1.5 s windows, every 0.5 s; shorter speech is repeated
    n=int(W*16000)
    if len(x)<n: return [np.tile(x,n//len(x)+1)[:n]]
    k=max(1,int(round((len(x)-n)/8000))+1); return [x[int(i):int(i)+n] for i in np.linspace(0,len(x)-n,k)]
if not os.path.exists('prof.pkl'):
    r=np.random.default_rng(5); en=sum((crops(w,'mic',segs(w,'you'),W,60,r) for w in(D['a'],D['f'])),[])
    L=[userltas(w) for w in(D['a'],D['f'])]; co=[]
    for i,f in enumerate(COH):
        x=asmic(trim(rd(f)),L[i%2],None)
        if len(x)>30000: co.append(x[4000:28000])
    pickle.dump((emb(en),emb(co)),open('prof.pkl','wb'))
E,C=pickle.load(open('prof.pkl','rb')); P=[u(e.mean(0)) for e in E]
sample=rd(os.path.expanduser('~/.tool-agents/untype/voice-sample.wav')); OLD=[u(m(sample)) for m in ms]
def top(X,G,k=20): return np.sort(X@G.T,1)[:,-k:].mean(1)
def F(X,P,kind):
    c=[]
    for i in range(2):
        if kind[i]=='1': c.append(X[i]@P[i])
        if kind[2]=='1' and kind[i]=='1': c.append(top(X[i],C[i]))
    return np.stack(c,1)
def fit(kind):
    a=F(E,P,kind); h=[]
    for i in range(2):
        G=C[i]@C[i].T; np.fill_diagonal(G,-1)
        if kind[i]=='1': h.append(C[i]@P[i])
        if kind[2]=='1' and kind[i]=='1': h.append(np.sort(G,1)[:,-20:].mean(1))
    b=np.stack(h,1); return LogisticRegression(class_weight='balanced',C=10).fit(np.r_[a,b],np.r_[np.ones(len(a)),np.zeros(len(b))])
def units(tk,gap=300,mx=4000): # by label and pause only
    out=[]
    for i,t in enumerate(tk):
        if out and t['speaker']==tk[out[-1][-1]]['speaker'] and t['start_ms']-tk[out[-1][-1]]['end_ms']<gap and t['end_ms']-tk[out[-1][0]]['start_ms']<mx: out[-1].append(i)
        else: out.append([i])
    return out
def load():
    R=[]
    for f in sorted(glob.glob('dia/*.json')):
        d=json.load(open(f)); x=rd(f.rsplit('.',2)[0]+'.wav'); ld=d['lead']; tk=[t for t in d['tokens'] if t['start_ms'] is not None and any(c.isalnum() for c in t['text'])]
        lead=[t for t in tk if t['start_ms']<ld]; tk=[dict(t,start_ms=t['start_ms']-ld,end_ms=t['end_ms']-ld) for t in tk if t['start_ms']>=ld]
        y=[]
        for t in tk:
            c=(t['start_ms']+t['end_ms'])/2000; b=min(d['truth'],key=lambda r:max(r[0]-c,c-r[1],0)); y.append(int(b[2]<0))
        U=units(tk); W_=[wins(x[max(0,int(tk[q[0]]['start_ms']*16)-800):int(tk[q[-1]]['end_ms']*16)+1600]) for q in U]; fl=[a for w in W_ for a in w]; e=emb(fl); own=np.repeat(range(len(U)),[len(w) for w in W_])
        lab=[t['speaker'] for t in lead if t['speaker']]; user=max(sorted(set(lab)),key=lab.count) if lab else None
        R.append(dict(name=os.path.basename(f)[:-5],tk=tk,y=np.array(y),U=U,e=e,own=own,user=user))
    return R
