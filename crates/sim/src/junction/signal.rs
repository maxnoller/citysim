//! Traffic signals: phase plans from the movements, demand per arm, and the controller that advances them.

use super::*;

/// Stage of the current signal phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SignalStage {
    #[default]
    Green,
    Yellow,
    /// Everyone red while the box clears.
    AllRed,
}

/// One phase of a signal plan: which movements have green.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignalPhase {
    /// Arms whose through and right movements are green (left turns too,
    /// permissive: they yield to oncoming traffic).
    pub arms: Vec<u8>,
    /// A protected-left phase: only left turns (and U-turns) of `arms` are
    /// green, and they do not yield.
    pub left_only: bool,
    pub min_green_s: f32,
    pub max_green_s: f32,
}

/// Phase plan of a signalised junction.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignalPlan {
    pub phases: Vec<SignalPhase>,
    /// Coordinated along an avenue: the first phase (the avenue) starts at
    /// a fixed point of a common cycle, shifted by `offset_s`.
    pub coordinated: bool,
    pub cycle_s: f32,
    pub offset_s: f32,
    /// Index of the main road's through phase (where a coordinated signal
    /// starts its cycle and a new signal starts).
    pub main: u8,
}

/// Live state of a signal.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct SignalState {
    pub phase: u8,
    pub stage: SignalStage,
    /// Ticks spent in the current stage.
    pub ticks: u32,
    /// Phase to switch to after the clearance (set when green ends).
    pub next: u8,
}

pub(super) fn phase_allows(phase: &SignalPhase, m: &Movement) -> bool {
    if phase.left_only && balance::RIGHT_TURN_OVERLAP && m.turn == Turn::Right && !phase.arms.contains(&m.from_arm) {
        // The other road's right turns run beside a left-arrow phase
        // (they hug the near corner; the box still keeps them apart).
        return true;
    }
    phase.arms.contains(&m.from_arm) && (!phase.left_only || matches!(m.turn, Turn::Left | Turn::UTurn))
}

/// Phase plan from the arms: opposite approaches share a phase, the main
/// road first; avenues get a protected left phase before their through
/// phase.
pub(super) fn build_plan(roads: &RoadNetwork, n: NodeId, arms: &[Arm], movements: &[Movement]) -> SignalPlan {
    let pockets: Vec<bool> = (0..arms.len())
        .map(|i| {
            movements
                .iter()
                .any(|m| m.from_arm as usize == i && m.from_lane >= arms[i].lanes_in)
        })
        .collect();
    let deg = arms.len();
    let mut groups: Vec<Vec<u8>> = Vec::new();
    let mut used = vec![false; deg];
    for i in 0..deg {
        if used[i] {
            continue;
        }
        used[i] = true;
        let mut g = vec![i as u8];
        if let Some(j) = arms[i].opposite {
            used[j as usize] = true;
            g.push(j);
        }
        groups.push(g);
    }
    let score = |g: &Vec<u8>| -> (u32, u32) {
        let rank: u32 = g.iter().map(|&a| arms[a as usize].kind.rank() as u32 * 10 + 1).sum();
        let lanes: u32 = g.iter().map(|&a| arms[a as usize].lanes_in as u32).sum();
        (rank, lanes)
    };
    // Stable: main group first, the rest in arm order.
    let main = (0..groups.len())
        .max_by(|&a, &b| score(&groups[a]).cmp(&score(&groups[b])).then(b.cmp(&a)))
        .unwrap_or(0);
    let main_group = groups.remove(main);
    groups.insert(0, main_group);
    let mut phases = Vec::new();
    let mut main = 0u8;
    // Two through roads of the same class (avenues crossing): both are
    // main roads, served alike.
    let equal = groups.len() >= 2 && score(&groups[0]) == score(&groups[1]);
    for (k, g) in groups.iter().enumerate() {
        let pocketed =
            balance::POCKET_LEFT_PHASES && g.iter().any(|&a| pockets.get(a as usize).copied().unwrap_or(false));
        let wide = pocketed
            || (balance::SIGNAL_LEFT_PHASES && g.len() == 2 && g.iter().any(|&a| arms[a as usize].lanes_in >= 2));
        if wide {
            phases.push(SignalPhase {
                arms: g.clone(),
                left_only: true,
                min_green_s: balance::SIGNAL_LEFT_MIN_GREEN_S,
                max_green_s: if pocketed {
                    balance::POCKET_LEFT_MAX_GREEN_S
                } else {
                    balance::SIGNAL_LEFT_MAX_GREEN_S
                },
            });
        }
        if k == 0 {
            main = phases.len() as u8;
        }
        phases.push(SignalPhase {
            arms: g.clone(),
            left_only: false,
            min_green_s: balance::SIGNAL_MIN_GREEN_S,
            max_green_s: if pocketed && (k == 0 || equal) {
                // Its lefts wait in pockets: a longer green pays for the
                // left phase's lost time.
                balance::POCKET_MAIN_MAX_GREEN_S
            } else if k == 0 || (equal && k == 1) {
                balance::SIGNAL_MAIN_MAX_GREEN_S
            } else {
                balance::SIGNAL_SIDE_MAX_GREEN_S
            },
        });
    }
    // Coordination along avenues: wherever the main group is an avenue
    // pair crossing or met by lesser roads, the avenue's green starts at a
    // fixed point of a common cycle shifted by the distance along it: a
    // green wave for its platoons. Two avenues crossing are served alike,
    // on demand (holding one for its platoons would starve the other), and
    // so is a crossing of streets.
    let g0 = &groups[0];
    let coordinated = g0.len() == 2 && g0.iter().all(|&a| arms[a as usize].kind == RoadKind::Avenue) && !equal;
    let cycle_s = balance::SIGNAL_COORD_CYCLE_S;
    let offset_s = if coordinated {
        // Canonical axis direction (pointing to +x, or +y when vertical).
        let mut d = arms[g0[0] as usize].dir;
        if d[0] < -1e-3 || (d[0].abs() <= 1e-3 && d[1] < 0.0) {
            d = [-d[0], -d[1]];
        }
        let p = roads.nodes[n].pos;
        let along = geom::dot(p, d);
        (along / balance::SIGNAL_PROGRESSION_SPEED).rem_euclid(cycle_s)
    } else {
        0.0
    };
    SignalPlan {
        phases,
        coordinated,
        cycle_s,
        offset_s,
        main,
    }
}

