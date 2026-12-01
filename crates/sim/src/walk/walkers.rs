//! People on foot: who walks, starting a walk, the walkers' storage and lookups, re-routing after road edits.

use super::*;

/// What a walker is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum WalkState {
    #[default]
    Walking,
    /// At the kerb, waiting to cross (the next leg is a crossing).
    Waiting,
    /// On a zebra.
    Crossing,
}

/// A person (or a parent with children) walking a route.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Walker {
    /// Children walking along (the leader is the key in `walkers`).
    pub party: Vec<CitizenId>,
    pub from: Option<BuildingId>,
    pub to: BuildingId,
    /// Boxed: the step reads only the fields below it.
    pub route: Box<Route>,
    /// Current leg (`route.pts[leg] -> route.pts[leg + 1]`) and metres along it.
    pub leg: u16,
    pub along: f32,
    /// Pace, m/s.
    pub speed: f32,
    /// Sideways from the route's line, metres to the right of travel (so
    /// people do not walk in single file on top of each other).
    pub offset: f32,
    pub seed: u32,
    /// Pose for renderers: position, heading (radians, `atan2` in sim
    /// axes), what they are doing.
    pub pos: [f32; 2],
    pub heading: f32,
    pub state: WalkState,
    /// Metres walked so far (the walk cycle's phase).
    pub walked_m: f32,
    /// Metres of the route before the current leg.
    pub leg_start_m: f32,
    pub started_tick: u64,
    /// Ticks spent waiting at kerbs on this walk.
    pub waited_ticks: u32,
    /// Ticks waiting at the current kerb.
    pub kerb_ticks: u32,
    /// The current leg: start, unit direction, length, and the index of
    /// the next leg that is a crossing (`u16::MAX`: none), kept here so a
    /// step reads nothing else.
    pub leg_a: [f32; 2],
    pub leg_d: [f32; 2],
    pub leg_len: f32,
    pub next_mark: u16,
    /// The crossing of the current leg, resolved (not saved).
    #[serde(skip)]
    pub(super) ci: CiCache,
    /// A walker of the junction bench (`capacity`): nobody behind it, gone
    /// on arrival (never in a city; not saved).
    #[serde(skip)]
    pub(crate) bench: bool,
}

/// A walker's current crossing as an index into the network: (network's
/// roads version, leg, crossing + 1; 0 none). Derived: always equal.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct CiCache(u64, u16, u32);

impl PartialEq for CiCache {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Walker {
    /// The index in `net` of the crossing on the current leg (cached).
    pub(super) fn crossing_index(&mut self, net: &WalkNet) -> Option<u32> {
        let CiCache(v, leg, ci) = self.ci;
        if v == net.roads_version && v != 0 && leg == self.leg {
            return ci.checked_sub(1);
        }
        let found = self.mark_at(self.leg).and_then(|k| net.crossing(k)).map(|x| x.0);
        self.ci = CiCache(net.roads_version, self.leg, found.map_or(0, |i| i + 1));
        found
    }

    /// The crossing on the current leg, if any.
    pub fn crossing(&self) -> Option<CrossingKey> {
        self.mark_at(self.leg)
    }

    pub(super) fn mark_at(&self, leg: u16) -> Option<CrossingKey> {
        self.route.marks.iter().find(|m| m.0 == leg).map(|m| m.1)
    }

    /// Metres still to walk.
    pub fn left_m(&self) -> f32 {
        (self.route.len - self.done_m()).max(0.0)
    }

    /// Metres of the route behind them.
    pub fn done_m(&self) -> f32 {
        self.leg_start_m + self.along
    }

    /// The rest of the way: from where they are to the door.
    pub fn ahead(&self) -> Vec<[f32; 2]> {
        let mut out = vec![self.pos];
        out.extend(self.route.pts.iter().skip(self.leg as usize + 1).copied());
        out
    }

