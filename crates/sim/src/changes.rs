//! What changed where: a log of the areas each edit touched, by kind, so a
//! renderer can redo what is there and nothing else (`World::changes_since`).
//!
//! Every change of the roads, the zoning cells or the buildings notes the
//! boxes it touched, and for its kind the version counter it accounts for.
//! A reader keeps a [`ChangeCursor`]; asking with it gives, per kind, nothing
//! (the counter did not move), the areas noted since, or [`Dirty::All`]
//! when the log cannot say (a counter moved without a note: a change made by
//! writing fields directly; or the reader fell more than the log's length
//! behind). Not saved; nothing here feeds the rules.

use std::collections::VecDeque;

use crate::World;

/// A box `(lo, hi)` in sim metres.
pub type Area = ([f32; 2], [f32; 2]);

/// What changed: the road graph, zoning cells (zones, blocks, who holds a
/// cell), or buildings (added, removed, grown, moved).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Roads,
    Grid,
    Buildings,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Roads, Kind::Grid, Kind::Buildings];

    fn index(self) -> usize {
        self as usize
    }

    fn version(self, w: &World) -> u64 {
        match self {
            Kind::Roads => w.versions.roads,
            Kind::Grid => w.versions.grid,
            Kind::Buildings => w.versions.buildings,
        }
    }
}

/// Entries kept; a reader further behind redoes everything.
const KEEP: usize = 16_384;
/// A noted box joins one of the last `MERGE_LOOK` entries of its kind when
/// both fit in a square of this side, metres.
const MERGE_M: f32 = 128.0;
const MERGE_LOOK: usize = 8;

#[derive(Debug, Clone, Default)]
pub(crate) struct ChangeLog {
    /// Sequence number of the next entry.
    next: u64,
    entries: VecDeque<(u64, Kind, Area)>,
    /// Per kind: the version counter the notes account for.
    noted: [u64; 3],
    /// One past the highest sequence number dropped (a reader at or below
    /// it may have missed an entry).
    lost: u64,
}

/// Where a reader is in the log.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ChangeCursor {
    seq: u64,
    versions: [u64; 3],
}

/// What changed of one kind since the cursor.
#[derive(Debug, Clone, PartialEq)]
pub enum Dirty {
    Clean,
    Areas(Vec<Area>),
    All,
}

/// Note that `area` changed for `kind` (call after its version counter
/// moved).
pub(crate) fn note(world: &mut World, kind: Kind, area: Area) {
    let v = kind.version(world);
    let log = &mut world.cache.changes;
    log.noted[kind.index()] = v;
    // A box near one of the last few of its kind joins it (while the two
    // fit in `MERGE_M`): an edit that clears a district notes hundreds of
    // lots side by side, and a reader asked about the larger box redoes a
    // little more, never less.
    let n = log.entries.len();
    for e in log.entries.range_mut(n.saturating_sub(MERGE_LOOK)..).rev() {
        if e.1 != kind {
            continue;
        }
        let lo = [e.2.0[0].min(area.0[0]), e.2.0[1].min(area.0[1])];
        let hi = [e.2.1[0].max(area.1[0]), e.2.1[1].max(area.1[1])];
        if hi[0] - lo[0] <= MERGE_M && hi[1] - lo[1] <= MERGE_M {
            // (Moved to the end: readers that saw the entry see it again.)
            e.2 = (lo, hi);
            e.0 = log.next;
            log.next += 1;
            return;
        }
    }
    log.entries.push_back((log.next, kind, area));
    log.next += 1;
    while log.entries.len() > KEEP {
        if let Some(e) = log.entries.pop_front() {
            log.lost = log.lost.max(e.0 + 1);
        }
    }
    log.noted[kind.index()] = v;
}

/// Note several areas.
pub(crate) fn note_all(world: &mut World, kind: Kind, areas: &[Area]) {
    for &a in areas {
        note(world, kind, a);
    }
    // A change without an area still accounts for the counter.
    let v = kind.version(world);
    world.cache.changes.noted[kind.index()] = v;
}

/// A footprint's box.
pub(crate) fn footprint_area(fp: &crate::Footprint) -> Area {
    let c = fp.corners();
    let lo = c
        .iter()
        .fold([f32::INFINITY; 2], |a, p| [a[0].min(p[0]), a[1].min(p[1])]);
    let hi = c
        .iter()
        .fold([f32::NEG_INFINITY; 2], |a, p| [a[0].max(p[0]), a[1].max(p[1])]);
    (lo, hi)
}

