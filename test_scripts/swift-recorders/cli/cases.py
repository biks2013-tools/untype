import json, random
random.seed(7)
cases=[]
ENV='home/.tool-agents/untype/.env'
STATE='home/.tool-agents/untype/state.json'
LAT='home/.tool-agents/untype/release-latency.jsonl'
names=set()
def add(name,kind,argv=(),**more):
    assert name not in names,name
    names.add(name)
    cases.append({'name':name,'kind':kind,'argv':list(argv),**more})
def dot(d): return ''.join(f'{k}={v}\n' for k,v in d.items())

# --- the command -----------------------------------------------------------
K=['--api-key','k','--no-refine']
def cmd(name,argv,**more): add('command '+name,'command',argv,**more)
for i,a in enumerate([['--help'],['-h'],['ui','--help'],['video-digest','-h'],['--version'],['-V'],['--version','--help'],['--api-key','--help'],['x','-V']]): cmd(f'help {i}',a)
cmd('ui 0',['ui']); cmd('ui 7',['ui','more'],ui={'code':7}); cmd('ui untype error',['ui'],ui={'error':'untype:bad ui config'}); cmd('ui other error',['ui'],ui={'error':'no window'})
bad=[[],['--does-not-exist'],['positional'],['--api-key'],['--stt-provider','zz'],['--stt-provider','google'],['--stt-provider','elevenlabs'],['--api-key','k','--refine'],['--api-key','k','--no-refine','--sample-rate','x'],
 ['--api-key','k','--no-refine','--interaction-mode','hybrid'],['--api-key','k','--no-refine','--endpoint','http://x'],['--api-key','k','--no-refine','--output-mode','zz'],['--api-key','k','--refine','--llm-provider','openai'],['--api-key','k','--no-refine','--language','auto','--language','el'],['ui2'],['--api-key','k','--alt-llm-provider','deepseek'],['--api-key','k','--no-refine','--translation-policy','zz'],['--verbose','ui']]
for i,a in enumerate(bad): cmd(f'configuration {i}',a)
cmd('session',K); cmd('session tty',K+['--verbose'],tty=True)
cmd('session start untype error',K,session={'start':'untype:no microphone'}); cmd('session start error',K,session={'start':'broken'})
cmd('session failure untype',K,session={'failure':'untype:lost'}); cmd('session failure',K,session={'failure':'lost'})
cmd('session make untype error',K,session={'make':'untype:bad'}); cmd('session make error',K,session={'make':'bad'})
cmd('session google from env',['--no-refine'],env={'UNTYPE_STT_PROVIDER':'google','GOOGLE_API_KEY':'g'})
cmd('session expired key',K+['--api-key-expires-at','2020-01-01'])
cmd('session bad expiry',K+['--api-key-expires-at','tomorrow'])
cmd('session cwd env',['--no-refine'],files={'cwd/.env':'SONIOX_API_KEY=x\nUNTYPE_MODEL=mine\n'})

L=['--llm-provider','deepseek','--llm-model','m']
VID={'UNTYPE_VIDEO_LIBRARY':'<T>/library','UNTYPE_YTDLP_PATH':'/bin/ls','UNTYPE_FFMPEG_PATH':'/bin/ls','UNTYPE_DENO_PATH':'/bin/ls'}
TALK={'UNTYPE_VIDEO_TALK_AZURE_ENDPOINT':'https://127.0.0.1:1','UNTYPE_VIDEO_TALK_AZURE_DEPLOYMENT':'d','UNTYPE_VIDEO_TALK_AZURE_TRANSCRIPTION_DEPLOYMENT':'t','UNTYPE_VIDEO_TALK_AZURE_API_KEY':'k','TAVILY_API_KEY':'t','UNTYPE_WEB_SEARCH_RESULTS':'5','UNTYPE_WEB_SEARCH_CONTENTS':'2','UNTYPE_WEB_SEARCH_CONTENT_CHARACTERS':'1000'}
SPEECH={'SONIOX_API_KEY':'k','DEEPSEEK_API_KEY':'dk','DEEPSEEK_API_BASE':'http://127.0.0.1:<PORT>'}
FULL={ENV:dot({**VID,**TALK,**SPEECH})}
def vid(sub,name,argv,files=FULL,**more): cmd(f'{sub} {name}',[sub]+argv,files=files,**more)

