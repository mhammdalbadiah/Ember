#!/usr/bin/env python3
"""Contact sheet of the logo at 16/32/64/128/256 px on black, white and slate.

Usage: python3 preview.py out.png
"""
import os, sys
from PIL import Image
sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from render import load, to_image

root = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')
big = to_image(load(os.path.join(root, 'ember.txt')))
small = to_image(load(os.path.join(root, 'ember-16.txt')))
sizes = [16, 32, 64, 128, 256]
bgs = [(0, 0, 0), (255, 255, 255), (40, 44, 52)]
pad = 24
W = sum(sizes) + pad * (len(sizes) + 1)
H = (256 + pad) * len(bgs) + pad
sheet = Image.new('RGB', (W, H))
for bi, bg in enumerate(bgs):
    y0 = pad // 2 + bi * (256 + pad)
    sheet.paste(Image.new('RGB', (W, 256 + pad), bg), (0, y0 - pad // 2))
    x = pad
    for s in sizes:
        img = small if s == 16 else big.resize((s, s), Image.NEAREST)
        sheet.paste(img, (x, y0 + 128 - s // 2), img)
        x += s + pad
sheet.save(sys.argv[1])