    /// Take up leg `self.leg` (its start, direction, length, the next
    /// crossing, the heading).
    pub(super) fn enter_leg(&mut self) {
        let pts = &self.route.pts;
        let i = self.leg as usize;
        let a = pts.get(i).or(pts.last()).copied().unwrap_or([0.0, 0.0]);
        let b = pts.get(i + 1).copied().unwrap_or(a);
        let l = geom::dist(a, b);
        self.leg_a = a;
        self.leg_len = l;
        if l > 1e-6 {
            self.leg_d = [(b[0] - a[0]) / l, (b[1] - a[1]) / l];
            self.heading = libm::atan2f(self.leg_d[1], self.leg_d[0]);
        }
        self.next_mark = self
            .route
            .marks
            .iter()
            .map(|m| m.0)
            .filter(|&m| m >= self.leg)
            .min()
            .unwrap_or(u16::MAX);
    }

    /// Position and direction on the route's line.
    pub(super) fn line_pose(&self) -> ([f32; 2], [f32; 2]) {
        let t = self.along.min(self.leg_len);
        (
            [self.leg_a[0] + self.leg_d[0] * t, self.leg_a[1] + self.leg_d[1] * t],
            self.leg_d,
        )
    }

    /// Move `offset` towards `to` by at most `by` metres.
    pub(super) fn ease_offset(&mut self, to: f32, by: f32) {
        if self.offset != to {
            self.offset = if self.offset < to {
                (self.offset + by).min(to)
            } else {
                (self.offset - by).max(to)
            };
        }
    }

    /// Update `pos` / `heading` from the route position.
    pub(super) fn update_pose(&mut self) {
        let (p, d) = self.line_pose();
        // Sideways offset, eased out over the first and last metres (the
        // door).
        // (Not at a kerb: their place there is kept in full.)
        let k = if self.state == WalkState::Waiting {
            1.0
        } else {
            (self.done_m() / 2.0).min(self.left_m() / 2.0).clamp(0.0, 1.0)
        };
        let r = crate::junction::right_of(d);
        let o = self.offset * k;
        self.pos = [p[0] + r[0] * o, p[1] + r[1] * o];
    }
}

/// The walkers under way, keyed by the citizen leading each: a dense list
/// (in the order they set off, a removal moves the last one into the gap)
/// with an index by citizen.
#[derive(Debug, Clone, Default)]
pub struct Walkers {
    pub(super) list: Vec<(CitizenId, Walker)>,
    pub(super) index: crate::SideTable<CitizenId, u32>,
}

impl PartialEq for Walkers {
    fn eq(&self, o: &Self) -> bool {
        self.list == o.list
    }
}

impl Walkers {
    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn get(&self, id: &CitizenId) -> Option<&Walker> {
        let i = *self.index.get(*id)? as usize;
        self.list.get(i).filter(|x| x.0 == *id).map(|x| &x.1)
    }

    pub fn get_mut(&mut self, id: &CitizenId) -> Option<&mut Walker> {
        let i = *self.index.get(*id)? as usize;
        self.list.get_mut(i).filter(|x| x.0 == *id).map(|x| &mut x.1)
    }

    pub fn contains_key(&self, id: &CitizenId) -> bool {
        self.get(id).is_some()
    }

    pub fn insert(&mut self, id: CitizenId, w: Walker) {
        if let Some(x) = self.get_mut(&id) {
            *x = w;
            return;
        }
        self.index.insert(id, self.list.len() as u32);
        self.list.push((id, w));
    }

