# Ember logo (جمر)

32x32 pixel-art ember/flame in an 8-bit style. Flat pixels only: no
anti-aliasing and no gradients. Every exported pixel is one of the seven
palette colours below, or transparent/black.

| Char | Colour | Role |
|---|---|---|
| `W` | `#FFF8DC` | white-hot core |
| `Y` | `#FFED4A` | yellow |
| `G` | `#FFD700` | gold |
| `O` | `#FF6B2B` | orange |
| `R` | `#FF4500` | red-orange |
| `D` | `#CC3300` | deep red |
| `C` | `#3D1A00` | dark coal outline |
| `.` | transparent | background |

## Files

- `ember.txt` is the 32x32 source grid, one character per pixel. Edit this.
- `ember-16.txt` is a hand-drawn 16x16 version for favicons and tiny UI,
  since halving the 32px art would drop pixels.
- `png/ember-<size>.png` has a transparent background; `png/ember-black-<size>.png`
  sits on black. Sizes 16 to 1024, all nearest-neighbour upscales.
- `ember.svg` / `ember-black.svg` are crisp vector versions built from rects.
- `favicon.ico` holds 16, 32, 64, 128 and 256 px frames.

## Regenerating

```sh
pip install pillow
python3 tools/render.py              # rebuild png/, svg and ico from the grids
python3 tools/preview.py sheet.png   # contact sheet at several sizes
python3 tools/ember_gen.py           # print the procedural draft the grid started from
```

Browser favicon:

```html
<link rel="icon" href="/favicon.ico" sizes="any">
<link rel="icon" href="/ember.svg" type="image/svg+xml">
```
