//! Invented names for what the town's signs say: shops by trade, offices,
//! works. A made-up country, German in its bones: family names and trade
//! words that sound at home there; no real brands or chains.

use super::noise::hash;

/// Family names over shops and works.
const FAMILIES: [&str; 40] = [
    "LINDNER",
    "HOLLMANN",
    "KESSLER",
    "BRANDT",
    "WENDT",
    "RÖDER",
    "ALBERS",
    "MERTENS",
    "VOGT",
    "HARMS",
    "SEIDEL",
    "BRÜCKNER",
    "LORENZ",
    "FALK",
    "ENGEL",
    "KRÜGER",
    "OSTERMANN",
    "TIEDE",
    "BEHREND",
    "SCHAAF",
    "MÖLLER",
    "HAGEDORN",
    "REINKE",
    "STRUCK",
    "WILMS",
    "FRERICHS",
    "DAHLKE",
    "PAULSEN",
    "KOLBE",
    "RIEDEL",
    "AMMANN",
    "GERDES",
    "HÜBNER",
    "LÜDERS",
    "THIEL",
    "BUSCH",
    "NOLTE",
    "ROSENAU",
    "HEYDEN",
    "MARTENS",
];

/// Words of a shop's trade: (prefix, suffix-name pairs) by trade index
/// (`building_com::Trade`).
const TRADES: [&[&str]; 12] = [
    // Café.
    &["CAFÉ", "KONDITOREI", "EISCAFÉ", "STADTCAFÉ", "CAFÉ AM MARKT"],
    // Grocer.
    &["OBST & GEMÜSE", "FEINKOST", "MARKTLADEN", "BIOLADEN"],
    // Florist.
    &["BLUMEN", "BLUMENHAUS", "GÄRTNEREI"],
    // Fashion.
    &["MODE", "MODEHAUS", "SCHUHE", "WÄSCHE"],
    // Bakery.
    &["BÄCKEREI", "BACKSTUBE", "BROTHAUS"],
    // Hardware.
    &["EISENWAREN", "HAUSHALT", "FARBEN", "WERKZEUG"],
    // Butcher.
    &["METZGEREI", "FLEISCHEREI"],
    // Books and paper.
    &["BÜCHER", "BUCHHANDLUNG", "SCHREIBWAREN"],
    // Optician.
    &["OPTIK", "AUGENOPTIK"],
    // Pharmacy (names of places, not families).
    &["APOTHEKE"],
    // Hairdresser.
    &["FRISEUR", "SALON"],
    // Shoes and leather.
    &["LEDERWAREN", "SCHUHHAUS"],
];

/// Places a pharmacy or an inn is named after (invented).
const PLACES: [&str; 10] = [
    "AM MARKT",
    "ZUM LÖWEN",
    "AM TOR",
    "LINDEN",
    "ROSEN",
    "STERN",
    "ADLER",
    "AN DER BRÜCKE",
    "AM RING",
    "KRONEN",
];

/// Offices on a ground floor or in an office block.
const OFFICES: [&str; 10] = [
    "VERSICHERUNG",
    "SPARKASSE",
    "STEUERBERATUNG",
    "REISEBÜRO",
    "IMMOBILIEN",
    "NOTARIAT",
    "ARCHITEKTEN",
    "PRAXIS",
    "KANZLEI",
    "STADTWERKE",
];

/// Kinds of works for a sign over a workshop's door.
const WORKS: [&str; 10] = [
    "TISCHLEREI",
    "SCHLOSSEREI",
    "DRUCKEREI",
    "SPEDITION",
    "METALLBAU",
    "KFZ-WERKSTATT",
    "ZIMMEREI",
    "BRAUEREI",
    "MÜHLE",
    "BAUSTOFFE",
];

fn pick<'a>(items: &[&'a str], h: u32) -> &'a str {
    items[(h as usize) % items.len()]
}

/// Number of trades `shop_name` knows.
pub const TRADE_COUNT: u32 = TRADES.len() as u32;

/// The name over a shop of `trade` (index, see `TRADES`), from a seed.
pub fn shop_name(trade: u32, seed: u32) -> String {
    let words = TRADES[(trade % TRADE_COUNT) as usize];
    let h = hash(seed ^ 0x5bd1_e995);
    let word = pick(words, h);
    match trade % TRADE_COUNT {
        // A pharmacy is named after a place or a sign.
        9 => format!("{} APOTHEKE", pick(&PLACES, h >> 8)),
        // "CAFÉ AM MARKT" stands alone.
        0 if word.contains(' ') => word.to_string(),
        _ => {
            let family = pick(&FAMILIES, h >> 8);
            if h & 0x1000 != 0 {
                format!("{word} {family}")
            } else {
                format!("{family} {word}")
            }
        }
    }
}

