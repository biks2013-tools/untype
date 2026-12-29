import json
d=json.load(open('../urls.json'))
m=dict((a,b) for a,b in d['urls'])
print(len(m))
def show(pre,suf):
    ok='';nil='';oth=[]
    for i in range(128):
        s=pre+chr(i)+suf
        r=m.get(s,'?')
        if r is None: nil+=chr(i)
        elif r==s: ok+=chr(i)
        else: oth.append((chr(i),r))
    print(repr((pre,suf)),'\n  OK',repr(ok),'\n  NIL',repr(nil),'\n  OTHER',len(oth),''.join(a for a,b in oth if a>' ').__repr__(),oth[-3:]+oth[33:36])
for a,b in [("https://e.com/p", "q/chat"), ("https://e.com/a b%20%zz", "q/chat"), ("https://e.com/p?x=", "&y"), ("https://e.com/p?x= %20", "&y"), ("https://e.com/p#f", "g"), ("https://us", "er:pw@e.com/p"), ("https://user:p", "w@e.com/p"), ("https://e", "x.com/p"), ("https://", "/p"), ("ht", "tp://e.com/p"), ("p", "q/chat"), ("https://e.com:8", "0/p"), ("", "https://e.com/p"),("https:", "x")]: show(a,b)
u=[a for a,b in d['urls']]
i=u.index("https://EXAMPLÉ.com/p")
for a,b in d['urls'][i:]: print(repr(a),'->',b)
for a,b in d['urls'][:i]:
    if any(x in a for x in ('é','%zz','%4','%C3','\u0301')) and not a.startswith('https://e.com/a b'): print(repr(a),'->',b)
print([ (a,b) for a,b in d['headers'] if a!=b])