d='video-digest'
for i,a in enumerate([[],['url'],['url']+L[:2],L,['url','two']+L,['url','--zz']+L,['url','--output','zz']+L,['url','--output'],['url','--add','x']+L,['--resume']+L[:2],['url','--llm-provider','--llm-model'],['url','--llm-provider'],['--resume'],['url','--docx','--captions-only']]): vid(d,f'usage {i}',a)
vid(d,'no settings',['url']+L,files={})
vid(d,'some settings',['url']+L,files={ENV:dot({k:v for k,v in VID.items() if 'FFMPEG' not in k})})
vid(d,'not a program',['url']+L,files={ENV:dot({**VID,**SPEECH,'UNTYPE_DENO_PATH':'/nonexistent/deno'})})
vid(d,'no key for the model',['https://youtu.be/x']+L,files={ENV:dot({**VID,'SONIOX_API_KEY':'k'})})
vid(d,'no speech key',['https://youtu.be/x']+L,files={ENV:dot({**VID,'DEEPSEEK_API_KEY':'k'})})
vid(d,'unknown provider',['url','--llm-provider','zz','--llm-model','m'])
vid(d,'unsupported provider',['url','--llm-provider','ollama','--llm-model','m'])
vid(d,'not a video',['https://example.com/a']+L)
vid(d,'not a video, every flag',['a','--language','Greek','--docx','--captions-only','--output','both','--add','digest']+L)
vid(d,'language without a value',['a']+L+['--language'])
vid(d,'library is a file',['a']+L,files={**FULL,'library':'x'})
vid(d,'resume a missing folder',['--resume','<T>/nowhere']+L)
vid(d,'resume a home folder',['--resume','~/none/']+L)
vid(d,'resume an empty folder',['--resume','<T>/library/v']+L,files={**FULL,'library/v/note.txt':'x'})
vid(d,'add to a missing folder',['--resume','<T>/nowhere','--add','transcript','--docx']+L)
STEM='recording-2026-11-20-10-10'
info={"id":"dQw4w9WgXcQ","url":"https://www.youtube.com/watch?v=dQw4w9WgXcQ","thumbnailURL":"http://127.0.0.1:<PORT>/thumb.jpg","title":"A talk","channel":"C","durationSeconds":60,"description":"","chapters":[]}
def job(stage,**more):
    return json.dumps({"request":{"url":"https://youtu.be/dQw4w9WgXcQ","docx":False,"output":"digest"},"video":info,"stage":stage,"device":"mac","started":"2026-11-20T10:10:00Z","updated":"2026-11-20T10:20:00Z",**more})
F=f'library/A talk-{STEM}'
for stage in ['started','transcribed','done','zz']:
    if stage=='started': continue
    if stage!='zz': vid(d,f'resume at {stage} with a transcript and pages',['--resume',f'<T>/{F}']+L,files={**FULL,f'{F}/{STEM}.video.json':job(stage,source='captions'),f'{F}/{STEM}.segments.jsonl':'@SEG@',f'{F}/{STEM}.digest.html':'<p>',f'{F}/{STEM}.transcript.html':'<p>'},server={'replies':['not json']})
    vid(d,f'add at {stage} with a transcript',['--resume',f'<T>/{F}','--add','transcript','--docx']+L,files={**FULL,f'{F}/{STEM}.video.json':job(stage,source='captions'),f'{F}/{STEM}.segments.jsonl':'@SEG@'},server={'replies':['not json']})
    for add_ in ([],['--add','transcript']):
        vid(d,f'resume at {stage} {add_}',['--resume',f'<T>/{F}']+add_+L,files={**FULL,f'{F}/{STEM}.video.json':job(stage)})
vid(d,'resume a broken job',['--resume',f'<T>/{F}']+L,files={**FULL,f'{F}/{STEM}.video.json':'{'})

