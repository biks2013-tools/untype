import json,glob,os,sys
key="cat > assistant_process_swift_cases.rs <<'E'"
best=None
def walk(v):
    global best
    if isinstance(v,dict):
        c=v.get("command")
        if isinstance(c,str) and key in c and "cat > models_support/mod.rs" in c and "recover" not in c: best=c
        for x in v.values(): walk(x)
    elif isinstance(v,list):
        for x in v: walk(x)
for f in glob.glob("**/*.jsonl",recursive=True):
    for line in open(f,errors="replace"):
        if "assistant_process_swift_cases.rs <<" in line:
            try: walk(json.loads(line))
            except Exception as e: print(e)
if not best: sys.exit("not found")
i=best.rindex("\ncd ../../.. && cargo test")
open("/private/tmp/claude-501/s/411994933016/scratchpad/models/write_tests.sh","w").write(best[:i]+"\n")
print(len(best))
