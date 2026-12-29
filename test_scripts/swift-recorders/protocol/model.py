import unicodedata as U, subprocess
rows=[l.rstrip('\n').split('\t') for l in open('scalars.tsv')]
ext={int(r[0],16) for r in rows if r[5]=='61'}
fold={int(r[0],16):[int(x,16) for x in r[1].split()] for r in rows}
data=[tuple([int(x,16) for x in p.split()] for p in l.rstrip('\n').split('\t')) for l in open('fold/seq.tsv')]
nfd=lambda c:[ord(x) for x in U.normalize('NFD',chr(c))]
def model(s):
    out=[];i=0
    while i<len(s):
        c=s[i]; j=i+1
        while j<len(s) and s[j] in ext: j+=1
        marks=s[i+1:j]
        d=nfd(c); f=fold.get(c,[c])
        if d[0]<0x510: out+=f
        else:
            if f==[c] and marks and marks[0]<0x510: marks=marks[1:]
            marks=[m for x in marks for m in nfd(x)]
            run=(f if c in ext else [])+marks
            if len(marks): run.sort(key=lambda m:U.combining(chr(m)))
            out+=run if c in ext else f+run
        i=j
    return out
bad=[(a,b,model(a)) for a,b in data if model(a)!=b]
print(len(bad))
for a,b,m in bad[:40]: print('  ',*[' '.join(f'{x:x}' for x in y)+' |' for y in(a,b,m)])
