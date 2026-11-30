# Ember logo, teal charcoal variant (جمر)

A 64x64 pixel-art pile of charcoal briquettes in a 16-bit style, based on the
reference photo: hexagonal ends facing out on the top and bottom layers, a
long log lying across the middle. The coal burns teal: hot ends go white-cyan
to turquoise to teal to black coal, the gaps between pieces glow, turquoise
flames rise from between the top pieces, and a 1px deep-teal halo traces the
outline. Flat colours only, no anti-aliasing.

| Char | Colour | Role |
|---|---|---|
| `k` | `#050A0C` | coal outline |
| `a` | `#10191C` | coal dark |
| `b` | `#1C2A2F` | coal mid |
| `c` | `#2C3E44` | coal light (top faces) |
| `d` | `#45606A` | coal rim highlight |
| `1` | `#063A40` | deep teal (halo, seams) |
| `2` | `#0A7A7E` | teal |
| `3` | `#12BDB4` | turquoise |
| `4` | `#4FF0E2` | bright turquoise |
| `5` | `#B4FFF8` | pale cyan |
| `6` | `#F2FFFE` | white-cyan core |
| `.` | transparent | background |

## Files

- `coal.txt` is the full 64x64 grid, one character per pixel.
- `coal-32.txt` is a simplified three-piece icon for 32px (taskbar, tabs),
  since the full pile turns to noise when halved. `coal-16.txt` is its 16px
  reduction for favicons.
- `png/coal-<size>.png` (transparent) and `png/coal-black-<size>.png`.
  16 and 32 come from the small grids; 64 to 1024 are nearest-neighbour
  upscales of the full pile.
- `coal.svg`, `coal-black.svg` (full pile) and `coal-icon.svg` (32px icon).
- `favicon.ico` holds 16, 32, 64, 128 and 256 px frames.

## Regenerating

```sh
python3 tools/coal_gen.py > coal.txt              # full pile
python3 tools/coal_gen.py --small > coal-32.txt   # icon cut
python3 tools/render.py                           # PNG / SVG / ICO from the grids
python3 tools/preview.py sheet.png                # contact sheet at icon sizes
```

The grids can also be edited by hand; `render.py` only reads the `.txt` files.
`coal-16.txt` is not regenerated automatically, so update it after changing
`coal-32.txt`.
