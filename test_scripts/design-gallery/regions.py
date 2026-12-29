"""Compares two window captures region by region (standard library only; PNG -> BMP through sips).

usage:
  regions.py compare <reference.png> <candidate.png> <regions.txt> [--dump dir] [--shift] [--only name,name]
  regions.py find <png> <x> <y> <w> <h> [tolerance]      bounding box of what differs from the region's top-left pixel
  regions.py crop <png> <x> <y> <w> <h> <out.png>        cut a region out (points)

A regions file has one region per line: `name x y w h [group]`, in points from the top-left corner of
the captured window (title bar included), `#` starts a comment. Both captures must have the same
pixel size; the scale is taken from `scale <n>` in the regions file (default 2).

For every region: the largest difference of any colour channel (0 to 255), the mean difference,
the share of pixels that differ by more than 8, and whether the drawn area (pixels that differ from
the region's top-left pixel by more than 6) has the same bounding box in both captures. With
`--shift` the candidate region is also tried at offsets of -2..2 device pixels in x and y and the
best mean is reported with its offset: a constant offset is a layout difference, what remains is a
drawing difference.
"""
import os, subprocess, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import imgtool


def read_regions(path):
    scale = 2
    regions = []
    for line in open(path, encoding="utf-8"):
        line = line.split("#")[0].strip()
        if not line:
            continue
        parts = line.split()
        if parts[0] == "scale":
            scale = int(parts[1])
            continue
        name, x, y, w, h = parts[0], *map(float, parts[1:5])
        group = parts[5] if len(parts) > 5 else "-"
        regions.append(dict(name=name, x=x, y=y, w=w, h=h, group=group))
    return scale, regions


def rect(region, scale):
    return (int(round(region["x"] * scale)), int(round(region["y"] * scale)),
            int(round(region["w"] * scale)), int(round(region["h"] * scale)))


def diff(a, b, r, dx=0, dy=0):
    x0, y0, w, h = r
    worst = 0; total = 0; over = 0; n = 0
    aw, ah = a[0], a[1]
    for y in range(y0, y0 + h):
        yb = y + dy
        if not (0 <= y < ah and 0 <= yb < ah):
            continue
        for x in range(x0, x0 + w):
            xb = x + dx
            if not (0 <= x < aw and 0 <= xb < aw):
                continue
            p = imgtool.px(a, x, y); q = imgtool.px(b, xb, yb)
            d = max(abs(p[0] - q[0]), abs(p[1] - q[1]), abs(p[2] - q[2]))
            if d > worst: worst = d
            if d > 8: over += 1
            total += d; n += 1
    n = max(n, 1)
    return worst, total / n, 100.0 * over / n


def dump(a, b, r, path_prefix):
    """Writes reference, candidate and difference (x8) side by side as a PPM, converted to PNG."""
    x0, y0, w, h = r
    out = bytearray()
    for y in range(y0, y0 + h):
        row_a = bytearray(); row_b = bytearray(); row_d = bytearray()
        for x in range(x0, x0 + w):
            p = imgtool.px(a, x, y); q = imgtool.px(b, x, y)
            row_a += bytes(p); row_b += bytes(q)
            row_d += bytes(min(255, abs(p[i] - q[i]) * 8) for i in range(3))
        out += row_a + bytes((255, 0, 255)) * 2 + row_b + bytes((255, 0, 255)) * 2 + row_d
    ppm = path_prefix + ".ppm"
    with open(ppm, "wb") as f:
        f.write(b"P6\n%d %d\n255\n" % (w * 3 + 4, h)); f.write(out)
    subprocess.run(["sips", "-s", "format", "png", ppm, "--out", path_prefix + ".png"], check=True, capture_output=True)
    os.remove(ppm)


def main():
    cmd = sys.argv[1]
    if cmd == "find":
        img = imgtool.load(sys.argv[2]); x, y, w, h = map(float, sys.argv[3:7])
        tol = int(sys.argv[7]) if len(sys.argv) > 7 else 6
        r = (int(x * 2), int(y * 2), int(w * 2), int(h * 2))
        bg = imgtool.px(img, r[0], r[1])
        b = imgtool.bbox(img, r, bg, tol)
        if b is None:
            print("background", bg, "nothing drawn"); return
        print("background", bg, "drawn x %.1f y %.1f w %.1f h %.1f (points, window)" % ((r[0] + b[0]) / 2, (r[1] + b[1]) / 2, b[2] / 2, b[3] / 2))
        return
    if cmd == "crop":
        x, y, w, h = map(float, sys.argv[3:7])
        subprocess.run(["sips", "-c", str(int(h * 2)), str(int(w * 2)), "--cropOffset", str(int(y * 2)), str(int(x * 2)),
                        sys.argv[2], "--out", sys.argv[7]], check=True, capture_output=True)
        return
    if cmd == "compare":
        a = imgtool.load(sys.argv[2]); b = imgtool.load(sys.argv[3])
        scale, regions = read_regions(sys.argv[4])
        args = sys.argv[5:]
        dump_dir = args[args.index("--dump") + 1] if "--dump" in args else None
        shift = "--shift" in args
        only = set(args[args.index("--only") + 1].split(",")) if "--only" in args else None
        if (a[0], a[1]) != (b[0], b[1]):
            print("SIZE DIFFERS: reference %dx%d candidate %dx%d" % (a[0], a[1], b[0], b[1]))
        if dump_dir:
            os.makedirs(dump_dir, exist_ok=True)
        groups = {}
        print("%-28s %-10s %5s %8s %8s  %-5s %s" % ("region", "group", "max", "mean", ">8 %", "bbox", "best shift" if shift else ""))
        for region in regions:
            if only and region["name"] not in only:
                continue
            r = rect(region, scale)
            worst, mean, over = diff(a, b, r)
            bg_a = imgtool.px(a, r[0], r[1]); bg_b = imgtool.px(b, r[0], r[1])
            same_box = imgtool.bbox(a, r, bg_a) == imgtool.bbox(b, r, bg_b)
            extra = ""
            if shift:
                best = (mean, 0, 0, worst)
                for dy in range(-2, 3):
                    for dx in range(-2, 3):
                        if dx == 0 and dy == 0: continue
                        w2, m2, _ = diff(a, b, r, dx, dy)
                        if m2 < best[0]: best = (m2, dx, dy, w2)
                extra = "mean %.3f max %d at dx %d dy %d" % (best[0], best[3], best[1], best[2])
            print("%-28s %-10s %5d %8.3f %8.2f  %-5s %s" % (region["name"], region["group"], worst, mean, over, "same" if same_box else "DIFF", extra))
            g = groups.setdefault(region["group"], [0, 0.0, 0.0, 0, 0])
            g[0] = max(g[0], worst); g[1] += mean; g[2] += over; g[3] += 1; g[4] += 1 if same_box else 0
            if dump_dir:
                dump(a, b, r, os.path.join(dump_dir, region["name"]))
        print()
        print("%-12s %5s %6s %8s %8s %s" % ("group", "count", "max", "mean", ">8 %", "same bbox"))
        for name, g in sorted(groups.items()):
            print("%-12s %5d %6d %8.3f %8.2f %d" % (name, g[3], g[0], g[1] / g[3], g[2] / g[3], g[4]))
        return
    print(__doc__)


if __name__ == "__main__":
    main()