    pub fn remove(&mut self, id: &CitizenId) -> Option<Walker> {
        let i = *self.index.get(*id)? as usize;
        if self.list.get(i).is_none_or(|x| x.0 != *id) {
            return None;
        }
        self.index.remove(*id);
        let (_, w) = self.list.swap_remove(i);
        if let Some(moved) = self.list.get(i) {
            self.index.insert(moved.0, i as u32);
        }
        Some(w)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&CitizenId, &Walker)> + '_ {
        self.list.iter().map(|(k, v)| (k, v))
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&CitizenId, &mut Walker)> + '_ {
        self.list.iter_mut().map(|(k, v)| (&*k, v))
    }

    pub fn values(&self) -> impl Iterator<Item = &Walker> + '_ {
        self.list.iter().map(|x| &x.1)
    }

    pub fn keys(&self) -> impl Iterator<Item = &CitizenId> + '_ {
        self.list.iter().map(|x| &x.0)
    }
}

impl std::ops::Index<&CitizenId> for Walkers {
    type Output = Walker;
    fn index(&self, id: &CitizenId) -> &Walker {
        self.get(id).expect("no such walker")
    }
}

impl FromIterator<(CitizenId, Walker)> for Walkers {
    fn from_iter<I: IntoIterator<Item = (CitizenId, Walker)>>(it: I) -> Self {
        let mut w = Walkers::default();
        for (k, v) in it {
            w.insert(k, v);
        }
        w
    }
}

/// Where on the pavement a person walks: metres to the right of its middle
/// line, personal, spread over most of the pavement's width (people keep
/// right of those coming the other way and do not walk in single file).
pub fn base_offset(seed: u32) -> f32 {
    let h = crate::people::hash(seed as u64 ^ 0x0FF5E7) as u32;
    balance::WALK_OFFSET_M[0] + (balance::WALK_OFFSET_M[1] - balance::WALK_OFFSET_M[0]) * (h % 1000) as f32 / 1000.0
}

/// Pace of a citizen, m/s.
pub fn pace(world: &World, id: CitizenId) -> f32 {
    let Some(c) = world.citizens.get(id) else {
        return balance::WALK_SPEED;
    };
    let k = 1.0 + balance::WALK_SPEED_SPREAD * (crate::people::habit(c.seed, 0x3A1C) * 2.0 - 1.0);
    balance::WALK_SPEED * k * balance::WALK_STAGE_FACTOR[c.stage.index()]
}

/// Share of the people who walk a route of `len` metres: `WALK_SHARE_NEAR`
/// up to `WALK_NEAR_M`, then falling by `1/e` every `WALK_DECAY_M`, none
/// beyond `WALK_MAX_M` (older people: `WALK_SENIOR_RANGE` of the
/// distances).
pub fn walk_share(len: f32, senior: bool) -> f32 {
    let r = if senior { balance::WALK_SENIOR_RANGE } else { 1.0 };
    if len > balance::WALK_MAX_M * r {
        return 0.0;
    }
    let over = (len - balance::WALK_NEAR_M * r).max(0.0);
    balance::WALK_SHARE_NEAR * libm::expf(-over / (balance::WALK_DECAY_M * r))
}

/// How many people may walk on the map at once.
pub fn walker_budget(world: &World) -> usize {
    (world.stats.population as usize * balance::WALKERS_PER_1000 / 1000)
        .clamp(balance::MIN_WALKERS, balance::MAX_WALKERS)
}

/// Start a walker for `leader` (and `party`) along `route`.
pub(crate) fn start(
    world: &mut World,
    leader: CitizenId,
    party: &[CitizenId],
    from: Option<BuildingId>,
    to: BuildingId,
    route: Route,
) {
    let mut speed = pace(world, leader);
    for &p in party {
        speed = speed.min(pace(world, p));
    }
    let seed = world.citizens.get(leader).map_or(0, |c| c.seed);
    let offset = base_offset(seed);
    let mut w = Walker {
        party: party.to_vec(),
        from,
        to,
        route: Box::new(route),
        leg: 0,
        along: 0.0,
        speed,
        offset,
        seed,
        pos: [0.0, 0.0],
        heading: 0.0,
        state: WalkState::Walking,
        walked_m: 0.0,
        leg_start_m: 0.0,
        started_tick: world.time.tick,
        waited_ticks: 0,
        kerb_ticks: 0,
        leg_a: [0.0, 0.0],
        leg_d: [1.0, 0.0],
        leg_len: 0.0,
        next_mark: u16::MAX,
        ci: CiCache::default(),
        bench: false,
    };
    w.enter_leg();
    w.update_pose();
    world.walking.walkers.insert(leader, w);
}

