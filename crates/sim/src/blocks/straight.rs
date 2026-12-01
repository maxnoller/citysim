//! Blocks along straight road sides: drafts of the lattices each side wants, matched against the lattices already
//! there.

use super::*;

/// Geometry of a block before its lattice is matched.
pub(super) struct Draft {
    pub(super) side: Side,
    pub(super) origin: [f32; 2],
    pub(super) u: [f32; 2],
    pub(super) min: [i32; 2],
    pub(super) max: [i32; 2],
    pub(super) front: Facing,
    pub(super) sub: u32,
    /// Straight segments: the `a` end and the length. Such a block may
    /// slide along its road (less than half a cell) onto a lattice whose
    /// rows line up with it; it then covers the cells centred within half
    /// a cell beyond either end.
    pub(super) span: Option<([f32; 2], f32)>,
}

pub(crate) fn opposite(f: Facing) -> Facing {
    match f {
        Facing::PlusX => Facing::MinusX,
        Facing::MinusX => Facing::PlusX,
        Facing::PlusY => Facing::MinusY,
        Facing::MinusY => Facing::PlusY,
    }
}

/// Blocks of a straight segment with reserve `r`, in lattice-free form.
pub(super) fn drafts(curve: &Curve, depth: i32, r: crate::Reserve) -> Vec<Draft> {
    let len = curve.length();
    let a = curve.start();
    let u = unit(geom::sub(curve.end(), a));
    let v = right_of(u);
    // Columns: cell (0, *) is centred on the `a` node. Rows: the first row
    // on each side starts at that side's kerb line (with half a cell
    // either side, the road is row 0 of the cell lattice).
    let at = |off: f32| {
        [
            a[0] - u[0] * CELL_SIZE * 0.5 + v[0] * off,
            a[1] - u[1] * CELL_SIZE * 0.5 + v[1] * off,
        ]
    };
    let right = at(r.right - CELL_SIZE);
    let left = at(-r.left);
    let n = libm::floorf(len / CELL_SIZE + balance::LATTICE_OFFSET_TOL) as i32;
    vec![
        Draft {
            side: Side::Right,
            origin: right,
            u,
            min: [0, 1],
            max: [n, depth],
            front: Facing::MinusY,
            sub: 0,
            span: Some((a, len)),
        },
        Draft {
            side: Side::Left,
            origin: left,
            u,
            min: [0, -depth],
            max: [n, -1],
            front: Facing::PlusY,
            sub: 0,
            span: Some((a, len)),
        },
    ]
}

/// A new lattice in the lowest free slot.
pub(super) fn alloc(z: &mut Zoning, l: Lattice) -> LatticeId {
    let id = match z.lattices.iter().position(|x| x.is_none()) {
        Some(k) => {
            z.lattices[k] = Some(l);
            LatticeId(k as u16)
        }
        None => {
            z.lattices.push(Some(l));
            LatticeId((z.lattices.len() - 1) as u16)
        }
    };
    crate::spatial::lattice_added(z, id);
    id
}

/// Index of the lattice a draft lives on (an existing one it coincides
/// with, else a new one), and the draft's rectangle and front in it.
pub(super) fn place(z: &mut Zoning, d: &Draft) -> (LatticeId, [i32; 2], [i32; 2], Facing) {
    let mut cand = Lattice::new(d.origin, d.u);
    let tol_a = balance::LATTICE_ANGLE_TOL_DEG.to_radians();
    let near = |x: f32| (x - libm::roundf(x)).abs() <= balance::LATTICE_OFFSET_TOL;
    let mut found: Option<LatticeId> = None;
    let mut slid = false;
    // The far corner of the draft's first row: the lattice must line up
    // there too (a slightly turned lattice drifts along a long road).
    let far = cand.world_at((d.max[0] + 1) as f32, d.min[1] as f32);
    for (id, l) in z.lattices() {
        if l.is_strip() {
            continue;
        }
        let a = curve::angle_between(l.u, d.u);
        let q = std::f32::consts::FRAC_PI_2;
        let r = a - libm::roundf(a / q) * q;
        if r.abs() > tol_a {
            continue;
        }
        let loc = l.local(d.origin);
        let loc_far = l.local(far);
        if near(loc[0]) && near(loc[1]) && near(loc_far[0]) && near(loc_far[1]) {
            found = Some(id);
            break;
        }
        // A straight road whose rows line up but whose cells are shifted
        // along it (split at a point between cell centres): slide it.
        if d.span.is_some() {
            let k = libm::roundf(a / q) as i32;
            let (perp, perp_far) = if k.rem_euclid(2) == 0 {
                (loc[1], loc_far[1])
            } else {
                (loc[0], loc_far[0])
            };
            if near(perp) && near(perp_far) {
                found = Some(id);
                cand.origin = l.world_at(libm::roundf(loc[0]), libm::roundf(loc[1]));
                slid = true;
                break;
            }
        }
    }
    let id = match found {
        Some(id) => id,
        None => {
            // A new lattice, its +i axis turned into [0°, 90°).
            let mut u = d.u;
            for _ in 0..4 {
                if u[0] > 0.0 && u[1] >= 0.0 || (u[1].abs() < 1e-7 && u[0] > 0.0) {
                    break;
                }
                u = right_of(u);
            }
            alloc(z, Lattice::new(d.origin, u))
        }
    };
    let l = z.lattice(id).expect("placed");
    // The draft's rows (and, slid, the cells within half a cell beyond the
    // ends) mapped through world space.
    let (mut i0, mut i1) = (d.min[0], d.max[0]);
    if let (true, Some((a, len))) = (slid, d.span) {
        let along = |i: i32| geom::dot(geom::sub(cand.cell_center(i, d.min[1]), a), d.u);
        let lim = CELL_SIZE * 0.5 - 0.01;
        i0 = (d.min[0] - 1..=d.max[0] + 1)
            .find(|&i| along(i) >= -lim)
            .unwrap_or(d.min[0]);
        i1 = (d.min[0] - 1..=d.max[0] + 1)
            .rev()
            .find(|&i| along(i) <= len + lim)
            .unwrap_or(d.max[0]);
    }
    let a = l.cell_of(cand.cell_center(i0, d.min[1]));
    let b = l.cell_of(cand.cell_center(i1, d.max[1]));
    let min = [a.0.min(b.0), a.1.min(b.1)];
    let max = [a.0.max(b.0), a.1.max(b.1)];
    let fd = cand.dir(d.front);
    let front = Facing::ALL
        .into_iter()
        .max_by(|x, y| geom::dot(l.dir(*x), fd).total_cmp(&geom::dot(l.dir(*y), fd)))
        .expect("four facings");
    (id, min, max, front)
}