pub(super) fn ticks(s: f32) -> u32 {
    (s * TICKS_PER_SECOND as f32).round() as u32
}

/// Per-arm demand seen by a signal this tick.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ArmDemand {
    /// A vehicle within detection range wants a non-left movement.
    pub through: bool,
    /// ... a left turn (or U-turn), stuck at the line (calls the protected
    /// left phase).
    pub left: bool,
    /// ... a left turn, anywhere within detection (the through phase
    /// serves it permissively).
    pub through_left: bool,
    /// A vehicle that would reach the line within the passage time
    /// (`SIGNAL_PASSAGE_S`): keeps its phase green (any other movement /
    /// a left turn). Vehicles further back call a phase but do not hold it,
    /// so a green ends in the gap between platoons.
    pub hold_through: bool,
    pub hold_left: bool,
    /// A car holding the green (above) is still pulling away from a queue
    /// (slower than `SIGNAL_DISCHARGE_SPEED`).
    pub discharging: bool,
    /// Cars within detection of the line in this arm's through lanes
    /// (moving or not).
    pub near: u16,
    /// Cars standing in this arm's turn pocket (its front left turner's
    /// count).
    pub pocket: u16,
    /// ... and it is full (but for one).
    pub pocket_full: bool,
    /// Longest a front car calling from this arm has waited, seconds.
    pub wait_s: f32,
    /// People wait to cross this arm (`walk`): a through phase that sends
    /// no traffic from it serves them.
    pub walk_call: bool,
    /// A tram within detection on this arm (not turning left): signal
    /// priority (`balance::TRAM_PRIORITY_EXTEND_S`).
    pub tram: bool,
    /// A vehicle with its lights on comes (`drive`): its arm gets the green.
    pub siren: bool,
}

pub(super) fn phase_demand(phase: &SignalPhase, demand: &[ArmDemand]) -> bool {
    // People waiting to cross (`walk::signal_walk`).
    let walkers = !phase.left_only
        && demand
            .iter()
            .enumerate()
            .any(|(a, d)| d.walk_call && !phase.arms.contains(&(a as u8)));
    walkers
        || phase.arms.iter().any(|&a| {
            let d = demand.get(a as usize).copied().unwrap_or_default();
            if phase.left_only {
                d.left
            } else {
                d.through || d.left || d.through_left
            }
        })
}

