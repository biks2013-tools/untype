from vcmp import *
d1=lambda n:'12-08' in n; d2=lambda n:'12-17' in n
G=[]
for C in(30,300):
    sc=model(('e',),'lin',C=C); s={d:units_s(sc([A['e'][d][0]]),*A['e'][d][1:]) for d in A['e'] if d[:3] in('col','you','nig')}
    for lab in(0,.5,1,2):
        for cap in(3,8):
            for th in np.arange(-3,1.1,.25):
                if lab==0 and cap==8: continue
                G.append((C,lab,cap,th,dia(sc,('e',),th,lab,20,cap,d1),dia(sc,('e',),th,lab,20,cap,d2)))
cost=lambda r:r[0]+r[1]
for a,b,n in((4,5,'tuned on 8/12, measured on 17/12'),(5,4,'tuned on 17/12, measured on 8/12')):
    g=min(G,key=lambda g:cost(g[a])); print(n,'C%g label %.1f cap %d limit %.2f'%g[:4],'-> lost %.1f let in %.1f'%g[b],'(tuned %.1f / %.1f)'%g[a])
print('both days, best 8:')
for g in sorted(G,key=lambda g:cost(g[4])+cost(g[5]))[:8]: print('  C%g label %.1f cap %d limit %+.2f'%g[:4],' 8/12 %.1f/%.1f'%g[4],' 17/12 %.1f/%.1f'%g[5])
sc=model(('e',),'lin',C=30)
print('per dialogue at label 1 cap 3 limit -1')
for r in A['e']['R']: print('  ',r['name'],'%.0f / %.0f'%dia(sc,('e',),-1,1,20,3,lambda n,x=r['name']:n==x))
# fewer enrolment pieces, one day only, and the night voice taught
O=A['e']; full=O['en'].copy(); X,own,n=O['night']
def tst(en,tag):
    O['en']=en; sc=model(('e',),'lin',C=30); s={d:units_s(sc([O[d][0]]),*O[d][1:]) for d in O if d[:3] in('col','you','nig')}
    print('%-34s pieces lost %4.1f let in %4.1f | hard dialogues %4.1f / %4.1f | night kept %3.0f'%(tag,np.mean([(s['you%d'%d]<=-1).mean() for d in(1,2,3)])*100,np.mean([(s['col%d'%d]>-1).mean() for d in(1,2,3)])*100,*dia(sc,('e',),-1,1),100*(s['night'][1::2]>-1).mean()))
tst(full,'all, 120 s'); tst(full[:20],'one day, 30 s'); tst(full[:40:4],'one day, 15 s'); tst(np.r_[full[:20],full[40:60]],'two days, 30 s each'); tst(np.r_[full,np.repeat(X[::2],3,0)],'all and half of the night')
