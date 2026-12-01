//! Derived tables, made again after any change of stops or lines (never saved; equal whatever they hold): which
//! stops and lines are on a road (for road edits), the stops by area (for trips), the depots, and the best ride
//! between any two stops with one change at most (for the choice of how to travel).

use std::sync::OnceLock;

use super::*;

/// The size of the squares stops are kept in by area, metres.
const BUCKET_M: f32 = 128.0;
/// Squares a side on the standard map; the index reaches as far as its
/// furthest stop on a larger one.
const BUCKETS: usize = (crate::MAP_SIZE_M / BUCKET_M) as usize;
/// No ride (in the tables).
pub(crate) const NO: u16 = u16::MAX;

/// A ride between two stops on one line: felt seconds (half the headway's wait weighted, the ride), the line, the
/// calls boarded and left at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Direct {
    pub cost: f32,
    pub line: u16,
    pub board: u16,
    pub alight: u16,
}

impl Direct {
    const NONE: Direct = Direct {
        cost: f32::INFINITY,
        line: NO,
        board: NO,
        alight: NO,
    };
}

/// The best way between two stops: felt seconds, and the stop changed at (`NO`: direct).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Best {
    pub cost: f32,
    pub via: u16,
}

#[derive(Debug, Default)]
pub(crate) struct Index {
    /// Stops by dense index, and each stop's index by slot.
    pub stops: Vec<StopId>,
    pub dense: Vec<u32>,
    /// Lines by dense index.
    pub lines: Vec<LineId>,
    /// Stops and lines on each segment slot: `(segment slot, stop)`, `(segment slot, line)`, sorted.
    pub seg_stops: Vec<(u32, StopId)>,
    pub seg_lines: Vec<(u32, LineId)>,
    /// Stops in each square (dense indices), `side` squares a side.
    pub buckets: Vec<Vec<u32>>,
    pub side: usize,
}

#[derive(Debug, Default)]
pub(crate) struct Rides {
    pub n: usize,
    pub direct: Vec<Direct>,
    pub best: Vec<Best>,
}

/// How well public transport serves each square of the map (0..1, `COVER_M` squares): the land value hook.
#[derive(Debug, Default)]
pub struct Cover {
    grid: Vec<f32>,
    /// Squares a side.
    n: usize,
}

/// The squares of [`Cover`], metres.
const COVER_M: f32 = 32.0;
/// Squares a side of [`Cover`] on the standard map (it reaches as far as
/// its stops do on a larger one).
const COVER_N: usize = (crate::MAP_SIZE_M / COVER_M) as usize;

/// Squares a side a grid of `size` metres squares needs, at least `least`,
/// to hold every one of `pts` (and `margin` metres beyond).
fn side_for(pts: impl Iterator<Item = [f32; 2]>, size: f32, margin: f32, least: usize) -> usize {
    pts.fold(least, |n, p| {
        let far = (p[0].max(p[1]) + margin) / size;
        if far.is_finite() && far > 0.0 {
            n.max(far as usize + 1)
        } else {
            n
        }
    })
}

impl Cover {
    /// At a position (0 off the map, and with no lines).
    pub fn at(&self, p: [f32; 2]) -> f32 {
        if self.grid.is_empty() || !(p[0] >= 0.0 && p[1] >= 0.0) {
            return 0.0;
        }
        let (x, y) = ((p[0] / COVER_M) as usize, (p[1] / COVER_M) as usize);
        if x >= self.n || y >= self.n {
            return 0.0;
        }
        self.grid[y * self.n + x]
    }
}

/// The derived tables (see the module docs).
#[derive(Debug, Clone, Default)]
pub(crate) struct Cache {
    index: OnceLock<std::sync::Arc<Index>>,
    rides: OnceLock<std::sync::Arc<Rides>>,
    cover: OnceLock<std::sync::Arc<Cover>>,
}

impl PartialEq for Cache {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Cache {
    pub(crate) fn clear(&mut self) {
        *self = Cache::default();
    }

    pub(crate) fn index(&self, t: &Transit) -> &Index {
        self.index.get_or_init(|| std::sync::Arc::new(build_index(t)))
    }