/// The junction bench's pedestrians (`capacity`): someone walking the
/// pavements and zebras from `from` to `to` (points near pavements), with no
/// citizen behind them, gone on arrival. `n` names them (distinct per
/// walker). False when there is no way.
pub fn bench_walk(world: &mut World, from: [f32; 2], to: [f32; 2], n: u32) -> bool {
    ensure_net(world);
    let Some(route) = world.walking.net.route(from, to, 2_000.0) else {
        return false;
    };
    // (The bench world has no citizens: small ids, reused once they are
    // long gone.)
    let id = CitizenId::from(slotmap::KeyData::from_ffi((1u64 << 32) | (1 + n % 4_000) as u64));
    if world.walking.walkers.contains_key(&id) || world.citizens.contains_key(id) {
        return false;
    }
    let h = crate::people::hash(n as u64 ^ 0x0FF5E7) as u32;
    let mut w = Walker {
        party: Vec::new(),
        from: None,
        to: BuildingId::default(),
        route: Box::new(route),
        leg: 0,
        along: 0.0,
        speed: balance::WALK_SPEED * (0.9 + 0.2 * (h % 1000) as f32 / 1000.0),
        offset: base_offset(h),
        seed: h,
        pos: [0.0, 0.0],
        heading: 0.0,
        state: WalkState::Walking,
        walked_m: 0.0,
        leg_start_m: 0.0,
        started_tick: world.time.tick,
        waited_ticks: 0,
        kerb_ticks: 0,
        leg_a: [0.0, 0.0],
        leg_d: [1.0, 0.0],
        leg_len: 0.0,
        next_mark: u16::MAX,
        ci: CiCache::default(),
        bench: true,
    };
    w.enter_leg();
    w.update_pose();
    world.walking.walkers.insert(id, w);
    true
}

/// After a road edit: everyone on foot finds their way again from where
/// they are (or finishes off screen if no way is left).
/// How near a changed road a walker's way or door must come to be found
/// again: pavements, kerb corners and zebras lie within this of the
/// centre lines of their roads, and a door snaps to a pavement this near.
const REDO_REACH_M: f32 = 50.0;