seg=[{"start":0.0,"end":2.0,"speaker":"1","language":"en","text":"Hello there."}]
seg2={"startMs":0,"endMs":2000,"speaker":"1","language":"en","text":"Hello there.","side":"call"}
t='video-talk'
for i,a in enumerate([[],['--zz'],['a','b'],['a','--provider','zz'],['a','--provider'],['a','--audio-file','x'],['a','--seconds','1'],['a','--audio-file','x','--seconds','abc'],['a','--audio-file','x','--seconds',' 1'],['a','--audio-file','x','--seconds','1 '],['a','--audio-file','x','--seconds','1s'],['a','--audio-file','x','--seconds',''],['a','--audio-file','x','--seconds'],['a','--audio-file']]):
    if a==['a','--audio-file']: continue
    vid(t,f'usage {i}',a)
A=['--provider','azure','--audio-file','<T>/q.pcm','--seconds']
Q={**FULL,'q.pcm':9600}
vid(t,'no settings',['a','--audio-file','x','--seconds','1'],files={})
for p in ['gemini','openai','azure','openai-live']: vid(t,f'no settings for {p}',['a','--provider',p,'--audio-file','x','--seconds','1'],files={})
vid(t,'bad provider in the settings',['a','--audio-file','x','--seconds','1'],files={ENV:'UNTYPE_VIDEO_TALK_PROVIDER=zz\n'})
vid(t,'no recording',['<T>/library/v']+A+['1'])
for s in ['1','0x1p-1','.5','1e0','+1','1.']: vid(t,f'no folder, {s} s',['<T>/library/v']+A+[s],files=Q)
vid(t,'no transcript',[f'<T>/{F}']+A+['0.2'],files={**Q,f'{F}/{STEM}.video.json':job('started')})
vid(t,'bad text model',[f'<T>/{F}']+A+['0.2','--llm-provider','zz'],files=Q)
vid(t,'no earlier conversation',[f'<T>/{F}']+A+['0.2','--continue','<T>/none.json'],files=Q)
vid(t,'a broken earlier conversation',[f'<T>/{F}']+A+['0.2','--continue','<T>/c.json'],files={**Q,'c.json':'{}'})
vid(t,'an unreadable earlier conversation',[f'<T>/{F}']+A+['0.2','--continue','<T>/c.json'],files={**Q,'c.json':'{'})
SEGFILES={f'{F}/{STEM}.video.json':job('done'),f'{F}/{STEM}.segments.jsonl':'@SEG@'}
conv=json.dumps({"provider":"azure","model":"d","started":"2026-11-20T10:30:00Z","turns":[{"id":0,"role":"user","text":"What is it about?","at":"2026-11-20T10:30:05Z"},{"id":1,"role":"model","text":"A greeting.","at":"2026-11-20T10:30:09Z"}]})
vid(t,'refused connection',[f'<T>/{F}']+A+['1.5'],files={**Q,**SEGFILES})
vid(t,'refused connection with a text model',[f'<T>/{F}']+A+['1.5']+L,files={**Q,**SEGFILES})
vid(t,'refused connection, continued',[f'<T>/{F}']+A+['1.5','--continue',f'<T>/{F}/{STEM}.conversations/c.json'],files={**Q,**SEGFILES,f'{F}/{STEM}.conversations/c.json':conv})

a_='video-agent'
for i,a in enumerate([[],['x']+L,L[:2],L+['--provider','zz'],L+['--text','a','--audio-file','b'],L+['--zz'],['--text','a']]): vid(a_,f'usage {i}',a)
vid(a_,'no settings',L+['--text','hello'],files={})
vid(a_,'no video settings',L+['--text','hello','--provider','azure'],files={ENV:dot({**TALK,**SPEECH})})
vid(a_,'no model key',L+['--text','hello','--provider','azure'],files={ENV:dot({**TALK,**VID})})
vid(a_,'no recording',L+['--audio-file','<T>/none.pcm','--provider','azure'])
vid(a_,'library is a file',L+['--text','hello','--provider','azure','--library','<T>/file'],files={**FULL,'file':'x'})
for name,more in [('text',['--text','hello']),('two texts',['--text','hello','--text','again','--library','~/videos']),('aloud',['--text','hello','--aloud']),('lose',['--text','hello','--lose-connection']),('recording',['--audio-file','<T>/q.pcm'])]:
    vid(a_,f'refused connection, {name}',L+['--provider','azure']+more,files=Q)

