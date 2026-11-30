#!/usr/bin/env python3
"""Build the 64x64 teal-ember charcoal pile as a character grid.

The pile copies the layout of the reference photo in simplified form:
hexagonal briquettes with their ends facing the viewer on the bottom and top
layers, and long logs lying crosswise in the middle. Burning ends glow
white-cyan -> turquoise -> teal -> coal, the gaps glow teal, small turquoise
flames rise from between the top pieces, and a dithered cyan halo traces the
outside edge.

Prints the grid to stdout. render.py turns a grid into PNG/SVG/ICO.
"""
import math

N = 64  # reset by build() for the small layout
# Palette characters (colours are defined in render.py)
OUT, C1, C2, C3, C4 = 'k', 'a', 'b', 'c', 'd'      # coal: outline, dark, mid, light, rim
T0, T1, T2, T3, T4, T5 = '1', '2', '3', '4', '5', '6'  # glow: deep teal ... white-cyan
GLOW = [C1, T1, T2, T3, T4, T5]

grid, owner = [], []   # owner: which piece painted each pixel

def reset(n):
    global N
    N = n
    grid[:] = [['.'] * n for _ in range(n)]
    owner[:] = [[-1] * n for _ in range(n)]
_next_id = [0]

def new_id():
    _next_id[0] += 1
    return _next_id[0]

def noise(x, y, s=0):
    """Deterministic hash noise in [0, 1)."""
    h = (x * 374761393 + y * 668265263 + s * 2147483647) & 0xFFFFFFFF
    h = (h ^ (h >> 13)) * 1274126177 & 0xFFFFFFFF
    return ((h ^ (h >> 16)) & 0xFFFF) / 65536.0

def put(x, y, ch, pid):
    if 0 <= x < N and 0 <= y < N:
        grid[y][x] = ch
        owner[y][x] = pid

def hexd(x, y, cx, cy, rx, ry):
    """Normalised distance for a flat-top hexagon (1.0 on the edge)."""
    u, v = abs(x - cx) / rx, abs(y - cy) / ry
    return max(v, u + v * 0.5)

def coal_tex(x, y, base, seed):
    n = noise(x, y, seed)
    if n < 0.06:
        return C1 if base != C1 else OUT
    if n > 0.95:
        return C3 if base != C3 else C4
    return base

def outline(pid):
    """Turn the outer ring of a piece into outline pixels."""
    edge = []
    for y in range(N):
        for x in range(N):
            if owner[y][x] != pid:
                continue
            for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)):
                a, b = x + dx, y + dy
                if not (0 <= a < N and 0 <= b < N) or owner[b][a] != pid:
                    edge.append((x, y))
                    break
    for x, y in edge:
        grid[y][x] = OUT

def end_log(cx, cy, rx=6.6, ry=5.6, depth=4, heat=1.0, seed=0):
    """A briquette pointing at the viewer: extruded hex + glowing end face."""
    pid = new_id()
    # extrusion toward the back (up-right)
    for t in range(depth, 0, -1):
        ox, oy = t, -t
        for y in range(N):
            for x in range(N):
                if hexd(x + .5, y + .5, cx + ox, cy + oy, rx, ry) <= 1:
                    top = (y + .5) < cy - ry + oy + 1.5 or (y + .5) < cy - ry * 0.4 and (x + .5) < cx + ox
                    put(x, y, coal_tex(x, y, C3 if top else C2, seed + 7), pid)
    # end face
    for y in range(N):
        for x in range(N):
            d = hexd(x + .5, y + .5, cx, cy, rx, ry)
            if d > 1:
                continue
            # glow pools a little low and toward the centre
            g = 1 - d / (0.78 * heat + 1e-6)
            if g <= 0:
                # bevelled rim: lit from the upper left
                lit = (x + .5 - cx) + (y + .5 - cy) < 0
                ch = coal_tex(x, y, (C3 if lit else C1) if d > 0.8 else C2, seed)
            else:
                k = min(5, 1 + int(g ** 0.6 * 5.0))
                # flecks of unburnt coal break up the outer glow bands
                if k == 1 and noise(x, y, seed + 9) < 0.35:
                    k -= 1
                ch = GLOW[k] if k > 0 else C2
            put(x, y, ch, pid)
    outline(pid)
    return pid

