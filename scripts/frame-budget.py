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


head = load("head")
base = load("base")
if head is None or "budget" not in head:
    print(f"no report with a budget in {out}/head.json")
    sys.exit(1)
hb = head["budget"]
bb = base.get("budget") if base else None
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
