#!/usr/bin/env bash
# The frame budget a change is held to, without a graphics card: the release
# game windowless on the avenue city of 20,000 residents (`hierarchy`, seed 3)
# on High, the simulation paused, a small image (a software renderer is
# enough: these are CPU times and counts). Per 1,000 residents: entities,
# entities with a mesh, mesh assets, mesh memory; and the main thread's time a
# frame, against the same run of another commit. Prints one table; exits 1
# when the head is over a budget (`scripts/frame-budget.py`,
# `docs/performance.md`, "The frame budget").
#
#   scripts/frame-budget.sh                # this checkout against origin/main
#   scripts/frame-budget.sh BASE           # this checkout against commit BASE
#   scripts/frame-budget.sh BASE HEAD      # two commits
#   FRAME_BUDGET_ONLY=1 scripts/frame-budget.sh   # this checkout alone
#
# A commit other than this checkout is built in a worktree of its own under
# ~/.cache/citysim/frame-budget/<sha> (its target directory seeded from this
# checkout's release build, so only what differs compiles). About 6 minutes a
# run on a software renderer once both are built; the first run builds the
# demo city. Results go to FRAME_BUDGET_OUT (default /tmp/citysim-budget-<time>).
set -euo pipefail
root=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
cd "$root"
base=${1:-origin/main}
head=${2:-}
work=${FRAME_BUDGET_DIR:-${XDG_CACHE_HOME:-$HOME/.cache}/citysim/frame-budget}
out=${FRAME_BUDGET_OUT:-/tmp/citysim-budget-$(date +%Y%m%d-%H%M%S)}
pop=${FRAME_BUDGET_POP:-20000}
frames=${FRAME_BUDGET_FRAMES:-600}
mkdir -p "$out" "$work"

# The checkout to run commit $1 in ("" = this one), built.
tree_of() {
    local rev=$1
    if [[ -z $rev ]]; then
        cargo build --release -p citysim >&2
        echo "$root"
        return
    fi
    local sha
    sha=$(git rev-parse --short=12 "$rev^{commit}")
    local t=$work/$sha
    if [[ ! -d $t ]]; then
        git worktree add --detach -q "$t" "$sha" >&2
        mkdir -p "$t/.cargo" "$t/target"
        [[ -f .cargo/config.toml ]] && cp .cargo/config.toml "$t/.cargo/"
        [[ -d target/release ]] && cp -a target/release "$t/target/"
    fi
    (cd "$t" && cargo build --release -p citysim >&2)
    echo "$t"
}

run() {
    local tree=$1 name=$2
    local tmp
    tmp=$(mktemp -d)
    echo "+ $name: $tree" >&2
    # (A software renderer is held to three threads and small shadow maps:
    # the main thread's work does not change, its times steady.)
    (cd "$tree" && env LP_NUM_THREADS="${LP_NUM_THREADS:-3}" CITYSIM_BENCH_SHADOW_MAP=256 CITYSIM_DEMO=hierarchy CITYSIM_SEED=3 CITYSIM_DEMO_POP="$pop" CITYSIM_GFX_QUALITY=high \
        CITYSIM_BENCH_SIZE=320x180 CITYSIM_BENCH_WARMUP=60 CITYSIM_BENCH_FRAMES="$frames" CITYSIM_BENCH_PAUSED=1 \
        CITYSIM_CONFIG_DIR="$tmp" CITYSIM_BENCH="$out/$name.json" target/release/citysim >"$out/$name.log" 2>&1) ||
        echo "  $name FAILED (see $out/$name.log)" >&2
    rm -rf "$tmp"
}

head_tree=$(tree_of "$head")
if [[ -z ${FRAME_BUDGET_ONLY:-} ]]; then
    base_tree=$(tree_of "$base")
    run "$base_tree" base
fi
run "$head_tree" head
python3 scripts/frame-budget.py "$out"
