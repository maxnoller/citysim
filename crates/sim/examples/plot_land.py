"""Maps of the fields a `land dump` wrote.

uv run --with matplotlib --with numpy python crates/sim/examples/plot_land.py STEM out.png [title]

STEM is OUT_DIR/SCENARIO (the files STEM_cells.csv, STEM_buildings.csv, STEM_meta.csv).
"""

import csv
import math
import sys

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt
import numpy as np

stem, out = sys.argv[1], sys.argv[2]
title = sys.argv[3] if len(sys.argv) > 3 else stem

rows = list(csv.DictReader(open(stem + "_cells.csv")))
meta = next(csv.DictReader(open(stem + "_meta.csv")))
cell = float(meta["field_m"])
xs = [int(r["x"]) for r in rows]
ys = [int(r["y"]) for r in rows]
n = max(max(xs), max(ys)) + 1


def grid(name):
    g = np.full((n, n), np.nan)
    for r in rows:
        g[int(r["y"]), int(r["x"])] = float(r[name])
    return g


blds = list(csv.DictReader(open(stem + "_buildings.csv")))
layers = [("AirDay", "Air (the day's)", "YlOrBr", 0, 60), ("NoiseDay", "Noise dB(A)", "magma", 35, 80),
          ("Value", "Land value", "viridis", 0, 1), ("Ground", "Ground", "copper_r", 0, 30)]
fig, axes = plt.subplots(1, 4, figsize=(24, 6.5))
xs_b = np.array([float(b["x"]) for b in blds]) / cell
ys_b = np.array([float(b["y"]) for b in blds]) / cell
lo = (min(xs_b.min(), 0) - 8, ys_b.min() - 8) if len(blds) else (0, 0)
hi = (xs_b.max() + 8, ys_b.max() + 8) if len(blds) else (n, n)
for ax, (name, label, cmap, vmin, vmax) in zip(axes, layers):
    g = grid(name)
    im = ax.imshow(g, origin="lower", cmap=cmap, vmin=vmin, vmax=vmax, interpolation="nearest")
    ax.scatter(xs_b, ys_b, s=1.5, c="white", alpha=0.35, linewidths=0)
    ax.set_xlim(lo[0], hi[0])
    ax.set_ylim(lo[1], hi[1])
    ax.set_title(label)
    fig.colorbar(im, ax=ax, shrink=0.8)
th = float(meta["wind_toward_rad"])
axes[0].annotate("", xy=(lo[0] + 14 + 8 * math.cos(th), lo[1] + 14 + 8 * math.sin(th)),
                 xytext=(lo[0] + 14, lo[1] + 14), arrowprops=dict(arrowstyle="->", color="black", lw=2))
fig.suptitle(f"{title} (pop {meta['population']}, wind {float(meta['wind_speed']):.1f} m/s)")
fig.tight_layout()
fig.savefig(out, dpi=80)
