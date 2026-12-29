from dia import *
import asyncio,websockets,re,sys
env={}
for l in open(os.path.expanduser('~/.tool-agents/untype/.env')):
    m=re.match(r'\s*([A-Z0-9_]+)\s*=\s*(.*?)\s*$',l)
    if m: env[m[1]]=m[2].strip('"\'')
KEY=env['SONIOX_API_KEY']
def pcm(x): return (np.clip(x,-1,1)*32767).astype('<i2').tobytes()
now=pcm(rd(os.path.expanduser('~/.tool-agents/untype/voice-sample.wav')))
c=max(crops(D['a'],'mic',segs(D['a'],'you',None,4),4,12,np.random.default_rng(4)),key=lambda x:np.percentile(abs(x),40)); good=pcm(c)
async def run(name,x,tr,sample):
  if os.path.exists(S+f'dia/{name}.json'): return
  async with SEM:
      toks=[]
      async with websockets.connect('wss://stt-rt.soniox.com/transcribe-websocket',max_size=None) as ws:
          await ws.send(json.dumps({'api_key':KEY,'model':'stt-rt-v6','audio_format':'pcm_s16le','sample_rate':16000,'num_channels':1,'enable_endpoint_detection':True,'enable_speaker_diarization':True,'language_hints':['el','en']}))
          await ws.send(sample+bytes(6400)); await ws.send('{"type":"finalize"}')
          async def rx():
              async for m in ws:
                  d=json.loads(m)
                  if d.get('error_message'): print(name,d.get('error_code'),d['error_message']); return
                  toks.extend(dict(t,at=round(asyncio.get_event_loop().time()-t0,2)) for t in d.get('tokens',[]) if t.get('is_final'))
                  if d.get('finished'): return
          t0=asyncio.get_event_loop().time(); r=asyncio.create_task(rx()); b=pcm(x)
          for i in range(0,len(b),3200):
              await ws.send(b[i:i+3200]); await asyncio.sleep(max(0,t0+(i/3200+1)*.1-asyncio.get_event_loop().time()))
          await ws.send('{"type":"finalize"}'); await asyncio.sleep(.4); await ws.send(''); await asyncio.wait_for(r,20)
      json.dump({'lead':len(sample)/2/16+200,'truth':tr,'tokens':[{k:t.get(k) for k in('text','start_ms','end_ms','speaker','at')} for t in toks]},open(S+f'dia/{name}.json','w'),ensure_ascii=False)
async def main():
    global SEM; SEM=asyncio.Semaphore(4)
    os.makedirs(S+'dia',exist_ok=True); J=[]
    for w in(D['d'],D['h']):
        L=userltas(w)
        for i in range(6):
            x,tr=dialogue(w,L,55 if i<5 else 220,1+i%3,rng); sf.write(S+f'dia/{w}-{i}.wav',x,16000)
            for n,s in(('now',now),('good',good)): J.append(run(f'{w}-{i}.{n}',x,tr,s))
    J.reverse()
    for r in await asyncio.gather(*J,return_exceptions=True):
        if r: print(type(r).__name__,str(r)[:100])
asyncio.run(main()); print(len(glob.glob(S+'dia/*.json')))
