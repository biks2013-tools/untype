"""Makes a regions file for ../../design-gallery/regions.py from a view dump of the reference harness.

usage: regions_from_dump.py <scene>-<appearance>.views.txt > <scene>.regions

One region per text, control, box and separator of the Settings window, with the frame AppKit or
SwiftUI gave it in the Swift app, cut at the edges of the pane; plus the sidebar's rows, the header
and the scroll bar. Groups: text, footer (texts of several lines), button, popup, field, switch,
stepper, segmented, icon, dot, kbd, sidebar, header, scroller, chrome, whole.
"""
import re
import sys

W, H = 860, 640
regions = []


def add(group, x, y, w, h, clip=None):
    x0, y0, x1, y1 = x, y, x + w, y + h
    if clip:
        x0, y0, x1, y1 = max(x0, clip[0]), max(y0, clip[1]), min(x1, clip[2]), min(y1, clip[3])
    if x1 - x0 >= 1 and y1 - y0 >= 1:
        name = "%s-%d-%d" % (group, x, y)
        if name not in [r[0] for r in regions]:
            regions.append((name, x0, y0, x1 - x0, y1 - y0, group))


part = "chrome"
hidden_depth = None
for line in open(sys.argv[1], encoding="utf-8"):
    if line.startswith("WINDOW") and "contentView=[" in line:
        W, H = map(float, re.search(r"contentView=\[\S+ \S+ (\S+) (\S+)\]", line).groups())
    m = re.match(r" *(\d+) (.*?) \[(\S+) (\S+) (\S+) (\S+)\] (.*)", line)
    if not m:
        continue
    depth, kind = int(m.group(1)), re.sub(r"<.*", "", m.group(2))
    x, y, w, h = map(float, m.groups()[2:6])
    rest = m.group(7)
    # What is behind the pane that shows (the Prompts pane at opacity 0).
    if hidden_depth is not None and depth > hidden_depth:
        continue
    hidden_depth = None
    if "hidden=true" in rest or re.search(r"alpha=0\.0+( |$)", rest):
        hidden_depth = depth
        continue
    if kind == "NSTitlebarContainerView":
        break
    if kind == "SwiftUIOutlineListView":
        part = "sidebar" if x < 100 else "list"
    if kind == "DocumentView":
        part = "form"
    pane = (216, 53, W, H)
    if part in ("sidebar",) and x < 215:
        if kind == "ListTableRowView" and h > 0:
            add("sidebar", 8, y, 200, h)
        continue
    if part == "list" and 216 <= x < 431 and kind == "ListTableRowView" and h > 0:
        add("list", 218, y, 212, h, (216, 81, 431, H))
        continue
    clip = pane if part in ("form", "list") else None
    if kind == "CGDrawingView" and x >= 216:
        if h > 0 and y < 53 and part != "form":
            add("header", x - 1, y, w + 2, h)
        elif depth <= 7 or part == "list":
            add("footer" if h > 24 or w > 584 else "text", x - 1, y, w + 2, h, clip)
        elif depth > 7 and part == "form" and h > 11 and w > 14:
            pass
    elif kind == "SwiftUIAppKitButton":
        add("button" if w > 30 else "icon", x, y, w, h, clip)
    elif kind == "SwiftUIPopupButton":
        add("popup", x + 3, y + 1, w - 7, h - 5, clip)
    elif kind == "AppKitTextField":
        add("field", x, y, w, h, clip)
    elif kind == "PlatformSwitch":
        add("switch", x, y, w, h, clip)
    elif kind == "EditTrackingStepper":
        add("stepper", x, y, w, h, clip)
    elif kind == "SwiftUISegmentedControl":
        add("segmented", x, y, w, h, clip)
    elif kind == "TextEditorScrollView":
        add("editor", x - 6, y - 6, w + 12, h + 12, clip)
    elif kind == "NSProgressIndicator":
        add("spinner", x, y, w, h, clip)
    elif kind == "NSScroller" and w > 0:
        add("scroller", x, y, w, h)
    elif kind == "_NSGraphicsView" and part in ("form", "list"):
        if h == 18 and w > 18:
            add("kbd", x, y, w, h, clip)
        elif w == 10.5 and h == 10.5:
            add("dot", x - 4, y - 4, w + 8, h + 8, clip)

print("# Made by regions_from_dump.py from the view dump of the Swift app.")
print("scale 2")
regions.append(("header-all", 216, 0, W - 216, 53, "header"))
regions.append(("version", 8, H - 33, 200, 33, "sidebar"))
regions.append(("whole-sidebar", 0, 30, 216, H - 30, "whole"))
regions.append(("whole-pane", 216, 0, W - 216, H - 14, "whole"))
for r in regions:
    print("%-24s %7.1f %7.1f %7.1f %7.1f %s" % r)
