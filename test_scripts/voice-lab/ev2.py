from ev import *
import sys
R=pickle.load(open('R.pkl','rb')) if len(sys.argv)<2 else load(); pickle.dump(R,open('R.pkl','wb'))
def rate(R,dec):
    a=b=n=m=0
    for r in R:
        k=dec(r); a+=((k==0)&(r['y']==1)).sum(); b+=((k==1)&(r['y']==0)).sum(); n+=(r['y']==1).sum(); m+=(r['y']==0).sum()
    return 100*a/n,100*b/m
def today(r): return np.array([1 if r['user'] is None or t['speaker']==r['user'] or t['speaker'] is None else 0 for t in r['tk']])
LR={k:fit(k) for k in('100','010','110','101','011','111')}
def score(r,kind,P): s=LR[kind].decision_function(F(r['e'],P,kind)); return np.array([s[r['own']==i].mean() for i in range(len(r['U']))]),np.array([(r['tk'][q[-1]]['end_ms']-r['tk'][q[0]]['start_ms'])/1000 for q in r['U']])
def new(kind,bias=0,lab=0,P=P,cap=3,win=20):
    def f(r):
        s,d=score(r,kind,P); s=np.clip(s,-6,6); w=np.clip(d,.3,3); k=np.zeros(len(r['tk']),int); L=[r['tk'][q[0]]['speaker'] for q in r['U']]
        for i,q in enumerate(r['U']):
            # what was heard before under the same label, the last `win` seconds of it; its weight never exceeds `cap` seconds
            num=den=0
            for j in range(i-1,-1,-1):
                if L[j]==L[i] and L[i] is not None and den<win: num+=s[j]*w[j]; den+=w[j]
            p=(num/den)*min(den,cap)*lab if den else 0; ww=min(den,cap)*lab if den else 0
            k[q]=int((s[i]*w[i]+p)/(w[i]+ww)+bias>0)
        return k
    return f
if __name__=='__main__':
    for v in('now','good'): print("today's filter, %s sample: lost %5.1f%%  let in %5.1f%%"%(v,*rate([r for r in R if r['name'].endswith(v)],today)))
    print('dialogues',len(R),'words',sum(len(r['y']) for r in R),'units',sum(len(r['U']) for r in R))
    N={'100':'ResNet34 alone','010':'ERes2Net alone','110':'both, no strangers','101':'ResNet34 + strangers','011':'ERes2Net + strangers','111':'both + strangers'}
    for k in N:
        print('%-24s'%N[k],*['| lab %.1f bias %+.1f: %4.1f / %4.1f'%(l,b,*rate(R,new(k,b,l))) for l,b in((0,0),(.5,0),(1,0),(1,1))])
    Q=[OLD[0],OLD[1]]
    print("both + strangers, only today's 4 s sample  | %4.1f / %4.1f"%rate(R,new('111',0,1,Q)))
