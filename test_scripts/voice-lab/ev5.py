import sys,ev2,ev
from ev import *
from ev2 import rate,today,new,units
NAMES={'e':'3dspeaker_speech_eres2net_base_200k_sv_zh-cn_16k-common','r':'wespeaker_en_voxceleb_resnet34_LM','R':'wespeaker_en_voxceleb_resnet293_LM','v':'3dspeaker_speech_eres2netv2_sv_zh-cn_16k-common'}
which=sys.argv[1]; m=M(S+'models/'+NAMES[which]+'.onnx',1); r=np.random.default_rng(9)
def e1(xs):
    with ThreadPoolExecutor(12) as e: return np.stack(list(e.map(m,xs)))
def sets(xs):
    W_=[wins(x) for x in xs]; return e1([a for w in W_ for a in w]),np.repeat(range(len(xs)),[len(w) for w in W_]),len(xs)
LL=[userltas(w) for w in(D['a'],D['f'])]; co=[]
for l in('en_us','it_it','es_419','de_de','tr_tr','bg_bg','ro_ro'):
    fs=sorted(glob.glob(f'fleurs/{l}/**/*.wav',recursive=True))
    for i,f in enumerate(fs[::max(1,len(fs)//60)]):
        x=trim(rd(f)); x=asmic(x,LL[i%2],None) if i%3 else x
        if len(x)>30000: co.append(x[4000:28000])
rr=np.random.default_rng(5); en=sum((crops(w,'mic',segs(w,'you'),1.5,40,rr) for w in(D['a'],D['f'])),[])
O=dict(en=e1(en),co=e1(co)); L=userltas(D['h'])
def sp(w): return sorted({q.get('speaker') for q in (json.loads(l) for l in open(idx[w]) if l.strip().endswith('}')) if q['side']=='call' and q.get('speaker')},key=str)
for d in(1,2,3):
    O['col%d'%d]=sets([asmic(x,L,None) for w in(D['d'],D['f'],D['g']) for k in sp(w) for x in crops(w,'system',segs(w,'call',k,max(1.5,d)),d,10,r)]); O['you%d'%d]=sets(sum((crops(w,'mic',segs(w,'you',None,d),d,50,r) for w in(D['d'],D['h'])),[]))
O['night']=sets(crops(D['i'],'mic',segs(D['i'],'you',None,1.5),1.5,30,r))
R=[]
for f in sorted(glob.glob('dia/*.json')):
    d=json.load(open(f)); x=rd(f.rsplit('.',2)[0]+'.wav'); ld=d['lead']; tk=[t for t in d['tokens'] if t['start_ms'] is not None and any(c.isalnum() for c in t['text'])]
    lab=[t['speaker'] for t in tk if t['start_ms']<ld and t['speaker']]; tk=[dict(t,start_ms=t['start_ms']-ld,end_ms=t['end_ms']-ld) for t in tk if t['start_ms']>=ld]
    y=[int(min(d['truth'],key=lambda q:max(q[0]-(t['start_ms']+t['end_ms'])/2000,(t['start_ms']+t['end_ms'])/2000-q[1],0))[2]<0) for t in tk]; U=units(tk)
    W_=[wins(x[max(0,int(tk[q[0]]['start_ms']*16)-800):int(tk[q[-1]]['end_ms']*16)+1600]) for q in U]
    if f.endswith('.now.json'): e=e1([a for w in W_ for a in w])
    else: e=e1([a for w in W_ for a in w])
    R.append(dict(name=os.path.basename(f)[:-5],tk=tk,y=np.array(y),U=U,e=e,own=np.repeat(range(len(U)),[len(w) for w in W_]),user=max(sorted(set(lab)),key=lab.count) if lab else None))
O['R']=R; pickle.dump(O,open(f'O_{which}.pkl','wb')); print(which,'done',len(R))
