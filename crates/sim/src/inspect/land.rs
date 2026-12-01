//! What a building's land is worth and why, in words (`inspect::land`).

use crate::fields::Layer;
use crate::land::{self, LandParts};
use crate::{BuildingId, RoadKind, Use, World, balance};

/// One thing that raises or lowers the value of a building's land.
#[derive(Debug, Clone, PartialEq)]
pub struct LandReason {
    /// "Noisy: the avenue", "Clean air", "Shops within a walk".
    pub text: String,
    /// Raises the value (else lowers it).
    pub good: bool,
    /// How much it moves the value (0..1), for ordering.
    pub weight: f32,
}

/// A building's land: what it is worth, what raises and lowers it, and
/// whether its district is declining.
#[derive(Debug, Clone, PartialEq)]
pub struct LandView {
    /// Land value, 0..1, and as a price per square metre.
    pub value: f32,
    pub price_m2: u32,
    /// "High", "Good", "Middling", "Low", "Poor".
    pub band: &'static str,
    /// The day's noise (dB(A)), air (index points), ground (points).
    pub noise_db: f32,
    pub air: f32,
    pub ground: f32,
    /// What raises and lowers it, the strongest first.
    pub reasons: Vec<LandReason>,
    /// Its value has fallen well below what it was: why ("Declining: bad
    /// air from the works upwind").
    pub declining: Option<String>,
    /// How much what stands there wants to stand there (0..1), and the
    /// level its land lets it grow to.
    pub desirability: f32,
    pub level_cap: u8,
}

/// Land value as a price per square metre (for show).
pub fn price_m2(value: f32) -> u32 {
    let p = 60.0 + 1400.0 * libm::powf(value.clamp(0.0, 1.0), 1.6);
    (libm::roundf(p / 10.0) * 10.0) as u32
}

/// A value in words.
pub fn value_band(value: f32) -> &'static str {
    match value {
        v if v >= 0.6 => "High",
        v if v >= 0.45 => "Good",
        v if v >= 0.3 => "Middling",
        v if v >= 0.15 => "Low",
        _ => "Poor",
    }
}

/// The land of building `id` (`None` if it is gone). Looks at the roads and
/// works within a few hundred metres to name what is loud or dirty: call it
/// for the selected building, not for every building every frame.
pub fn land(world: &World, id: BuildingId) -> Option<LandView> {
    let b = world.buildings.get(id)?;
    let spot = land::spot_of(b);
    let p = land::parts_at(world, spot);
    let value = land::value_at(world, spot);
    let slow = world.fields.at(Layer::ValueSlow, spot);
    let mut reasons = Vec::new();
    let mut add = |text: String, good: bool, weight: f32| reasons.push(LandReason { text, good, weight });
    // Noise.
    let noise = p.noise_pen();
    if noise > 0.2 {
        add(
            format!("Noisy: {}", loudest(world, spot)),
            false,
            balance::VALUE_NOISE * noise,
        );
    } else if p.noise_db <= balance::NOISE_QUIET_DB - 3.0 {
        let quiet = if b.has_homes() { "Quiet at home" } else { "Quiet" };
        add(quiet.into(), true, 0.05);
    }
    // Air and ground.
    let air = p.air_pen();
    if air > 0.15 {
        add(
            format!("Bad air: {}", dirt(world, spot)),
            false,
            balance::VALUE_AIR * air,
        );
    } else if p.air <= balance::AIR_CLEAN {
        add("Clean air".into(), true, 0.05);
    }
    if p.ground_pen() > 0.15 {
        add(
            "Spoilt ground from industry".into(),
            false,
            balance::VALUE_GROUND * p.ground_pen(),
        );
    }
    if p.works > 0.3 && !b.uses.has(Use::Industry) {
        add("Industry next door".into(), false, balance::VALUE_WORKS * p.works);
    }
    if p.hooks.crime > 0.15 {
        let text = if p.hooks.crime > 0.6 {
            "Break-ins all around"
        } else {
            "Break-ins nearby"
        };
        add(text.into(), false, balance::VALUE_CRIME * p.hooks.crime);
    }
    // What is near.
    let on_plaza = crate::day::on_a_plaza(world, b);
    if p.green > 0.35 {
        let text = if on_plaza {
            "Faces a square"
        } else {
            "A park or square nearby"
        };
        add(text.into(), true, balance::VALUE_GREEN * p.green);
    }
    if p.water > 0.3 {
        add("By the river".into(), true, balance::VALUE_WATER * p.water);
    }
    if p.shops > 0.3 {
        add("Shops within a walk".into(), true, balance::VALUE_SHOPS * p.shops);
    }
    if p.work > 0.3 {
        add("Work within a walk".into(), true, balance::VALUE_WORK * p.work);
    }
    if p.centre > 0.3 {
        let pedestrian = on_pedestrian(world, spot);
        let text = if pedestrian {
            "On a pedestrian street"
        } else if p.centre > 0.75 {
            "In the town centre"
        } else {
            "Near the town centre"
        };
        add(text.into(), true, balance::VALUE_CENTRE * p.centre);
    }
    reasons.sort_by(|a, b| b.weight.total_cmp(&a.weight));
    let declining = (value < slow - balance::VALUE_DECLINE).then(|| {
        let why = reasons
            .iter()
            .find(|r| !r.good)
            .map_or("its value is falling".to_string(), |r| lower_first(&r.text));
        format!("Declining: {why}")
    });
    let desirability = land::desirability(b.zone, &p, value);
    let mut level_cap = b.level.max(1);
    while level_cap < balance::MAX_LEVEL[crate::derived::zone_index(b.zone).min(4)]
        && land::level_allowed(b.zone, level_cap + 1, desirability)
    {
        level_cap += 1;
    }
    Some(LandView {
        value,
        price_m2: price_m2(value),
        band: value_band(value),
        noise_db: p.noise_db,
        air: p.air,
        ground: p.ground,
        reasons,
        declining,
        desirability,
        level_cap,
    })
}

fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_lowercase().chain(c).collect(),
        None => String::new(),
    }
}

/// Within this of a spot, roads and works are looked at to name a noise.
const NEAR_M: f32 = 220.0;

/// The noisiest thing near `spot`, in words: a road by its kind, the works,
/// the bars at night.
fn loudest(world: &World, spot: [f32; 2]) -> String {
    let f = &world.fields;
    let mut best: Option<(f32, &'static str)> = None;
    let mut consider = |level: f32, name: &'static str| {
        if best.is_none_or(|b| level > b.0) {
            best = Some((level, name));
        }
    };
    for seg in world.roads.segments.values() {
        let (lo, hi) = seg.curve.bounds();
        if spot[0] < lo[0] - NEAR_M || spot[0] > hi[0] + NEAR_M || spot[1] < lo[1] - NEAR_M || spot[1] > hi[1] + NEAR_M
        {
            continue;
        }
        let n = libm::ceilf(seg.length / 8.0).max(1.0) as u32;
        let (mut d, mut at) = (f32::MAX, seg.pose(0.0, 0.0).pos);
        for k in 0..=n {
            let q = seg.pose(seg.length * k as f32 / n as f32, 0.0).pos;
            let dk = crate::geom::dist(q, spot);
            if dk < d {
                (d, at) = (dk, q);
            }
        }
        if d > NEAR_M {
            continue;
        }
        let name = match seg.kind {
            RoadKind::Highway | RoadKind::Ramp => "the highway",
            RoadKind::Avenue => "the avenue",
            RoadKind::Pedestrian => "the pedestrian street",
            RoadKind::Street | RoadKind::Narrow => "the street",
        };
        consider(f.at(Layer::NoiseDay, at) - d * balance::NOISE_DB_PER_M, name);
    }
    let ix = crate::spatial::buildings(world);
    let mut slots = Vec::new();
    ix.query(
        [spot[0] - NEAR_M, spot[1] - NEAR_M],
        [spot[0] + NEAR_M, spot[1] + NEAR_M],
        &mut slots,
    );
    for s in slots {
        let Some(id) = world.buildings.key_at(s as usize) else {
            continue;
        };
        let b = &world.buildings[id];
        let at = land::spot_of(b);
        let d = crate::geom::dist(at, spot);
        if d > NEAR_M {
            continue;
        }
        if b.uses.has(Use::Industry) {
            consider(f.at(Layer::NoiseDay, at) - d * balance::NOISE_DB_PER_M, "the works");
        } else if b.has_customers() && d < 60.0 {
            consider(
                f.at(Layer::NoiseDay, at) - 3.0 - d * balance::NOISE_DB_PER_M,
                "bars and cafés at night",
            );
        }
    }
    best.map_or("traffic", |b| b.1).to_string()
}

