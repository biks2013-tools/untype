import json
d=json.load(open('out1.json'))
print(d['system']); print(json.dumps(d['scripts'],ensure_ascii=False,indent=0)); print(d['files']); 
t=[0]*5
for c in d['echo']:
  t=[a+b for a,b in zip(t,c['ints'])]
print(t,len(d['echo']),sum(len(c['chunks']) for c in d['echo'])); print([len(c['chunks']) for c in d['echo']])
print(d['duck'][0][:8], d['convert'][1]['out'][:4])
