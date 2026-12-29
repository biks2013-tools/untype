"""One compact fixture: in the sequences a step holds only the state that changed since the step before."""
import json
S=json.load(open('small.json')); O=json.load(open('overlay.json')); D=json.load(open('digest.json')); T=json.load(open('talk.json'))
def diff(steps,keys):
    prev={}
    for s in steps:
        for k in keys:
            full=s[k]; old=prev.get(k,{}); s[k]={a:b for a,b in full.items() if a not in old or old[a]!=b}; prev[k]=full
for q in O['sequences']: diff(q['steps'],['state','view'])
def flat(steps,keep):
    prev={}
    for i,s in enumerate(steps):
        full=dict(s)
        for a in list(s):
            if a not in keep and a in prev and prev[a]==s[a]: del s[a]
        prev=full
for q in D['sequences']: flat(q,{'op','calls','now'})
for q in S['prompts']['sequences']: flat(q,{'op'})
home=S.pop('home'); out=json.dumps({**S,'overlay':O,'digest':D,'talk':T},ensure_ascii=False,sort_keys=True,separators=(',',':')).replace(home,'$HOME')
P='/Volumes/My Shared Files/aiwork/tools/Untype-2/crates/untype-mac/tests/fixtures/app_ui_group.json'
open(P,'w').write(out); print(len(out))
w=S['push']['whole']; F='/Volumes/My Shared Files/aiwork/tools/Untype-2/crates/untype-mac/src/push_to_act_panel.rs'; t=open(F).read()
import re
t=re.sub(r'const WHOLE_NUMBERS: \[&str; 3\] = \[.*?\];','const WHOLE_NUMBERS: [&str; 3] = [\n'+''.join('    "%s",\n'%x for x in w)+'];',t,flags=re.S); open(F,'w').write(t)
