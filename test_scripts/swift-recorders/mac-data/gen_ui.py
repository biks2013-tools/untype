import re
sw=open("/Volumes/My Shared Files/aiwork/tools/untype-s/Sources/UntypeMac/UntypeUISettings.swift").read().split("\n")
def snake(n): return re.sub(r'([A-Z])',lambda m:'_'+m.group(1).lower(),n)
def ty(t):
    o=t.endswith("?"); t=t.rstrip("?")
    r={"String":"String","[String]":"Vec<String>","Int":"i64","Bool":"bool","Double":"f64"}.get(t,t)
    return f"Option<{r}>" if o else r
def body(start,end):
    i=next(k for k,l in enumerate(sw) if l.startswith(start)); fields=[]; docs=[]
    for l in sw[i+1:]:
        s=l.strip()
        if s.startswith(end): break
        if s.startswith("///"): docs.append(s); continue
        m=re.match(r'(?:public )?(?:var|let) (\w+): ([\w\[\]?]+)',s)
        if m: fields.append((m.group(1),m.group(2),docs)); 
        docs=[]
    return fields
S=body("public struct UntypeUISettings:","public static let operatorLetters")
P=body("public struct UntypeUISettingsPatch","public init(")
D=body("private struct PersistedUISettings:","enum CodingKeys")
def struct(name,f,vis,derive,skip):
    o=f"{derive}\n{vis}struct {name} {{\n"
    fv="pub " if vis else ""
    for n,t,d in f:
        for x in d: o+=f"    {x}\n"
        if skip and t.endswith("?"): o+='    #[serde(skip_serializing_if = "Option::is_none")]\n'
        o+=f"    {fv}{snake(n)}: {ty(t)},\n"
    return o+"}\n"
settings=struct("UntypeUISettings",S,"pub ","#[derive(Clone, Debug, PartialEq, Serialize)]\n#[serde(rename_all = \"camelCase\")]",True)
patch=struct("UntypeUISettingsPatch",P,"pub ","#[derive(Clone, Debug, Default, PartialEq)]",False)
pers=struct("PersistedUISettings",D,"","#[derive(Serialize)]\n#[serde(rename_all = \"camelCase\")]",True)
special={"handsFree":None,"voiceFilter":"decode_voice_filter","balanceAlert":"decode_balance_alert"}
def dec(name,f):
    o=f"untype_core::swift_decodable!({name} {{\n"
    for n,t,_ in f:
        k=special.get(n) or ("decode_optional" if t.endswith("?") else "decode_required")
        if name=="UntypeUISettings" and n in("voiceFilter","balanceAlert"): k+="_required"
        o+=f'    {snake(n)}: {k} = "{n}",\n'
    return o+"});\n"
# default literal
i=next(k for k,l in enumerate(sw) if "public static let `default` = UntypeUISettings(" in l)
defs={}
for l in sw[i+1:]:
    if l.strip()==")": break
    k,v=l.strip().rstrip(",").split(": ",1); defs[k]=v
def rv(n,t):
    v=defs.get(n)
    if v is None:
        return {"pushToAct":"None","overlayPosition":"None","experimentalOperators":"false","meeting":"MeetingPreferences::default()","pinnedOperators":"Vec::new()"}.get(n,t+"::default()")
    m={"STTProvider.soniox.rawValue":"STTProvider::Soniox.as_str().to_string()","STTProvider.soniox.defaultModel":"STTProvider::Soniox.default_model().to_string()","SelectionRole.material.rawValue":"SelectionRole::Material.as_str().to_string()","UntypeUISettings.defaultPerTurnOperators":"Self::default_per_turn_operators()","TranslationPolicy.opposite.rawValue":"TranslationPolicy::Opposite.as_str().to_string()","LLMProvider.azureOpenAI.rawValue":"LLMProvider::AzureOpenAI.as_str().to_string()","UntypeUISettings.defaultSelectionHotkey":"Self::DEFAULT_SELECTION_HOTKEY.to_string()",'["el", "en"]':'vec!["el".to_string(), "en".to_string()]','""':"String::new()"}
    if v in m: return m[v]
    if v.startswith('"'): return v+".to_string()"
    if t=="Double": return v+".0"
    return v
default="".join(f"            {snake(n)}: {rv(n,t)},\n" for n,t,_ in S)
plain=[n for n,_,_ in P if n not in("resetOverlayPosition","overlayPosition","pushToAct")]
# the order of the Swift `merged`
def lst(ns,ind):
    out=[];cur=ind
    for n in ns:
        w=snake(n)+", "
        if len(cur+w)>112: out.append(cur.rstrip()); cur=ind
        cur+=w
    return "\n".join(out+[cur.rstrip()])
fromset="".join(f"            {snake(n)}: "+(f"Some(settings.{snake(n)}.clone())" if t.endswith("?") and n not in("pushToAct","overlayPosition") else f"settings.{snake(n)}.clone()")+",\n" for n,t,_ in D)
fromset=re.sub(r'(settings\.(\w+))\.clone\(\)',lambda m:m.group(1)+("" if dict((snake(n),t.rstrip("?")) for n,t,_ in D)[m.group(2)] in("Bool","Int","Double","UntypeOverlayPosition","HandsFreePreferences","VoiceFilterPreferences","BalanceAlertPreferences") else ".clone()"),fromset)
dopt={"meeting":".unwrap_or_default()","pinnedOperators":".unwrap_or_default()","handsFree":".unwrap_or_default()","voiceFilter":".unwrap_or_default()","balanceAlert":".unwrap_or_default()"}
topatch=""
for n,t,_ in D:
    s=snake(n)
    if n in("pushToAct","overlayPosition"): e=f"self.{s}"+("" if n!="pushToAct" else ".clone()"); topatch+=f"            {s}: {e},\n"; continue
    c="" if t.rstrip("?") in("Bool","Int","Double","HandsFreePreferences","VoiceFilterPreferences","BalanceAlertPreferences") else ".clone()"
    if t.endswith("?"): e=f"self.{s}{c}"+dopt.get(n,f".unwrap_or(defaults.{s})")
    else: e=f"self.{s}{c}"
    topatch+=f"            {s}: Some({e}),\n"
tpl=open("/private/tmp/claude-501/s/411994933016/scratchpad/mac-data/ui.tpl").read()
for k,v in dict(SETTINGS=settings,SETTINGSDEC=dec("UntypeUISettings",S),PATCH=patch,PERS=pers,PERSDEC=dec("PersistedUISettings",D),DEFAULT=default,PLAIN=lst(plain,"            "),FROMSET=fromset,TOPATCH=topatch).items(): tpl=tpl.replace(f"@@{k}@@",v.rstrip("\n"))
open("untype_ui_settings.rs","w").write(tpl)
