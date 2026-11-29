"""Charts of `examples/scale.rs measure`: cost per phase against city size.

uv run --with matplotlib --with numpy python crates/sim/examples/plot_scale.py \
    out.png "title" after.csv [before.csv]

Each CSV argument may also be a directory: every measure.csv below it is read.
One panel per metric (tick, midnight step, one road edit, previewing a long
street, load), the total as a thick line and the largest phases as thin ones;
with a `before` file its totals are drawn dashed in grey.
"""

import csv
import os
import sys
from collections import defaultdict

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt  # noqa: E402

PANELS = [
    ("tick", "a tick (06:00-08:00 mean)", {
        "step.traffic": "traffic", "traffic.drive": "  cars moving", "step.households": "households and days",
        "step.walk": "people on foot", "step.stats": "HUD statistics", "traffic.loads": "segment loads",
    }),
    ("midnight", "the step at midnight", {
        "traffic.drive": "cars moving", "step.end_of_day": "the day's books", "step.households": "households",
        "step.growth": "growth checks",
    }),
    ("edit", "one road edit (apply + next step's extra)", {
        "roads.walk_reroute": "walkers re-routed", "roads.walk_net": "walking network", "roads.cache": "road caches",
        "blocks.sync": "zoning blocks", "roads.reanchor_cars": "cars re-anchored", "roads.junctions": "junctions",
        "edit.execute": "the command itself",
    }),
    ("preview_long", "previewing a 100-cell street", {"preview.plan": "plan"}),
    ("load", "loading the save", {
        "load.decode": "decode", "load.check": "checks", "load.faces": "block faces", "load.cache": "caches",
        "load.walking": "walkers", "load.junctions": "junctions",
    }),
]


def read(path):
    files = []
    if os.path.isdir(path):
        for root, _, names in os.walk(path):
            files += [os.path.join(root, n) for n in names if n == "measure.csv"]
    else:
        files = [path]
    data = defaultdict(lambda: defaultdict(dict))  # metric -> phase -> pop -> us
    for f in files:
        with open(f) as fh:
            for r in csv.DictReader(fh):
                data[r["metric"]][r["phase"]][int(r["population"])] = float(r["us"])
    return data


def main():
    out, title, after = sys.argv[1], sys.argv[2], read(sys.argv[3])
    before = read(sys.argv[4]) if len(sys.argv) > 4 else None
    fig, axes = plt.subplots(1, len(PANELS), figsize=(4.2 * len(PANELS), 4.6))
    colours = ["#d1495b", "#edae49", "#00798c", "#30638e", "#8f2d56", "#66a182", "#7d5ba6"]
    for ax, (metric, label, phases) in zip(axes, PANELS):
        if before and metric in before:
            t = before[metric]["total"]
            xs = sorted(t)
            ax.plot([x / 1000 for x in xs], [t[x] / 1000 for x in xs], "--", color="#888", lw=2, label="before")
        if metric in after:
            t = after[metric]["total"]
            xs = sorted(t)
            ax.plot([x / 1000 for x in xs], [t[x] / 1000 for x in xs], "-o", color="#222", lw=2.5, ms=4,
                    label="total" if not before else "after")
            for (key, name), c in zip(phases.items(), colours):
                p = after[metric].get(key)
                if not p:
                    continue
                xs = sorted(p)
                ax.plot([x / 1000 for x in xs], [p[x] / 1000 for x in xs], "-", color=c, lw=1.3, label=name)
        ax.set_title(label, fontsize=10)
        ax.set_xlabel("residents (thousands)")
        ax.set_ylabel("ms")
        ax.set_ylim(bottom=0)
        ax.grid(alpha=0.3)
        ax.legend(fontsize=7, loc="upper left")
    fig.suptitle(title, fontsize=12)
    fig.tight_layout()
    fig.savefig(out, dpi=110)


if __name__ == "__main__":
    main()