c='video-channels'
for i,a in enumerate([[],['--follow'],['a','b'],['--zz'],['--library'],['--library','x'],['-','-']]): vid(c,f'usage {i}',a)
vid(c,'no settings',['-'],files={},stdin='x')
vid(c,'nothing in the input',['-'],stdin='no address here')
vid(c,'empty input',['--follow','-'])
vid(c,'missing file',['<T>/none.txt']); vid(c,'missing file, library',['--library','<T>/l','~/none.txt'],files={})
vid(c,'nothing in the file',['<T>/t.txt','--follow'],files={**FULL,'t.txt':'nothing'})
vid(c,'not a text',['<T>/bin','--library','<T>/l'],files={'bin':50}); vid(c,'a folder',['<T>/home','--library','<T>/l'])

# --- the factory for the command line --------------------------------------
STT={'soniox':['--api-key','k'],'elevenlabs':['--stt-provider','elevenlabs','--elevenlabs-api-key','k'],'google':['--stt-provider','google','--google-api-key','k']}
LLMENV={'AZURE_OPENAI_API_KEY':'ak','AZURE_OPENAI_ENDPOINT':'http://127.0.0.1:<PORT>','DEEPSEEK_API_KEY':'dk','DEEPSEEK_API_BASE':'http://127.0.0.1:<PORT>','ANTHROPIC_API_KEY':'an','GOOGLE_API_KEY':'gk','ANTHROPIC_FOUNDRY_API_KEY':'fk','ANTHROPIC_FOUNDRY_BASE_URL':'http://127.0.0.1:<PORT>/anthropic'}
ALL=['refine','translate','clipboard','input','ask','followup','selection','alternative','screenshot','windowtext']
def make(name,argv,**more): add('make '+name,'make',argv,**{'env':LLMENV,**more})
for p,a in STT.items():
    for mode in ['dictation','agent-protocol','hybrid']:
        extra=['--protocol-output','<T>/out/protocol.jsonl'] if mode=='hybrid' else []
        make(f'{p} {mode}',a+['--no-refine','--interaction-mode',mode,'-v']+extra,toggles=['refine','translate','ask'])
for o in ['overwrite','append','final-only']:
    for tty in [False,True]: make(f'output {o} {tty}',STT['soniox']+['--no-refine','--output-mode',o],tty=tty)
for llm,m in [('azure-openai','gpt'),('openai','x'),('anthropic','claude'),('azure-anthropic','claude'),('google','gemini'),('deepseek','deepseek-chat'),('azure-ai-inference','x'),('ollama','x'),('litellm','x'),('openai-compat','x')]:
    make(f'llm {llm}',STT['soniox']+['--refine','--llm-provider',llm,'--llm-model',m,'--interaction-mode','agent-protocol'],toggles=['refine'])
    make(f'alternative {llm}',STT['soniox']+['--no-refine','--alt-llm-provider',llm,'--alt-llm-model',m])
    make(f'alternative2 {llm}',STT['soniox']+['--no-refine','--alt2-llm-provider',llm,'--alt2-llm-model',m])
for p,a in STT.items():
    for e in ['ws://a b','wss://','ws://127.0.0.1:1/x?y=1','WSS://host','ws://[']: make(f'endpoint {p} {e}',a+['--no-refine','--endpoint',e])
    make(f'sample rate {p}',a+['--no-refine','--sample-rate','44100']); make(f'rate zero {p}',a+['--no-refine','--sample-rate','0'])