def long_log(x0, x1, ytop, h=11, heat=1.0, seed=0, cracks=()):
    """A briquette lying crosswise: three long facets + a hex end on the left."""
    pid = new_id()
    facets = [C3] * 3 + [C2] * 5 + [C1] * 3
    for y in range(ytop, ytop + h):
        r = y - ytop
        # chamfered corners of the hex profile
        inset = max(0, 2 - r) if r < 3 else max(0, r - (h - 3))
        for x in range(x0 + inset, x1 - inset + 1):
            put(x, y, coal_tex(x, y, facets[min(r, 10)], seed), pid)
    # glowing cracks running along the length
    for (cy, cxa, cxb) in cracks:
        for x in range(cxa, cxb + 1):
            y = ytop + cy + (1 if noise(x // 3, cy, seed) > 0.75 else 0)
            put(x, y, T2 if noise(x, y, seed + 3) > 0.35 else T1, pid)
            if noise(x, y, seed + 5) > 0.8:
                put(x, y, T3, pid)
    # left end face, foreshortened
    ecx, ecy = x0 + 3.5, ytop + h / 2
    for y in range(ytop, ytop + h):
        for x in range(x0, x0 + 8):
            d = hexd(x + .5, y + .5, ecx, ecy, 3.6, h / 2)
            if d <= 1 and owner[y][x] == pid:
                g = 1 - d / (0.8 * heat)
                put(x, y, GLOW[min(5, 1 + int(g * 5.2))] if g > 0 else C2, pid)
    outline(pid)
    return pid

def tongue(x, y, cx, base_y, height, width, lean=0.0, wave=0.0):
    t = (base_y - y) / height
    if not 0 <= t <= 1:
        return False
    w = width * (1 - t) ** 0.7 * min(1.0, (t + 0.1) / 0.25) ** 0.5
    off = lean * t ** 2.2 + wave * math.sin(t * math.pi * 1.4)
    return abs(x - cx - off) <= w

def fire(tongues):
    """One flame mass from several tongues, banded by distance to its edge so
    the hottest white-cyan sits low in the middle."""
    pid = new_id()
    m = [[any(tongue(x + .5, y + .5, *tg) for tg in tongues) for x in range(N)] for y in range(N)]
    d = [[99 if m[y][x] else 0 for x in range(N)] for y in range(N)]
    for _ in range(N):
        for y in range(N):
            for x in range(N):
                if m[y][x]:
                    nb = [d[b][a] if 0 <= a < N and 0 <= b < N else 0
                          for a, b in ((x-1, y), (x+1, y), (x, y-1), (x, y+1))]
                    d[y][x] = min(d[y][x], min(nb) + 1)
    for y in range(N):
        for x in range(N):
            if m[y][x]:
                lift = max(0.0, N * 0.34 - y) / (N * 0.22)   # cooler toward the tips
                h = d[y][x] * (1.0 - 0.2 * min(1.0, lift))
                k = 1 if h < 1.5 else 2 if h < 2.4 else 3 if h < 3.3 else 4 if h < 4.4 else 5
                put(x, y, GLOW[k], pid)
    return pid

def gap_glow():
    """Outline pixels squeezed between two pieces glow teal, like seams."""
    for y in range(1, N - 1):
        for x in range(1, N - 1):
            if grid[y][x] != OUT:
                continue
            ids = {owner[y + dy][x + dx] for dx in (-1, 0, 1) for dy in (-1, 0, 1)}
            ids.discard(-1)
            if len(ids) >= 2 and owner[y][x] in ids and all(
                    grid[y + dy][x + dx] != '.' for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1))):
                grid[y][x] = T1 if noise(x, y, 11) > 0.45 else T0

def halo():
    """1px solid teal halo plus a dithered second ring outside the pile."""
    filled = [[grid[y][x] != '.' for x in range(N)] for y in range(N)]
    def near(x, y, r):
        for dy in range(-r, r + 1):
            for dx in range(-r, r + 1):
                a, b = x + dx, y + dy
                if abs(dx) + abs(dy) <= r and 0 <= a < N and 0 <= b < N and filled[b][a]:
                    return True
        return False
    for y in range(N):
        for x in range(N):
            if filled[y][x]:
                continue
            if near(x, y, 1):
                grid[y][x] = T0

def build():
    """Full 64x64 pile: 3 ends on top, a long log across, 4 ends below."""
    reset(64)
    # flames sit behind the coal so they appear to rise out of the gaps
    fire([
        (25.0, 26, 23, 6.5, 3.0, -2.2),   # tall tongue, S-curve
        (38.5, 26, 19, 6.0, -1.0, 2.0),   # right tongue, curls back in
        (31.5, 26, 15, 8.0, 0.0, 0.8),    # body between them
        (15.0, 27, 12, 4.5, -2.0, 0.8),   # left lick
        (48.5, 27, 12, 4.5, 2.0, -0.8),   # right lick
    ])
    end_log(19.5, 27.5, heat=0.6, seed=1)
    end_log(31.5, 27.5, heat=1.0, seed=2)
    end_log(43.5, 27.5, heat=0.5, seed=3)
    long_log(9, 55, 33, heat=0.7, seed=4, cracks=[(5, 15, 24), (6, 33, 45)])
    end_log(12.5, 51.5, heat=0.5, seed=5)
    end_log(25.5, 51.5, heat=1.05, seed=6)
    end_log(38.5, 51.5, heat=0.8, seed=7)
    end_log(51.5, 51.5, heat=0.4, seed=8)
    gap_glow()
    halo()
    return grid

def build_small():
    """32x32 icon cut: the same idea with only three pieces so it survives
    favicon and taskbar sizes."""
    reset(32)
    fire([
        (15.5, 14, 14, 6.0, 1.5, -1.2),   # main tongue over the top piece
        (9.0, 20, 9, 3.5, -1.5, 0.0),     # licks from the gaps either side
        (23.5, 20, 9, 3.5, 1.5, 0.0),
    ])
    end_log(15.5, 14.5, rx=5.6, ry=4.6, depth=2, heat=1.0, seed=2)
    end_log(9.5, 24.5, rx=5.6, ry=4.6, depth=2, heat=0.75, seed=5)
    end_log(21.5, 24.5, rx=5.6, ry=4.6, depth=2, heat=1.0, seed=6)
    gap_glow()
    halo()
    return grid

if __name__ == '__main__':
    import sys
    g = build_small() if '--small' in sys.argv else build()
    print('\n'.join(''.join(r) for r in g))
