#!/usr/bin/env python3
"""Draws the mats (assets/mats/*.png) and the four built-in fill textures
(src/ops/fx/texture_fill/assets/*.bmp): small gray tiles that repeat without
a seam, each made here from a formula and a fixed seed, so they are the
project's own work. Needs numpy and Pillow.

    scripts/make_textures.py            write the files
    scripts/make_textures.py --sheet F  also a sheet of all of them, tiled 2x2
"""
import os
import sys

import numpy as np
from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
MATS = os.path.join(ROOT, 'assets', 'mats')
FILLS = os.path.join(ROOT, 'src', 'ops', 'fx', 'texture_fill', 'assets')
N = 96            # a mat's side
LO, HI = 63, 192  # a mat's darkest and lightest gray


def noise(seed, beta=2.0, n=N, stretch=(1.0, 1.0), angle=0.0):
    """Seamless noise in -1..1: white noise with its spectrum falling as
    1/f^beta, the frequencies stretched and turned for a grain."""
    rng = np.random.default_rng(seed)
    f = np.fft.fft2(rng.standard_normal((n, n)))
    fy, fx = np.meshgrid(np.fft.fftfreq(n) * n, np.fft.fftfreq(n) * n, indexing='ij')
    c, s = np.cos(angle), np.sin(angle)
    u, v = (fx * c + fy * s) * stretch[0], (-fx * s + fy * c) * stretch[1]
    r = np.hypot(u, v)
    r[0, 0] = 1.0
    a = np.real(np.fft.ifft2(f / r ** (beta / 2.0)))
    a -= a.mean()
    return a / np.abs(a).max()


def relief(h, strength=1.0):
    """A height map lit from the upper left, about zero."""
    d = (np.roll(h, 1, 0) - np.roll(h, -1, 0)) + (np.roll(h, 1, 1) - np.roll(h, -1, 1))
    return d * strength


def tile(a, mean=None):
    """To the mat's grays: the 1st and 99th percentiles to LO and HI, and
    the average moved toward `mean` by a gamma."""
    lo, hi = np.percentile(a, 1), np.percentile(a, 99)
    t = np.clip((a - lo) / max(hi - lo, 1e-9), 0, 1)
    if mean is not None:
        want = (mean - LO) / (HI - LO)
        g = 1.0
        for _ in range(30):
            m = (t ** g).mean()
            g *= np.log(want) / np.log(max(m, 1e-9))
        t = t ** g
    return np.round(LO + t * (HI - LO)).astype(np.uint8)


def grid(n=N):
    y, x = np.meshgrid(np.arange(n), np.arange(n), indexing='ij')
    return x.astype(float), y.astype(float)


def cells(seed, count, n=N, w=None, h=None):
    """Distance to the nearest and second nearest of `count` points, with
    the tile (n square, or w by h) wrapped, and the nearest point's number."""
    w, h = w or n, h or n
    rng = np.random.default_rng(seed)
    px, py = rng.uniform(0, w, count), rng.uniform(0, h, count)
    x, y = np.meshgrid(np.arange(float(w)), np.arange(float(h)))
    dx = np.abs(x[..., None] - px)
    dy = np.abs(y[..., None] - py)
    d = np.hypot(np.minimum(dx, w - dx), np.minimum(dy, h - dy))
    order = np.argsort(d, axis=2)
    first = np.take_along_axis(d, order[..., :1], 2)[..., 0]
    second = np.take_along_axis(d, order[..., 1:2], 2)[..., 0]
    return first, second, order[..., 0]


def wave(v, period):
    return np.sin(2 * np.pi * v / period)