state=lambda ops,policy='to-el',v=1: json.dumps({'version':v,'saved_at':'2026-01-01T00:00:00.000Z','protocol':{'operators':{**{k:False for k in ALL},**ops},'translation_policy':policy}})
AP=['--no-refine','--interaction-mode','agent-protocol','-v']
make('saved operators',STT['soniox']+AP,files={STATE:state({'refine':True,'ask':True})},toggles=ALL)
make('saved operators and flags',STT['soniox']+AP+['--refine-default','off','--translation-policy','to-en'],files={STATE:state({'refine':True,'ask':True})},toggles=['translate','refine'])
for i,s in enumerate(['{',state({},v=2),state({},policy='zz'),'[]','']): make(f'broken state {i}',STT['soniox']+AP,files={STATE:s})
make('protocol output cannot be opened',STT['soniox']+['--no-refine','--protocol-output','<T>/file/x'],files={'file':'x'})
make('protocol output in dictation',STT['soniox']+['--no-refine','--protocol-output','<T>/p.jsonl'],toggles=['ask'],files={})
make('protocol output before the llm',STT['soniox']+['--refine','--llm-provider','deepseek','--llm-model','m','--protocol-output','<T>/p.jsonl','--endpoint','wss://'])
make('latency log',STT['soniox']+['--no-refine','--release-latency-log'],submitPending=True)
make('latency log reset',STT['soniox']+['--no-refine','--release-latency-log'],files={LAT:'old\n'},env={**LLMENV,'UNTYPE_RELEASE_LATENCY_LOG_RESET_ON_START':'on'})
make('latency log cannot be reset',STT['soniox']+['--no-refine','--release-latency-log','--release-latency-log-path','<T>/file/log'],files={'file':'x'},env={**LLMENV,'UNTYPE_RELEASE_LATENCY_LOG_RESET_ON_START':'on'})
make('latency log elsewhere',STT['soniox']+['--no-refine','--release-latency-log-path','<T>/lat/x.jsonl','--release-latency-log'])

# --- the factory for the UI ------------------------------------------------
def tok(text,final=True,speaker=None,s=0,e=200):
    x={'text':text,'is_final':final,'start_ms':s,'end_ms':e}
    if speaker: x['speaker']=speaker
    return x
sf=lambda *t: json.dumps({'tokens':list(t)},ensure_ascii=False)
SCRIPT={
 'soniox':{'onAudio':[sf(tok('hello ',False)),sf(tok('hello kosmos'),tok(' now',False)),sf(tok('hello kosmos'),tok('<end>'))],'onCommit':[sf(tok('<fin>'))]},
 'elevenlabs':{'onOpen':['{"message_type":"session_started"}'],'onAudio':['{"message_type":"partial_transcript","text":"hello"}','{"message_type":"committed_transcript","text":"hello kosmos"}'],'onCommit':[]},
 'google':{'onOpen':['{"setupComplete":{}}'],'onAudio':['{"serverContent":{"interimInputTranscription":{"text":"hello"}}}','{"serverContent":{"inputTranscription":{"text":"hello kosmos"}}}'],'onCommit':[]}}
LATE={'soniox':{'onAudio':[sf(tok('hello ',False))],'onCommit':[sf(tok('hello kosmos'),tok('<fin>'))]}}
URL={'soniox':'ws://127.0.0.1:<PORT>/listen','elevenlabs':'ws://127.0.0.1:<PORT>/v1/stt?extra=1','google':'ws://127.0.0.1:<PORT>/live'}
OFF=['--clipboard-default','off']
DS=['--refine','--llm-provider','deepseek','--llm-model','deepseek-chat']
AZ=['--refine','--llm-provider','azure-openai','--llm-model','gpt']
FO=['--refine','--llm-provider','azure-anthropic','--llm-model','claude-x']
STEPS=[{'start':1},{'audio':100},{'wait':'transcript','contains':'final:'},{'submit':1},{'stop':'ui-stop'}]
RELEASE=[{'start':1},{'audio':100},{'wait':'transcript','contains':'final:'},{'stop':'ui-hotkey-release','submitPending':True}]
def ui(name,p='soniox',extra=(),steps=STEPS,server=None,ops=(),**more):
    argv=STT[p]+['--endpoint',URL[p]]+OFF
    for o in ['refine','translate','input','ask','followup','selection','alternative','screenshot','windowtext']: argv+=[f'--{o}-default','on' if o in ops else 'off']
    extra=list(extra)
    if '--refine' not in extra: extra.append('--no-refine')
    if '--interaction-mode' not in extra: extra+=['--interaction-mode','hybrid']
    add('ui '+name,'ui',argv+extra,steps=steps,server=server or SCRIPT[p],**{'env':LLMENV,**more})
