import re
src=open('/Volumes/My Shared Files/aiwork/tools/untype-s/Sources/UntypeMac/UntypeCommand.swift').read()
t=open('/private/tmp/claude-501/s/411994933016/scratchpad/cli/command.tpl').read()
for name in ['helpText','videoDigestUsage','videoTalkUsage','videoAgentUsage','videoChannelsUsage']:
    m=re.search(r'let '+name+r' = """\n(.*?)\n    """',src,re.S)
    lines=m.group(1).split('\n')
    assert all(l=='' or l.startswith('    ') for l in lines), name
    text='\n'.join(l[4:] for l in lines)
    assert '\\' not in text and '"#' not in text, name
    t=t.replace('@@'+name+'@@',text)
assert '@@' not in t
open('/Volumes/My Shared Files/aiwork/tools/Untype-2/crates/untype-mac/src/untype_command.rs','w').write(t)