    pub(crate) fn cover(&self, t: &Transit) -> std::sync::Arc<Cover> {
        self.cover.get_or_init(|| std::sync::Arc::new(build_cover(t))).clone()
    }

    pub(crate) fn rides(&self, t: &Transit) -> &Rides {
        self.rides
            .get_or_init(|| std::sync::Arc::new(build_rides(t, self.index(t))))
    }

    /// Stops on segment `s`.
    pub(crate) fn stops_on(&self, t: &Transit, s: SegmentId) -> Vec<StopId> {
        let ix = self.index(t);
        let k = crate::idmap::key_index(s) as u32;
        let lo = ix.seg_stops.partition_point(|x| x.0 < k);
        ix.seg_stops[lo..]
            .iter()
            .take_while(|x| x.0 == k)
            .map(|x| x.1)
            .collect()
    }

    /// Lines whose route or stops are on segment `s`.
    pub(crate) fn lines_on(&self, t: &Transit, s: SegmentId) -> Vec<LineId> {
        let ix = self.index(t);
        let k = crate::idmap::key_index(s) as u32;
        let lo = ix.seg_lines.partition_point(|x| x.0 < k);
        ix.seg_lines[lo..]
            .iter()
            .take_while(|x| x.0 == k)
            .map(|x| x.1)
            .collect()
    }

