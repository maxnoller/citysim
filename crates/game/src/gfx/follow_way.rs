//! The way round a followed car or person, for the follow camera at 6x and
//! 12x (`camera::follow_drawn`): behind the body, where it was drawn; ahead
//! of it, the way the simulation says it will take (`inspect::vehicle_path`,
//! `Walker::ahead`). The camera follows the mean of that way over a window
//! round the body, so it starts into a turn before the body does and comes
//! out after it: the view glides round corners instead of being pulled
//! round them, and on a straight run the mean is the body itself.

use std::collections::VecDeque;

use bevy::prelude::*;

/// Trail points are at least this far apart, metres.
const TRAIL_STEP_M: f32 = 0.5;
/// Metres of way kept on either side of the body (more than any window).
const KEEP_M: f32 = 60.0;
/// How far along the way ahead the body is looked for, from where it was
/// found last, metres.
const SEARCH_M: f32 = 40.0;

/// The way behind and ahead of the followed body.
#[derive(Default)]
pub(super) struct Way {
    /// Where the body was drawn, newest last.
    trail: VecDeque<Vec3>,
    /// The way ahead as the simulation had it when it was last read.
    ahead: Vec<Vec3>,
    /// The leg of `ahead` the body was found on last.
    at: usize,
}

impl Way {
    /// Note where the body is drawn this frame.
    pub fn drawn(&mut self, p: Vec3) {
        if self.trail.back().is_none_or(|b| b.distance(p) >= TRAIL_STEP_M) {
            self.trail.push_back(p);
        }
        let mut len = 0.0;
        let mut keep = self.trail.len();
        for (i, w) in self.trail.iter().rev().zip(self.trail.iter().rev().skip(1)).enumerate() {
            len += w.0.distance(*w.1);
            if len > KEEP_M {
                keep = i + 2;
                break;
            }
        }
        let drop = self.trail.len() - keep;
        self.trail.drain(..drop);
    }

    /// The way ahead as the simulation has it now (sim metres, from about
    /// the body on).
    pub fn set_ahead(&mut self, pts: &[[f32; 2]]) {
        self.ahead.clear();
        self.at = 0;
        let mut len = 0.0;
        for p in pts {
            let p = Vec3::new(p[0], 0.0, p[1]);
            if let Some(last) = self.ahead.last() {
                len += last.distance(p);
            }
            self.ahead.push(p);
            if len > KEEP_M + SEARCH_M {
                break;
            }
        }
    }

    /// The mean of the way over `half` metres either side of the body at
    /// `p` (over less where less of it is known on either side, the same
    /// on both, so a straight run gives `p` itself).
    pub fn rounded(&mut self, p: Vec3, half: f32) -> Vec3 {
        let start = self.find(p);
        let rest = start.map_or(&[][..], |(_, i)| self.ahead.get(i..).unwrap_or(&[]));
        let ahead = start.map(|(q, _)| q).into_iter().chain(rest.iter().copied());
        let behind = self.trail.iter().rev().copied();
        let (_, a) = along(p, ahead.clone(), half);
        let (_, b) = along(p, behind.clone(), half);
        let h = a.min(b);
        if h < 1e-3 {
            return p;
        }
        let (sa, _) = along(p, ahead, h);
        let (sb, _) = along(p, behind, h);
        (sa + sb) / (2.0 * h)
    }

    /// Which way and how fast the rounded way (`rounded`) moves as the
    /// body at `p` moves on, per metre: `(P(h) - P(-h)) / 2h` for the point
    /// `P(s)` `s` metres along the way from the body (behind it if negative)
    /// and the same half window `h` as `rounded` (`half`, or less where less
    /// is known, the same both ways). On a straight run that is the way's
    /// direction; round a corner it turns as the corner passes through the
    /// window and is shorter as the corner is cut. With the half window
    /// used; `None` where nothing is known one way.
    pub fn pace(&mut self, p: Vec3, half: f32) -> Option<(Vec3, f32)> {
        let start = self.find(p);
        let rest = start.map_or(&[][..], |(_, i)| self.ahead.get(i..).unwrap_or(&[]));
        let ahead = start.map(|(q, _)| q).into_iter().chain(rest.iter().copied());
        let behind = self.trail.iter().rev().copied();
        let h = along(p, ahead.clone(), half).1.min(along(p, behind.clone(), half).1);
        if h < 1e-3 {
            return None;
        }
        Some(((point_along(p, ahead, h) - point_along(p, behind, h)) / (2.0 * h), h))
    }