BOTH=json.dumps({'refined_text':'Hello, world.','translated_text':'Γειά σου, κόσμε.'},ensure_ascii=False)
DICT=[{'term':'Κόσμος','heard':['kosmos']},{'term':'NBG'},{'term':'a very long term beyond the limit of ElevenLabs'}]
for p in STT:
    ui(f'{p}',p); ui(f'{p} dictionary, verbose',p,['-v'],dictionary=DICT)
    ui(f'{p} no endpoint detection',p,['--no-endpoint-detection','--language','el'])
    ui(f'{p} release with latency log',p,['--release-latency-log'],RELEASE,ops=['input'],server=SCRIPT[p])
    ui(f'{p} gate closed',p,steps=[{'start':1},{'audio':100},{'pause':200},{'stop':'ui-stop'}],gate=False)
    ui(f'{p} gate open',p,gate=True)
    for mode in ['dictation','agent-protocol']: ui(f'{p} {mode}',p,['--interaction-mode',mode])
ui('soniox transcription context',files={'home/.tool-agents/untype/prompts/008-x.txt':'x'},dictionary=DICT[:1])
ui('quick close, partial',extra=['--quick-close','--release-latency-log'],server={'onAudio':[sf(tok('hello wor',False))],'onCommit':[]},steps=[{'start':1},{'audio':100},{'wait':'transcript'},{'stop':'ui-hotkey-release','submitPending':True}])
ui('quick close, nothing',extra=['--quick-close','--release-latency-log'],server={},steps=[{'start':1},{'stop':'ui-hotkey-release','submitPending':True}])
ui('final after the release',server=LATE['soniox'],steps=[{'start':1},{'audio':100},{'wait':'transcript'},{'stop':'ui-hotkey-release','submitPending':True}],extra=['--release-latency-log'])
ui('never a final',server={'onAudio':[sf(tok('hello',False))]},steps=[{'start':1},{'audio':100},{'wait':'transcript'},{'stop':'ui-hotkey-release','submitPending':True}],extra=['--release-latency-log'])
ui('released before the start',steps=[{'stop':'ui-hotkey-release','submitPending':True}],extra=['--release-latency-log'])
ui('submitted before the start',steps=[{'submit':1}],extra=['--release-latency-log'])
for name,llm in [('deepseek',DS),('azure',AZ),('foundry',FO)]:
    for ops in [['refine'],['translate'],['refine','translate'],['ask'],['ask','translate']]:
        ui(f'{name} {"+".join(ops)}',extra=llm,ops=ops,server={**SCRIPT['soniox'],'replies':[BOTH if ops==['refine','translate'] else 'Hello, world.','Γειά σου.']})
    ui(f'{name} streaming both',extra=llm+['--llm-streaming'],ops=['refine','translate'],server={**SCRIPT['soniox'],'replies':[BOTH]})
    ui(f'{name} streaming',extra=llm+['--llm-streaming'],ops=['refine'],server={**SCRIPT['soniox'],'replies':['Hello, world.']})
    ui(f'{name} tuning',extra=llm+['--llm-max-output-tokens','321','--llm-reasoning-effort','low','--ask-max-output-tokens','77'],ops=['ask'],server={**SCRIPT['soniox'],'replies':['An answer.']})
    for status in [401,404,429,500]:
        ui(f'{name} fails with {status}',extra=llm+['-v'],ops=['refine'],server={**SCRIPT['soniox'],'replies':[{'status':status,'body':{'error':{'message':'no'}}}]})
ALT=['--alt-llm-provider','azure-openai','--alt-llm-model','alt-gpt','--alt2-llm-provider','azure-anthropic','--alt2-llm-model','alt2-claude']
for ops in [['refine','alternative'],['translate','alternative'],['refine','translate','alternative'],['ask','alternative']]:
    ui('alternative '+'+'.join(ops),extra=DS+ALT,ops=ops,server={**SCRIPT['soniox'],'replies':[BOTH if 'refine' in ops and 'translate' in ops else 'One.','Two.']})