    /// Stops within `r` metres of `p` with their distance, nearest first.
    pub(crate) fn stops_near(&self, t: &Transit, p: [f32; 2], r: f32) -> Vec<(u32, f32)> {
        let ix = self.index(t);
        let n = ix.side;
        let mut out = Vec::new();
        let b = |v: f32| (v / BUCKET_M).floor() as i64;
        let (x0, x1, y0, y1) = (b(p[0] - r), b(p[0] + r), b(p[1] - r), b(p[1] + r));
        for y in y0.max(0)..=y1.min(n as i64 - 1) {
            for x in x0.max(0)..=x1.min(n as i64 - 1) {
                for &k in &ix.buckets[y as usize * n + x as usize] {
                    let s = &t.stops[ix.stops[k as usize]];
                    let d = crate::geom::dist(s.pos, p);
                    if d <= r {
                        out.push((k, d));
                    }
                }
            }
        }
        out.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        out
    }
}

fn build_index(t: &Transit) -> Index {
    let n = side_for(t.stops.values().map(|s| s.pos), BUCKET_M, 0.0, BUCKETS);
    let mut ix = Index {
        buckets: vec![Vec::new(); n * n],
        side: n,
        ..Index::default()
    };
    ix.dense = vec![u32::MAX; t.stops.slot_count()];
    for (id, s) in t.stops.iter() {
        let k = ix.stops.len() as u32;
        ix.dense[crate::idmap::key_index(id)] = k;
        ix.stops.push(id);
        ix.seg_stops.push((crate::idmap::key_index(s.segment) as u32, id));
        let b = |v: f32| ((v / BUCKET_M).floor().max(0.0) as usize).min(n - 1);
        ix.buckets[b(s.pos[1]) * n + b(s.pos[0])].push(k);
    }
    for (id, l) in t.lines.iter() {
        ix.lines.push(id);
        let mut segs: Vec<u32> = l
            .plan
            .legs
            .iter()
            .flat_map(|g| g.route.iter().map(|s| crate::idmap::key_index(*s) as u32))
            .collect();
        for s in l.stops() {
            if let Some(st) = t.stops.get(s) {
                segs.push(crate::idmap::key_index(st.segment) as u32);
            }
        }
        segs.sort_unstable();
        segs.dedup();
        ix.seg_lines.extend(segs.into_iter().map(|s| (s, id)));
    }
    ix.seg_stops.sort();
    ix.seg_lines.sort();
    ix
}

/// The felt seconds of waiting for a line: `WAIT_WEIGHT` times half its headway.
pub(crate) fn wait_cost(l: &Line) -> Option<f32> {
    l.headway_s().map(|h| h * 0.5 * balance::WAIT_WEIGHT)
}

fn build_rides(t: &Transit, ix: &Index) -> Rides {
    let n = ix.stops.len();
    let mut direct = vec![Direct::NONE; n * n];
    for (li, &lid) in ix.lines.iter().enumerate() {
        let l = &t.lines[lid];
        let Some(wait) = wait_cost(l) else { continue };
        let calls = &l.plan.calls;
        for (i, ci) in calls.iter().enumerate() {
            let Some(&a) = ix.dense.get(crate::idmap::key_index(ci.stop)) else {
                continue;
            };
            for (j, cj) in calls.iter().enumerate() {
                if i == j || ci.stop == cj.stop {
                    continue;
                }
                let Some(&b) = ix.dense.get(crate::idmap::key_index(cj.stop)) else {
                    continue;
                };
                if a == u32::MAX || b == u32::MAX {
                    continue;
                }
                let cost = wait + l.plan.ride_s(i as u16, j as u16);
                let d = &mut direct[a as usize * n + b as usize];
                if cost < d.cost {
                    *d = Direct {
                        cost,
                        line: li as u16,
                        board: i as u16,
                        alight: j as u16,
                    };
                }
            }
        }
    }
    let mut best: Vec<Best> = direct.iter().map(|d| Best { cost: d.cost, via: NO }).collect();
    // One change: at a stop two lines call at.
    let mut lines_at: Vec<u8> = vec![0; n];
    for &lid in &ix.lines {
        let mut seen: Vec<u32> = t.lines[lid]
            .plan
            .calls
            .iter()
            .filter_map(|c| ix.dense.get(crate::idmap::key_index(c.stop)).copied())
            .filter(|&k| k != u32::MAX)
            .collect();
        seen.sort_unstable();
        seen.dedup();
        for k in seen {
            lines_at[k as usize] = lines_at[k as usize].saturating_add(1);
        }
    }
    let hubs: Vec<usize> = (0..n).filter(|&k| lines_at[k] >= 2).collect();
    if !hubs.is_empty() {
        for s in 0..n {
            for &h in &hubs {
                let first = direct[s * n + h];
                if !first.cost.is_finite() {
                    continue;
                }
                for u in 0..n {
                    let second = direct[h * n + u];
                    if second.line == first.line || !second.cost.is_finite() {
                        continue;
                    }
                    let c = first.cost + balance::TRANSFER_PENALTY_S + second.cost;
                    let b = &mut best[s * n + u];
                    if c < b.cost {
                        *b = Best { cost: c, via: h as u16 };
                    }
                }
            }
        }
    }
    Rides { n, direct, best }
}

/// Each stop with a line running: full value near it, falling off to nothing at `STOP_VALUE_M`, less for a rare
/// service (`GOOD_HEADWAY_S`); a square takes its best stop.
fn build_cover(t: &Transit) -> Cover {
    if t.lines.is_empty() {
        return Cover::default();
    }
    let mut best_headway: std::collections::BTreeMap<StopId, f32> = std::collections::BTreeMap::new();
    for l in t.lines.values() {
        let Some(h) = l.headway_s() else { continue };
        for c in &l.plan.calls {
            let e = best_headway.entry(c.stop).or_insert(f32::INFINITY);
            *e = e.min(h);
        }
    }
    let r = balance::STOP_VALUE_M;
    let n = side_for(
        best_headway.keys().filter_map(|&s| t.stops.get(s)).map(|s| s.pos),
        COVER_M,
        r,
        COVER_N,
    );
    let mut grid = vec![0.0f32; n * n];
    for (s, h) in best_headway {
        let Some(st) = t.stops.get(s) else { continue };
        let freq = (balance::GOOD_HEADWAY_S / h).min(1.0);
        let k = 0.4 + 0.6 * freq;
        let cell = |v: f32| (v / COVER_M).floor() as i64;
        for y in cell(st.pos[1] - r).max(0)..=cell(st.pos[1] + r).min(n as i64 - 1) {
            for x in cell(st.pos[0] - r).max(0)..=cell(st.pos[0] + r).min(n as i64 - 1) {
                let c = [(x as f32 + 0.5) * COVER_M, (y as f32 + 0.5) * COVER_M];
                let d = crate::geom::dist(c, st.pos);
                if d >= r {
                    continue;
                }
                let v = (1.0 - d / r) * k;
                let g = &mut grid[y as usize * n + x as usize];
                *g = g.max(v);
            }
        }
    }
    Cover { grid, n }
}
