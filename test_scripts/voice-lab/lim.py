from vcmp import *
from lab import *
m=M('models/3dspeaker_speech_eres2net_base_200k_sv_zh-cn_16k-common.onnx'); O=A['e']
def e1(xs):
    with ThreadPoolExecutor(14) as e: return np.stack(list(e.map(m,xs)))
def sp(x):
    f=x[:len(x)//320*320].reshape(-1,320); d=10*np.log10((f*f).mean(1)+1e-12); lim=max(np.percentile(d,90)-22,np.percentile(d,10)+6); k=d>lim; k=np.array([k[max(0,i-5):i+6].any() for i in range(len(k))]); return f[k].ravel()
E=[]
for w in(D['a'],D['f']):
    x=sp(sf.read(f'teach-{w}.wav',dtype='float32')[0]); E.append(e1([x[i:i+24000] for i in range(0,len(x)-24000,8000)]))
Y=e1sets=None
yo=[np.stack([a]) for a in []]
r=np.random.default_rng(4); you={d:crops(D['h'],'mic',segs(D['h'],'you',None,d),d,80,r) for d in(1,2,3)}
def pr(xs):
    import ev; W_=[wins(x) for x in xs]; return e1([a for w in W_ for a in w]),np.repeat(range(len(xs)),[len(w) for w in W_]),len(xs)
def wins(x):
    n=24000
    if len(x)<n: return [np.tile(x,n//len(x)+1)[:n]]
    k=max(1,int(round((len(x)-n)/8000))+1); return [x[int(i):int(i)+n] for i in np.linspace(0,len(x)-n,k)]
you={d:pr(x) for d,x in you.items()}
for tag,en in(('taught 1 day',E[0]),('taught 2 days',np.concatenate(E))):
    O['en']=en; sc=model(('e',),'lin',C=30)
    for th in(-1.5,-.75,0,.75,1.5): print(tag,'limit %+.2f'%th,'| yours lost 1/2/3 s:',*('%4.1f'%(100*(units_s(sc([you[d][0]]),*you[d][1:])<=th).mean()) for d in(1,2,3)),'| real colleagues let in:',*('%4.1f'%(100*(units_s(sc([O['col%d'%d][0]]),*O['col%d'%d][1:])>th).mean()) for d in(1,2,3)))
