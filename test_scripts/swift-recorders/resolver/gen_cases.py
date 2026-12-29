import json
cases=[]
K=["--api-key","k","--no-refine"]
def c(name, argv, shell=None, files=None, now=None, hybrid=True, validate=True):
    cases.append({"name":name,"argv":argv,"shell":shell or {},"files":files or {},"now":now,"requireProtocolOutputForHybrid":hybrid,"validateLLMProviderConfig":validate})
P=".tool-agents/untype/prompts/"
E=".tool-agents/untype/.env"
c("defaults", K)
c("no key", ["--no-refine"])
c("no key elevenlabs", ["--no-refine","--stt-provider","elevenlabs"])
c("no key google", ["--no-refine","--stt-provider=google"])
c("blank flag key falls to env", ["--api-key","  ","--no-refine"], {"SONIOX_API_KEY":" env-key "})
c("flag key trimmed", ["--api-key"," k k ","--no-refine"])
c("bad provider", K+["--stt-provider","whisper"])
c("provider from env", ["--no-refine"], {"UNTYPE_STT_PROVIDER":"elevenlabs","ELEVENLABS_API_KEY":"xi"})
c("empty provider flag", K+["--stt-provider",""])
c("legacy folder", K, files={".tool-agents/mic-tool-ts/x":"1"})
c("unknown option", K+["--nope"])
c("unknown short", K+["-x"])
c("unknown arg", K+["positional"])
c("missing value", ["--no-refine","--api-key"])
c("inline equals", ["--api-key=a=b","--no-refine","--model=m=1","--language=el","--language","en"])
c("equals on switch", K+["--verbose=yes"])
c("refine=1 inline", ["--api-key","k","--refine=0"], validate=False)
for d in ["2026-05-30","2026-05-23","2026-06-06","2026-06-07","2026-05-24","2027-01-01"," 2026-05-30 "]:
    c("expiry "+d, K+["--api-key-expires-at",d], now=1779494400)
for d in ["2026-5-30","2026-02-30","tomorrow","", "1582-10-10","0000-01-01"]:
    c("bad expiry "+repr(d), K+["--api-key-expires-at",d], now=1779494400)
c("expiry env", K, {"SONIOX_API_KEY_EXPIRES_AT":"2026-05-25"}, now=1779494400)
c("bad expiry env", K, {"SONIOX_API_KEY_EXPIRES_AT":"x"}, now=1779494400)
c("expiry elevenlabs flag", ["--no-refine","--stt-provider","elevenlabs","--elevenlabs-api-key","x","--elevenlabs-api-key-expires-at","2026-05-24"], now=1779494400)
c("expiry google env", ["--no-refine","--stt-provider","google","--google-api-key","x"], {"GOOGLE_API_KEY_EXPIRES_AT":"2026-05-31"}, now=1779494400)
c("model empty", K+["--model","  "])
c("model env", K, {"UNTYPE_MODEL":" custom "})
for ep in ["ws://localhost:8080/x","WSS://Host/Path","wss://","wss:///","wss://a","http://x/y","wss://a b/c"," wss://h/p ","wss://h/\u00a0p","ws:/x/y/z","wss://é/ü","wss:\u0301//x/y"]:
    c("endpoint "+repr(ep), K+["--endpoint",ep])
c("endpoint env", K, {"UNTYPE_ENDPOINT":"ws://env/x"})
for langs in [["el"],["pt-BR"],["auto"],["auto","en"],["EN"],["english"],["e"],[" el "],["el-gr"],["el\n"],["ελ"],["en-USA"]]:
    a=K[:]
    for l in langs: a+=["--language",l]
    c("languages "+repr(langs), a)
for csv in ["el, en ,,de","",",,"," , ","auto","auto,en","el;en","fr\u00a0,\u2003de"]:
    c("languages env "+repr(csv), K, {"UNTYPE_LANGUAGES":csv})
