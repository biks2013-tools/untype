from vcmp import *
from lab import *
m=M('models/3dspeaker_speech_eres2net_base_200k_sv_zh-cn_16k-common.onnx'); O=A['e']; full=O['en'].copy()
def e1(xs):
    with ThreadPoolExecutor(14) as e: return np.stack(list(e.map(m,xs)))
def speech(x):
    f=x[:len(x)//320*320].reshape(-1,320); d=10*np.log10((f*f).mean(1)+1e-12); lim=max(np.percentile(d,90)-22,np.percentile(d,10)+6); k=d>lim; k=np.array([k[max(0,i-5):i+6].any() for i in range(len(k))]); return f[k].ravel()
T=[]
for w in(D['a'],D['f']):
    x=speech(sf.read(f'teach-{w}.wav',dtype='float32')[0]); T.append(e1([x[i:i+24000] for i in range(0,len(x)-24000,8000)])); print(w,len(x)/16000,'s',T[-1].shape)
    c=T[-1].mean(0); c/=np.linalg.norm(c); g=full.mean(0)/np.linalg.norm(full.mean(0)); print('  like lab profile %.2f'%(c@g),'pieces unlike the middle (<.55): %.0f%%'%(100*((T[-1]@c)<.55).mean()), 'lab en unlike: %.0f%%'%(100*((full@g)<.55).mean()))
r=np.random.default_rng(1)
def go(en,tag):
    O['en']=en; sc=model(('e',),'lin',C=30)
    print('%-38s'%tag,' | '.join('lab %.1f cap %d lim %+.2f: %4.1f/%4.1f'%(l,c,t,*dia(sc,('e',),t,l,20,c)) for l,c,t in((1,3,-1),(1,5,-.75),(.5,5,-.75),(.5,5,-.25))))
go(full,'lab, 80 random pieces of two days'); go(T[0],'taught day 1, all'); go(T[0][r.permutation(len(T[0]))[:57]],'taught day 1, 57 pieces'); go(np.r_[T[0],T[1]],'both, all'); go(np.r_[T[0][r.permutation(len(T[0]))[:57]],T[1]],'both, 57 each')
for q in(.6,.7):
    K=[]
    for t in T: c=t.mean(0); c/=np.linalg.norm(c); K.append(t[(t@c)>q])
    go(np.r_[K[0][:120],K[1]],'both, only pieces near the middle %.1f'%q)
