#!/usr/bin/env python3
"""Builds the small HDR HEIC test files in tests/data (F-22).

Needs ffmpeg with libx265. The base picture is the one in blocks.heic (64x48);
the gain map is a 32x24 grayscale HEVC picture, 0 on its left half and 255 on
its right half. Outputs:

  hdr-apple.heic  gain map as an auxiliary image (Apple's URN), headroom in an
                  EXIF maker note, as an iPhone writes it
  hdr-tmap.heic   gain map as the second input of an ISO 21496-1 `tmap` item

Run from the repository root: python3 scripts/make_hdr_heic.py
"""
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

DATA = Path("tests/data")


def box(kind, payload):
    return struct.pack(">I4s", 8 + len(payload), kind) + payload


def full(kind, payload, version=0, flags=0):
    return box(kind, struct.pack(">I", version << 24 | flags) + payload)


def boxes_of(b, o=0, e=None):
    e = len(b) if e is None else e
    while o + 8 <= e:
        size, kind = struct.unpack(">I4s", b[o:o + 8])
        yield kind, b[o + 8:o + size], o
        o += size


def find(b, path):
    for kind, body, _ in boxes_of(b):
        if kind == path[0]:
            if len(path) == 1:
                return body
            inner = body[4:] if path[0] == b"meta" else body
            return find(inner, path[1:])
    raise KeyError(path)


def base_parts():
    src = (DATA / "blocks.heic").read_bytes()
    ipco = find(src, [b"meta", b"iprp", b"ipco"])
    props = {k: box(k, body) for k, body, _ in boxes_of(ipco)}
    mdat = find(src, [b"mdat"])
    return props, mdat


def gain_map_stream():
    ramp = bytes([0] * 16 + [255] * 16) * 24
    with tempfile.TemporaryDirectory() as d:
        out = Path(d) / "gm.hevc"
        subprocess.run(
            ["ffmpeg", "-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "gray",
             "-s", "32x24", "-i", "-", "-frames:v", "1", "-c:v", "libx265",
             "-pix_fmt", "gray",
             "-x265-params", "log-level=error:keyint=1:bframes=0:qp=10", "-f", "hevc", str(out)],
            input=ramp, check=True)
        data = out.read_bytes()
    nals, i = [], 0
    starts = []
    while True:
        j = data.find(b"\x00\x00\x01", i)
        if j < 0:
            break
        starts.append(j + 3)
        i = j + 3
    for k, s in enumerate(starts):
        end = starts[k + 1] - 3 if k + 1 < len(starts) else len(data)
        nals.append(data[s:end].rstrip(b"\x00") if k + 1 < len(starts) else data[s:end])
    return nals


def hvcc_mono(nals):
    alpha = (DATA / "alpha.heic").read_bytes()
    ipco = find(alpha, [b"meta", b"iprp", b"ipco"])
    hv = [body for k, body, _ in boxes_of(ipco) if k == b"hvcC"][1]
    out = hv[:22]
    arrays = []
    for t in (32, 33, 34):
        sel = [n for n in nals if (n[0] >> 1) & 63 == t]
        arrays.append(bytes([0x80 | t]) + struct.pack(">H", len(sel)) +
                      b"".join(struct.pack(">H", len(n)) + n for n in sel))
    return box(b"hvcC", out + bytes([3]) + b"".join(arrays))


def maker_note():
    def rat(n, d):
        return struct.pack(">ii", n, d)
    entries = struct.pack(">HHII", 33, 10, 1, 44) + struct.pack(">HHII", 48, 10, 1, 52)
    # 33 = 1.2 and 48 = 0.05, which give a headroom of 2^2.288
    return (b"Apple iOS\0\0\1MM" + struct.pack(">H", 2) + entries + b"\0\0\0\0"
            + rat(12, 10) + rat(5, 100))


def exif_item():
    mn = maker_note()
    ifd = struct.pack(">H", 1) + struct.pack(">HHII", 0x927C, 7, len(mn), 8 + 2 + 12 + 4) + b"\0\0\0\0"
    return struct.pack(">I", 0) + b"MM\0*" + struct.pack(">I", 8) + ifd + mn


def tmap_payload():
    def u(n, d):
        return struct.pack(">II", n, d)

    def s(n, d):
        return struct.pack(">iI", n, d)
    return (b"\0" + b"\0\0" + b"\0\0" + b"\0" + u(0, 1) + u(2, 1)
            + s(0, 1) + s(2, 1) + u(1, 1) + s(1, 64) + s(1, 64))


def build(kind):
    props, base_mdat = base_parts()
    gm_nals = gain_map_stream()
    slices = [n for n in gm_nals if (n[0] >> 1) & 63 in (19, 20)]
    assert len(slices) == 1, "one IDR slice expected"
    gm_slice = struct.pack(">I", len(slices[0])) + slices[0]
    ipco = (props[b"hvcC"] + props[b"ispe"] + props[b"clap"] + props[b"pixi"]  # 1-4
            + hvcc_mono(gm_nals) + full(b"ispe", struct.pack(">II", 32, 24))  # 5-6
            + full(b"pixi", bytes([1, 8])) )  # 7
    if kind == "apple":
        ipco += full(b"auxC", b"urn:com:apple:photo:2020:aux:hdrgainmap\0")  # 8
    items = [(1, b"hvc1", 0), (2, b"hvc1", 1)]
    payloads = [base_mdat, gm_slice]
    iref = b""
    assoc = {1: [0x81, 2, 0x83, 4], 2: [0x85, 6, 7]}
    if kind == "apple":
        items.append((3, b"Exif", 0))
        payloads.append(exif_item())
        assoc[2].append(0x88)
        iref = box(b"auxl", struct.pack(">HHH", 2, 1, 1)) + box(b"cdsc", struct.pack(">HHH", 3, 1, 1))
    else:
        items.append((3, b"tmap", 0))
        payloads.append(b"")  # filled below: one payload
        payloads[-1] = tmap_payload()
        iref = box(b"dimg", struct.pack(">HHHH", 3, 2, 1, 2))
    ipma = struct.pack(">I", len(assoc))
    for iid, a in assoc.items():
        ipma += struct.pack(">HB", iid, len(a)) + bytes(a)
    iprp = box(b"iprp", box(b"ipco", ipco) + full(b"ipma", ipma))
    infe = b"".join(full(b"infe", struct.pack(">HH", iid, 0) + t + b"\0", version=2, flags=hidden)
                    for iid, t, hidden in items)
    iinf = full(b"iinf", struct.pack(">H", len(items)) + infe)
    pitm = full(b"pitm", struct.pack(">H", 1))
    hdlr = full(b"hdlr", b"\0" * 4 + b"pict" + b"\0" * 12 + b"\0")
    ftyp = box(b"ftyp", b"heic\0\0\0\0mif1heicmiaf")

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
    for kind in ("apple", "tmap"):
        out = DATA / f"hdr-{kind}.heic"
        out.write_bytes(build(kind))
        print(out, out.stat().st_size)