c("elevenlabs two languages", ["--no-refine","--stt-provider","elevenlabs","--elevenlabs-api-key","x","--language","el","--language","en"])
for sr in ["16000","8000","48000","7999","48001","0","-1","+16000","016000","16000.0","abc",""," 24000 ","99999999999999999999","١٦٠٠٠"]:
    c("sample rate "+repr(sr), K+["--sample-rate",sr])
for sr in ["22050","12000","16000"]:
    c("elevenlabs sample rate "+sr, ["--no-refine","--stt-provider","elevenlabs","--elevenlabs-api-key","x","--sample-rate",sr])
    c("google sample rate "+sr, ["--no-refine","--stt-provider","google","--google-api-key","x","--sample-rate",sr])
c("sample rate env", K, {"UNTYPE_SAMPLE_RATE":"44100"})
for b in ["true","YES","On","1","false","No","OFF","0","maybe","","tRuE"," true"]:
    c("quick close env "+repr(b), K, {"UNTYPE_QUICK_CLOSE":b})
c("bools env", K, {"UNTYPE_ENABLE_ENDPOINT_DETECTION":"no","UNTYPE_VERBOSE":"1","UNTYPE_VOICE_COMMANDS":"off","UNTYPE_LLM_STREAMING":"yes","UNTYPE_RELEASE_LATENCY_LOG":"true","UNTYPE_RELEASE_LATENCY_LOG_RESET_ON_START":"1"})
c("bools flags", K+["--no-endpoint-detection","-v","--no-voice-commands","--llm-streaming","--release-latency-log","--quick-close"], {"UNTYPE_QUICK_CLOSE":"garbage"})
c("bad endpoint detection env", K, {"UNTYPE_ENABLE_ENDPOINT_DETECTION":"x"})
c("bad verbose env", K, {"UNTYPE_VERBOSE":"x"})
c("bad voice env", K, {"UNTYPE_VOICE_COMMANDS":"x"})
c("bad latency env", K, {"UNTYPE_RELEASE_LATENCY_LOG":"x"})
c("bad reset env", K, {"UNTYPE_RELEASE_LATENCY_LOG_RESET_ON_START":"x"})
c("bad refine env", ["--api-key","k"], {"UNTYPE_REFINE":"x"})
c("refine env off", ["--api-key","k"], {"UNTYPE_REFINE":"off"})
c("refine flag beats env", ["--api-key","k","--refine"], {"UNTYPE_REFINE":"off"}, validate=False)
for om in ["append","final-only","overwrite","Append",""]:
    c("output mode "+repr(om), K+["--output-mode",om])
for gp in ["τέλος εντολής","  stop  ","","   ","!!!","—","\u0301","e\u0301","٣","日本","🙂","a🙂","\u200b","_","ǅ"]:
    c("guard "+repr(gp), K+["--guard-phrase",gp])
c("guard env", K, {"UNTYPE_GUARD_PHRASE":"ΤΈΛΟΣ"})
for im in ["dictation","agent-protocol","hybrid","x"]:
    c("interaction "+im, K+["--interaction-mode",im])
c("hybrid with output", K+["--interaction-mode","hybrid","--protocol-output"," out.jsonl "])
c("hybrid blank output", K+["--interaction-mode","hybrid","--protocol-output","  "])
c("hybrid not required", K+["--interaction-mode","hybrid"], hybrid=False)
c("hybrid not required blank", K+["--interaction-mode","hybrid","--protocol-output",""], hybrid=False)
c("protocol output env", K, {"UNTYPE_PROTOCOL_OUTPUT":"/tmp/x.jsonl"})
for f in ["--command-phrase","--section-end-phrase","--section-cancel-phrase","--literal-next-phrase"]:
    c("phrase empty "+f, K+[f,"  "])
    c("phrase set "+f, K+[f," my phrase "])
