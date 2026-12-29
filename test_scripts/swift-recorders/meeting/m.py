import json,struct,math,datetime
T=json.load(open("fixture.json"))["times"]
R=978307200.0
rd=lambda x: math.floor(x+.5)
def hz(x): return math.floor(abs(x)+.5)*(1 if x>=0 else -1)
models={
"ms70 floor+.5":lambda t: rd((t+R)*1000),
"ms70 half away":lambda t: hz((t+R)*1000),
"ms70 rint":lambda t: round((t+R)*1000),
"split70":lambda t: math.floor(t+R)*1000+rd(((t+R)-math.floor(t+R))*1000),
"split70 rint":lambda t: math.floor(t+R)*1000+round(((t+R)-math.floor(t+R))*1000),
"ms01":lambda t: rd(t*1000)+978307200000,
}
def want(s): 
    d=datetime.datetime.strptime(s,"%Y-%m-%dT%H:%M:%S.%fZ")-datetime.datetime(1970,1,1); return round(d/datetime.timedelta(milliseconds=1))
for k,f in models.items():
    bad=[(t[2]) for t in T if f(struct.unpack("d",struct.pack("Q",int(t[0])))[0]+t[1]/1000)!=want(t[2])]
    print(k,len(bad),bad[:4])
