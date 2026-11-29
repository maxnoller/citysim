//! The one colour palette every 3D surface takes its colour from, so the
//! whole diorama stays consistent. sRGB hex values; meshes store them as
//! linear vertex colours via [`lin`].

use bevy::prelude::*;

const fn c(hex: u32) -> Color {
    Color::srgb_u32(hex)
}

/// Linear RGBA for a vertex-colour attribute.
pub fn lin(color: Color) -> [f32; 4] {
    color.to_linear().to_f32_array()
}

/// Multiply a colour's brightness (in linear space) by `k`.
pub fn shade(color: Color, k: f32) -> Color {
    let l = color.to_linear();
    Color::linear_rgba(l.red * k, l.green * k, l.blue * k, l.alpha)
}

/// Mix two colours in linear space (`t = 0` -> `a`).
pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let (a, b) = (a.to_linear(), b.to_linear());
    Color::linear_rgba(
        a.red + (b.red - a.red) * t,
        a.green + (b.green - a.green) * t,
        a.blue + (b.blue - a.blue) * t,
        a.alpha + (b.alpha - a.alpha) * t,
    )
}

// ------------------------------------------------------------ ground
pub const GRASS: Color = c(0x7FA65A);
pub const GRASS_LIGHT: Color = c(0x8DB365);
pub const GRASS_DARK: Color = c(0x6F9550);
pub const EARTH: Color = c(0xB7A77F);
/// Countryside beyond the playable map: a touch drier and duller.
pub const GRASS_OUTSIDE: Color = c(0x86A260);

// ------------------------------------------------------------ roads
pub const ASPHALT: Color = c(0x3F4247);
pub const ASPHALT_HIGHWAY: Color = c(0x36393E);
pub const MARKING: Color = c(0xE8E4D8);
pub const SIDEWALK: Color = c(0xB9B4A8);
pub const KERB: Color = c(0x9A958A);
pub const GUARDRAIL: Color = c(0xC9CCCF);
pub const GRAVEL: Color = c(0x9C9584);
/// Concrete of motorway barriers.
pub const BARRIER: Color = c(0xBDB8AD);
pub const LAMP: Color = c(0x5E656B);
pub const LAMP_GLASS: Color = c(0xF4EED8);
/// Motorway direction signs.
pub const SIGN_BLUE: Color = c(0x1F4F9C);
/// Road signs (continental): the white face, red rims, the priority road's
/// yellow, black lettering, the grey poles and backs, the bus stop's green.
pub const SIGN_WHITE: Color = c(0xF1EFE8);
pub const SIGN_RED: Color = c(0xC8322B);
pub const SIGN_YELLOW: Color = c(0xF2BE2C);
pub const SIGN_BLACK: Color = c(0x202225);
pub const SIGN_POLE: Color = c(0xA9AEB2);
pub const SIGN_BACK: Color = c(0x8E9396);
pub const BUS_GREEN: Color = c(0x1F7A4A);
/// Old-style street lanterns and their posts (dark green-grey cast iron).
pub const LANTERN: Color = c(0x2F3A36);
/// Tree grates and bollards: cast iron.
pub const CAST_IRON: Color = c(0x3A3D40);
/// Bus shelter glass (opaque in this look: a pale blue-grey).
pub const SHELTER_GLASS: Color = c(0xA9C3CF);
/// Red surfacing of cycle tracks.
pub const CYCLE_TRACK: Color = c(0xA5503F);
pub const MEDIAN_GRASS: Color = c(0x6E9A4E);

// ------------------------------------------------------------ water
/// River water (deep): the shader lightens the shallows and adds the sky.
pub const WATER: Color = c(0x2A5560);
/// Wet mud of a river bank.
pub const RIVER_MUD: Color = c(0x6B5B45);
/// Reeds at the water's edge.
pub const REED: Color = c(0x7D8A45);
/// Brick of a quay wall.
pub const QUAY_BRICK: Color = c(0x8E5A46);