c("phrases env", K, {"UNTYPE_COMMAND_PHRASE":"cmd","UNTYPE_SECTION_END_PHRASE":"go","UNTYPE_SECTION_CANCEL_PHRASE":"drop","UNTYPE_LITERAL_NEXT_PHRASE":"lit"})
ops=["refine","translate","clipboard","input","ask","followup","selection","alternative","screenshot","windowtext"]
for o in ops:
    c("op flag "+o, K+["--%s-default"%o,"on"])
    c("op env "+o, K, {"UNTYPE_%s_DEFAULT"%o.upper():"yes"})
    c("op bad "+o, K+["--%s-default"%o,"si"])
c("op flag off still configured", K+["--refine-default","off","--translate-default","0"])
c("op empty flag", K+["--ask-default",""])
for tp in ["opposite","to-en","to-el","to-fr"]:
    c("policy "+tp, K+["--translation-policy",tp])
c("policy env", K, {"UNTYPE_TRANSLATION_POLICY":"to-en"})
for p in ["~","~/logs/x.jsonl","/abs/dir/../x.jsonl","/abs//y/","  ","", "~user/x"]:
    c("latency path "+repr(p), K+["--release-latency-log-path",p])
c("latency path env", K, {"UNTYPE_RELEASE_LATENCY_LOG_PATH":"~/e.jsonl"})
# LLM
A={"AZURE_OPENAI_API_KEY":"ak","AZURE_OPENAI_ENDPOINT":"https://e"}
c("azure ok", ["--api-key","k"], A)
c("azure deployment+version", ["--api-key","k","--llm-model","m"], dict(A, AZURE_OPENAI_DEPLOYMENT="dep", AZURE_OPENAI_API_VERSION="2025-01-01"))
c("azure missing both", ["--api-key","k"])
c("azure missing key", ["--api-key","k"], {"AZURE_OPENAI_ENDPOINT":"https://e"})
c("azure missing endpoint", ["--api-key","k"], {"AZURE_OPENAI_API_KEY":"ak"})
c("azure not validated", ["--api-key","k"], {"AZURE_OPENAI_DEPLOYMENT":"dep"}, validate=False)
c("bad llm provider", K+["--llm-provider","gpt"])
c("llm model empty", K+["--llm-model"," "])
for p in ["openai","azure-ai-inference","ollama","litellm","openai-compat"]:
    c("unimplemented "+p, ["--api-key","k","--llm-provider",p])
c("google llm ok", ["--api-key","k","--llm-provider","google","--llm-model","gemini"], {"GOOGLE_API_KEY":"g"})
c("google llm missing", ["--api-key","k","--llm-provider","google"])
c("google llm disabled", K+["--llm-provider","google"])
c("anthropic ok", ["--api-key","k","--llm-provider","anthropic"], {"ANTHROPIC_API_KEY":"a"})
c("anthropic missing", ["--api-key","k","--llm-provider","anthropic"])
c("anthropic disabled", K+["--llm-provider","anthropic"])
c("foundry resource", ["--api-key","k","--llm-provider","azure-anthropic"], {"ANTHROPIC_FOUNDRY_API_KEY":"f","ANTHROPIC_FOUNDRY_RESOURCE":"res"})
c("foundry base", ["--api-key","k","--llm-provider","azure-anthropic"], {"ANTHROPIC_FOUNDRY_API_KEY":"f","ANTHROPIC_FOUNDRY_BASE_URL":"https://b"})
c("foundry both", ["--api-key","k","--llm-provider","azure-anthropic"], {"ANTHROPIC_FOUNDRY_API_KEY":"f","ANTHROPIC_FOUNDRY_BASE_URL":"https://b","ANTHROPIC_FOUNDRY_RESOURCE":"res"})
c("foundry nothing", ["--api-key","k","--llm-provider","azure-anthropic"])
c("foundry no key", ["--api-key","k","--llm-provider","azure-anthropic"], {"ANTHROPIC_FOUNDRY_RESOURCE":"res"})
c("foundry no key both", ["--api-key","k","--llm-provider","azure-anthropic"], {"ANTHROPIC_FOUNDRY_RESOURCE":"res","ANTHROPIC_FOUNDRY_BASE_URL":"https://b"})
c("foundry no endpoint", ["--api-key","k","--llm-provider","azure-anthropic"], {"ANTHROPIC_FOUNDRY_API_KEY":"f"})
c("foundry disabled", K+["--llm-provider","azure-anthropic"])
c("deepseek ok", ["--api-key","k","--llm-provider","deepseek"], {"DEEPSEEK_API_KEY":"d"})
c("deepseek base", ["--api-key","k","--llm-provider","deepseek"], {"DEEPSEEK_API_KEY":"d","DEEPSEEK_API_BASE":"https://p/v1"})
c("deepseek missing", ["--api-key","k","--llm-provider","deepseek"])
c("deepseek disabled base", K+["--llm-provider","deepseek"], {"DEEPSEEK_API_BASE":"https://p/v1"})
for t in ["600"," 12 ","0","-5","x","+7","1.5","99999999999999999999",""]:
    c("max tokens "+repr(t), K+["--llm-max-output-tokens",t])
    c("ask tokens "+repr(t), K+["--ask-max-output-tokens",t])
