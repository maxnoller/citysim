//! Names and portraits: a citizen's given and family name and a building's name from its seed, the portrait's
//! colours.

use super::*;

pub(super) const FIRST: [&str; 64] = [
    "Ada", "Bram", "Cleo", "Dario", "Elin", "Femi", "Greta", "Hugo", "Ines", "Jonas", "Kaia", "Lior", "Mara", "Nils",
    "Odile", "Pavel", "Quinn", "Rosa", "Sami", "Tilde", "Umar", "Vera", "Wim", "Xenia", "Yara", "Zeno", "Alba",
    "Benno", "Carys", "Dmitri", "Edda", "Felix", "Gaia", "Henrik", "Ida", "Jasper", "Klara", "Luca", "Mina", "Noor",
    "Otto", "Priya", "Rafael", "Selma", "Teo", "Uma", "Viggo", "Wanda", "Yusuf", "Zora", "Aron", "Bea", "Cyril",
    "Dana", "Emil", "Fleur", "Gideon", "Hana", "Ivo", "Juno", "Kofi", "Lena", "Milo", "Nadia",
];

pub(super) const LAST: [&str; 48] = [
    "Abbing",
    "Brandt",
    "Castell",
    "Dorsey",
    "Ekdahl",
    "Ferrin",
    "Gallo",
    "Holm",
    "Ibarra",
    "Jansen",
    "Kovac",
    "Lindqvist",
    "Moreau",
    "Novak",
    "Okafor",
    "Pereira",
    "Quist",
    "Rahman",
    "Sato",
    "Tamm",
    "Urquhart",
    "Varga",
    "Weller",
    "Yilmaz",
    "Zeller",
    "Arnaud",
    "Bianchi",
    "Calder",
    "Duarte",
    "Engel",
    "Fournier",
    "Grieg",
    "Haddad",
    "Iversen",
    "Jurado",
    "Keller",
    "Lund",
    "Marsh",
    "Nakamura",
    "Olsen",
    "Petrov",
    "Reyes",
    "Strand",
    "Thorne",
    "Uddin",
    "Vos",
    "Wilde",
    "Ziegler",
];

pub(super) fn mix(seed: u32, salt: u32) -> u32 {
    let mut x = seed ^ salt.wrapping_mul(0x9E37_79B9);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^ (x >> 16)
}

/// First name from a citizen's seed.
pub fn first_name(seed: u32) -> &'static str {
    FIRST[mix(seed, 1) as usize % FIRST.len()]
}

/// Family name from a household's seed (shared by its members).
pub fn family_name(seed: u32) -> &'static str {
    LAST[mix(seed, 2) as usize % LAST.len()]
}

/// A citizen's first name, never the same as an older member's of their
/// household.
pub fn given_name(world: &World, id: CitizenId) -> &'static str {
    let Some(c) = world.citizens.get(id) else {
        return "Someone";
    };
    let taken: Vec<&str> = world
        .households
        .get(c.household)
        .map(|h| {
            h.citizens
                .iter()
                .take_while(|&&m| m != id)
                .filter_map(|&m| world.citizens.get(m).map(|mc| first_name(mc.seed)))
                .collect()
        })
        .unwrap_or_default();
    let k = mix(c.seed, 1) as usize;
    (0..FIRST.len())
        .map(|i| FIRST[(k + i * 7) % FIRST.len()])
        .find(|n| !taken.contains(n))
        .unwrap_or(FIRST[k % FIRST.len()])
}

/// "Mara Holm".
pub fn name(world: &World, id: CitizenId) -> String {
    let Some(c) = world.citizens.get(id) else {
        return "Someone who left".into();
    };
    let family = world.households.get(c.household).map_or(0, |h| h.seed);
    format!("{} {}", given_name(world, id), family_name(family))
}

/// A small face drawn from a seed: colours are sRGB `0..=1`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Portrait {
    pub skin: [f32; 3],
    pub hair: [f32; 3],
    pub shirt: [f32; 3],
    /// 0 short, 1 long, 2 bun, 3 none (bald).
    pub hair_style: u8,
    /// Grey hair, small head: from the life stage.
    pub stage: LifeStage,
}

pub(super) const SKINS: [[f32; 3]; 6] = [
    [0.96, 0.82, 0.70],
    [0.91, 0.74, 0.60],
    [0.80, 0.60, 0.45],
    [0.66, 0.47, 0.34],
    [0.50, 0.35, 0.25],
    [0.36, 0.25, 0.18],
];

pub(super) const HAIRS: [[f32; 3]; 6] = [
    [0.15, 0.11, 0.08],
    [0.35, 0.22, 0.12],
    [0.62, 0.42, 0.22],
    [0.85, 0.70, 0.42],
    [0.55, 0.20, 0.10],
    [0.08, 0.08, 0.09],
];

pub(super) const SHIRTS: [[f32; 3]; 8] = [
    [0.30, 0.55, 0.85],
    [0.85, 0.40, 0.35],
    [0.35, 0.70, 0.50],
    [0.90, 0.72, 0.30],
    [0.55, 0.45, 0.80],
    [0.25, 0.30, 0.38],
    [0.90, 0.55, 0.65],
    [0.45, 0.65, 0.70],
];

pub fn portrait(seed: u32, stage: LifeStage) -> Portrait {
    let h = mix(seed, 3);
    let mut hair = HAIRS[(h >> 8) as usize % HAIRS.len()];
    if stage == LifeStage::Senior {
        hair = [0.78, 0.78, 0.80];
    }
    Portrait {
        skin: SKINS[h as usize % SKINS.len()],
        hair,
        shirt: SHIRTS[(h >> 16) as usize % SHIRTS.len()],
        hair_style: ((h >> 24) % 4) as u8,
        stage,
    }
}

/// "Shop on Lindqvist Street"-like name of a building: its kind and a
/// family name from its seed.
pub fn building_name(world: &World, b: BuildingId) -> String {
    let Some(bd) = world.buildings.get(b) else {
        return "A building that is gone".into();
    };
    let who = family_name(bd.seed);
    // Named for its ground floor.
    match bd.uses.first().map(|s| s.kind) {
        Some(Use::Homes) | None if bd.home_capacity() > 6 => format!("{who} House flats"),
        Some(Use::Homes) | None => format!("The {who} home"),
        Some(Use::Shops) if bd.has_homes() => format!("{who}'s, with flats above"),
        Some(Use::Offices) => format!("{who} Offices"),
        Some(Use::Shops) if bd.level >= 3 => format!("{who} Offices"),
        Some(Use::Shops) => format!("{who}'s shop"),
        Some(Use::Industry) => format!("{who} Works"),
        Some(Use::Public) => bd
            .placed
            .map_or_else(|| format!("{who} Hall"), |p| p.spec().name.to_string()),
    }
}