// ------------------------------------------------------------ houses
/// Rendered fronts of the town's houses and blocks (the look: German in
/// its bones): pastel ochre, cream, pink, white, a pale green and a pale
/// grey-blue for variety. Trim and window surrounds are `STONE`.
pub const TOWN_RENDERS: [Color; 8] = [
    c(0xE8C98A), // ochre
    c(0xF0DDB0), // pale ochre
    c(0xF3EAD6), // cream
    c(0xF6F2EA), // white
    c(0xEBC3B4), // old pink
    c(0xE2B49C), // salmon
    c(0xD5DCC2), // pale green
    c(0xD3DADF), // pale grey-blue
];
/// Tiled roofs of the town: red and brown clay.
pub const TOWN_ROOFS: [Color; 5] = [
    c(0xA8452F), // red tile
    c(0x8E3B2C), // dark red
    c(0xB5553C), // terracotta
    c(0x7A4A36), // brown
    c(0x6B3F30), // dark brown
];
/// Facing bricks: red, orange, brown, buff, grey-brown.
pub const BRICKS: [Color; 5] = [c(0x9E5A48), c(0xAD7259), c(0x8A5E4E), c(0xC9A886), c(0x957D6F)];
/// Front doors.
pub const DOORS: [Color; 7] = [
    c(0x5A4030), // stained wood
    c(0x2F4F6F), // navy
    c(0x7A2E2A), // oxblood
    c(0x2E5E4A), // green
    c(0xEDE7D8), // white
    c(0x2A2D31), // black
    c(0xC9973E), // mustard
];
/// Window shutters.
pub const SHUTTERS: [Color; 5] = [c(0x4F6B4A), c(0x3E5F7A), c(0x7A3530), c(0x5C6670), c(0xE9E1CC)];
/// Stone for sills, lintels, cornices and copings.
pub const STONE: Color = c(0xD9D2C2);
/// Trim of the town's rendered fronts: window surrounds, cornices, string
/// courses (sandstone, a warm sandstone, a pale stone, white).
pub const TOWN_TRIMS: [Color; 4] = [c(0xE4D9C0), c(0xD6C29C), c(0xD9D2C2), c(0xF3EEE3)];
/// Plinths and rusticated ground floors: grey, brown and red sandstone,
/// granite.
pub const PLINTHS: [Color; 4] = [c(0xB3A890), c(0xA39078), c(0x9C9A94), c(0xB49882)];
/// Glass of the town's windows (darker than a shop's: rooms behind).
pub const TOWN_GLASS: Color = c(0x4E6574);
/// Shop awnings: muted fabric colours.
pub const AWNINGS: [Color; 6] = [
    c(0x2F5A46),
    c(0x7A2E2A),
    c(0x2E3F5C),
    c(0xB38A3E),
    c(0x5C6168),
    c(0xA8483A),
];
/// Painted shop fronts and fascias: dark green, dark brown, dark blue-grey,
/// cream, grey, oxblood.
pub const SHOP_FRONTS: [Color; 6] = [
    c(0x2E3A33),
    c(0x4A2E26),
    c(0x2C3440),
    c(0xE9E3D3),
    c(0x6B6E70),
    c(0x5E2623),
];
/// Letters on fascias: gold, cream, black.
pub const SIGN_INKS: [Color; 3] = [c(0xD9B45A), c(0xF3EBD8), c(0x23262A)];
/// A pharmacy's green cross.
pub const PHARMACY_GREEN: Color = c(0x1E9E4A);
/// Dark metal: gutters, railings, window bars on modern blocks.
pub const METAL_DARK: Color = c(0x3B4046);
/// Profiled cladding on works and warehouses.
pub const CLADDING: [Color; 7] = [
    c(0xC9C4BA),
    c(0x9DB0BC),
    c(0xA9B9A4),
    c(0xD8CBA6),
    c(0xB8C0C6),
    c(0xC2A58A),
    c(0x7F96A8),
];
/// Shipping containers.
pub const CONTAINERS: [Color; 6] = [
    c(0xB8432F),
    c(0x2F6FB5),
    c(0x3F8A5A),
    c(0xD9A441),
    c(0x8A8F94),
    c(0x7A3B5A),
];
pub const WINDOW: Color = c(0x6F8FA6);
pub const WINDOW_FRAME: Color = c(0xF7F1E5);
pub const DOOR: Color = c(0x5A4030);
pub const HEDGE: Color = c(0x4A7F42);
pub const FENCE: Color = c(0xEFE9DC);
pub const PATH: Color = c(0xCFC6B0);

// ------------------------------------------------------------ shops / offices
pub const SHOP_WALLS: [Color; 2] = [c(0xE9EEF2), c(0xF3EFE6)];
pub const GLASS: Color = c(0x7FB2D0);
pub const OFFICE_WALLS: [Color; 6] = [
    c(0xE9EEF2),
    c(0xF3EFE6),
    c(0xD9C7A7), // warm stone
    c(0xC98B6B), // brick
    c(0xA9ADB0), // concrete
    c(0xE3CFA6), // sandstone
];
pub const ACCENTS: [Color; 4] = [c(0xE0564A), c(0x2F8FCB), c(0xF2B33D), c(0x3FA66B)];
pub const ROOF_FLAT: Color = c(0xA9A9A2);
pub const ROOF_DETAIL: Color = c(0x8F959A);
pub const PAVING: Color = c(0xC4BEB0);

