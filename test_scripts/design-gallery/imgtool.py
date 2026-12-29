"""Pixel tools for the gallery comparison (standard library only; PNG -> BMP through sips).
usage:
  imgtool.py sample <png> <spec> [kind]           print the mean colour of the centre of every cell's content
  imgtool.py compare <swift.png> <rust.png> <spec> [--kinds a,b] [--dump dir] [--only i,j]
"""
import struct, subprocess, sys, os, tempfile

SCALE = 2
INSET = 16

def load(png):
    tmp = tempfile.mktemp(suffix=".bmp")
    subprocess.run(["sips", "-s", "format", "bmp", png, "--out", tmp], check=True, capture_output=True)
    data = open(tmp, "rb").read(); os.remove(tmp)
    off, = struct.unpack_from("<I", data, 10)
    w, h = struct.unpack_from("<ii", data, 18)
    bpp, = struct.unpack_from("<H", data, 28)
    flip = h > 0; h = abs(h)
    bpc = bpp // 8
    stride = (w * bpc + 3) & ~3
    rows = []
    for y in range(h):
        sy = h - 1 - y if flip else y
        rows.append(data[off + sy * stride: off + sy * stride + w * bpc])
    return w, h, bpc, rows

def px(img, x, y):
    w, h, bpc, rows = img
    r = rows[y]; i = x * bpc
    return (r[i + 2], r[i + 1], r[i])  # BMP is BGR(A)

def spec_cells(path):
    cells = []; y = 0; x = 0; rowh = 0
    for line in open(path, encoding="utf-8").read().split("\n"):
        if line.startswith("row "):
            y += rowh; x = 0; rowh = float(line[4:])
        elif line.startswith("cell "):
            w, rest = line[5:].split(" ", 1)
            parts = rest.split("|")
            cells.append(dict(i=len(cells), x=x, y=y, w=float(w), h=rowh, kind=parts[0], args=parts[1:]))
            x += float(w)
    return cells, y + rowh

def content_top(img, total_h):
    return img[1] - int(total_h * SCALE)   # the title bar is whatever is above the content

def crop(img, top, c):
    x0 = int(c["x"] * SCALE); y0 = top + int(c["y"] * SCALE)
    return x0, y0, int(c["w"] * SCALE), int(c["h"] * SCALE)

def bbox(img, rect, bg, tol=6):
    x0, y0, w, h = rect
    minx = miny = 10**9; maxx = maxy = -1
    for y in range(y0, y0 + h):
        for x in range(x0, x0 + w):
            p = px(img, x, y)
            if abs(p[0]-bg[0]) > tol or abs(p[1]-bg[1]) > tol or abs(p[2]-bg[2]) > tol:
                if x < minx: minx = x
                if x > maxx: maxx = x
                if y < miny: miny = y
                if y > maxy: maxy = y
    if maxx < 0: return None
    return (minx - x0, miny - y0, maxx - minx + 1, maxy - miny + 1)