    /// Where the way ahead starts for the body at `p`: the nearest point to
    /// it on the way ahead and the index of the next point of the way
    /// (`None` once the way is passed or not known).
    fn find(&mut self, p: Vec3) -> Option<(Vec3, usize)> {
        let mut best: Option<(f32, usize, Vec3)> = None;
        let mut searched = 0.0;
        for i in self.at..self.ahead.len().saturating_sub(1) {
            let (a, b) = (self.ahead[i], self.ahead[i + 1]);
            let ab = b - a;
            let t = if ab.length_squared() > 1e-8 {
                ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let q = a + ab * t;
            let d = q.distance_squared(p);
            if best.is_none_or(|(bd, ..)| d < bd) {
                best = Some((d, i, q));
            }
            searched += ab.length();
            if searched > SEARCH_M {
                break;
            }
        }
        match best {
            Some((_, i, q)) => {
                self.at = i;
                // Past the end of the way: nothing is known ahead.
                (i + 2 < self.ahead.len() || q.distance_squared(self.ahead[i + 1]) > 1e-6).then_some((q, i + 1))
            }
            None => self.ahead.first().map(|&q| (q, 1)),
        }
    }
}

/// The integral of the position along the line from `p` through `pts` over
/// its first `len` metres, and the metres it covered (less if the line is
/// shorter).
fn along(p: Vec3, pts: impl Iterator<Item = Vec3>, len: f32) -> (Vec3, f32) {
    let mut sum = Vec3::ZERO;
    let mut done = 0.0;
    let mut a = p;
    for b in pts {
        let l = a.distance(b);
        if l < 1e-6 {
            continue;
        }
        let take = l.min(len - done);
        let end = a + (b - a) * (take / l);
        sum += (a + end) * 0.5 * take;
        done += take;
        if done >= len {
            break;
        }
        a = b;
    }
    (sum, done)
}

/// The point `len` metres along the line from `p` through `pts` (its end
/// if it is shorter).
fn point_along(p: Vec3, pts: impl Iterator<Item = Vec3>, len: f32) -> Vec3 {
    let mut done = 0.0;
    let mut a = p;
    for b in pts {
        let l = a.distance(b);
        if l < 1e-6 {
            continue;
        }
        if done + l >= len {
            return a + (b - a) * ((len - done) / l);
        }
        done += l;
        a = b;
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    fn way(trail: &[[f32; 2]], ahead: &[[f32; 2]]) -> Way {
        let mut w = Way::default();
        for p in trail {
            w.drawn(Vec3::new(p[0], 0.0, p[1]));
        }
        w.set_ahead(ahead);
        w
    }

    #[test]
    fn a_straight_run_is_the_body_itself() {
        let trail: Vec<[f32; 2]> = (0..=40).map(|i| [i as f32, 0.0]).collect();
        let mut w = way(&trail, &[[40.0, 0.0], [200.0, 0.0]]);
        let c = w.rounded(Vec3::new(40.0, 0.0, 0.0), 10.0);
        assert!(c.distance(Vec3::new(40.0, 0.0, 0.0)) < 1e-3, "{c}");
    }

    #[test]
    fn a_corner_is_cut_by_a_quarter_of_the_window_each_way() {
        // Along x to the corner at (40, 0), then along z.
        let trail: Vec<[f32; 2]> = (0..=40).map(|i| [i as f32, 0.0]).collect();
        let mut w = way(&trail, &[[40.0, 0.0], [40.0, 100.0]]);
        let c = w.rounded(Vec3::new(40.0, 0.0, 0.0), 10.0);
        assert!(c.distance(Vec3::new(37.5, 0.0, 2.5)) < 1e-3, "{c}");
        // Less known behind (a new follow): the same, less, on both sides.
        let mut w = way(&[[36.0, 0.0], [40.0, 0.0]], &[[40.0, 0.0], [40.0, 100.0]]);
        let c = w.rounded(Vec3::new(40.0, 0.0, 0.0), 10.0);
        assert!(c.distance(Vec3::new(39.0, 0.0, 1.0)) < 1e-3, "{c}");
        // The body past the end of the way: nothing ahead, the body itself.
        let mut w = way(&trail, &[[30.0, 0.0], [40.0, 0.0]]);
        let p = Vec3::new(40.0, 0.0, 0.0);
        assert!(w.rounded(p, 10.0).distance(p) < 1e-3);
    }

    #[test]
    fn the_pace_is_the_ways_direction_and_turns_through_a_corner() {
        let trail: Vec<[f32; 2]> = (0..=40).map(|i| [i as f32, 0.0]).collect();
        let mut w = way(&trail, &[[40.0, 0.0], [200.0, 0.0]]);
        let (pace, _) = w.pace(Vec3::new(40.0, 0.0, 0.0), 10.0).expect("known");
        assert!(pace.distance(Vec3::X) < 1e-4, "{pace}");
        // At a right-angled corner: half along each leg.
        let mut w = way(&trail, &[[40.0, 0.0], [40.0, 100.0]]);
        let (pace, _) = w.pace(Vec3::new(40.0, 0.0, 0.0), 10.0).expect("known");
        assert!(pace.distance(Vec3::new(0.5, 0.0, 0.5)) < 1e-4, "{pace}");
        // Less known behind (a new follow): the same, less, both ways.
        let mut w = way(&[[36.0, 0.0], [40.0, 0.0]], &[[40.0, 0.0], [40.0, 100.0]]);
        let (pace, h) = w.pace(Vec3::new(40.0, 0.0, 0.0), 10.0).expect("known");
        assert!(
            pace.distance(Vec3::new(0.5, 0.0, 0.5)) < 1e-4 && (h - 4.0).abs() < 1e-4,
            "{pace} {h}"
        );
        // Nothing known ahead.
        let mut w = way(&trail, &[]);
        assert!(w.pace(Vec3::new(40.0, 0.0, 0.0), 10.0).is_none());
    }

    #[test]
    fn the_trail_keeps_only_what_a_window_can_use() {
        let trail: Vec<[f32; 2]> = (0..=400).map(|i| [i as f32 * 0.5, 0.0]).collect();
        let w = way(&trail, &[]);
        assert!(
            w.trail.len() <= (KEEP_M / TRAIL_STEP_M) as usize + 2,
            "{}",
            w.trail.len()
        );
        assert!(w.trail.len() >= (KEEP_M / TRAIL_STEP_M) as usize, "{}", w.trail.len());
    }
}