// ------------------------------------------------------------ industry
pub const INDUSTRY_ROOF: Color = c(0x7D868C);
pub const INDUSTRY_STRIPE: Color = c(0xD98F3E);
pub const BRICK: Color = c(0x8E3B34);
pub const TANK: Color = c(0xAEB6BB);
pub const CRATE: Color = c(0xA47B4F);
pub const YARD_CONCRETE: Color = c(0xA8A397);

// ------------------------------------------------------------ the edge of town
// Houses, slab blocks, offices, the discount market and the works.
/// White and off-white render: most houses at the edge of town.
pub const EDGE_WHITES: [Color; 4] = [c(0xF5F2EB), c(0xEFEBE2), c(0xF8F6F1), c(0xE8E4DA)];
/// Pale pastel render for some houses: pale yellow, sand, apricot, sage,
/// grey, rose.
pub const EDGE_PASTELS: [Color; 6] = [
    c(0xF2E4B9),
    c(0xEBDDC4),
    c(0xF0D5C0),
    c(0xDCE3CF),
    c(0xDCDFDF),
    c(0xEDD8D3),
];
/// Facing brick for a few houses and the works: red-brown, red, dark
/// red, buff, yellow clinker.
pub const EDGE_BRICKS: [Color; 5] = [c(0x9A5442), c(0xA4513C), c(0x7E4134), c(0xC4A27E), c(0xD6BE8E)];
/// Clay and concrete tiles of the houses: red and brown.
pub const EDGE_ROOFS: [Color; 6] = [
    c(0xB04A33),
    c(0xA0402E),
    c(0x8C3A2B),
    c(0xB85C3E),
    c(0x7A4A36),
    c(0x5F3E33),
];
/// Anthracite: modern window frames, garage doors, roof window frames.
pub const ANTHRACITE: Color = c(0x45494C);
/// Grey of a plinth (the rendered base of a house).
pub const PLINTH: Color = c(0x9C9890);
/// Concrete paving stones of paths and drives.
pub const PAVERS: Color = c(0xB3ADA2);
/// Prefabricated panels of a slab block: pale render and concrete tones.
pub const SLAB_PANELS: [Color; 5] = [c(0xEDE8DC), c(0xE4E0D6), c(0xF1E9D2), c(0xDDE1DC), c(0xE9DCCB)];
/// Accent bands and loggia backs of a refurbished slab: muted colours.
pub const SLAB_ACCENTS: [Color; 6] = [
    c(0x4F86B8),
    c(0xC8553D),
    c(0x5E9C6A),
    c(0xE0A93B),
    c(0x8A6FA8),
    c(0x3F8E9A),
];
/// Signs of firms: dark blue, dark green, oxblood, anthracite, teal.
pub const FIRM_SIGNS: [Color; 5] = [c(0x1F3F6E), c(0x23533E), c(0x6E2626), c(0x33373A), c(0x1D5C63)];

// ------------------------------------------------------------ trees
pub const CANOPIES: [Color; 3] = [c(0x4E8B4A), c(0x5E9C52), c(0x3F7A46)];
pub const TRUNK: Color = c(0x6B4E36);

// ------------------------------------------------------------ sky
/// Horizon haze (also the fog colour): pale and slightly warm.
pub const SKY_HORIZON: Color = c(0xDCE5E6);
/// Clear blue a little above the horizon.
pub const SKY_MID: Color = c(0x6FA9EA);
/// Deeper blue overhead.
pub const SKY_ZENITH: Color = c(0x3B7BD8);
/// Warm glow towards the sun near the horizon.
pub const SKY_GLOW: Color = c(0xF6E7C8);
pub const SUN: Color = c(0xFFF1DC);

