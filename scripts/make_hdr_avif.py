#!/usr/bin/env python3
"""Builds the small HDR AVIF test file in tests/data (F-24).

Needs ffmpeg with libaom-av1 and Pillow. The base picture is the one in
blocks.avif (64x48); the gain map is a 32x24 grayscale AV1 picture, 0 on its
left half and 255 on its right half. Output:

  hdr-tmap.avif  gain map as the second input of an ISO 21496-1 `tmap` item

Run from the repository root: python3 scripts/make_hdr_avif.py
"""
import struct
import subprocess
import tempfile
from pathlib import Path

from PIL import Image

DATA = Path("tests/data")


def box(kind, payload):
    return struct.pack(">I4s", 8 + len(payload), kind) + payload


def full(kind, payload, version=0, flags=0):
    return box(kind, struct.pack(">I", version << 24 | flags) + payload)


def boxes_of(b):
    o = 0
    while o + 8 <= len(b):
        size, kind = struct.unpack(">I4s", b[o:o + 8])
        yield kind, b[o + 8:o + size]
        o += size


def find(b, path):
    for kind, body in boxes_of(b):
        if kind == path[0]:
            if len(path) == 1:
                return body
            return find(body[4:] if kind == b"meta" else body, path[1:])
    raise KeyError(path)


def parts(src):
    """The properties (by type, in order) and the picture data of an AVIF."""
    ipco = find(src, [b"meta", b"iprp", b"ipco"])
    props = [(k, box(k, body)) for k, body in boxes_of(ipco)]
    return props, find(src, [b"mdat"])


def gain_map_avif():
    img = Image.new("L", (32, 24))
    for y in range(24):
        for x in range(32):
            img.putpixel((x, y), 255 if x >= 16 else 0)
    with tempfile.TemporaryDirectory() as d:
        png, out = Path(d) / "gm.png", Path(d) / "gm.avif"
        img.save(png)
        subprocess.run(["ffmpeg", "-y", "-v", "error", "-i", str(png), "-c:v", "libaom-av1",
                        "-pix_fmt", "gray", "-still-picture", "1", "-crf", "4", "-b:v", "0",
                        "-frames:v", "1", str(out)], check=True)
        return out.read_bytes()


def tmap_payload():
    def u(n, d):
        return struct.pack(">II", n, d)

    def s(n, d):
        return struct.pack(">iI", n, d)
    return (b"\0" + b"\0\0" + b"\0\0" + b"\0" + u(0, 1) + u(2, 1)
            + s(0, 1) + s(2, 1) + u(1, 1) + s(1, 64) + s(1, 64))


def build():
    base_props, base_data = parts((DATA / "blocks.avif").read_bytes())
    gm_props, gm_data = parts(gain_map_avif())
    pick = lambda props, kind: [b for k, b in props if k == kind][0]
    # 1 av1C, 2 ispe, 3 colr (the base's); 4 av1C, 5 ispe, 6 pixi (the map's)
    ipco = (pick(base_props, b"av1C") + pick(base_props, b"ispe") + pick(base_props, b"colr")
            + pick(gm_props, b"av1C") + pick(gm_props, b"ispe") + pick(gm_props, b"pixi"))
    items = [(1, b"av01", 0), (2, b"av01", 1), (3, b"tmap", 0)]
    payloads = [base_data, gm_data, tmap_payload()]
    assoc = {1: [0x81, 2, 0x83], 2: [0x84, 5, 6]}
    ipma = struct.pack(">I", len(assoc))
    for iid, a in assoc.items():
        ipma += struct.pack(">HB", iid, len(a)) + bytes(a)
    iprp = box(b"iprp", box(b"ipco", ipco) + full(b"ipma", ipma))
    infe = b"".join(full(b"infe", struct.pack(">HH", iid, 0) + t + b"\0", version=2, flags=hidden)
                    for iid, t, hidden in items)
    iinf = full(b"iinf", struct.pack(">H", len(items)) + infe)
    pitm = full(b"pitm", struct.pack(">H", 1))
    hdlr = full(b"hdlr", b"\0" * 4 + b"pict" + b"\0" * 12 + b"\0")
    iref = box(b"dimg", struct.pack(">HHHH", 3, 2, 1, 2))
    ftyp = box(b"ftyp", b"avif\0\0\0\0avifmif1miaf")

    def meta(offsets):
        iloc = struct.pack(">BBH", 0x44, 0x00, len(items))
        for (iid, _, _), off, p in zip(items, offsets, payloads):
            iloc += struct.pack(">HHHII", iid, 0, 1, off, len(p))
        return full(b"meta", hdlr + pitm + full(b"iloc", iloc) + iinf
                    + full(b"iref", iref) + iprp)

    size = len(ftyp) + len(meta([0] * len(items))) + 8
    offsets, o = [], size
    for p in payloads:
        offsets.append(o)
        o += len(p)
    return ftyp + meta(offsets) + box(b"mdat", b"".join(payloads))


if __name__ == "__main__":
    out = DATA / "hdr-tmap.avif"
    out.write_bytes(build())
    print(out, out.stat().st_size)
