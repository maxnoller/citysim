//! Following the world: the one place that knows what changed.
//!
//! Once a frame, before anything is drawn, [`read_changes`] asks the
//! simulation what changed since the last frame (`World::changes_since`: the
//! areas each edit touched, by kind) and publishes it as [`WorldChanges`],
//! together with whether a new world arrived (load, new game). Every cache
//! that follows the world keeps a [`DirtyChunks`] set: it marks the chunks
//! the frame's changes reach and redoes those, and only those, as it can
//! afford. What a frame's caches redo after an edit shares one
//! [`RebuildBudget`]: a grid of a hundred streets committed at once, or a
//! district bulldozed, is spread over frames instead of making one long one.
//! A new world is redone all at once (behind the loading card).

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use bevy::prelude::*;
use citysim_sim::changes::{Area, ChangeCursor, Dirty, Kind};

use crate::shared::{GameSet, SceneReady, SimWorld};

/// Milliseconds a frame may spend redoing what edits changed, all caches
/// together (at least one piece of work each a frame, so everything
/// finishes).
pub const REBUILD_MS: f64 = 3.0;

/// What changed this frame (see the module docs).
#[derive(Resource)]
pub struct WorldChanges {
    /// A different world arrived this frame: everything is redone.
    pub new_world: bool,
    /// Per kind (`Kind::ALL` order: roads, zoning cells, buildings).
    pub dirty: [Dirty; 3],
    generation: Option<u64>,
    cursor: ChangeCursor,
}

impl Default for WorldChanges {
    fn default() -> Self {
        WorldChanges {
            new_world: false,
            dirty: [Dirty::Clean, Dirty::Clean, Dirty::Clean],
            generation: None,
            cursor: ChangeCursor::default(),
        }
    }
}

/// The chunks of one cache that must be redone (see the module docs).
#[derive(Debug, Default)]
pub struct DirtyChunks {
    /// Everything (a new world, or a change the log could not place).
    pub all: bool,
    set: BTreeSet<(i32, i32)>,
}

impl DirtyChunks {
    /// Mark what this frame's changes of `kinds` reach: chunks of `size`
    /// metres meeting a changed area grown by `margin` (as far as a change
    /// can show in this cache's drawing).
    pub fn mark(&mut self, changes: &WorldChanges, kinds: &[Kind], size: f32, margin: f32) {
        if changes.new_world {
            self.all = true;
        }
        for &k in kinds {
            match &changes.dirty[k as usize] {
                Dirty::Clean => {}
                Dirty::All => self.all = true,
                Dirty::Areas(areas) => {
                    for a in areas {
                        self.mark_area(*a, size, margin);
                    }
                }
            }
        }
    }

    /// Mark the chunks an area (grown by `margin`) meets.
    pub fn mark_area(&mut self, (lo, hi): Area, size: f32, margin: f32) {
        let c0 = ((lo[0] - margin) / size).floor() as i32;
        let c1 = ((hi[0] + margin) / size).floor() as i32;
        let r0 = ((lo[1] - margin) / size).floor() as i32;
        let r1 = ((hi[1] + margin) / size).floor() as i32;
        // A degenerate area (non-finite) means everything.
        if c1 < c0 || r1 < r0 || c1 - c0 > 4096 || r1 - r0 > 4096 {
            self.all = true;
            return;
        }
        for y in r0..=r1 {
            for x in c0..=c1 {
                self.set.insert((x, y));
            }
        }
    }

    /// Mark one chunk.
    pub fn insert(&mut self, c: IVec2) {
        self.set.insert((c.x, c.y));
    }

    pub fn is_empty(&self) -> bool {
        !self.all && self.set.is_empty()
    }

    /// Is this chunk marked (or everything)?
    pub fn contains(&self, c: IVec2) -> bool {
        self.all || self.set.contains(&(c.x, c.y))
    }

    /// The marked chunks, in a fixed order (`all` aside).
    pub fn chunks(&self) -> impl Iterator<Item = IVec2> + '_ {
        self.set.iter().map(|&(x, y)| IVec2::new(x, y))
    }

    /// Done with a chunk.
    pub fn clear(&mut self, c: IVec2) {
        self.set.remove(&(c.x, c.y));
    }

    /// Done with everything.
    pub fn clear_all(&mut self) {
        self.all = false;
        self.set.clear();
    }
}

