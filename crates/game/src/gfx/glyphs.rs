//! A small built-in lettering face: capitals, figures, the umlauts and a
//! few signs on a 5 x 7 grid, drawn as runs of cells (one quad per run).
//! Shop fascias, number plates and street name boards use it, so the town
//! reads real words without textures (the look stays vertex-coloured, one
//! material).
//!
//! Units: a glyph cell is `h / 7` square for letters `h` high; a glyph is
//! five cells wide and is followed by one cell of space.

use bevy::prelude::*;

use super::mesh_util::{Glow, MeshBuilder};

const ROWS: usize = 7;
const COLS: usize = 5;
/// Advance per character, in cells.
const ADVANCE: f32 = 6.0;

/// The 5 x 7 pattern of `c` (top row first), or `None` for a space or an
/// unknown character (drawn as a space).
fn pattern(c: char) -> Option<[&'static str; ROWS]> {
    Some(match c.to_uppercase().next().unwrap_or(c) {
        'A' => [".###.", "#...#", "#...#", "#####", "#...#", "#...#", "#...#"],
        'B' => ["####.", "#...#", "#...#", "####.", "#...#", "#...#", "####."],
        'C' => [".###.", "#...#", "#....", "#....", "#....", "#...#", ".###."],
        'D' => ["####.", "#...#", "#...#", "#...#", "#...#", "#...#", "####."],
        'E' | 'É' => ["#####", "#....", "#....", "####.", "#....", "#....", "#####"],
        'F' => ["#####", "#....", "#....", "####.", "#....", "#....", "#...."],
        'G' => [".###.", "#...#", "#....", "#.###", "#...#", "#...#", ".###."],
        'H' => ["#...#", "#...#", "#...#", "#####", "#...#", "#...#", "#...#"],
        'I' => [".###.", "..#..", "..#..", "..#..", "..#..", "..#..", ".###."],
        'J' => ["..###", "...#.", "...#.", "...#.", "...#.", "#..#.", ".##.."],
        'K' => ["#...#", "#..#.", "#.#..", "##...", "#.#..", "#..#.", "#...#"],
        'L' => ["#....", "#....", "#....", "#....", "#....", "#....", "#####"],
        'M' => ["#...#", "##.##", "#.#.#", "#.#.#", "#...#", "#...#", "#...#"],
        'N' => ["#...#", "#...#", "##..#", "#.#.#", "#..##", "#...#", "#...#"],
        'O' => [".###.", "#...#", "#...#", "#...#", "#...#", "#...#", ".###."],
        'P' => ["####.", "#...#", "#...#", "####.", "#....", "#....", "#...."],
        'Q' => [".###.", "#...#", "#...#", "#...#", "#.#.#", "#..#.", ".##.#"],
        'R' => ["####.", "#...#", "#...#", "####.", "#.#..", "#..#.", "#...#"],
        'S' => [".####", "#....", "#....", ".###.", "....#", "....#", "####."],
        'T' => ["#####", "..#..", "..#..", "..#..", "..#..", "..#..", "..#.."],
        'U' => ["#...#", "#...#", "#...#", "#...#", "#...#", "#...#", ".###."],
        'V' => ["#...#", "#...#", "#...#", "#...#", "#...#", ".#.#.", "..#.."],
        'W' => ["#...#", "#...#", "#...#", "#.#.#", "#.#.#", "#.#.#", ".#.#."],
        'X' => ["#...#", "#...#", ".#.#.", "..#..", ".#.#.", "#...#", "#...#"],
        'Y' => ["#...#", "#...#", ".#.#.", "..#..", "..#..", "..#..", "..#.."],
        'Z' => ["#####", "....#", "...#.", "..#..", ".#...", "#....", "#####"],
        'Ä' => ["#...#", ".....", ".###.", "#...#", "#####", "#...#", "#...#"],
        'Ö' => ["#...#", ".....", ".###.", "#...#", "#...#", "#...#", ".###."],
        'Ü' => ["#...#", ".....", "#...#", "#...#", "#...#", "#...#", ".###."],
        '0' => [".###.", "#...#", "#..##", "#.#.#", "##..#", "#...#", ".###."],
        '1' => ["..#..", ".##..", "..#..", "..#..", "..#..", "..#..", ".###."],
        '2' => [".###.", "#...#", "....#", "...#.", "..#..", ".#...", "#####"],
        '3' => ["####.", "....#", "....#", ".###.", "....#", "....#", "####."],
        '4' => ["...#.", "..##.", ".#.#.", "#..#.", "#####", "...#.", "...#."],
        '5' => ["#####", "#....", "####.", "....#", "....#", "#...#", ".###."],
        '6' => ["..##.", ".#...", "#....", "####.", "#...#", "#...#", ".###."],
        '7' => ["#####", "....#", "...#.", "..#..", ".#...", ".#...", ".#..."],
        '8' => [".###.", "#...#", "#...#", ".###.", "#...#", "#...#", ".###."],
        '9' => [".###.", "#...#", "#...#", ".####", "....#", "...#.", ".##.."],
        '-' => [".....", ".....", ".....", ".###.", ".....", ".....", "....."],
        '.' => [".....", ".....", ".....", ".....", ".....", ".##..", ".##.."],
        '·' => [".....", ".....", ".....", "..#..", ".....", ".....", "....."],
        '\'' => ["..#..", "..#..", ".....", ".....", ".....", ".....", "....."],
        '&' => [".##..", "#..#.", "#.#..", ".#...", "#.#.#", "#..#.", ".##.#"],
        '/' => ["....#", "....#", "...#.", "..#..", ".#...", "#....", "#...."],
        _ => return None,
    })
}

