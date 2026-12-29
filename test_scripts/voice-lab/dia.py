from lab import *
from scipy.signal import welch,fftconvolve,firwin2
idx=json.load(open(S+'idx.json')); rng=np.random.default_rng(11)
el=sorted(glob.glob(S+'fleurs/el_gr/**/*.wav',recursive=True)); en=sorted(glob.glob(S+'fleurs/en_us/**/*.wav',recursive=True)); perm=np.random.default_rng(0).permutation(len(el)); TEST=[el[i] for i in perm[:140]]; COH=[el[i] for i in perm[140:]]+en[::3]
def rd(f): return sf.read(f,dtype='float32')[0]
def ltas(x): f,p=welch(x,16000,nperseg=512); return f,p/p.sum()
def trim(x):
    f=x[:len(x)//160*160].reshape(-1,160); d=10*np.log10((f*f).mean(1)+1e-10); k=np.where(d>d.max()-32)[0]; return x[k[0]*160:(k[-1]+1)*160]
def userltas(w): return ltas(np.concatenate(crops(w,'mic',segs(w,'you',None,2),2,40,np.random.default_rng(2))))
def asmic(x,L,noise):
    f,p=ltas(x); g=np.clip(np.sqrt(L[1]/(p+1e-12)),.03,30); h=firwin2(513,f/8000,g/g.max()); y=fftconvolve(x,h,'same'); return y/np.sqrt((y*y).mean()+1e-12)
def noise(w,n):
    a=wav(w,'mic'); f=a[:len(a)//1600*1600].reshape(-1,1600); e=(f*f).mean(1); q=np.where((e>0)&(e<np.percentile(e[e>0],12)))[0]; return np.concatenate([f[i]*np.hanning(1600) for i in np.random.default_rng(1).choice(q,n//800+4)])[:n] if False else np.tile(np.concatenate([f[i] for i in q[:200]]),1+n//(1600*200))[:n]
def dialogue(w,L,secs,nother,rng):
    U=[s for s in segs(w,'you',None,1.0) if s[1]-s[0]<9]; a=wav(w,'mic'); files=rng.choice(TEST,nother,replace=False); O=[]
    for k,f in enumerate(files):
        x=asmic(trim(rd(f)),L,None); O.append([x,0])
    out=[];tr=[];t=0;who=rng.random()<.5; ul=.04
    while t<secs:
        if who:
            s,e=U[rng.integers(len(U))]; x=a[int(s*16000):int(e*16000)]; x=trim(x); x=x/np.sqrt((x*x).mean()+1e-9)*ul; o=-1
        else:
            o=int(rng.integers(nother)); X,p=O[o]; n=int(rng.uniform(.8,5)*16000)
            if p+n>len(X): p=0
            x=X[p:p+n]*ul*10**(rng.uniform(-6,0)/20); O[o][1]=p+n
        tr.append((t,t+len(x)/16000,o)); out.append(x); t+=len(x)/16000; g=int(rng.uniform(.15,.8)*16000); out.append(np.zeros(g)); t+=g/16000
        if rng.random()<.8: who=not who
    y=np.concatenate(out).astype(np.float32); return y+noise(w,len(y))*1.0,tr