c("max tokens env", K, {"UNTYPE_LLM_MAX_OUTPUT_TOKENS":"321","UNTYPE_ASK_MAX_OUTPUT_TOKENS":"4321"})
for e in ["none","MINIMAL"," Low ","medium","high","xhigh",""]:
    c("effort "+repr(e), K+["--llm-reasoning-effort",e])
c("effort env", K, {"UNTYPE_LLM_REASONING_EFFORT":"High"})
# alternatives
for slot,env in [("alt","UNTYPE_ALT_LLM"),("alt2","UNTYPE_ALT2_LLM")]:
    f="--%s-llm"%slot
    c(slot+" provider only", K+[f+"-provider","google"])
    c(slot+" model only", K+[f+"-model","m"])
    c(slot+" bad provider", K+[f+"-provider","nope",f+"-model","m"])
    c(slot+" blank provider with model", K+[f+"-provider"," ",f+"-model","m"])
    c(slot+" blank both", K+[f+"-provider"," ",f+"-model"," "])
    c(slot+" provider blank model", K+[f+"-provider","google",f+"-model"," "])
    c(slot+" google missing key", K+[f+"-provider","google",f+"-model","m"])
    c(slot+" google ok", K+[f+"-provider","google",f+"-model","m"], {"GOOGLE_API_KEY":"g"})
    c(slot+" azure ok", K+[f+"-provider","azure-openai",f+"-model","dep2"], dict(A, AZURE_OPENAI_DEPLOYMENT="primary"))
    c(slot+" azure missing", K+[f+"-provider","azure-openai",f+"-model","dep2"])
    c(slot+" anthropic missing", K+[f+"-provider","anthropic",f+"-model","m"])
    c(slot+" foundry missing", K+[f+"-provider","azure-anthropic",f+"-model","m"])
    c(slot+" deepseek missing", K+[f+"-provider","deepseek",f+"-model","m"])
    c(slot+" unimplemented", K+[f+"-provider","ollama",f+"-model","m"])
    c(slot+" env", K, {env+"_PROVIDER":"deepseek",env+"_MODEL":"ds","DEEPSEEK_API_KEY":"d"})
    c(slot+" not validated", K+[f+"-provider","google",f+"-model","m"], validate=False)