def main():
    cmd = sys.argv[1]
    if cmd == "sample":
        img = load(sys.argv[2]); cells, total = spec_cells(sys.argv[3])
        kind = sys.argv[4] if len(sys.argv) > 4 else "color"
        top = content_top(img, total)
        print("background", px(img, 4, top + 4), "size", img[0], img[1], "content top", top)
        for c in cells:
            if c["kind"] != kind: continue
            x0, y0, w, h = crop(img, top, c)
            cx = x0 + (INSET + 16) * SCALE; cy = y0 + (INSET + 10) * SCALE
            print(c["i"], c["kind"], "|".join(c["args"]), px(img, cx, cy))
        return
    if cmd == "compare":
        a = load(sys.argv[2]); b = load(sys.argv[3]); cells, total = spec_cells(sys.argv[4])
        kinds = None; dump = None; only = None
        args = sys.argv[5:]
        while args:
            k = args.pop(0)
            if k == "--kinds": kinds = args.pop(0).split(",")
            elif k == "--dump": dump = args.pop(0)
            elif k == "--only": only = [int(v) for v in args.pop(0).split(",")]
        ta = content_top(a, total); tb = content_top(b, total)
        bga = px(a, 4, ta + 4); bgb = px(b, 4, tb + 4)
        print(f"# swift {a[0]}x{a[1]} top {ta} bg {bga} | rust {b[0]}x{b[1]} top {tb} bg {bgb}")
        print("# idx kind args | bbox swift (x y w h px) | bbox rust | max|d| | mean|d| | px>8 | px>32 | px>96 | of")
        summary = {}
        for c in cells:
            if kinds and c["kind"] not in kinds: continue
            if only and c["i"] not in only: continue
            # a pressed cell needs its own Swift capture (GALLERY_PRESS), see compare_pressed.sh
            if not only and "pressed" in c["args"]: continue
            ra = crop(a, ta, c); rb = crop(b, tb, c)
            ba = bbox(a, ra, bga); bb = bbox(b, rb, bgb)
            # the same at a tolerance that ignores shadow tails: the solid shapes only
            sa = bbox(a, ra, bga, 48); sb = bbox(b, rb, bgb, 48)
            n = ra[2] * ra[3]; mx = 0; tot = 0; n8 = n32 = n96 = 0
            for y in range(ra[3]):
                rowa = a[3][ra[1] + y]; rowb = b[3][rb[1] + y]
                ia = ra[0] * a[2]; ib = rb[0] * b[2]
                for x in range(ra[2]):
                    d = max(abs(rowa[ia] - rowb[ib]), abs(rowa[ia+1] - rowb[ib+1]), abs(rowa[ia+2] - rowb[ib+2]))
                    ia += a[2]; ib += b[2]
                    if d:
                        tot += d
                        if d > mx: mx = d
                        if d > 8:
                            n8 += 1
                            if d > 32:
                                n32 += 1
                                if d > 96: n96 += 1
            geo = "==" if ba == bb else "!="
            print(f'{c["i"]:3d} {c["kind"]:11s} {"|".join(c["args"])[:44]:44s} {str(ba):22s} {geo} {str(bb):22s} max {mx:3d} mean {tot/n:6.3f} >8 {n8:5d} >32 {n32:5d} >96 {n96:4d} of {n} solid {"==" if sa == sb else "!= " + str(sa) + " " + str(sb)}')
            s = summary.setdefault(c["kind"], dict(cells=0, geo=0, solid=0, mx=0, tot=0.0, n=0, n8=0, n32=0, n96=0))
            s["cells"] += 1; s["geo"] += ba == bb; s["solid"] += sa == sb; s["mx"] = max(s["mx"], mx); s["tot"] += tot; s["n"] += n; s["n8"] += n8; s["n32"] += n32; s["n96"] += n96
            if dump and (ba != bb or n32):
                os.makedirs(dump, exist_ok=True)
                for name, img, r in (("swift", a, ra), ("rust", b, rb)):
                    out = os.path.join(dump, f'{c["i"]:03d}-{c["kind"]}-{name}.ppm')
                    with open(out, "wb") as f:
                        f.write(b"P6 %d %d 255\n" % (r[2], r[3]))
                        for y in range(r[3]):
                            row = img[3][r[1] + y]
                            for x in range(r[2]):
                                i = (r[0] + x) * img[2]
                                f.write(bytes((row[i+2], row[i+1], row[i])))
        print("# summary per kind: cells | same bbox (tolerance 6, with shadow tails) | same solid bbox (tolerance 48) | max|d| | mean|d| | %px>8 | %px>32 | %px>96")
        for k, s in summary.items():
            print(f'{k:11s} {s["cells"]:3d} {s["geo"]:3d} {s["solid"]:3d} max {s["mx"]:3d} mean {s["tot"]/s["n"]:6.3f} >8 {100*s["n8"]/s["n"]:6.3f}% >32 {100*s["n32"]/s["n"]:6.3f}% >96 {100*s["n96"]/s["n"]:6.3f}%')

if __name__ == "__main__":
    main()