/// Where the bad air at `spot` comes from, in words: works upwind, or the
/// traffic.
fn dirt(world: &World, spot: [f32; 2]) -> &'static str {
    let toward = crate::fields::wind(world).dir();
    let prevailing = [
        libm::cosf(balance::WIND_TOWARD_RAD),
        libm::sinf(balance::WIND_TOWARD_RAD),
    ];
    let upwind = |at: [f32; 2], d: [f32; 2]| {
        let v = [spot[0] - at[0], spot[1] - at[1]];
        let len = libm::sqrtf(v[0] * v[0] + v[1] * v[1]).max(1.0);
        (v[0] * d[0] + v[1] * d[1]) / len > 0.5
    };
    let works = world.buildings.values().filter(|b| b.uses.has(Use::Industry)).any(|b| {
        let at = land::spot_of(b);
        crate::geom::dist(at, spot) < 700.0 && (upwind(at, toward) || upwind(at, prevailing))
    });
    if works {
        "smoke from the works upwind"
    } else {
        "exhaust from the traffic"
    }
}

/// Is `spot` within a few metres of a pedestrian street?
fn on_pedestrian(world: &World, spot: [f32; 2]) -> bool {
    world
        .roads
        .segments
        .values()
        .filter(|s| s.kind == RoadKind::Pedestrian)
        .any(|seg| {
            let n = libm::ceilf(seg.length / 4.0).max(1.0) as u32;
            (0..=n).any(|k| crate::geom::dist(seg.pose(seg.length * k as f32 / n as f32, 0.0).pos, spot) < 22.0)
        })
}

/// The parts of a building's land (the numbers behind [`land`]).
pub fn land_parts(world: &World, id: BuildingId) -> Option<LandParts> {
    let b = world.buildings.get(id)?;
    Some(land::parts_at(world, land::spot_of(b)))
}

/// The city's land at a glance (the maps tray): how many residents live in
/// bad air or noise, what homes' land is worth, how many are declining.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LandSummary {
    /// Shares of residents whose home's air is dirty (past the middle of
    /// the clean..bad range) and whose home is loud (over 60 dB(A)).
    pub residents_bad_air: f32,
    pub residents_noisy: f32,
    /// Mean land value of homes (by residents) and its price per m².
    pub home_value: f32,
    pub home_price_m2: u32,
    /// Homes whose land is declining.
    pub declining_homes: u32,
    /// The worst air any home has (index points).
    pub worst_air: f32,
}

/// [`LandSummary`] of the city now: one pass over the buildings (call it a
/// few times a second at most).
pub fn land_summary(world: &World) -> LandSummary {
    let mid = 0.5 * (balance::AIR_CLEAN + balance::AIR_BAD);
    let (mut people, mut dirty, mut loud, mut value) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    let mut s = LandSummary::default();
    for b in world.buildings.values().filter(|b| b.has_homes()) {
        let spot = land::spot_of(b);
        let n = b.residents() as f64;
        let air = world.fields.at(Layer::AirDay, spot);
        let noise = world.fields.at(Layer::NoiseDay, spot);
        let v = land::value_at(world, spot);
        people += n;
        if air > mid {
            dirty += n;
        }
        if noise > 60.0 {
            loud += n;
        }
        value += v as f64 * n;
        s.worst_air = s.worst_air.max(air);
        if v < world.fields.at(Layer::ValueSlow, spot) - balance::VALUE_DECLINE {
            s.declining_homes += 1;
        }
    }
    if people > 0.0 {
        s.residents_bad_air = (dirty / people) as f32;
        s.residents_noisy = (loud / people) as f32;
        s.home_value = (value / people) as f32;
    }
    s.home_price_m2 = price_m2(s.home_value);
    s
}
