#!/usr/bin/env python3
"""Contact sheet: 16/32/64/128/256 px on black, white and slate. Usage: preview.py out.png [grid]"""
import os, sys
sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from PIL import Image
from render import load, to_image, shrink

root = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')
grid = sys.argv[2] if len(sys.argv) > 2 else os.path.join(root, 'coal.txt')
rows = load(grid)
sp = os.path.join(root, 'coal-32.txt')
r32 = load(sp) if os.path.exists(sp) and len(sys.argv) <= 2 else shrink(rows, 2)
r16 = os.path.join(root, 'coal-16.txt')
r16 = load(r16) if os.path.exists(r16) and len(sys.argv) <= 2 else shrink(r32, 2)
imgs = {16: to_image(r16), 32: to_image(r32)}
big = to_image(rows)
sizes, pad = [16, 32, 64, 128, 256], 24
bgs = [(0, 0, 0), (255, 255, 255), (40, 44, 52)]
W = sum(sizes) + pad * (len(sizes) + 1)
sheet = Image.new('RGB', (W, (256 + pad) * 3 + pad))
for bi, bg in enumerate(bgs):
    y0 = pad // 2 + bi * (256 + pad)
    sheet.paste(Image.new('RGB', (W, 256 + pad), bg), (0, y0 - pad // 2))
    x = pad
    for s in sizes:
        img = imgs.get(s) or big.resize((s, s), Image.NEAREST)
        sheet.paste(img, (x, y0 + 128 - s // 2), img)
        x += s + pad
sheet.save(sys.argv[1])