// ------------------------------------------------------------ vehicles
/// Car paints as a European street has them: mostly silver, grey, white,
/// black and dark blue, some dark red and dark green, a few muted colours,
/// rare bright ones (`vehicle_gen::paint` gives the shares).
pub const CAR_BODIES: [Color; 12] = [
    c(0xF0EFEA), // white
    c(0xBCC1C5), // silver
    c(0x5A6066), // grey
    c(0x25282C), // black
    c(0x22314D), // dark blue
    c(0x6E2427), // dark red
    c(0x2C4538), // dark green
    c(0x3D4651), // anthracite blue-grey
    c(0x6F8396), // muted steel blue
    c(0xC4B89A), // beige
    c(0xB9342B), // bright red
    c(0xD99A2E), // amber
];
pub const CAR_GLASS: Color = c(0x3E5566);
/// Delivery lorries and vans: (cab, body, livery band). Plain and muted,
/// the odd coloured cab.
pub const TRUCK_LIVERIES: [(Color, Color, Color); 6] = [
    (c(0xEEEDE8), c(0xEEEDE8), c(0x22314D)),
    (c(0xEEEDE8), c(0xD9DCDD), c(0x2C5A40)),
    (c(0x22314D), c(0xEEEDE8), c(0x22314D)),
    (c(0x7A2A28), c(0xE8E6DF), c(0x5A6066)),
    (c(0xBCC1C5), c(0xC9CDD0), c(0x8E2E2A)),
    (c(0xD27A2C), c(0xEEEDE8), c(0x3D4651)),
];
/// Number plates: white, a narrow band at the left in the invented
/// country's teal with a white emblem, black characters.
pub const PLATE: Color = c(0xF1F0EA);
pub const PLATE_BAND: Color = c(0x0F7A6C);
pub const PLATE_INK: Color = c(0x1B1C1F);
pub const TYRE: Color = c(0x26282B);

// ------------------------------------------------------------ overlays & tools
pub const ZONE_RES: Color = c(0x5CCB6B);
pub const ZONE_COM: Color = c(0x4DA3F0);
pub const ZONE_IND: Color = c(0xF0C24D);
/// The town centre (shops below, flats above).
pub const ZONE_MIX: Color = c(0xD86FB4);
/// Houses (low-density housing): a lighter, yellower green than town
/// housing's.
pub const ZONE_HOUSES: Color = c(0xB4DC5A);
/// Squares: warm stone.
pub const ZONE_SQUARE: Color = c(0xC9B99B);
pub const TOOL_OK: Color = c(0xBFE3FF);
pub const TOOL_BAD: Color = c(0xF04A3C);
pub const TOOL_BULLDOZE: Color = c(0xF08A3C);
pub const TRAFFIC_FREE: Color = c(0x4CC66A);
pub const TRAFFIC_BUSY: Color = c(0xF2C23D);
pub const TRAFFIC_JAM: Color = c(0xE0453A);

// ------------------------------------------------------------ people
// A person's colours are chosen per person (`person_gen::person_tag`) from
// these lists; the city shader reads them from the shared day buffer
// (`city_material::DayParams::to_buffer`), in this order.
pub const PERSON_SKIN: [Color; 6] = [
    c(0xF1D3B8),
    c(0xE3B48F),
    c(0xC68E66),
    c(0xA06C4A),
    c(0x7A4E33),
    c(0x5A3825),
];
pub const PERSON_HAIR: [Color; 8] = [
    c(0x2A2420), // near black
    c(0x4A3426), // dark brown
    c(0x7A5434), // brown
    c(0xB0895A), // dark blond
    c(0xD9BD84), // blond
    c(0x9B4A2C), // red
    c(0xA9A6A0), // grey
    c(0xE4E2DC), // white
];
pub const PERSON_TOP: [Color; 16] = [
    c(0xC9483D), // red
    c(0x2F6FB5), // blue
    c(0x2E7D4F), // green
    c(0xE0A23A), // mustard
    c(0xF0EFEA), // white
    c(0x3A3F47), // charcoal
    c(0x7E5FA8), // purple
    c(0xE07A8A), // pink
    c(0x4FAAB4), // teal
    c(0xB86A3C), // rust
    c(0x8FA35C), // olive
    c(0x1F2A44), // navy
    c(0xCBC2A8), // beige
    c(0xEBCB45), // yellow
    c(0x6C3B4A), // plum
    c(0x9BB7D4), // light blue
];
pub const PERSON_BOTTOM: [Color; 8] = [
    c(0x2B3A55), // dark denim
    c(0x4A6A90), // denim
    c(0x2A2D31), // black
    c(0x5B6269), // grey
    c(0xC2B08A), // khaki
    c(0x5A4632), // brown
    c(0x6E7E5A), // olive
    c(0x8E3B34), // maroon
];
pub const PERSON_SHOE: Color = c(0x2B2622);
pub const PERSON_BELT: Color = c(0x3A2E25);
pub const PERSON_BAG: Color = c(0x6B4A30);