ui('alternative not configured',extra=DS,ops=['refine','alternative'],server={**SCRIPT['soniox'],'replies':['One.']})
ui('no language model',ops=['refine','translate','ask'])
for policy in ['opposite','to-en','to-el']: ui(f'translate {policy}',extra=DS+['--translation-policy',policy],ops=['translate'],server={**SCRIPT['soniox'],'replies':['X.']})
EX=[['first question','first answer'],['second','two']]
ui('follow-up',extra=DS,ops=['ask','followup'],exchanges=EX,server={**SCRIPT['soniox'],'replies':['More.']})
ui('ask without follow-up',extra=DS,ops=['ask'],exchanges=EX,server={**SCRIPT['soniox'],'replies':['More.']})
for ops in [['refine','selection'],['ask','selection'],['selection'],['translate','selection']]:
    for ctx in [False,True]:
        ui(f'selection {"+".join(ops)} context={ctx}',extra=DS,ops=ops,selection='the selected text',selectionIsContext=ctx,server={**SCRIPT['soniox'],'replies':['Out.']})
ui('selection alone',extra=DS,ops=['ask','selection'],selection='the selected text',server={'replies':['Out.']},steps=[{'start':1},{'stop':'ui-hotkey-release','submitPending':True}])
for s in ['notUsed','dictationOnly:the part','typed','untouched:the caret moved']:
    for r in ['completed','untouched:keys were pressed']:
        ui(f'input {s} {r}',ops=['input'],sentence=s,reconcile=r,steps=RELEASE,extra=['--release-latency-log'])
ui('voice filter',voiceFilter='sample',server={'onAudio':[sf(tok('sample',True,'1',0,1500)),sf(tok('hello',True,'1',2250,2290),tok(' other',True,'2',2290,2299),tok('<end>'))],'onCommit':[sf(tok('<fin>'))]})
ui('voice filter learns',voiceFilter='learn',server=SCRIPT['soniox'])
for i,frame in enumerate(['{"error_code":401,"error_message":"bad key"}','{"error_code":402,"error_message":"Organization balance exhausted"}','{"error_code":500,"error_message":"oops"}','[]','nonsense']):
    ui(f'soniox error {i}',server={'onAudio':[frame]},steps=[{'start':1},{'audio':50},{'wait':'events','contains':'state:stopped'}],extra=['-v'])
ui('elevenlabs error','elevenlabs',server={'onAudio':['{"message_type":"error","error_type":"auth_error","message":"bad key"}']},steps=[{'start':1},{'audio':50},{'wait':'events','contains':'state:stopped'}])
# Soniox: two errors of one refusal race in Swift.
for p in ['elevenlabs','google']: ui(f'{p} refuses',p,steps=[{'start':1},{'wait':'events','contains':'state:stopped'}],server=SCRIPT[p]); cases[-1]['argv'][cases[-1]['argv'].index('--endpoint')+1]='ws://127.0.0.1:1/x'
ui('spoken commands',server={'onAudio':[sf(tok('hello command send'),tok('<end>'))],'onCommit':[sf(tok('<fin>'))]},steps=[{'start':1},{'audio':50},{'wait':'protocol','contains':'section.'},{'pause':150},{'toggle':'ask'},{'toggle':'refine'},{'stop':'ui-stop'}],extra=['-v'])
ui('spoken commands off',server={'onAudio':[sf(tok('hello command send'),tok('<end>'))],'onCommit':[sf(tok('<fin>'))]},extra=['--no-voice-commands'])
ui('own markers',server={'onAudio':[sf(tok('hello over'),tok('<end>'))],'onCommit':[sf(tok('<fin>'))]},steps=[{'start':1},{'audio':50},{'wait':'protocol','contains':'section.'},{'pause':150},{'stop':'ui-stop'}],extra=['--section-end-phrase','over'])
ui('own prompts',extra=DS,ops=['refine'],files={'home/.tool-agents/untype/prompts/001-refinement-system.txt':'My own prompt.'},server={**SCRIPT['soniox'],'replies':['X.']})
ui('saved operators win over the defaults',extra=DS,files={STATE:state({'refine':True})},server={**SCRIPT['soniox'],'replies':['X.']})
c0=cases[-1]; a=c0['argv']; i=a.index('--refine-default'); del a[i:i+2]
ui('broken state',files={STATE:'{'}); ui('protocol output file',extra=['--protocol-output','<T>/p/out.jsonl'])
ui('protocol output cannot be opened',extra=['--protocol-output','<T>/file/out.jsonl'],files={'file':'x'})
ui('bad endpoint'); cases[-1]['argv'][cases[-1]['argv'].index('--endpoint')+1]='wss://'