impl World {
    /// What changed since `cursor`, per kind (`Kind::ALL` order), and moves
    /// the cursor to now. A fresh cursor, or one from another world, gets
    /// [`Dirty::All`] for every kind whose counter differs from what it saw.
    pub fn changes_since(&self, cursor: &mut ChangeCursor) -> [Dirty; 3] {
        let log = &self.cache.changes;
        let out = Kind::ALL.map(|k| {
            let v = k.version(self);
            if v == cursor.versions[k.index()] {
                Dirty::Clean
            } else if log.noted[k.index()] != v || cursor.seq < log.lost || cursor.seq > log.next {
                Dirty::All
            } else {
                Dirty::Areas(
                    log.entries
                        .iter()
                        .filter(|e| e.0 >= cursor.seq && e.1 == k)
                        .map(|e| e.2)
                        .collect(),
                )
            }
        });
        *cursor = ChangeCursor {
            seq: log.next,
            versions: Kind::ALL.map(|k| k.version(self)),
        };
        out
    }
}

// ------------------------------------------------------ what roads touched ----

/// What road edits touched, for the simulation's own derived state that is
/// kept up to date where an edit changed it instead of being made again
/// (kerb spaces, the walking network, the zoning indices): per edit, the
/// segments made, changed or removed, and the nodes whose junction was built
/// afresh (its arms, set-backs or ring may differ). A reader keeps a
/// [`TouchCursor`]; [`touched_since`] gives what was touched since, or
/// `None` when the record cannot say (a fresh reader, one that fell more
/// than the record's length behind, a world just loaded or copied for
/// commands, roads changed without an edit being recorded): then it makes
/// everything again. Not saved; it only says where to look, never what to
/// find there.
#[derive(Debug, Clone, Default)]
pub(crate) struct TouchLog {
    next: u64,
    entries: VecDeque<(u64, Touch)>,
    /// `versions.roads` the entries account for.
    noted: u64,
    /// Nodes `traffic::sync_junctions` built afresh since the last edit was
    /// recorded.
    pub(crate) pending_nodes: Vec<crate::roads::NodeId>,
}

/// One thing a road edit touched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Touch {
    Segment(crate::roads::SegmentId),
    Node(crate::roads::NodeId),
}

/// Where a reader of the [`TouchLog`] is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct TouchCursor {
    seq: u64,
    /// `versions.roads` when it last read (0: never).
    roads: u64,
}

/// Entries kept; a reader further behind makes everything again.
const TOUCH_KEEP: usize = 65_536;

/// Record what the road edit that brought `versions.roads` to its value
/// touched (call once its junctions are built: `World::after_edit`).
pub(crate) fn record_touched(world: &mut World, segments: impl IntoIterator<Item = crate::roads::SegmentId>) {
    let v = world.versions.roads;
    let log = &mut world.cache.touched;
    let nodes = std::mem::take(&mut log.pending_nodes);
    for t in segments
        .into_iter()
        .map(Touch::Segment)
        .chain(nodes.into_iter().map(Touch::Node))
    {
        log.entries.push_back((log.next, t));
        log.next += 1;
    }
    while log.entries.len() > TOUCH_KEEP {
        log.entries.pop_front();
    }
    log.noted = v;
}

/// The segments and nodes road edits touched since `cursor` (each once, in
/// id order), and moves the cursor to now; `None`: unknown, make
/// everything again. Empty when the roads did not change.
pub(crate) fn touched_since(
    world: &World,
    cursor: &mut TouchCursor,
) -> Option<(Vec<crate::roads::SegmentId>, Vec<crate::roads::NodeId>)> {
    let log = &world.cache.touched;
    let v = world.versions.roads;
    let first = log.entries.front().map_or(log.next, |e| e.0);
    let known = cursor.roads != 0 && log.noted == v && cursor.seq >= first && cursor.seq <= log.next;
    let unchanged = cursor.roads == v;
    let out = if unchanged {
        Some((Vec::new(), Vec::new()))
    } else if known {
        let mut segs = Vec::new();
        let mut nodes = Vec::new();
        for &(_, t) in log.entries.iter().filter(|e| e.0 >= cursor.seq) {
            match t {
                Touch::Segment(s) => segs.push(s),
                Touch::Node(n) => nodes.push(n),
            }
        }
        segs.sort_unstable();
        segs.dedup();
        nodes.sort_unstable();
        nodes.dedup();
        Some((segs, nodes))
    } else {
        None
    };
    *cursor = TouchCursor {
        seq: log.next,
        roads: v,
    };
    out
}