/// Advance a signal by one tick. `box_clear`: nobody is inside the box
/// (all-red may end early once it is).
pub(crate) fn tick_signal(j: &mut JunctionState, demand: &[ArmDemand], now: u64, box_clear: bool) {
    let Some(plan) = j.plan.as_ref() else { return };
    if j.control != JunctionControl::Signal || plan.phases.is_empty() {
        return;
    }
    let np = plan.phases.len();
    let s = &mut j.signal;
    if s.phase as usize >= np {
        *s = fresh_signal(Some(plan));
    }
    let main = plan.main;
    s.ticks += 1;
    match s.stage {
        SignalStage::Green => {
            let phase = &plan.phases[s.phase as usize];
            let elapsed = s.ticks;
            // A vehicle with its lights on: the green for its arm, held while
            // it comes; another phase ends as soon as it safely may.
            if let Some(a) = demand.iter().position(|d| d.siren) {
                let serves = |p: &SignalPhase| !p.left_only && p.arms.contains(&(a as u8));
                if serves(phase) {
                    return;
                }
                if elapsed >= ticks(phase.min_green_s.min(balance::SIREN_MIN_GREEN_S))
                    && let Some(next) = (0..np).find(|&p| serves(&plan.phases[p]))
                {
                    s.stage = SignalStage::Yellow;
                    s.ticks = 0;
                    s.next = next as u8;
                }
                return;
            }
            if elapsed < ticks(phase.min_green_s) {
                return;
            }
            // Tram priority: a green that serves a tram coming is held (up to its longest and a little more); a
            // tram at a red ends the running phase now and its phase comes next.
            let tram_on = |p: &SignalPhase| {
                !p.left_only && p.arms.iter().any(|&a| demand.get(a as usize).is_some_and(|d| d.tram))
            };
            if tram_on(phase) {
                if elapsed < ticks(phase.max_green_s + balance::TRAM_PRIORITY_EXTEND_S) {
                    return;
                }
            } else if let Some(p) = (1..np)
                .map(|k| (s.phase as usize + k) % np)
                .find(|&p| tram_on(&plan.phases[p]))
            {
                s.stage = SignalStage::Yellow;
                s.ticks = 0;
                s.next = p as u8;
                return;
            }
            // Next phase with demand: in plan order on a coordinated
            // signal; else the one with the most cars standing (a phase whose
            // cars have waited `SIGNAL_STARVED_S` first), plan order on a tie.
            let order = (1..np).map(|k| (s.phase as usize + k) % np);
            let next = if plan.coordinated || !balance::SIGNAL_BY_QUEUE {
                order.clone().find(|&p| phase_demand(&plan.phases[p], demand))
            } else {
                let score = |p: usize| {
                    let ph = &plan.phases[p];
                    let mut cars = 0u32;
                    let mut starved = false;
                    for &a in &ph.arms {
                        let d = demand.get(a as usize).copied().unwrap_or_default();
                        let q = j.queue.get(a as usize).copied().unwrap_or(0);
                        starved |= d.wait_s >= balance::SIGNAL_STARVED_S;
                        cars += if ph.left_only {
                            d.pocket.max(d.left as u16) as u32 * balance::SIGNAL_POCKET_WEIGHT
                        } else {
                            q.saturating_sub(d.pocket) as u32
                        };
                    }
                    (starved, cars)
                };
                // A through phase whose own left phase is called comes after
                // it (lefts lead: a full pocket would block the inner lane).
                let left_first = |p: usize| {
                    let ph = &plan.phases[p];
                    !ph.left_only
                        && plan.phases.iter().enumerate().any(|(q, l)| {
                            q != s.phase as usize
                                && l.left_only
                                && l.arms == ph.arms
                                && l.arms.iter().any(|&a| {
                                    demand
                                        .get(a as usize)
                                        .is_some_and(|d| d.pocket >= balance::SIGNAL_LEFT_FIRST_CARS)
                                })
                        })
                };
                // Roads take turns: after a through phase, its own road's
                // phases wait while another road has demand.
                let cur = &plan.phases[s.phase as usize];
                let other_road = order
                    .clone()
                    .any(|p| plan.phases[p].arms != cur.arms && phase_demand(&plan.phases[p], demand));
                let turn_over = |p: usize| !cur.left_only && other_road && plan.phases[p].arms == cur.arms;
                order
                    .filter(|&p| phase_demand(&plan.phases[p], demand) && !left_first(p) && !turn_over(p))
                    .enumerate()
                    .max_by(|(ia, a), (ib, b)| score(*a).cmp(&score(*b)).then(ib.cmp(ia)))
                    .map(|(_, p)| p)
            };
            let Some(mut next) = next else {
                // Nobody else waits: rest in this phase.
                return;
            };
            // A running phase holds for cars about to reach the line that
            // it serves (a left phase for left turners, moving or not).
            let mine = phase.arms.iter().any(|&a| {
                let d = demand.get(a as usize).copied().unwrap_or_default();
                if phase.left_only {
                    d.hold_left
                } else {
                    d.hold_through || d.hold_left
                }
            });
            // Pressure gap-out: once this phase's standing queues have
            // discharged, the cars still arriving hold the green only while
            // they outweigh the queue standing for another phase.
            let served = phase
                .arms
                .iter()
                .map(|&a| j.queue.get(a as usize).copied().unwrap_or(0))
                .max()
                .unwrap_or(0);
            let (mut discharging, mut arriving) = (false, 0u32);
            for &a in &phase.arms {
                let d = demand.get(a as usize).copied().unwrap_or_default();
                discharging |= d.discharging;
                arriving += d.near as u32;
            }
            let waiting = plan
                .phases
                .iter()
                .filter(|p| p.arms != phase.arms && !p.left_only)
                .map(|p| {
                    p.arms
                        .iter()
                        .map(|&a| j.queue.get(a as usize).copied().unwrap_or(0) as u32)
                        .sum::<u32>()
                })
                .max()
                .unwrap_or(0);
            let holding = mine;
            // A full pocket on the road being served: its lefts spill into
            // the inner lane, so the green is held no longer than the usual
            // maximum (its left phase comes sooner).
            let max_green = if !phase.left_only
                && phase
                    .arms
                    .iter()
                    .any(|&a| demand.get(a as usize).is_some_and(|d| d.pocket_full))
            {
                phase.max_green_s.min(balance::POCKET_FULL_MAX_GREEN_S)
            } else {
                phase.max_green_s
            };
            let mine = mine
                && (phase.left_only
                    || discharging
                    || served > balance::SIGNAL_DISCHARGED_CARS
                    || waiting < balance::SIGNAL_SWITCH_QUEUE_CARS as u32
                    || arriving * balance::SIGNAL_SWITCH_RATIO >= waiting);
            let mut end = !mine || elapsed >= ticks(max_green);
            if plan.coordinated {
                let c = ticks(plan.cycle_s).max(1) as u64;
                let t = (now + c - (ticks(plan.offset_s) as u64 % c)) % c;
                let clear = ticks(balance::SIGNAL_YELLOW_S + balance::SIGNAL_ALL_RED_S) as u64;
                if s.phase == main {
                    // The avenue keeps green until its share of the cycle
                    // is used (a platoon is on its way; queues elsewhere do
                    // not cut it short).
                    let hold = (c as f32 * balance::SIGNAL_COORD_MAIN_SHARE) as u64;
                    let end = (!holding || elapsed >= ticks(max_green)) && (!holding || t >= hold);
                    // An empty avenue gaps out early (the phase returns
                    // at the next cycle start anyway).
                    let end = end && t + clear < c;
                    if end {
                        s.stage = SignalStage::Yellow;
                        s.ticks = 0;
                        s.next = next as u8;
                    }
                    return;
                } else if t + clear >= c {
                    // Force-off so the avenue turns green on time.
                    end = true;
                    next = main as usize;
                }
            }
            if end {
                s.stage = SignalStage::Yellow;
                s.ticks = 0;
                s.next = next as u8;
            }
        }
        SignalStage::Yellow => {
            if s.ticks >= ticks(balance::SIGNAL_YELLOW_S) {
                s.stage = SignalStage::AllRed;
                s.ticks = 0;
            }
        }
        SignalStage::AllRed => {
            let min = ticks(balance::SIGNAL_ALL_RED_S);
            if s.ticks >= min && (box_clear || !balance::SIGNAL_ALL_RED_WAITS_FOR_BOX || s.ticks >= 3 * min) {
                s.stage = SignalStage::Green;
                s.ticks = 0;
                s.phase = s.next.min(np as u8 - 1);
            }
        }
    }
}

