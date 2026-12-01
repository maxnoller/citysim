"""Mode shares and the standing targets from `headless --seeds N` runs (per-seed `<scenario>_seed<k>_days.csv`).

    uv run --with matplotlib --with numpy python crates/sim/examples/plot_transit.py DIR OUT.png [SCENARIO...]

Prints, per scenario (medians over seeds): the share of trips by mode on the last full day; in the band of
9,000-11,000 residents the delay factor (trip time over free flow) and the share of car trips given up; net income
a day at 10,000 and at the end, whether it rose; transit figures. Draws the mode shares as stacked bars.
"""

import csv
import glob
import os
import statistics as st
import sys

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt  # noqa: E402

MODES = [("by_car", "Car"), ("as_passenger", "Lift"), ("no_car", "Without a car"), ("on_foot", "On foot"),
         ("by_transit", "Bus")]
# Categorical slots 1-5 of the validated palette, in fixed order.
COLOURS = ["#257de0", "#f47230", "#00b894", "#f2a600", "#ee7fac"]


def num(v):
    try:
        return float(v)
    except (TypeError, ValueError):
        return 0.0


def seed_rows(d, sc):
    out = []
    for f in sorted(glob.glob(os.path.join(d, f"{sc}_seed*_days.csv"))):
        out.append(list(csv.DictReader(open(f))))
    return out


def summary(rows):
    full = rows[-2] if len(rows) >= 2 else rows[-1]
    total = sum(num(full.get(k, 0)) for k, _ in MODES) or 1.0
    shares = {k: num(full.get(k, 0)) / total for k, _ in MODES}
    band = [r for r in rows if 9000 <= num(r["population"]) <= 11000]
    delay = st.mean(num(r["delay_factor"]) for r in band) if band else float("nan")
    given = sum(num(r["given_up"]) for r in band) / max(1.0, sum(num(r["trips"]) for r in band)) if band else float(
        "nan")
    net = [num(r["income"]) - num(r["expenses"]) for r in rows]
    at10 = next((n for r, n in zip(rows, net) if num(r["population"]) >= 10000), float("nan"))
    end = net[-2] if len(net) >= 2 else net[-1]
    return {
        "shares": shares,
        "delay": delay,
        "given": given,
        "net10": at10,
        "net_end": end,
        "rising": end > at10,
        "pop": num(rows[-1]["population"]),
        "money": num(rows[-1]["money"]),
        "boardings": num(full.get("boardings", 0)),
        "fares": num(full.get("fares", 0)),
        "running": num(full.get("transit_running", 0)),
        "buses": num(full.get("buses", 0)),
        "gave_up": num(full.get("transit_gave_up", 0)),
        "unseen": num(full.get("unseen_mean", 0)),
        "parked_far": num(full.get("parked_far", 0)),
        "parked_gave_up": num(full.get("parked_gave_up", 0)),
    }


def med(xs):
    xs = [x for x in xs if x == x]
    return st.median(xs) if xs else float("nan")


def main():
    d, out = sys.argv[1], sys.argv[2]
    scs = sys.argv[3:] or ["hierarchy", "hierarchy_no_transit", "european", "european_no_transit", "streets",
                           "organic"]
    res = {}
    for sc in scs:
        rs = [summary(r) for r in seed_rows(d, sc) if r]
        if not rs:
            continue
        res[sc] = rs
        m = lambda k: med([r[k] for r in rs])  # noqa: E731
        shares = {k: med([r["shares"][k] for r in rs]) for k, _ in MODES}
        print(f"{sc} ({len(rs)} seeds): pop {m('pop'):.0f}, money ${m('money'):,.0f}; "
              f"delay at 9-11k {m('delay'):.2f}, given up {100 * m('given'):.2f} %; "
              f"net/day at 10k ${m('net10'):,.0f}, at the end ${m('net_end'):,.0f}, "
              f"rising in {sum(r['rising'] for r in rs)}/{len(rs)}")
        print("   modes " + ", ".join(f"{n} {100 * shares[k]:.1f} %" for k, n in MODES))
        print(f"   transit: {m('boardings'):.0f} boardings, fares ${m('fares'):,.0f}, running ${m('running'):,.0f}, "
              f"{m('buses'):.0f} buses, {m('gave_up'):.0f} gave up; cars out of sight {100 * m('unseen'):.1f} %, "
              f"parked far {m('parked_far'):.0f}, no space {m('parked_gave_up'):.0f}")
    names = {"hierarchy": "Avenue city, with lines", "hierarchy_no_transit": "Avenue city, no lines",
             "european": "European town, with lines", "european_no_transit": "European town, no lines",
             "streets": "Streets-only city", "organic": "Organic town"}
    order = [s for s in scs if s in res]
    fig, ax = plt.subplots(figsize=(11, 0.75 * len(order) + 1.6), dpi=150)
    for i, sc in enumerate(order):
        left = 0.0
        for (k, n), col in zip(MODES, COLOURS):
            v = 100 * med([r["shares"][k] for r in res[sc]])
            if v <= 0:
                continue
            ax.barh(i, v, left=left, color=col, edgecolor="white", linewidth=2, height=0.62,
                    label=n if i == 0 else None)
            if v >= 2.0:
                ax.text(left + v / 2, i, f"{v:.0f}%" if v >= 4 else f"{v:.1f}", ha="center", va="center",
                        fontsize=9, color="#1a1a1a")
            left += v
    ax.set_yticks(range(len(order)), [names.get(s, s) for s in order], fontsize=10, color="#1a1a1a")
    ax.invert_yaxis()
    ax.set_xlim(0, 100)
    ax.set_xlabel("Share of residents' trips on the last full day, median of seeds (%)", color="#555555")
    for sp in ("top", "right", "left"):
        ax.spines[sp].set_visible(False)
    ax.spines["bottom"].set_color("#cccccc")
    ax.tick_params(axis="x", colors="#555555")
    ax.tick_params(axis="y", length=0)
    handles, labels = ax.get_legend_handles_labels()
    seen = {}
    for h, lab in zip(handles, labels):
        seen.setdefault(lab, h)
    ax.legend(seen.values(), seen.keys(), ncol=5, loc="lower left", bbox_to_anchor=(0.0, 1.0), frameon=False,
              fontsize=10)
    fig.suptitle("How people travel, with and without bus lines", x=0.02, ha="left", fontsize=13, color="#1a1a1a")
    fig.tight_layout(rect=(0, 0, 1, 0.97))
    fig.savefig(out)


if __name__ == "__main__":
    main()
