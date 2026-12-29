import re
src=open("/Volumes/My Shared Files/aiwork/tools/untype-s/Sources/UntypeCore/MeetingTranscript.swift",encoding="utf8").read()
def block(name):
    b=re.search(name+r' = """\n(.*?)\n    """',src,re.S).group(1)
    s="\n".join(l[4:] if l.startswith("    ") else l for l in b.split("\n"))
    assert '"#' not in s and "\\" not in s
    return 'r#"'+s+'"#'
t=open("/private/tmp/claude-501/s/411994933016/scratchpad/meeting/mt.rs.in",encoding="utf8").read()
t=t.replace("@@SYSTEM@@",block("systemPrompt")).replace("@@TITLE@@",block("titlePrompt"))
open("/Volumes/My Shared Files/aiwork/tools/Untype-2/crates/untype-core/src/meeting_transcript.rs","w",encoding="utf8").write(t)
