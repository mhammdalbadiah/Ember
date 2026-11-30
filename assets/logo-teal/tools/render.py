#!/usr/bin/env python3
"""Export the teal Ember charcoal logo from its 64x64 text grid.

Usage: python3 render.py   (reads ../coal*.txt, writes next to them)
One character per pixel; see PALETTE. Every output pixel is a palette
colour or transparent: nearest-neighbour scaling only, no anti-aliasing.
"""
import os, sys
from collections import Counter
from PIL import Image

def hx(s):
    return tuple(int(s[i:i + 2], 16) for i in (1, 3, 5))

PALETTE = {
    '.': None,
    'k': hx('#050A0C'),  # coal outline
    'a': hx('#10191C'),  # coal dark
    'b': hx('#1C2A2F'),  # coal mid
    'c': hx('#2C3E44'),  # coal light (top facets)
    'd': hx('#45606A'),  # coal rim highlight
    '1': hx('#063A40'),  # deep teal (halo, seams)
    '2': hx('#0A7A7E'),  # teal
    '3': hx('#12BDB4'),  # turquoise
    '4': hx('#4FF0E2'),  # bright turquoise
    '5': hx('#B4FFF8'),  # pale cyan
    '6': hx('#F2FFFE'),  # white-cyan core
}
# brightness priority used when shrinking the grid for tiny icons
PRIORITY = '.1kabcd23456'

def load(path):
    rows = [l.rstrip('\n') for l in open(path) if l.strip()]
    assert all(len(r) == len(rows) for r in rows), 'grid must be square'
    assert all(ch in PALETTE for r in rows for ch in r), 'unknown pixel'
    return rows

def to_image(rows, bg=None):
    n = len(rows)
    img = Image.new('RGBA', (n, n), bg + (255,) if bg else (0, 0, 0, 0))
    for y, r in enumerate(rows):
        for x, ch in enumerate(r):
            if PALETTE[ch]:
                img.putpixel((x, y), PALETTE[ch] + (255,))
    return img

def shrink(rows, f):
    """Downsample by an integer factor with a palette-preserving vote.

    Each f x f block takes its most common colour, but a glow pixel wins
    ties and any block with 2+ bright pixels keeps its brightest, so
    the embers stay lit instead of turning to coal.
    """
    n = len(rows) // f
    out = []
    for by in range(n):
        line = ''
        for bx in range(n):
            block = [rows[by * f + j][bx * f + i] for j in range(f) for i in range(f)]
            c = Counter(block)
            bright = [ch for ch in block if ch in '3456']
            if len(bright) >= max(2, f * f // 4):
                line += max(bright, key=PRIORITY.index)
            else:
                line += max(c, key=lambda ch: (c[ch], PRIORITY.index(ch)))
        out.append(line)
    return out

def to_svg(rows, bg=None):
    n = len(rows)
    h = lambda c: '#%02X%02X%02X' % c
    out = [f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {n} {n}" '
           f'width="512" height="512" shape-rendering="crispEdges">']
    if bg:
        out.append(f'  <rect width="{n}" height="{n}" fill="{h(bg)}"/>')
    for y, r in enumerate(rows):
        x = 0
        while x < n:
            ch, run = r[x], 1
            while x + run < n and r[x + run] == ch:
                run += 1
            if PALETTE[ch]:
                out.append(f'  <rect x="{x}" y="{y}" width="{run}" height="1" fill="{h(PALETTE[ch])}"/>')
            x += run
    out.append('</svg>')
    return '\n'.join(out) + '\n'

def main():
    root = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')
    grids = {n: load(os.path.join(root, f)) for n, f in
             ((64, 'coal.txt'), (32, 'coal-32.txt'), (16, 'coal-16.txt'))}
    pngdir = os.path.join(root, 'png')
    os.makedirs(pngdir, exist_ok=True)
    for name, bg in (('coal', None), ('coal-black', (0, 0, 0))):
        # 16 and 32 use their own simplified grids; 64+ upscale the full pile
        to_image(grids[16], bg).save(os.path.join(pngdir, f'{name}-16.png'))
        to_image(grids[32], bg).save(os.path.join(pngdir, f'{name}-32.png'))
        big = to_image(grids[64], bg)
        for s in (64, 128, 256, 512, 1024):
            big.resize((s, s), Image.NEAREST).save(os.path.join(pngdir, f'{name}-{s}.png'))
    big = to_image(grids[64])
    frames = [to_image(grids[16]), to_image(grids[32]), big,
              big.resize((128, 128), Image.NEAREST), big.resize((256, 256), Image.NEAREST)]
    frames[-1].save(os.path.join(root, 'favicon.ico'), format='ICO',
                    sizes=[f.size for f in frames], append_images=frames[:-1])
    for name, rows, bg in (('coal.svg', grids[64], None), ('coal-black.svg', grids[64], (0, 0, 0)),
                           ('coal-icon.svg', grids[32], None)):
        with open(os.path.join(root, name), 'w') as f:
            f.write(to_svg(rows, bg))

if __name__ == '__main__':
    main()
