#!/usr/bin/env python3
"""Writes tests/data/crx_small.cr3: a small made-up CR3 for the tests of the
reader of Canon sensor data (F-6h). It is a valid container (ftyp, a moov with
a sensor track and a timed-metadata track holding black levels, an mdat)
whose sensor sample has three wavelet levels, old-style headers and
pseudo-random bit streams: any bytes decode to some picture, so this checks
the whole path from the boxes to a developed picture without a real photo.
"""
import random
import struct
import sys

W, H = 96, 96  # mosaic; tile = the whole mosaic (planes of 48 x 48)
LEVELS = 3
DEPTH = 14


def box(kind, content):
    return struct.pack(">I4s", 8 + len(content), kind) + content


def full(kind, content):
    return box(kind, b"\0\0\0\0" + content)


def sample_bytes(seed):
    rnd = random.Random(seed)
    bands = 3 * LEVELS + 1
    planes = []
    for p in range(4):
        subs = []
        for b in range(bands):
            side = 6 << ((b - 1) // 3 if b else 0)  # the subband's side
            data = bytes(rnd.randrange(256) for _ in range(side * side * 3))
            hdr = struct.pack(">HHI", 0xFF03, 8, len(data)) + struct.pack(
                ">I", (b << 28) | (4 << 19)
            )
            subs.append((hdr, data))
        body = b"".join(d for _, d in subs)
        plane_hdr = struct.pack(">HHI", 0xFF02, 8, len(body)) + bytes([p << 4 | 8, 0, 0, 0])
        planes.append((plane_hdr, [h for h, _ in subs], body))
    tile_size = sum(len(b) for _, _, b in planes)
    head = struct.pack(">HHIHH", 0xFF01, 8, tile_size, 0, 0)
    for plane_hdr, sub_hdrs, _ in planes:
        head += plane_hdr + b"".join(sub_hdrs)
    return head, b"".join(b for _, _, b in planes)


def cmp1(header_bytes):
    return struct.pack(
        ">HHHHIIIIBBBBI",
        0xFF00, 0x30, 0x100, 0,
        W, H, W, H,
        DEPTH, 0x40, LEVELS, 0, header_bytes,
    ) + bytes(20)


def cdi1():
    words = [0, 0, W, H, 0, 0, 0, 0,
             4, 4, W - 5, H - 5,  # default picture area (inclusive)
             0, 0, 3, H - 1, 0, 0, W - 1, 3,
             4, 4, W - 5, H - 5]
    return struct.pack(">QI", 0x38, 0x49414431) + struct.pack(">24H", *words)


def maker_note():
    n = 1824
    words = [0] * n
    words[0] = 17
    words[792:798] = [511, 510, 511, 510, 12735, 14008]
    entry = struct.pack("<HHII", 0x4001, 3, n, 8 + 2 + 12 + 4)
    return b"II*\0" + struct.pack("<I", 8) + struct.pack("<H", 1) + entry + struct.pack("<I", 0) + struct.pack("<%dH" % n, *words)


def cmt1(orientation):
    entry = struct.pack("<HHIHH", 0x112, 3, 1, orientation, 0)
    tiff = b"II*\0" + struct.pack("<I", 8) + struct.pack("<H", 1) + entry + struct.pack("<I", 0)
    return box(b"CMT1", tiff)


def ctmd_sample():
    note = maker_note()
    item = struct.pack("<II", 8 + len(note), 0x927C) + note
    return struct.pack("<IH", 12 + len(item), 8) + bytes([1, 1, 0, 1, 0xFF, 0xFF]) + item


def stbl(entry, offset, size):
    stsd = full(b"stsd", struct.pack(">I", 1) + entry)
    stsz = full(b"stsz", struct.pack(">II", size, 1))
    co64 = full(b"co64", struct.pack(">IQ", 1, offset))
    return box(b"stbl", stsd + stsz + co64)


def track(entry, offset, size):
    minf = box(b"minf", stbl(entry, offset, size))
    return box(b"trak", box(b"mdia", minf))


def file_bytes(seed):
    head, data = sample_bytes(seed)
    sample = head + data
    ctmd = ctmd_sample()
    kids = box(b"CMP1", cmp1(len(head))) + box(b"CDI1", cdi1())
    entry_body = bytes(82) + kids
    entry = struct.pack(">I4s", 8 + len(entry_body), b"CRAW") + entry_body
    ctmd_entry = struct.pack(">I4s", 8 + 68, b"CTMD") + bytes(68)
    ftyp = box(b"ftyp", b"crx \0\0\0\1crx isom")
    # Offsets depend on the size of moov, which does not depend on them.
    uuid = box(b"uuid", bytes(range(16)) + cmt1(6))
    probe = box(b"moov", uuid + track(entry, 0, len(sample)) + track(ctmd_entry, 0, len(ctmd)))
    base = len(ftyp) + len(probe) + 8
    moov = box(b"moov", uuid + track(entry, base, len(sample)) + track(ctmd_entry, base + len(sample), len(ctmd)))
    assert len(moov) == len(probe)
    return ftyp + moov + box(b"mdat", sample + ctmd)


if __name__ == "__main__":
    seed = int(sys.argv[1]) if len(sys.argv) > 1 else 1
    out = sys.argv[2] if len(sys.argv) > 2 else "tests/data/crx_small.cr3"
    open(out, "wb").write(file_bytes(seed))