def mats():
    x, y = grid()
    out = {}
    # Creased paper: ridges where two noises cross zero.
    out['bondery'] = tile(relief(-np.abs(noise(1, 3.2)) - 0.5 * np.abs(noise(2, 2.6)), 4) + 0.08 * noise(3, 0.8), 147)
    # Drops: half spheres of several sizes on a flat ground.
    rng = np.random.default_rng(4)
    h = np.zeros((N, N))
    for _ in range(26):
        cx, cy, r = rng.uniform(0, N), rng.uniform(0, N), rng.choice([3, 4, 6, 9, 12], p=[.3, .25, .2, .15, .1])
        dx, dy = np.abs(x - cx), np.abs(y - cy)
        d2 = np.minimum(dx, N - dx) ** 2 + np.minimum(dy, N - dy) ** 2
        h = np.maximum(h, np.sqrt(np.clip(r * r - d2, 0, None)))
    out['bubbles'] = tile(relief(h) + 0.05 * noise(5, 0.3), 118)
    # Plain weave: threads over and under, uneven.
    over = ((np.floor(x / 4) + np.floor(y / 4)) % 2)
    thread = np.where(over > 0, np.cos(np.pi * (y % 4 - 1.5) / 4), np.cos(np.pi * (x % 4 - 1.5) / 4))
    out['canvas'] = tile(thread + 0.35 * noise(6, 0.8) + 0.25 * noise(7, 2.0, stretch=(1, 6)), 142)
    # Fired clay: fine grain.
    out['ceramc'] = tile(noise(8, 0.4) + 0.3 * noise(9, 1.5), 125)
    # Torn blots: two tones with ragged edges.
    c = noise(10, 2.4, stretch=(0.7, 1.4))
    out['clash'] = tile(np.tanh(6 * c) + 0.35 * noise(11, 0.9) + 0.4 * relief(c, 3), 115)
    # Crumpled foil: flat facets, each tilted its own way.
    _, _, who = cells(12, 34)
    rng = np.random.default_rng(13)
    gx, gy = rng.uniform(-1, 1, 34), rng.uniform(-1, 1, 34)
    xs, ys = (x - N / 2) / N, (y - N / 2) / N
    facet = gx[who] * np.sin(2 * np.pi * xs) + gy[who] * np.sin(2 * np.pi * ys)
    out['crumple'] = tile(facet + 0.25 * noise(14, 1.8), 115)
    # Marbled leaf: bands that fold back on themselves, mirrored.
    m = noise(15, 3.6)
    m = (m + m[::-1, :] + m[:, ::-1] + m[::-1, ::-1]) / 4
    out['goldleaf'] = tile(np.sin(7 * m / np.abs(m).max()) + 0.1 * noise(44, 1.0), 132)
    # Drifting layers: long horizontal strata.
    s = noise(16, 2.6, stretch=(1.8, 0.35))
    out['heatmap'] = tile(np.round(3 * s) / 3 + 0.5 * s + 0.2 * noise(17, 0.7), 117)
    # Leather: creases along one slant over a pebbled grain.
    p1, p2, _ = cells(18, 260)
    cre = -np.abs(noise(19, 3.0, stretch=(2.0, 0.6), angle=0.7))
    out['leather'] = tile(np.clip((p2 - p1) / 1.8, 0, 1) + 0.9 * relief(cre, 4) + 0.1 * noise(20, 1.0), 142)
    # Linen: fine upright threads, slubbed.
    out['linen'] = tile(wave(x, 3) * (0.7 + 0.3 * noise(21, 1.5, stretch=(1, 8))) + 0.5 * noise(22, 1.2, stretch=(6, 0.5))
                        + 0.25 * wave(y, 2.4), 128)
    # Scales: cells with dark seams.
    f1, f2, _ = cells(23, 150)
    out['mesh'] = tile(np.clip((f2 - f1) / 2.2, 0, 1) + 0.12 * noise(24, 0.8), 162)
    # Thick paint: short ridged dabs.
    o = np.round(4 * noise(25, 3.0, stretch=(1.6, 0.6), angle=0.4)) / 4 + 0.4 * np.abs(noise(26, 2.4))
    out['oil'] = tile(relief(o, 3) + 0.5 * o + 0.1 * noise(27, 1.0), 133)
    # Brushwork, three hands: long strokes on a slant, in steps of tone.
    b1 = noise(28, 2.3, stretch=(0.3, 2.2), angle=-0.9)
    out['painting_1'] = tile(np.round(2.5 * b1) / 2.5 + 0.4 * noise(29, 1.2, stretch=(0.3, 2.0), angle=-0.9), 135)
    b2 = noise(30, 2.5, stretch=(0.25, 1.6), angle=0.5)
    out['painting_2'] = tile(np.tanh(3 * b2) + 0.3 * relief(b2, 5) + 0.15 * noise(31, 0.5), 88)
    b3 = noise(32, 2.4, stretch=(0.4, 1.5), angle=1.2)
    out['painting_3'] = tile(np.abs(b3) ** 0.6 * np.sign(b3) + 0.35 * noise(33, 1.4, stretch=(0.4, 2.0), angle=1.2), 149)
    out['plain'] = np.full((N, N), 255, np.uint8)
    # Combed marbling: slanted bands, feathered.
    w = noise(34, 3.4)
    ph = (x + y) / (N / 3) + 1.6 * w
    out['rainform'] = tile(np.sin(2 * np.pi * ph) + 0.35 * np.sin(2 * np.pi * (4 * ph + 0.8 * noise(35, 3.0))), 131)
    # Herringbone.
    zig = np.abs((x % 12) - 6)
    out['saw'] = tile(wave(y + zig, 4) + 0.2 * noise(36, 0.7), 147)
    # Tartan: crossing bands of several widths under a twill.
    band = lambda v: (wave(v, N / 2) > 0.2) * 1.0 + (wave(v + 7, N / 4) > 0.75) * 0.8 + (wave(v + 3, N / 8) > 0.9) * 0.5
    out['scotch'] = tile(band(x) + band(y) + 0.3 * wave(x + y, 3) + 0.15 * noise(37, 0.6), 131)
    # Shagreen: dark, with fine curling lines.
    k = np.minimum(np.abs(noise(38, 2.8)), np.abs(noise(39, 2.8)))
    out['shagreen'] = tile(-np.exp(-(k / 0.05) ** 2) + 0.12 * noise(40, 0.8) + 0.25 * noise(41, 2.6), 107)
    # Fibres: upright streaks.
    out['textile'] = tile(noise(42, 1.6, stretch=(0.25, 5)) + 0.35 * noise(43, 0.6, stretch=(0.6, 3)), 146)
    return out


