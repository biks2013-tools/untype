"""Mechanical patch of the COPY of Sources/UntypeMac and Sources/UntypeCore (never the Swift repository).

1. Access: in UntypeMac `private`, `fileprivate`, `private(set)`, `fileprivate(set)` are removed (in UntypeCore only `private(set)`), so that the
   ReferenceUI executable (`@testable import UntypeMac`) can build any view and set any state.
   (Step 1 creates no name collision between files today; the build would report one.)
2. REGEX rules (patch_rules.py) replace, line by line, calls that would ask the machine
   (permissions, event taps, child processes, remembered window frames).
3. EXACT rules replace one piece of text each (a view's own start-up call, the initial value of
   a `@State`); each must match exactly once or the patch fails, so that a change of the Swift
   sources is noticed.
"""
import re, sys, pathlib

REGEX = []
EXACT = []

exec(open(pathlib.Path(__file__).with_name("patch_rules.py")).read())

root = pathlib.Path(sys.argv[1])
counts = [0] * len(REGEX)
exact = [0] * len(EXACT)
for path in sorted(root.glob("Untype*/*.swift")):
    if path.name == "ReferenceHooks.swift":
        continue
    text = path.read_text()
    out = []
    for line in text.split("\n"):
        if line.lstrip().startswith("//"):
            out.append(line); continue
        line = re.sub(r"\b(fileprivate|private)\(set\) ", "", line)
        if path.parent.name == "UntypeMac":
            line = re.sub(r"\b(fileprivate|private) ", "", line)
        for i, (f, a, b, _) in enumerate(REGEX):
            if f == path.name or (f == "*" and path.parent.name == "UntypeMac"):
                line, n = re.subn(a, b, line)
                counts[i] += n
        out.append(line)
    text = "\n".join(out)
    for i, (f, a, b) in enumerate(EXACT):
        if f == path.name:
            exact[i] += text.count(a)
            text = text.replace(a, b)
    path.write_text(text)
for (f, a, b, least), n in zip(REGEX, counts):
    print(f"{n:3d}  {f}: {a}")
    assert n >= least, f"expected at least {least} matches of {a}, found {n}: the Swift sources changed"
for (f, a, b), n in zip(EXACT, exact):
    print(f"{n:3d}  {f}: {a[:70]!r}")
    assert n == 1, f"expected exactly one match in {f} of {a!r}, found {n}: the Swift sources changed"