/// One frame's time for redoing what edits changed, shared by every cache
/// (see the module docs). Caches run in parallel, so it counts the work
/// they report as done; each does at least one piece a frame.
#[derive(Resource)]
pub struct RebuildBudget {
    used_us: AtomicU64,
    /// Unlimited this frame (a new world).
    unlimited: bool,
}

impl Default for RebuildBudget {
    fn default() -> Self {
        RebuildBudget {
            used_us: AtomicU64::new(0),
            unlimited: false,
        }
    }
}

/// A cache's share of the frame's budget, from when it starts.
pub struct Share<'a> {
    budget: &'a RebuildBudget,
    start: Instant,
    reported: bool,
}

impl RebuildBudget {
    pub fn share(&self) -> Share<'_> {
        Share {
            budget: self,
            start: Instant::now(),
            reported: false,
        }
    }

    /// No limit this frame (a new world, or nothing shown yet).
    pub fn unlimited(&self) -> bool {
        self.unlimited
    }

    /// Milliseconds used this frame by the caches that have finished.
    pub fn used_ms(&self) -> f64 {
        self.used_us.load(Ordering::Relaxed) as f64 / 1000.0
    }
}

impl Share<'_> {
    /// Milliseconds since this share started.
    pub fn elapsed_ms(&self) -> f64 {
        self.start.elapsed().as_secs_f64() * 1000.0
    }

    /// The frame's budget is used up (counting this cache's work so far).
    pub fn spent(&self) -> bool {
        !self.budget.unlimited && self.budget.used_ms() + self.start.elapsed().as_secs_f64() * 1000.0 > REBUILD_MS
    }

    /// May a cache that has done `done` pieces of work this frame start
    /// another? While the budget lasts; the first piece of the frame always
    /// (so everything finishes), however long.
    pub fn may_start(&self, done: usize) -> bool {
        self.budget.unlimited || !self.spent() || (done == 0 && self.budget.used_us.load(Ordering::Relaxed) == 0)
    }
}

impl Drop for Share<'_> {
    fn drop(&mut self) {
        if !self.reported {
            self.reported = true;
            let us = self.start.elapsed().as_micros() as u64;
            self.budget.used_us.fetch_add(us, Ordering::Relaxed);
        }
    }
}

pub struct FollowPlugin;

/// The caches that redo what edits changed, in the order they take the
/// frame's budget (each sees what those before it spent).
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Rebuild {
    Buildings,
    Roads,
    Yards,
    Trees,
    Squares,
    Fits,
}

/// Add [`FollowPlugin`] unless it is there (every cache that follows the
/// world needs it; tests build apps of a few caches).
pub fn needed(app: &mut App) {
    if !app.is_plugin_added::<FollowPlugin>() {
        app.add_plugins(FollowPlugin);
    }
}

impl Plugin for FollowPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<WorldChanges>()
            .init_resource::<RebuildBudget>()
            .configure_sets(
                Update,
                (
                    Rebuild::Buildings,
                    Rebuild::Roads,
                    Rebuild::Yards,
                    Rebuild::Trees,
                    Rebuild::Squares,
                    Rebuild::Fits,
                )
                    .chain()
                    .in_set(GameSet::Render),
            )
            .add_systems(Update, read_changes.after(GameSet::Sim).before(GameSet::Render));
    }
}

/// What changed since last frame; a new frame's budget.
fn read_changes(
    sim: Res<SimWorld>,
    ready: Option<Res<SceneReady>>,
    mut changes: ResMut<WorldChanges>,
    mut budget: ResMut<RebuildBudget>,
) {
    let c = &mut *changes;
    c.new_world = c.generation != Some(sim.generation);
    if c.new_world {
        c.generation = Some(sim.generation);
        c.cursor = ChangeCursor::default();
    }
    c.dirty = sim.world.changes_since(&mut c.cursor);
    *budget.used_us.get_mut() = 0;
    // A new world is made all at once, while the loading card shows.
    budget.unlimited = c.new_world || !ready.is_some_and(|r| r.0);
}
