import numpy as np,soundfile as sf,json,onnxruntime as ort,kaldi_native_fbank as knf,glob,os,sys,time
from concurrent.futures import ThreadPoolExecutor
S=os.environ['VOICE_LAB'].rstrip('/')+'/'  # the folder of the recordings and models, never in the repository
D=json.load(open(S+'days.json'))  # letter -> name of a recording
def fb(x,scale):
    o=knf.FbankOptions(); o.frame_opts.dither=0; o.frame_opts.samp_freq=16000; o.frame_opts.snip_edges=True; o.frame_opts.window_type='hamming' if scale>1 else 'povey'; o.mel_opts.num_bins=80
    f=knf.OnlineFbank(o); f.accept_waveform(16000,(x*scale).astype(np.float32)); f.input_finished()
    m=np.stack([f.get_frame(i) for i in range(f.num_frames_ready)]); return (m-m.mean(0)).astype(np.float32)
class M:
    def __init__(s,path,th=1):
        so=ort.SessionOptions(); so.intra_op_num_threads=th; s.s=ort.InferenceSession(path,so,providers=['CPUExecutionProvider']); m=s.s.get_modelmeta().custom_metadata_map
        s.scale=1.0 if m.get('normalize_samples','1')=='1' else 32768.0; s.i=s.s.get_inputs()[0].name; s.name=os.path.basename(path)[:-5]
    def __call__(s,x):
        # level normalised: the user's microphone changes by 20 dB between days
        x=x/(np.sqrt((x*x).mean())+1e-9)*0.05; e=s.s.run(None,{s.i:fb(np.clip(x,-1,1),s.scale)[None]})[0][0]; return e/np.linalg.norm(e)
def segs(w,side,spk=None,mind=1.5):
    out=[]
    for l in open(json.load(open(S+'idx.json'))[w]):
        try:q=json.loads(l)
        except:continue
        if q['side']==side and q.get('speaker')==spk and (q['endMs']-q['startMs'])/1000>=mind: out.append((q['startMs']/1000,q['endMs']/1000))
    return out
_w={}
def wav(w,ch):
    if (w,ch) not in _w: _w[(w,ch)]=sf.read(S+f'wav/{w}.{ch}.wav',dtype='float32')[0]
    return _w[(w,ch)]
def crops(w,ch,sg,dur,n,rng):
    a=wav(w,ch); r=[]; idx=rng.permutation(len(sg))
    for k in list(idx)*3:
        s,e=sg[k]
        if e-s<dur: continue
        t=s+rng.random()*(e-s-dur); x=a[int(t*16000):int((t+dur)*16000)]
        if len(x)<dur*16000*.98: continue
        f=x[:len(x)//160*160].reshape(-1,160); d=10*np.log10((f*f).mean(1)+1e-10)
        if (d>d.max()-25).mean()<.45: continue
        r.append(x)
        if len(r)==n: break
    return r
def eer(p,n):
    t=np.sort(np.r_[p,n]); fr=np.searchsorted(np.sort(p),t)/len(p); fa=1-np.searchsorted(np.sort(n),t)/len(n); i=np.argmin(abs(fr-fa)); return (fr[i]+fa[i])/2,t[i]
