#!/usr/bin/env python3
"""Builds the small AVIF test files in tests/data (F-23).

Needs ffmpeg with libaom-av1 and ImageMagick with AVIF
(libheif). The picture is 64x48 in four blocks: red (220, 30, 30) at the top
left, green (30, 200, 30) top right, blue (30, 30, 220) bottom left, gray
(128, 128, 128) bottom right (the picture of blocks.heic). Outputs:

  blocks.avif        8 bits, 4:2:0 (ImageMagick, libheif and libaom)
  blocks-444.avif    8 bits, 4:4:4 (libaom through ffmpeg)
  blocks-10bit.avif  10 bits, 4:2:0 (libaom through ffmpeg)
  blocks-gray.avif   8 bits, monochrome (libaom through ffmpeg)
  alpha.avif         the blocks, the right half transparent (ImageMagick)
  left.avif, right.avif  the left and right halves (32x48), 4:4:4, for
                     tests that lay tiles out in a grid

Run from the repository root: python3 scripts/make_avif_samples.py
"""
import subprocess
import tempfile
from pathlib import Path

from PIL import Image

DATA = Path("tests/data")


def blocks(alpha=False):
    img = Image.new("RGBA" if alpha else "RGB", (64, 48))
    colors = {(0, 0): (220, 30, 30), (1, 0): (30, 200, 30), (0, 1): (30, 30, 220), (1, 1): (128, 128, 128)}
    for (cx, cy), c in colors.items():
        for y in range(24):
            for x in range(32):
                a = 255 if not (alpha and cx == 1) else 0
                img.putpixel((cx * 32 + x, cy * 24 + y), c + ((a,) if alpha else ()))
    return img


def run(*args):
    subprocess.run(args, check=True, capture_output=True)


def ffmpeg(src, out, codec, pix, *extra):
    run("ffmpeg", "-y", "-v", "error", "-i", str(src), "-c:v", codec, "-pix_fmt", pix, *extra, "-frames:v", "1", str(out))


def main():
    with tempfile.TemporaryDirectory() as t:
        t = Path(t)
        png = t / "blocks.png"
        blocks().save(png)
        run("convert", str(png), "-quality", "95", str(DATA / "blocks.avif"))
        aom = ("-still-picture", "1", "-crf", "8", "-b:v", "0")
        ffmpeg(png, DATA / "blocks-444.avif", "libaom-av1", "yuv444p", *aom)
        ffmpeg(png, DATA / "blocks-gray.avif", "libaom-av1", "gray", *aom)
        ffmpeg(png, DATA / "blocks-10bit.avif", "libaom-av1", "yuv420p10le", *aom)
        rgba = t / "alpha.png"
        blocks(alpha=True).save(rgba)
        run("convert", str(rgba), "-quality", "95", str(DATA / "alpha.avif"))
        full = blocks()
        for name, box in (("left", (0, 0, 32, 48)), ("right", (32, 0, 64, 48))):
            half = t / f"{name}.png"
            full.crop(box).save(half)
            ffmpeg(half, DATA / f"{name}.avif", "libaom-av1", "yuv444p", *aom)


main()
