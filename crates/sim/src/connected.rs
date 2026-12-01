//! Land on connected roads: the zone cells of blocks whose road is connected to the entry, and their front rows
//! with the zones the road in front lets grow (`Derived::ensure_zoning`, read by growth and the lots).
//!
//! Kept segment by segment: each connected segment's blocks are counted in (every cell they hold, every front-row
//! cell and side with the zones its kind lets grow), and a road edit takes out and puts back only the segments
//! whose blocks, kind or connection changed. The counts make the sets exactly what counting every block again
//! gives. World-lattice cells are counted in 64 x 64-cell pieces of the map, made only where blocks are.

use std::collections::BTreeMap;

use crate::roads::SegmentId;
use crate::zoning::{Block, CellRef, Zone};
use crate::{LatticeId, MapSize, RoadKind};

/// Cells along a piece's side.
const PIECE: i32 = 64;

/// What one connected segment counts in: its kind (the zones its front rows let grow) and its blocks.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Contribution {
    pub(crate) kind: Option<RoadKind>,
    pub(crate) blocks: Vec<Block>,
}

/// The zones a road of `kind` lets grow (bits by `zone_index`; none known: all).
fn zones_of(kind: Option<RoadKind>) -> u8 {
    Zone::ALL
        .into_iter()
        .filter(|&z| kind.is_none_or(|k| k.grows(z)))
        .fold(0u8, |m, z| m | 1 << crate::derived::zone_index(z))
}

/// Per front-row cell and side: how many blocks have it in front, then per zone how many of their roads let it grow.
type FrontCounts = [u16; 7];

#[derive(Debug, Clone, Default)]
pub(crate) struct ConnectedLand {
    /// The map's size (pieces per side follow it).
    map: MapSize,
    /// Front-row cells whose counts changed since growth's candidates last
    /// looked (`Derived::candidates`); `all_dirty`: everything was counted
    /// again.
    pub(crate) dirty: Vec<CellRef>,
    pub(crate) all_dirty: bool,
    /// Per piece: connected blocks over each world-lattice cell on the map.
    world: Vec<Option<Box<[u16]>>>,
    /// The other cells (other lattices, or off the map): connected blocks over each.
    other: BTreeMap<CellRef, u16>,
    /// Front-row cells and their side (`Facing as u8`).
    fronts: BTreeMap<(CellRef, u8), FrontCounts>,
    /// What each segment counted in (connected segments with blocks only).
    by_seg: BTreeMap<SegmentId, Contribution>,
}

fn pieces_per_side(map: MapSize) -> i32 {
    (map.cells() + PIECE - 1) / PIECE
}

/// Piece and index within it of a world-lattice cell on the map.
fn world_slot(map: MapSize, c: CellRef) -> Option<(usize, usize)> {
    let n = map.cells();
    if c.lattice != LatticeId::WORLD || !(0..n).contains(&c.i) || !(0..n).contains(&c.j) {
        return None;
    }
    let p = (c.j / PIECE * pieces_per_side(map) + c.i / PIECE) as usize;
    let k = ((c.j % PIECE) * PIECE + c.i % PIECE) as usize;
    Some((p, k))
}

impl ConnectedLand {
    /// The map it counts on.
    pub(crate) fn map(&self) -> MapSize {
        self.map
    }

    /// Nothing counted, on a map of this size.
    pub(crate) fn clear(&mut self, map: MapSize) {
        *self = ConnectedLand {
            map,
            all_dirty: true,
            ..Default::default()
        };
    }

    /// Count `c` in (`sign` 1) or out (-1).
    fn count(&mut self, c: &Contribution, sign: i32) {
        let zones = zones_of(c.kind);
        let n = (pieces_per_side(self.map) * pieces_per_side(self.map)) as usize;
        if self.world.len() < n {
            self.world.resize(n, None);
        }
        for b in &c.blocks {
            for cell in b.cells() {
                match world_slot(self.map, cell) {
                    Some((p, k)) => {
                        let piece = self.world[p].get_or_insert_with(|| vec![0u16; (PIECE * PIECE) as usize].into());
                        piece[k] = (piece[k] as i32 + sign) as u16;
                    }
                    None => {
                        let e = self.other.entry(cell).or_insert(0);
                        *e = (*e as i32 + sign) as u16;
                        if *e == 0 {
                            self.other.remove(&cell);
                        }
                    }
                }
                if b.in_front_row(cell) {
                    self.dirty.push(cell);
                    let key = (cell, b.front as u8);
                    let e = self.fronts.entry(key).or_insert([0; 7]);
                    e[0] = (e[0] as i32 + sign) as u16;
                    for z in 0..6 {
                        if zones & 1 << z != 0 {
                            e[z + 1] = (e[z + 1] as i32 + sign) as u16;
                        }
                    }
                    if e[0] == 0 {
                        self.fronts.remove(&key);
                    }
                }
            }
        }
    }

    /// Make segment `s` count as `now` (nothing: not connected, or no blocks).
    pub(crate) fn set(&mut self, s: SegmentId, now: Option<Contribution>) {
        let now = now.filter(|c| !c.blocks.is_empty());
        if self.by_seg.get(&s) == now.as_ref() {
            return;
        }
        if let Some(old) = self.by_seg.remove(&s) {
            self.count(&old, -1);
        }
        if let Some(c) = now {
            self.count(&c, 1);
            self.by_seg.insert(s, c);
        }
    }

    pub(crate) fn cell(&self, c: CellRef) -> bool {
        match world_slot(self.map, c) {
            Some((p, k)) => self.world.get(p).and_then(|x| x.as_ref()).is_some_and(|x| x[k] > 0),
            None => self.other.contains_key(&c),
        }
    }

    pub(crate) fn front(&self, c: CellRef, f: u8) -> Option<u8> {
        self.fronts.get(&(c, f)).map(mask)
    }

    /// The zones the roads in front of `c` let grow, over all its sides
    /// (`None`: not in a connected block's front row).
    pub(crate) fn front_zones(&self, c: CellRef) -> Option<u8> {
        let mut out = None;
        for (_, e) in self.fronts.range((c, 0)..=(c, u8::MAX)) {
            out = Some(out.unwrap_or(0) | mask(e));
        }
        out
    }

    /// Front-row cells and sides in order, with the zones their roads let grow.
    pub(crate) fn fronts(&self) -> impl Iterator<Item = (CellRef, u8, u8)> + '_ {
        self.fronts.iter().map(|(&(c, f), e)| (c, f, mask(e)))
    }

    /// Everything counted, for comparing with a recount (tests).
    pub(crate) fn same_as(&self, o: &ConnectedLand) -> Result<(), String> {
        if self.by_seg != o.by_seg {
            return Err("connected segments' blocks differ".into());
        }
        if self.other != o.other || self.fronts != o.fronts {
            return Err("connected cells or fronts differ".into());
        }
        let piece = |w: &Vec<Option<Box<[u16]>>>, p: usize| -> Vec<u16> {
            w.get(p)
                .and_then(|x| x.as_ref())
                .map_or(vec![0; (PIECE * PIECE) as usize], |x| x.to_vec())
        };
        for p in 0..self.world.len().max(o.world.len()) {
            if piece(&self.world, p) != piece(&o.world, p) {
                return Err(format!("connected world cells of piece {p} differ"));
            }
        }
        Ok(())
    }
}

fn mask(e: &FrontCounts) -> u8 {
    (0..6).filter(|&z| e[z + 1] > 0).fold(0u8, |m, z| m | 1 << z)
}
