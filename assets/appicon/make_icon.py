#!/usr/bin/env python3
"""Renders Pixtorium's app icon: a lit colour sphere on a deep-teal
rounded tile, with three R/G/B dots below it. Needs numpy and Pillow.

usage: make_icon.py VARIANT OUTDIR      (VARIANT: a, b or c)
Writes icon_<size>.png for 1024..16 and pixtorium.ico.
"""
import colorsys
import math
import os
import sys

import numpy as np
from PIL import Image

SS = 2048  # supersampled canvas


def grid(n):
    y, x = np.mgrid[0:n, 0:n].astype(np.float32) + 0.5
    return x / n, y / n


def squircle_mask(x, y, cx, cy, half, power=5.0):
    d = np.abs((x - cx) / half) ** power + np.abs((y - cy) / half) ** power
    # Smooth edge over ~1.5 px of the supersampled canvas.
    edge = 1.5 / (half * SS)
    return np.clip((1.0 - d) / (power * edge) + 0.5, 0, 1)


def disc(x, y, cx, cy, r, soft=1.5):
    d = np.sqrt((x - cx) ** 2 + (y - cy) ** 2)
    return np.clip((r - d) * SS / soft + 0.5, 0, 1), d


def hsv_to_rgb(h, s, v):
    i = np.floor(h * 6).astype(int) % 6
    f = h * 6 - np.floor(h * 6)
    p, q, t = v * (1 - s), v * (1 - f * s), v * (1 - (1 - f) * s)
    r = np.choose(i, [v, q, p, p, t, v])
    g = np.choose(i, [t, v, v, q, p, p])
    b = np.choose(i, [p, p, t, v, v, q])
    return np.stack([r, g, b], -1)


def over(dst, rgb, a):
    a = a[..., None]
    return dst * (1 - a) + rgb * a


def render(variant):
    x, y = grid(SS)
    img = np.zeros((SS, SS, 3), np.float32)
    alpha = np.zeros((SS, SS), np.float32)

    # Tile: rounded square with a vertical gradient and a soft top glow.
    tile = squircle_mask(x, y, 0.5, 0.5, 0.41)
    if variant == 'b':
        top, bottom = np.array([0.97, 0.98, 0.98]), np.array([0.84, 0.89, 0.90])
    else:
        top, bottom = np.array([0.07, 0.30, 0.32]), np.array([0.02, 0.10, 0.12])
    t = np.clip((y - 0.09) / 0.82, 0, 1)[..., None]
    bg = top * (1 - t) + bottom * t
    glow = np.exp(-(((x - 0.36) / 0.30) ** 2 + ((y - 0.18) / 0.20) ** 2))[..., None]
    bg = bg + glow * (0.10 if variant != 'b' else 0.03)
    # Drop shadow under the tile.
    shadow = squircle_mask(x, y, 0.5, 0.515, 0.415) * 0.35
    alpha = np.maximum(alpha, shadow)
    img = over(img, np.zeros(3), shadow)
    img = over(img, bg, tile)
    alpha = np.maximum(alpha, tile)

    # The sphere.
    cx, cy, r = (0.5, 0.46, 0.255) if variant != 'c' else (0.5, 0.5, 0.29)
    # Soft shadow below it.
    sh, _ = disc(x, y, cx + 0.012, cy + 0.03, r * 1.02, soft=60)
    img = over(img, np.zeros(3), sh * 0.45 * tile)
    m, d = disc(x, y, cx, cy, r)
    ang = (np.arctan2(y - cy, x - cx) / (2 * math.pi) + 0.25) % 1.0
    rad = np.clip(d / r, 0, 1)
    sat = np.clip(rad ** 1.1 * 1.08, 0, 1)
    col = hsv_to_rgb(ang, sat, np.ones_like(ang) * 0.98)
    # Light from the upper left: Lambert shading of a sphere.
    nx, ny = (x - cx) / r, (y - cy) / r
    nz = np.sqrt(np.clip(1 - nx ** 2 - ny ** 2, 0, 1))
    lx, ly, lz = -0.45, -0.55, 0.70
    lam = np.clip(nx * lx + ny * ly + nz * lz, 0, 1)
    shade = (0.80 + 0.26 * lam)[..., None]
    col = np.clip(col * shade, 0, 1)
    # Specular highlight.
    hx, hy = cx - r * 0.38, cy - r * 0.42
    spec = np.exp(-(((x - hx) / (r * 0.30)) ** 2 + ((y - hy) / (r * 0.22)) ** 2)) * 0.55
    col = col + (1 - col) * spec[..., None]
    # Rim.
    rim = np.clip(1 - np.abs(d - r) * SS / 3.0, 0, 1) * 0.25
    col = col * (1 - rim[..., None])
    img = over(img, col, m)

    # The R, G, B dots.
    if variant != 'c':
        dots_y = 0.805
        for i, c in enumerate([(0.93, 0.26, 0.24), (0.20, 0.78, 0.35), (0.22, 0.47, 0.96)]):
            dx = 0.5 + (i - 1) * 0.085
            dm, dd = disc(x, y, dx, dots_y, 0.026)
            dc = np.array(c)
            hl = np.exp(-(((x - dx + 0.008) / 0.012) ** 2 + ((y - dots_y + 0.009) / 0.009) ** 2)) * 0.5
            dot = dc[None, None, :] + (1 - dc[None, None, :]) * hl[..., None]
            img = over(img, dot, dm)
    else:
        # A thin frame around the sphere: the "picture".
        fr = squircle_mask(x, y, 0.5, 0.5, 0.345, 6) - squircle_mask(x, y, 0.5, 0.5, 0.335, 6)
        img = over(img, np.array([0.85, 0.95, 0.95]), np.clip(fr, 0, 1) * 0.6)

    rgba = np.concatenate([np.clip(img, 0, 1), alpha[..., None]], -1)
    # Un-premultiply where the shadow is semi-transparent.
    out = rgba.copy()
    a = np.maximum(out[..., 3:4], 1e-6)
    out[..., :3] = np.where(out[..., 3:4] > 0, out[..., :3] / np.maximum(a, 1e-6) * np.minimum(a, 1), 0)
    return Image.fromarray((out * 255 + 0.5).astype(np.uint8), 'RGBA')


def main():
    variant, outdir = sys.argv[1], sys.argv[2]
    os.makedirs(outdir, exist_ok=True)
    big = render(variant)
    # 180: the site's icon for phones' home screens.
    sizes = [1024, 512, 256, 180, 128, 64, 32, 16]
    for s in sizes:
        big.resize((s, s), Image.LANCZOS).save(os.path.join(outdir, f'icon_{s}.png'))
    big.resize((256, 256), Image.LANCZOS).save(
        os.path.join(outdir, 'pixtorium.ico'), sizes=[(s, s) for s in [256, 128, 64, 32, 16]])


if __name__ == '__main__':
    main()
