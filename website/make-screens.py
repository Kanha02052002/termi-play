"""Packs the screens drawn by TermiPlay itself for the website.

  SCREENS=screens.json cargo test export_screens -- --ignored
  python website/make-screens.py screens.json
"""
import base64, json, pathlib, struct, sys, zlib

d = json.load(open(sys.argv[1], encoding="utf8"))
W, H = d["w"], d["h"]


def png(hexed):
    raw, n = bytes.fromhex(hexed), 48
    part = lambda kind, b: struct.pack(">I", len(b)) + kind + b + struct.pack(">I", zlib.crc32(kind + b))
    rows = b"".join(b"\0" + raw[y * n * 4:(y + 1) * n * 4] for y in range(n))
    out = b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", n, n, 8, 6, 0, 0, 0)) + part(b"IDAT", zlib.compress(rows, 9)) + part(b"IEND", b"")
    return "data:image/png;base64," + base64.b64encode(out).decode()


def spread(runs):
    return [c for n, c in zip(runs[::2], runs[1::2]) for _ in range(n)]


def gather(cells):
    out = []
    for c in cells:
        if out and out[-1] == c:
            out[-2] += 1
        else:
            out += [1, c]
    return out


def packed(frames):
    first = frames[0]
    text, cells = first["text"], spread(first["runs"])
    later = []
    for f in frames[1:]:
        t, c = f["text"], spread(f["runs"])
        spans = []
        for y in range(H):
            at = [i for i in range(y * W, y * W + W) if t[i] != text[i] or c[i] != cells[i]]
            if at:
                # One span a row, from the first change to the last.
                a, b = at[0], at[-1] + 1
                spans.append([a, t[a:b], gather(c[a:b])])
        later.append(spans)
    return {"text": text, "runs": first["runs"], "pics": first["pics"], "later": later}


groups = [{"themes": g["themes"], "colors": g["colors"], "screens": [packed(s) for s in g["screens"]]} for g in d["groups"]]
out = {"w": W, "h": H, "dots": d["dots"], "signs": {k: png(v) for k, v in d["signs"].items()}, "groups": groups}
to = pathlib.Path(__file__).with_name("screens.js")
to.write_text("// Made by make-screens.py from TermiPlay's own drawing code.\nwindow.SCREENS = " + json.dumps(out, ensure_ascii=False, separators=(",", ":")) + ";\n", encoding="utf8", newline="\n")
print(to, to.stat().st_size, "gzip", len(zlib.compress(to.read_bytes(), 9)))