/// Walkers find their way again on a new network: those whose way ahead
/// or door comes near where the roads changed (`Walking::redo`), or all
/// when that is not known.
pub(super) fn reroute(world: &mut World) {
    let redo = world.walking.redo.replace(Vec::new());
    // (All the boxes together, grown by the reach: what misses it misses
    // every box.)
    let all = redo.as_ref().map(|boxes| {
        boxes
            .iter()
            .fold(([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]), |(lo, hi), (blo, bhi)| {
                (
                    [lo[0].min(blo[0] - REDO_REACH_M), lo[1].min(blo[1] - REDO_REACH_M)],
                    [hi[0].max(bhi[0] + REDO_REACH_M), hi[1].max(bhi[1] + REDO_REACH_M)],
                )
            })
    });
    let ids: Vec<CitizenId> = world.walking.walkers.keys().copied().collect();
    for id in ids {
        let w = &world.walking.walkers[&id];
        let (pos, to) = (w.pos, w.to);
        let who = walker_who(world, id);
        // On the way to their car: to the pavement beside it.
        let target = match crate::parking::walk_goal(world, id) {
            Some(p) => Some([p, p]),
            None => world.buildings.get(to).map(|b| door_path(b, who)),
        };
        let Some(target) = target else {
            continue;
        };
        if let Some(boxes) = &redo {
            let near = |p: [f32; 2]| {
                boxes.iter().any(|(lo, hi)| {
                    p[0] >= lo[0] - REDO_REACH_M
                        && p[0] <= hi[0] + REDO_REACH_M
                        && p[1] >= lo[1] - REDO_REACH_M
                        && p[1] <= hi[1] + REDO_REACH_M
                })
            };
            let ahead = &w.route.pts[(w.leg as usize).min(w.route.pts.len())..];
            // A leg is near a box if its own box is: test both ends and
            // every point between (legs are short: pavement pieces).
            let (alo, ahi) = all.unwrap_or(([f32::NEG_INFINITY; 2], [f32::INFINITY; 2]));
            let leg_near = ahead.windows(2).any(|l| {
                let (lo, hi) = (
                    [l[0][0].min(l[1][0]), l[0][1].min(l[1][1])],
                    [l[0][0].max(l[1][0]), l[0][1].max(l[1][1])],
                );
                if lo[0] > ahi[0] || hi[0] < alo[0] || lo[1] > ahi[1] || hi[1] < alo[1] {
                    return false;
                }
                boxes.iter().any(|(blo, bhi)| {
                    lo[0] <= bhi[0] + REDO_REACH_M
                        && hi[0] >= blo[0] - REDO_REACH_M
                        && lo[1] <= bhi[1] + REDO_REACH_M
                        && hi[1] >= blo[1] - REDO_REACH_M
                })
            });
            if !leg_near && !near(pos) && !near(target[0]) && !near(target[1]) {
                continue;
            }
        }
        let left = w.left_m();
        let route = world
            .walking
            .net
            .route(pos, target[1], (left * 2.0 + 200.0).max(balance::WALK_MAX_M))
            .map(|r| r.between_doors(None, Some(target[0])));
        match route {
            Some(r) => {
                let w = world.walking.walkers.get_mut(&id).expect("walker");
                let walked = w.walked_m;
                *w.route = r;
                w.leg = 0;
                w.along = 0.0;
                w.leg_start_m = 0.0;
                w.state = WalkState::Walking;
                w.walked_m = walked;
                w.enter_leg();
                w.update_pose();
            }
            None => {
                world.walking.walkers.remove(&id);
                crate::day::continue_off_screen(world, id);
            }
        }
    }
}

/// Whose door a walker uses: their household's (`door_for`).
pub(crate) fn walker_who(world: &World, id: CitizenId) -> u64 {
    world.citizens.get(id).map_or(0, |c| key_index(c.household) as u64)
}

/// Count a trip started (for the share on foot).
pub(crate) fn count_trip(world: &mut World, on_foot: bool) {
    let h = (world.time.hour() as usize).min(23);
    let s = &mut world.walking.stats;
    if on_foot {
        s.walked_today += 1;
        s.walked_by_hour[h] += 1;
    } else {
        s.other_today += 1;
        s.other_by_hour[h] += 1;
    }
}

/// Where a walking citizen is, if walked on the map (leader or party).
pub fn walker_of(world: &World, id: CitizenId) -> Option<(CitizenId, &Walker)> {
    if let Some(w) = world.walking.walkers.get(&id) {
        return Some((id, w));
    }
    let c = world.citizens.get(id)?;
    let Location::Travelling(j) = c.location else {
        return None;
    };
    if j.mode != TravelMode::Walking && j.mode != TravelMode::Passenger {
        return None;
    }
    let lead = j.driver?;
    world.walking.walkers.get(&lead).map(|w| (lead, w))
}

/// Every walker's body as a circle (centre, radius) on the crossings, for
/// tests: party members stand beside the leader.
pub fn people_on_crossings(world: &World) -> Vec<([f32; 2], f32)> {
    let mut out = Vec::new();
    for w in world.walking.walkers.values() {
        if w.state != WalkState::Crossing {
            continue;
        }
        out.push((w.pos, 0.3 + 0.7 * (w.party.len().min(1) as f32)));
    }
    out
}
