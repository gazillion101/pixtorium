#!/usr/bin/env python3
"""Cuts a perspective view out of a Radiance .hdr panorama (an
equirectangular HDRI) for the HDR sample (examples/hdr_sample.rs).

  python3 scripts/hdr_view.py PANORAMA.hdr OUT YAW PITCH FOV WIDTH HEIGHT WHITE_PERCENTILE

Writes OUT.npy, linear float32 light scaled so the given percentile of the
view's luminance is 1.0 (the picture's white), and OUT.png, a preview.
Needs numpy and Pillow.
"""
import sys

import numpy as np
from PIL import Image

LUM = np.array([0.2126, 0.7152, 0.0722], np.float32)


def read_hdr(path):
    """A run-length encoded Radiance picture, as linear float32 RGB."""
    with open(path, 'rb') as f:
        while f.readline().strip():
            pass
        dims = f.readline().split()
        h, w = int(dims[1]), int(dims[3])
        data = np.frombuffer(f.read(), np.uint8)
    out = np.zeros((h, w, 4), np.uint8)
    p = 0
    for y in range(h):
        p += 4  # the scanline's marker: 2, 2, width
        for c in range(4):
            x, row = 0, out[y, :, c]
            while x < w:
                n = int(data[p])
                p += 1
                if n > 128:
                    n -= 128
                    row[x:x + n] = data[p]
                    p += 1
                else:
                    row[x:x + n] = data[p:p + n]
                    p += n
                x += n
    e = out[..., 3].astype(np.int32)
    scale = np.where(e > 0, np.ldexp(1.0, e - 136), 0.0).astype(np.float32)
    return out[..., :3].astype(np.float32) * scale[..., None]


def view(pano, yaw, pitch, fov, w, h):
    """A pinhole camera's view, bilinear from the panorama."""
    ph, pw, _ = pano.shape
    f = (w / 2) / np.tan(np.radians(fov) / 2)
    xs, ys = np.meshgrid(np.arange(w) - w / 2 + 0.5, np.arange(h) - h / 2 + 0.5)
    d = np.stack([xs, -ys, np.full_like(xs, f)], -1)
    d /= np.linalg.norm(d, axis=-1, keepdims=True)
    cp, sp = np.cos(np.radians(pitch)), np.sin(np.radians(pitch))
    y2 = d[..., 1] * cp + d[..., 2] * sp
    z2 = -d[..., 1] * sp + d[..., 2] * cp
    lon = np.arctan2(d[..., 0], z2) + np.radians(yaw)
    lat = np.arcsin(np.clip(y2, -1, 1))
    u = ((lon / (2 * np.pi) + 0.5) % 1) * pw
    v = (0.5 - lat / np.pi) * ph
    x0 = np.floor(u).astype(int) % pw
    y0 = np.clip(np.floor(v).astype(int), 0, ph - 1)
    x1, y1 = (x0 + 1) % pw, np.clip(y0 + 1, 0, ph - 1)
    fx, fy = (u - np.floor(u))[..., None], (v - np.floor(v))[..., None]
    return (pano[y0, x0] * (1 - fx) * (1 - fy) + pano[y0, x1] * fx * (1 - fy)
            + pano[y1, x0] * (1 - fx) * fy + pano[y1, x1] * fx * fy).astype(np.float32)


def main():
    src, out = sys.argv[1], sys.argv[2]
    yaw, pitch, fov = map(float, sys.argv[3:6])
    w, h, pct = int(sys.argv[6]), int(sys.argv[7]), float(sys.argv[8])
    v = view(read_hdr(src), yaw, pitch, fov, w, h)
    v /= np.percentile(v @ LUM, pct)
    lum = v @ LUM
    print(f'{out}: median {np.median(lum):.2f}, {100 * (lum > 1).mean():.0f}% above white, '
          f'99.9th percentile {np.percentile(lum, 99.9):.0f} times white')
    np.save(out + '.npy', v)
    t = v / (1 + v / 8)
    Image.fromarray((np.clip(t, 0, 1) ** (1 / 2.2) * 255).astype(np.uint8)).save(out + '.png')


if __name__ == '__main__':
    main()
