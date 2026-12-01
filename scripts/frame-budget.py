#!/usr/bin/env python3
"""Table of `scripts/frame-budget.sh`'s results: python3 scripts/frame-budget.py DIR.

Reads DIR/head.json (and DIR/base.json, if there) and prints, per 1,000
residents, entities, entities with a mesh, mesh assets and mesh memory against
their budgets, and the main thread's time a frame against the base's. Exits 1
when the head is over a budget. The budgets are in `docs/performance.md`
("The frame budget"); change them there and here together.
"""
import json
import os
import sys

# Per 1,000 residents, the avenue city of 20,000 on High.
BUDGET = {
    "entities_per_1k": 750.0,
    "mesh_entities_per_1k": 450.0,
    "mesh_assets_per_1k": 375.0,
    "mesh_mb_per_1k": 27.5,
}
# The main thread may take this much more than the base's (and noise).
MAIN_SLACK = 1.05
MAIN_NOISE_MS = 0.15

out = sys.argv[1] if len(sys.argv) > 1 else "."


def load(name):
    p = os.path.join(out, name + ".json")
    if not os.path.exists(p):
        return None
    with open(p) as f:
        return json.load(f)


def budget(name, j):
    """The report's budget section, or the same figures from an older
    report's counts and frame CSV (a commit from before the section; its
    mesh memory then counts every GPU-only mesh ever built)."""
    if j is None:
        return None
    if "budget" in j:
        return j["budget"]
    k = max(j.get("population", 0), 1) / 1000.0
    main, parts = 0.0, {}
    path = os.path.join(out, name + ".frames.csv")
    if os.path.exists(path):
        import csv

        rows = list(csv.DictReader(open(path)))
        n = max(len(rows), 1)
        main = sum(float(r["main_ms"]) for r in rows) / n
        for p in ("pre", "input", "tools", "sim_cmds", "render_set", "post"):
            col = "main_" + p
            if rows and col in rows[0]:
                parts[p] = sum(float(r[col]) for r in rows) / n
    return {
        "residents": j.get("population", 0),
        "entities_per_1k": j["entities"] / k,
        "mesh_entities_per_1k": j["mesh_entities"] / k,
        "mesh_assets_per_1k": j["mesh_assets"] / k,
        "mesh_mb_per_1k": j["mesh_mb"] / k,
        "main_ms": main,
        "main_parts": parts,
    }


head = load("head")
base = load("base")
hb = budget("head", head)
bb = budget("base", base)
if hb is None:
    print(f"no report in {out}/head.json")
    sys.exit(1)
fail = False
print(f"{'figure':<26} {'budget':>9} {'base':>9} {'head':>9}  result")
for k, limit in BUDGET.items():
    v = hb[k]
    ok = v <= limit
    fail |= not ok
    b = f"{bb[k]:9.1f}" if bb and k in bb else f"{'-':>9}"
    print(f"{k:<26} {limit:9.1f} {b} {v:9.1f}  {'PASS' if ok else 'FAIL'}")
v = hb["main_ms"]
if bb:
    limit = bb["main_ms"] * MAIN_SLACK + MAIN_NOISE_MS
    ok = v <= limit
    fail |= not ok
    print(f"{'main thread ms / frame':<26} {limit:9.2f} {bb['main_ms']:9.2f} {v:9.2f}  {'PASS' if ok else 'FAIL'}")
    for part, x in hb["main_parts"].items():
        print(f"  {part:<24} {'':>9} {bb['main_parts'].get(part, 0):9.2f} {x:9.2f}")
else:
    print(f"{'main thread ms / frame':<26} {'-':>9} {'-':>9} {v:9.2f}  (no base)")
print(f"residents: head {hb['residents']}" + (f", base {bb['residents']}" if bb else ""))
for name, j in (("base", base), ("head", head)):
    if j:
        print(
            f"{name}: {j['entities']} entities, {j['mesh_entities']} with a mesh, {j['mesh_assets']} mesh assets, "
            f"{j['mesh_mb']} MB, {j['camera_triangles_k']} k triangles drawn by the camera"
        )
sys.exit(1 if fail else 0)
