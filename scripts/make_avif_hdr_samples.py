#!/usr/bin/env python3
"""Builds the HDR AVIF test files in tests/data (F-27).

Needs ffmpeg with libaom-av1. Each is 64x48, 10 bits, 4:2:0, BT.2020 colors,
neutral gray: the left half is 203 nits (the HDR reference white, light 1.0)
and the right half 1000 nits (light 4.93):

  hdr-pq.avif   the PQ transfer (SMPTE ST 2084)
  hdr-hlg.avif  the HLG transfer (ARIB STD-B67): 0.75 and 1.0 of the signal

Run from the repository root: python3 scripts/make_avif_hdr_samples.py
"""
import os
import struct
import subprocess
import tempfile

M1, M2 = 2610 / 16384, 2523 / 4096 * 128
C1, C2, C3 = 3424 / 4096, 2413 / 4096 * 32, 2392 / 4096 * 32
W, H = 64, 48


def pq_signal(nits):
    y = (nits / 10000) ** M1
    return ((C1 + C2 * y) / (1 + C3 * y)) ** M2


def code(signal):
    """A 10-bit studio-range code."""
    return round(64 + signal * 876)


def make(name, left, right, trc):
    luma = b"".join(struct.pack("<H", left if x < W // 2 else right) for x in range(W)) * H
    chroma = struct.pack("<H", 512) * ((W // 2) * (H // 2))
    with tempfile.TemporaryDirectory() as d:
        raw = os.path.join(d, "in.yuv")
        with open(raw, "wb") as f:
            f.write(luma + chroma + chroma)
        out = os.path.join("tests", "data", name + ".avif")
        subprocess.run(
            ["ffmpeg", "-y", "-v", "error", "-f", "rawvideo", "-pix_fmt", "yuv420p10le",
             "-s", f"{W}x{H}", "-color_range", "tv", "-i", raw, "-c:v", "libaom-av1",
             "-still-picture", "1", "-crf", "2", "-b:v", "0", "-pix_fmt", "yuv420p10le",
             "-color_primaries", "bt2020", "-color_trc", trc, "-colorspace", "bt2020nc",
             "-frames:v", "1", out], check=True)
        print(out, os.path.getsize(out))


make("hdr-pq", code(pq_signal(203)), code(pq_signal(1000)), "smpte2084")
make("hdr-hlg", code(0.75), code(1.0), "arib-std-b67")
