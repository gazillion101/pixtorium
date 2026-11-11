#!/usr/bin/env python3
"""F-31 (#639): what an HDR gain-map JPEG says, to compare a file made by
another program (an iPhone, a Pixel) with one Pixtorium writes.

  scripts/gainmap_dump.py FILE.jpg

Lists the segments of the first picture, the MPF index (where the second
picture is), then the gain map picture's segments, its XMP (Google's `hdrgm`
description) and its ISO 21496-1 metadata, field by field. Standard library
only."""
import re
import struct
import sys

ISO_NS = b'urn:iso:std:iso:ts:21496:-1\0'


def segments(j):
    i, out = 2, []
    while i + 4 <= len(j) and j[i] == 0xFF:
        m = j[i + 1]
        if m == 0xDA:
            break
        n = struct.unpack('>H', j[i + 2:i + 4])[0]
        out.append((i, m, j[i + 4:i + 2 + n]))
        i += 2 + n
    return out


def describe(m, body):
    if m == 0xE1 and body.startswith(b'http://ns.adobe.com/xap/1.0/\0'):
        return 'XMP, %d bytes' % len(body)
    if m == 0xE1 and body.startswith(b'Exif\0\0'):
        return 'EXIF, %d bytes' % len(body)
    if m == 0xE2 and body.startswith(b'MPF\0'):
        return 'MPF index'
    if m == 0xE2 and body.startswith(ISO_NS):
        return 'ISO 21496-1, %d bytes after the namespace' % (len(body) - len(ISO_NS))
    if m == 0xE2 and body.startswith(b'ICC_PROFILE'):
        return 'ICC profile, %d bytes' % len(body)
    return 'APP/other %s' % body[:16]


def mpf_images(b):
    at = b.find(b'MPF\0')
    if at < 0:
        return []
    tiff = at + 4
    le = b[tiff:tiff + 2] == b'II'
    e = '<' if le else '>'
    ifd = struct.unpack(e + 'I', b[tiff + 4:tiff + 8])[0]
    n = struct.unpack(e + 'H', b[tiff + ifd:tiff + ifd + 2])[0]
    tags = {}
    for k in range(n):
        tag, typ, cnt, val = struct.unpack(e + 'HHII', b[tiff + ifd + 2 + k * 12:tiff + ifd + 14 + k * 12])
        tags[tag] = (typ, cnt, val)
    count = tags.get(0xB001, (0, 0, 0))[2]
    off = tags.get(0xB002, (0, 0, 0))[2]
    out = []
    for k in range(count):
        attr, size, start = struct.unpack(e + 'III', b[tiff + off + 16 * k:tiff + off + 16 * k + 12])
        out.append((attr, size, 0 if k == 0 else tiff + start))
    return out


def iso_fields(meta):
    mv, wv, flags = struct.unpack('>HHB', meta[:5])
    f = lambda o, signed=False: (lambda n, d: (n / d if d else float('nan')))(*struct.unpack('>iI' if signed else '>II', meta[o:o + 8]))
    out = {'min_version': mv, 'writer_version': wv, 'flags': hex(flags),
           'multichannel': bool(flags & 0x80), 'use_base_colour_space': bool(flags & 0x40)}
    out['base_hdr_headroom'] = f(5)
    out['alternate_hdr_headroom'] = f(13)
    o = 21
    for c in range(3 if flags & 0x80 else 1):
        out[f'ch{c}'] = {'gain_min': f(o, True), 'gain_max': f(o + 8, True), 'gamma': f(o + 16),
                        'base_offset': f(o + 24, True), 'alternate_offset': f(o + 32, True)}
        o += 40
    return out


def main(path):
    b = open(path, 'rb').read()
    print(path, len(b), 'bytes')
    print('first picture:')
    for at, m, body in segments(b):
        print('  @%-6d FF%02X %-6d %s' % (at, m, len(body), describe(m, body)))
    imgs = mpf_images(b)
    print('MPF images:', [(hex(a), s, st) for a, s, st in imgs])
    for k, (attr, size, start) in enumerate(imgs[1:], 1):
        j = b[start:start + size]
        print(f'picture {k + 1} at {start}, {size} bytes, starts', j[:4].hex())
        for at, m, body in segments(j):
            print('  @%-6d FF%02X %-6d %s' % (at, m, len(body), describe(m, body)))
            if m == 0xE1 and body.startswith(b'http://ns.adobe.com/xap/1.0/\0'):
                x = body.decode('latin1')
                print('    hdrgm:', dict(re.findall(r'hdrgm:(\w+)="([^"]*)"', x)))
                print('    apple:', re.findall(r'(HDRGainMap\w*|apdi:\w+)', x)[:6])
            if m == 0xE2 and body.startswith(ISO_NS):
                try:
                    print('    iso:', iso_fields(body[len(ISO_NS):]))
                except Exception as e:  # a short or odd block
                    print('    iso: unreadable', e, body[len(ISO_NS):][:40].hex())
    prim_iso = [body for _, m, body in segments(b) if m == 0xE2 and body.startswith(ISO_NS)]
    for body in prim_iso:
        print('first picture ISO block:', body[len(ISO_NS):].hex())


if __name__ == '__main__':
    main(sys.argv[1])