def fills():
    """The four fill textures, at the sizes the effect's defaults suit, as
    full-range grays."""
    def full(a, mean):
        t = (a - a.min()) / max(a.max() - a.min(), 1e-9)
        want, g = (mean + 0.5) / 255.0, 1.0   # the effect takes the whole part of the mean
        for _ in range(30):
            g *= np.log(want) / np.log(max((t ** g).mean(), 1e-9))
        return np.round(255 * t ** g).astype(np.uint8)

    out = {}
    x, y = grid(20)
    over = ((np.floor(x / 5) + np.floor(y / 5)) % 2)
    thread = np.where(over > 0, np.cos(np.pi * (y % 5 - 2) / 5), np.cos(np.pi * (x % 5 - 2) / 5))
    out['canvas'] = full(thread + 0.3 * noise(50, 0.5, n=20), 140)
    # Cracks: dark seams between irregular plates, on a 27 by 33 tile.
    f1, f2, _ = cells(51, 7, w=27, h=33)
    rng = np.random.default_rng(52)
    out['cracks'] = full(np.clip((f2 - f1) / 1.6, 0, 1) + 0.3 * rng.uniform(-1, 1, (33, 27)), 135)
    # Mosaic: one bevelled tile and its grout.
    m = np.zeros((8, 8))
    m[1:7, 1:7] = 0.75
    m[1, 1:7] = 1.0
    m[1:7, 1] = 1.0
    m[6, 1:7] = 0.5
    m[1:7, 6] = 0.5
    out['mosaic'] = np.round(m * 255 * 105 / (m.mean() * 255)).clip(0, 255).astype(np.uint8)
    # Padding: quilted diamonds, 50 by 37, lit from the upper left.
    x, y = np.meshgrid(np.arange(50.0), np.arange(37.0))
    u, v = (x / 50 + y / 37) * 2, (x / 50 - y / 37) * 2
    h = np.sqrt(np.abs(np.sin(np.pi * u)) * np.abs(np.sin(np.pi * v)))
    d = (np.roll(h, 1, 0) - np.roll(h, -1, 0)) + (np.roll(h, 1, 1) - np.roll(h, -1, 1))
    out['padding'] = full(h + 1.2 * d, 104)
    return out


def main():
    os.makedirs(MATS, exist_ok=True)
    os.makedirs(FILLS, exist_ok=True)
    m, f = mats(), fills()
    for name, a in m.items():
        Image.fromarray(a, 'L').save(os.path.join(MATS, name + '.png'), optimize=True)
    for name, a in f.items():
        Image.fromarray(a, 'L').convert('RGB').save(os.path.join(FILLS, name + '.bmp'))
    if '--sheet' in sys.argv:
        tiles = [np.tile(a, (2, 2)) for a in m.values()] + [
            np.kron(np.tile(a, (3, 3)), np.ones((2, 2), np.uint8))[:192, :192] for a in f.values()]
        sheet = Image.new('L', (7 * 200, 4 * 200), 40)
        for i, t in enumerate(tiles):
            sheet.paste(Image.fromarray(t, 'L'), ((i % 7) * 200 + 4, (i // 7) * 200 + 4))
        sheet.save(sys.argv[sys.argv.index('--sheet') + 1])
    print(len(m), 'mats,', len(f), 'fill textures')


if __name__ == '__main__':
    main()
