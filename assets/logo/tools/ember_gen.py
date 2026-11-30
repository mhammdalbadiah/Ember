#!/usr/bin/env python3
"""Draft the Ember flame grid from a silhouette.

The silhouette is a list of filled spans per row. Colour bands come from the
4-connected distance to the outside edge, weighted so heat pools low in the
body like a coal bed. Prints a 32x32 character grid. The hand-tuned result
in ../ember.txt is the source of truth for every export (see render.py).
"""
N = 32
BANDS = ['D', 'R', 'O', 'G', 'Y', 'W']
RADII = (12.0, 9.6, 6.6, 4.6, 2.7)  # radius under which band k+1 is allowed

SPANS = {
    1: [(19, 19)], 2: [(18, 19)], 3: [(18, 19)], 4: [(17, 19)],
    5: [(17, 20)], 6: [(16, 20)], 7: [(16, 21)],
    8: [(7, 7), (15, 21)], 9: [(7, 8), (15, 22)], 10: [(7, 8), (14, 22)],
    11: [(7, 9), (13, 22), (26, 26)], 12: [(6, 9), (12, 22), (25, 26)],
    13: [(6, 10), (12, 23), (25, 26)], 14: [(6, 11), (12, 23), (24, 26)],
    15: [(6, 26)], 16: [(5, 26)], 17: [(5, 27)], 18: [(5, 27)],
    19: [(4, 27)], 20: [(4, 28)], 21: [(4, 28)], 22: [(4, 28)],
    23: [(4, 28)], 24: [(4, 28)], 25: [(5, 27)], 26: [(5, 27)],
    27: [(6, 26)], 28: [(7, 25)], 29: [(9, 23)], 30: [(11, 21)],
}

def mask():
    m = [[False] * N for _ in range(N)]
    for j, spans in SPANS.items():
        for l, r in spans:
            for i in range(l, r + 1):
                m[j][i] = True
    return m

def build(thresholds=(1.5, 2.5, 3.5, 4.6, 6.0), core=(16.5, 23.0), lift_k=0.4):
    m = mask()
    d = [[0 if not m[j][i] else 99 for i in range(N)] for j in range(N)]
    for _ in range(N):
        for j in range(N):
            for i in range(N):
                if m[j][i]:
                    nb = [d[b][a] if 0 <= a < N and 0 <= b < N else 0
                          for a, b in ((i-1, j), (i+1, j), (i, j-1), (i, j+1))]
                    d[j][i] = min(d[j][i], min(nb) + 1)
    g = [['.'] * N for _ in range(N)]
    for j in range(N):
        for i in range(N):
            if not m[j][i]:
                continue
            if d[j][i] == 1:
                g[j][i] = 'C'
                continue
            lift = max(0.0, core[1] - (j + .5)) / 18.0
            h = (d[j][i] - 1) * (1.0 - lift_k * lift)
            k_edge = sum(h >= t for t in thresholds)
            # radial cap: a teardrop-shaped hot spot, taller above the core
            dx = (i + .5) - core[0]
            dy = (j + .5) - core[1]
            dy /= 2.1 if dy < 0 else 0.9
            r = (dx * dx + dy * dy) ** 0.5
            k_core = sum(r < t for t in RADII)
            g[j][i] = BANDS[min(k_edge, k_core)]
    return g

if __name__ == '__main__':
    print('\n'.join(''.join(r) for r in build()))
