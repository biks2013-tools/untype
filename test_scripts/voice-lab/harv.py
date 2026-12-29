from vcmp import *
from lab import *
import hashlib
m=M('models/3dspeaker_speech_eres2net_base_200k_sv_zh-cn_16k-common.onnx'); O=A['e']; full=O['en'].copy(); r=np.random.default_rng(2)
def e1(xs):
    with ThreadPoolExecutor(14) as e: return np.stack(list(e.map(m,xs)))
def speech(x):
    f=x[:len(x)//320*320].reshape(-1,320); d=10*np.log10((f*f).mean(1)+1e-12); lim=max(np.percentile(d,90)-22,np.percentile(d,10)+6); k=d>lim; k=np.array([k[max(0,i-5):i+6].any() for i in range(len(k))]); return f[k].ravel()
T=[]
for w in(D['a'],D['f']):
    x=speech(sf.read(f'teach-{w}.wav',dtype='float32')[0])[:16000*34]; T.append([x[i:i+24000] for i in range(0,len(x)-24000,8000)])
E1=[e1(t) for t in T]
def aug(x):
    n=[]
    for _ in range(3):
        y=x.copy(); k=int(r.uniform(.5,1)*len(y)); s=r.integers(0,len(y)-k+1); y=np.tile(y[s:s+k],3)[:len(x)]
        b=np.fft.rfft(y); f=np.linspace(0,1,len(b)); g=np.interp(f,np.linspace(0,1,7),r.uniform(-7,7,7)); y=np.fft.irfft(b*10**(g/20),len(y)); y=y+r.normal(size=len(y))*np.sqrt((y*y).mean())*10**(-r.uniform(8,28)/20); n.append(y.astype(np.float32))
    return n
def go(en,tag):
    O['en']=en; sc=model(('e',),'lin',C=30); s={d:units_s(sc([O[d][0]]),*O[d][1:]) for d in O if d[:3] in('col','you','nig')}
    print('%-46s'%tag,' | '.join('l%.1f %+.2f: %4.1f/%4.1f'%(l,t,*dia(sc,('e',),t,l,20,5)) for l,t in((1,-.75),(.5,-.75),(.5,0))),'| pieces %4.1f/%4.1f night %3.0f'%(np.mean([(s['you%d'%d]<=0).mean() for d in(1,2,3)])*100,np.mean([(s['col%d'%d]>0).mean() for d in(1,2,3)])*100,100*(s['night']>0).mean())); return sc
# whole meetings, every speaker at the microphone; the days of the dialogues are left out
H={}
for w in(D['a'],D['f'],D['g'],D['c'],D['e'],D['i']):
    a=wav(w,'mic'); xs=[]
    for _ in range(1500):
        t=r.integers(0,len(a)-24000); x=a[t:t+24000]; f=x.reshape(-1,160); d=10*np.log10((f*f).mean(1)+1e-10)
        if d.max()>-55 and (d>d.max()-25).mean()>.6: xs.append(x)
        if len(xs)==220: break
    H[w]=e1(xs)
print({w:len(v) for w,v in H.items()})
go(full,'lab reference')
for i,n in((1,'taught 11/12'),(0,'taught 20/11')):
    go(E1[i],n+', 34 s'); go(np.r_[E1[i],e1([y for x in T[i] for y in aug(x)])],'  + made to vary')
    for t in(1,2,3):
        O['en']=E1[i]; sc=model(('e',),'lin',C=30); K=[]; cnt={}
        for w,v in H.items(): k=sc([v])>t; cnt[w[5:10]]=int(k.sum()); K.append(v[k])
        G=np.concatenate(K); G=G[r.permutation(len(G))[:240]]; sc2=go(np.r_[E1[i],G],'  + harvest over %d %s'%(t,'')); 
        if t==2: print('     taken per meeting',cnt); 