c("alt inherits primary", ["--api-key","k","--llm-max-output-tokens","77","--llm-reasoning-effort","low","--llm-streaming","-v","--ask-max-output-tokens","9000","--alt-llm-provider","google","--alt-llm-model","g2","--alt2-llm-provider","anthropic","--alt2-llm-model","c"], dict(A, GOOGLE_API_KEY="g", ANTHROPIC_API_KEY="a"))
# env files
c("local env beats user beats shell", ["--no-refine"], {"SONIOX_API_KEY":"shell","UNTYPE_MODEL":"shell-model","UNTYPE_LANGUAGES":"fr"}, files={"work/.env":"SONIOX_API_KEY=local\n", E:"SONIOX_API_KEY=user\nUNTYPE_MODEL=user-model\n"})
c("dotenv edge cases", ["--no-refine"], files={"work/.env":"# c\nexport SONIOX_API_KEY=\"q k\"\nUNTYPE_MODEL='m' # not stripped\nUNTYPE_LANGUAGES=el,en # inline\nUNTYPE_GUARD_PHRASE=τέλος # x\r\nUNTYPE_VERBOSE = on\n"})
c("blank local falls through", ["--no-refine"], {"SONIOX_API_KEY":"shell"}, files={"work/.env":"SONIOX_API_KEY=   \n"})
c("existing user env kept", ["--no-refine"], files={E:"SONIOX_API_KEY=from-file\n"})
c("local env not utf8", K, files={"work/.env":"hex:fffe"})
# prompt files
c("custom prompts", K, files={P+"001-refinement-system.txt":"R", P+"003-translation-user-template.txt":"{target_language}{text}", P+"004-soniox-transcription-context.txt":" ctx \n", P+"005-elevenlabs-previous-text.txt":"prev", P+"006-elevenlabs-keyterms.txt":"a\n\n b \r\nc\u2028d\n"})
for n in ["001-refinement-system.txt","002-translation-system.txt","007-composite-refine-translate-system.txt","010-ask-system.txt","013-selection-context-template.txt"]:
    c("empty "+n, K, files={P+n:" \n"})
for n,content in [("003-translation-user-template.txt","{text}"),("003-translation-user-template.txt","{target_language}"),("008-composite-refinement-template.txt","x"),("009-composite-translation-template.txt","x"),("011-ask-user-template.txt","x"),("012-ask-translated-user-template.txt","{text}"),("013-selection-context-template.txt","x"),("014-ask-selection-template.txt","x"),("015-ask-conversation-template.txt","x"),("016-screenshot-context-template.txt","x"),("017-ask-screenshot-template.txt","x"),("018-window-text-context-template.txt","{app}"),("018-window-text-context-template.txt","{text}"),("019-ask-window-text-template.txt","x"),("008-composite-refinement-template.txt","{text\u0301}")]:
    c("placeholder %s %r"%(n,content), K, files={P+n:content})
c("soniox context too long", K, files={P+"004-soniox-transcription-context.txt":"x"*10001})
c("soniox context at limit", K, files={P+"004-soniox-transcription-context.txt":"x"*10000})
c("soniox context long but elevenlabs", ["--no-refine","--stt-provider","elevenlabs","--elevenlabs-api-key","x"], files={P+"004-soniox-transcription-context.txt":"x"*10001})
EL=["--no-refine","--stt-provider","elevenlabs","--elevenlabs-api-key","x"]
c("previous text too long", EL, files={P+"005-elevenlabs-previous-text.txt":"y"*51})
c("previous text 50", EL, files={P+"005-elevenlabs-previous-text.txt":"y"*50})
c("previous text long but soniox", K, files={P+"005-elevenlabs-previous-text.txt":"y"*51})
c("too many keyterms", EL, files={P+"006-elevenlabs-keyterms.txt":"\n".join("k%d"%i for i in range(51))})
c("keyterm too long", EL, files={P+"006-elevenlabs-keyterms.txt":"ok\n"+"z"*21+"\n"})
c("keyterm 20 graphemes", EL, files={P+"006-elevenlabs-keyterms.txt":"e\u0301"*20})
c("prompt with bom", K, files={P+"001-refinement-system.txt":"\ufeffBOM prompt"})
c("prompt not utf8", K, files={P+"002-translation-system.txt":"hex:fffe"})
c("prompt is directory", K, files={P+"001-refinement-system.txt/inner":"x"})
c("prompts path is file", K, files={".tool-agents/untype/prompts":"x"})
c("untype path is file", K, files={".tool-agents/untype":"x"})
c("tool-agents path is file", K, files={".tool-agents":"x"})
json.dump(cases, open("cases.json","w"), ensure_ascii=True, indent=1)
print(len(cases))