/// Estimated seconds until arm `arm`'s main aspect changes.
pub(super) fn time_to_change(j: &JunctionState, arm: usize, any_demand_elsewhere: bool) -> Option<f32> {
    let plan = j.plan.as_ref()?;
    let s = j.signal;
    let tps = TICKS_PER_SECOND as f32;
    let el = s.ticks as f32 / tps;
    let phase = plan.phases.get(s.phase as usize)?;
    let green_here = phase.arms.contains(&(arm as u8)) && !phase.left_only;
    let clear = balance::SIGNAL_YELLOW_S + balance::SIGNAL_ALL_RED_S;
    match s.stage {
        SignalStage::Yellow if green_here => Some((balance::SIGNAL_YELLOW_S - el).max(0.0)),
        SignalStage::Green if green_here => {
            if !any_demand_elsewhere {
                None
            } else {
                Some((phase.min_green_s - el).max(0.0))
            }
        }
        _ => {
            // Red: remaining clearance plus the greens of the phases before
            // this arm's next through phase (at their minimum).
            let mut t = match s.stage {
                SignalStage::Green => (phase.min_green_s - el).max(0.0) + clear,
                SignalStage::Yellow => (balance::SIGNAL_YELLOW_S - el).max(0.0) + balance::SIGNAL_ALL_RED_S,
                SignalStage::AllRed => (balance::SIGNAL_ALL_RED_S - el).max(0.0),
            };
            let np = plan.phases.len();
            let start = if s.stage == SignalStage::Green {
                s.phase as usize + 1
            } else {
                s.next as usize
            };
            for k in 0..np {
                let p = &plan.phases[(start + k) % np];
                if p.arms.contains(&(arm as u8)) && !p.left_only {
                    return Some(t);
                }
                t += p.min_green_s + clear;
            }
            None
        }
    }
}