/// The name of an office from a seed.
pub fn office_name(seed: u32) -> String {
    let h = hash(seed ^ 0x27d4_eb2d);
    let word = pick(&OFFICES, h);
    match word {
        "SPARKASSE" | "STADTWERKE" | "REISEBÜRO" => word.to_string(),
        _ => format!("{word} {}", pick(&FAMILIES, h >> 8)),
    }
}

/// The name over a works from a seed.
pub fn works_name(seed: u32) -> String {
    let h = hash(seed ^ 0x1656_67b1);
    format!("{} {}", pick(&WORKS, h), pick(&FAMILIES, h >> 8))
}

/// The name on a haulier's lorry from a seed ("SPEDITION KESSLER",
/// "BRANDT LOGISTIK").
pub fn haulier_name(seed: u32) -> String {
    let h = hash(seed ^ 0x7feb_352d);
    let family = pick(&FAMILIES, h >> 8);
    match h % 5 {
        0 | 1 => format!("SPEDITION {family}"),
        2 => format!("{family} LOGISTIK"),
        3 => format!("{family} TRANSPORTE"),
        _ => format!("{family} & SÖHNE"),
    }
}

/// What a school is named after: places and trees of the town (invented, no real school's name).
const SCHOOL_PLACES: [&str; 12] = [
    "AM LINDENHOF",
    "AM TOR",
    "AM RING",
    "AN DER BRÜCKE",
    "AM MARKT",
    "AM HOLZTOR",
    "AM WALL",
    "AN DEN EICHEN",
    "AM STADTPARK",
    "AM KIRCHPLATZ",
    "AM MÜHLBACH",
    "AN DER WEIDE",
];

/// The name at a school's gate from its level (1 primary, 2 secondary, 3 college) and a seed: "GRUNDSCHULE AM
/// TOR", "BRANDT-SCHULE", "GYMNASIUM AM RING", "HOCHSCHULE LINDNER".
pub fn school_name(level: u8, seed: u32) -> String {
    let h = hash(seed ^ 0x3c6e_f372);
    let place = pick(&SCHOOL_PLACES, h >> 4);
    let family = pick(&FAMILIES, h >> 12);
    match (level, h % 4) {
        (1, 0) => format!("{family}-SCHULE"),
        (1, 1) => format!("SCHULE {place}"),
        (1, _) => format!("GRUNDSCHULE {place}"),
        (2, 0) => format!("{family}-GYMNASIUM"),
        (2, 1) => format!("REALSCHULE {place}"),
        (2, 2) => format!("GESAMTSCHULE {family}"),
        (2, _) => format!("GYMNASIUM {place}"),
        (_, 0) => format!("HOCHSCHULE {family}"),
        (_, 1) => format!("AKADEMIE {place}"),
        (_, 2) => format!("KOLLEG {place}"),
        _ => format!("FACHHOCHSCHULE {family}"),
    }
}

/// The name on a removal firm's van from a seed ("UMZÜGE LORENZ").
pub fn removal_name(seed: u32) -> String {
    let h = hash(seed ^ 0x846c_a68b);
    let family = pick(&FAMILIES, h >> 8);
    if h & 1 == 0 {
        format!("UMZÜGE {family}")
    } else {
        format!("{family} UMZÜGE")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_use_only_letters_the_glyphs_draw() {
        let ok = |s: &str| {
            s.chars()
                .all(|c| c == ' ' || super::super::glyphs::width(&c.to_string(), 1.0) > 0.0 && glyph_known(c))
        };
        for seed in 0..400 {
            for t in 0..TRADE_COUNT {
                let n = shop_name(t, seed);
                assert!(ok(&n), "{n}");
                assert!(n.chars().count() <= 26, "{n}");
            }
            assert!(ok(&office_name(seed)));
            assert!(ok(&works_name(seed)));
            assert!(ok(&haulier_name(seed)));
            assert!(ok(&removal_name(seed)));
            for level in 1..=3 {
                let n = school_name(level, seed);
                assert!(ok(&n) && n.chars().count() <= 26, "{n}");
            }
        }
    }

    fn glyph_known(c: char) -> bool {
        !super::super::glyphs::runs(&c.to_string(), 1.0).is_empty()
    }
}
