#!/usr/bin/env python3
"""Export the Ember logo from its text pixel grid.

Usage: python3 render.py [grid.txt] [outdir]
Each character in the grid is one pixel; see PALETTE for the legend.
Outputs flat, nearest-neighbour PNGs (no anti-aliasing), an SVG of rects,
and a multi-size favicon.ico.
"""
import os, sys
from PIL import Image

PALETTE = {
    '.': None,                 # transparent
    'W': (0xFF, 0xF8, 0xDC),   # white-hot core  #FFF8DC
    'Y': (0xFF, 0xED, 0x4A),   # yellow          #FFED4A
    'G': (0xFF, 0xD7, 0x00),   # gold            #FFD700
    'O': (0xFF, 0x6B, 0x2B),   # orange          #FF6B2B
    'R': (0xFF, 0x45, 0x00),   # red-orange      #FF4500
    'D': (0xCC, 0x33, 0x00),   # deep red        #CC3300
    'C': (0x3D, 0x1A, 0x00),   # dark coal       #3D1A00
}

def load(path):
    rows = [l.rstrip('\n') for l in open(path) if l.strip() and not l.startswith('#')]
    n = len(rows)
    assert all(len(r) == n for r in rows), 'grid must be square'
    for r in rows:
        for ch in r:
            assert ch in PALETTE, f'unknown pixel {ch!r}'
    return rows

def to_image(rows, bg=None):
    img = Image.new("RGBA", (len(rows), len(rows)), bg + (255,) if bg else (0, 0, 0, 0))
    for y, r in enumerate(rows):
        for x, ch in enumerate(r):
            c = PALETTE[ch]
            if c:
                img.putpixel((x, y), c + (255,))
    return img

def scaled(img, size):
    return img.resize((size, size), Image.NEAREST)

def to_svg(rows, bg=None):
    hexc = lambda c: '#%02X%02X%02X' % c
    out = ['<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32" '
           'width="512" height="512" shape-rendering="crispEdges">']
    if bg:
        out.append(f'  <rect width="32" height="32" fill="{hexc(bg)}"/>')
    for y, r in enumerate(rows):
        x = 0
        while x < 32:  # merge horizontal runs of the same colour
            ch = r[x]
            run = 1
            while x + run < 32 and r[x + run] == ch:
                run += 1
            if PALETTE[ch]:
                out.append(f'  <rect x="{x}" y="{y}" width="{run}" height="1" fill="{hexc(PALETTE[ch])}"/>')
            x += run
    out.append('</svg>')
    return '\n'.join(out) + '\n'

def main():
    here = os.path.dirname(os.path.abspath(__file__))
    root = os.path.join(here, '..')
    grid = sys.argv[1] if len(sys.argv) > 1 else os.path.join(root, 'ember.txt')
    outdir = sys.argv[2] if len(sys.argv) > 2 else root
    pngdir = os.path.join(outdir, 'png')
    os.makedirs(pngdir, exist_ok=True)

    rows = load(grid)
    base, black = to_image(rows), to_image(rows, bg=(0, 0, 0))
    for name, img in (('ember', base), ('ember-black', black)):
        for s in (32, 64, 128, 256, 512, 1024):
            scaled(img, s).save(os.path.join(pngdir, f'{name}-{s}.png'))

    # 16px uses its own hand-drawn grid: halving the 32px art would drop pixels
    small_grid = os.path.join(os.path.dirname(os.path.abspath(grid)), 'ember-16.txt')
    small_rows = load(small_grid)
    small = to_image(small_rows)
    small.save(os.path.join(pngdir, 'ember-16.png'))
    to_image(small_rows, bg=(0, 0, 0)).save(os.path.join(pngdir, 'ember-black-16.png'))

    frames = [small, base, scaled(base, 64), scaled(base, 128), scaled(base, 256)]
    frames[-1].save(os.path.join(outdir, 'favicon.ico'), format='ICO',
                    sizes=[f.size for f in frames], append_images=frames[:-1])
    with open(os.path.join(outdir, 'ember.svg'), 'w') as f:
        f.write(to_svg(rows))
    with open(os.path.join(outdir, 'ember-black.svg'), 'w') as f:
        f.write(to_svg(rows, bg=(0, 0, 0)))

if __name__ == '__main__':
    main()