# --- Push-to-Act -----------------------------------------------------------
def hot(name,ops,extra=DS,selected='the selected text',replies=('One.','Two.'),**more):
    add('hotkey '+name,'hotkey',STT['soniox']+OFF+['--interaction-mode','hybrid']+list(extra),operators=ops,selected=selected,server={'replies':list(replies)},**{'env':LLMENV,**more})
I=['input','selection']
for ops in [['refine'],['translate'],['refine','translate'],['ask'],['ask','translate'],[]]: hot('+'.join(ops) or 'nothing on',ops+I)
hot('refine+translate answered',['refine','translate']+I,replies=[BOTH],extra=DS+['--release-latency-log'])
hot('no selection',['refine','input']); hot('empty selection',['refine']+I,selected='')
for second in [False,True]: hot(f'alternative second={second}',['refine','translate','alternative']+I,extra=DS+ALT,second=second); hot(f'alternative missing second={second}',['refine','alternative']+I,second=second)
for policy in ['to-en','to-el','opposite']: hot(f'policy {policy}',['translate']+I,policy=policy,extra=DS+['--translation-policy','to-en'])
hot('screenshot',['ask','screenshot']+I,screenshot=1); hot('streaming',['refine']+I,extra=DS+['--llm-streaming'])
hot('refused',['refine']+I,replacer='ax_failed',extra=DS+['--release-latency-log']); hot('latency log',['refine','translate']+I,extra=DS+['--release-latency-log','-v'])
hot('latency log cannot be written',['refine']+I,extra=DS+['--release-latency-log','--release-latency-log-path','<T>/file/x'],files={'file':'x'})
hot('nothing with latency log',I,extra=DS+['--release-latency-log'])
hot('provider fails',['refine','translate']+I,replies=[{'status':500,'body':{}}]); hot('key refused',['ask']+I,replies=[{'status':401,'body':{}}])
hot('not delivered',['refine','selection']); hot('agent protocol',['refine']+I,extra=DS+['--interaction-mode','agent-protocol']); hot('dictation',['refine']+I,extra=DS+['--interaction-mode','dictation'])
hot('no language model',['refine']+I,extra=['--no-refine']); hot('broken state',['refine']+I,files={STATE:'['})
hot('protocol output file',['refine']+I,extra=DS+['--protocol-output','<T>/p.jsonl'])

# --- the UI's renderer -----------------------------------------------------
texts=['','hello','hello','world','<end>','<fin>',' hello <end>','hello<fin>\n','a\r\nb',' ','\u00a0x\u2003','caf\u00e9','cafe\u0301','<END>','<en<end>d>','<end>\u0301','Καλημέρα <fin> σου','😀','<end','\u200bx']
seqs=[]
for _ in range(400):
    seqs.append([[k,random.choice(texts)] if k not in('boundary','dispose') else [k] for k in (random.choices(['partial','final','refined','boundary','dispose'],[8,3,2,1,.3],k=random.randint(1,14)))])
add('renderer','renderer',sequences=seqs)

out=json.dumps(cases,ensure_ascii=False)
out=out.replace('"@SEG@"',json.dumps(json.dumps(seg2)+'\n'))
open('/private/tmp/claude-501/s/411994933016/scratchpad/cli/cases.json','w').write(out)
from collections import Counter
print(Counter(c['kind'] for c in cases))
