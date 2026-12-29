from lab import *
m=M('models/3dspeaker_speech_eres2net_base_200k_sv_zh-cn_16k-common.onnx')
def P(w,k,mn=3,n=400):
    a=wav(w,'mic'); sg=[s for s in segs(w,'you',k,mn)][:n]; xs=[a[int((s+e)/2*16000)-24000:int((s+e)/2*16000)+24000] for s,e in sg]; xs=[(x,s) for x,(s,e) in zip(xs,sg) if len(x)==48000]
    with ThreadPoolExecutor(14) as ex: return np.stack(list(ex.map(m,[x for x,_ in xs]))),np.array([s for _,s in xs])
R={}
for w in(D['a'],D['f'],D['h'],D['d']): R[w]=P(w,None)
u=lambda v:v/np.linalg.norm(v)
ref=u(np.concatenate([R[D['a']][0],R[D['f']][0]]).mean(0)); room={k:u(P(D['c'],k)[0].mean(0)) for k in(None,'2','3','4')}
for w,(E,t) in R.items():
    s=E@ref; print(w[5:],'3 s pieces',len(E),'| like you: <0.4 %3.0f%%  0.4-0.6 %3.0f%%  >0.6 %3.0f%%'%(100*(s<.4).mean(),100*((s>=.4)&(s<.6)).mean(),100*(s>=.6).mean()),end=' ')
    lo=E[s<.45]
    if len(lo)>3:
        c=u(lo.mean(0)); print('| the unlike ones: like each other %.2f, like you %.2f, like room 7/12 %s, first at %.0f s last %.0f s'%((lo@c).mean(),c@ref,[round(float(c@v),2) for v in room.values()],t[s<.45].min(),t[s<.45].max()))
    else: print()
