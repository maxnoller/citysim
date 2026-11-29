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

#[derive(Debug, Clone, Default)]
pub(crate) struct ChangeLog {
    /// Sequence number of the next entry.
    next: u64,
    entries: VecDeque<(u64, Kind, Area)>,
    /// Per kind: the version counter the notes account for.
    noted: [u64; 3],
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
    log.entries.push_back((log.next, kind, area));
    log.next += 1;
    while log.entries.len() > KEEP {
        log.entries.pop_front();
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
        let first = log.entries.front().map_or(log.next, |e| e.0);
        let out = Kind::ALL.map(|k| {
            let v = k.version(self);
            if v == cursor.versions[k.index()] {
                Dirty::Clean
            } else if log.noted[k.index()] != v || cursor.seq < first || cursor.seq > log.next {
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