/// Width of `text` in metres for letters `h` high (no trailing space).
pub fn width(text: &str, h: f32) -> f32 {
    let n = text.chars().count() as f32;
    if n == 0.0 {
        return 0.0;
    }
    (n * ADVANCE - 1.0) * h / ROWS as f32
}

/// The cells of `text` as rectangles `(x0, x1, y0, y1)` in metres, the
/// text's bottom-left at the origin, letters `h` high: one rectangle per
/// horizontal run of a glyph's row.
pub fn runs(text: &str, h: f32) -> Vec<(f32, f32, f32, f32)> {
    let cell = h / ROWS as f32;
    let mut out = Vec::new();
    for (i, c) in text.chars().enumerate() {
        let Some(p) = pattern(c) else { continue };
        let x = i as f32 * ADVANCE;
        for (row, line) in p.iter().enumerate() {
            let y1 = (ROWS - row) as f32;
            let bytes = line.as_bytes();
            let mut col = 0;
            while col < COLS {
                if bytes[col] != b'#' {
                    col += 1;
                    continue;
                }
                let start = col;
                while col < COLS && bytes[col] == b'#' {
                    col += 1;
                }
                out.push((
                    (x + start as f32) * cell,
                    (x + col as f32) * cell,
                    (y1 - 1.0) * cell,
                    y1 * cell,
                ));
            }
        }
    }
    out
}

/// Draw `text` on a plane: `origin` is the bottom-left of the first letter,
/// `right` and `up` unit vectors in the plane (the face is `right x up`),
/// letters `h` high, glowing as `glow` (`None`: plain paint).
#[allow(clippy::too_many_arguments)]
pub fn draw(
    m: &mut MeshBuilder,
    origin: Vec3,
    right: Vec3,
    up: Vec3,
    h: f32,
    text: &str,
    color: Color,
    glow: Option<Glow>,
) {
    let put = |m: &mut MeshBuilder| {
        for (x0, x1, y0, y1) in runs(text, h) {
            m.quad(
                origin + right * x0 + up * y0,
                origin + right * x1 + up * y0,
                origin + right * x1 + up * y1,
                origin + right * x0 + up * y1,
                color,
            );
        }
    };
    match glow {
        Some(g) => m.glow(g, 0.0, put),
        None => put(m),
    }
}

/// Draw `text` centred on `centre` (the middle of the line), shrunk to fit
/// `max_w` metres if it is wider at height `h`. Returns the height used.
#[allow(clippy::too_many_arguments)]
pub fn draw_centred(
    m: &mut MeshBuilder,
    centre: Vec3,
    right: Vec3,
    up: Vec3,
    h: f32,
    max_w: f32,
    text: &str,
    color: Color,
    glow: Option<Glow>,
) -> f32 {
    let w0 = width(text, h);
    let h = if w0 > max_w && w0 > 0.0 { h * max_w / w0 } else { h };
    let w = width(text, h);
    let origin = centre - right * (w * 0.5) - up * (h * 0.5);
    draw(m, origin, right, up, h, text, color, glow);
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pattern_is_five_by_seven() {
        for c in "ABCDEFGHIJKLMNOPQRSTUVWXYZÄÖÜÉ0123456789-.·'&/".chars() {
            let p = pattern(c).unwrap_or_else(|| panic!("no glyph for {c:?}"));
            for line in p {
                assert_eq!(line.len(), COLS, "{c:?}");
                assert!(line.bytes().all(|b| b == b'#' || b == b'.'), "{c:?}");
            }
        }
    }

    #[test]
    fn runs_stay_inside_the_measured_width() {
        let h = 0.35;
        let text = "BÄCKEREI LINDNER";
        let w = width(text, h);
        for (x0, x1, y0, y1) in runs(text, h) {
            assert!(x0 >= 0.0 && x1 <= w + 1e-4 && x0 < x1, "{x0} {x1} {w}");
            assert!(y0 >= 0.0 && y1 <= h + 1e-4 && y0 < y1);
        }
        assert!(runs(" ", h).is_empty());
        // Lower case draws as capitals.
        assert_eq!(runs("abc", h).len(), runs("ABC", h).len());
    }
}
