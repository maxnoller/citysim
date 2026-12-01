//! Executing a validated plan: the world changes, money is paid, version counters move.

use super::*;

pub(crate) fn execute(world: &mut World, plan: Plan) -> Outcome {
    let preview = plan.preview(world);
    match plan {
        Plan::Road { plan, .. } => {
            // The buildings in the way go first (as the bulldozer takes
            // them: residents leave, staff lose the job); those with only
            // their yard in the way keep a shorter lot.
            for &(id, fp) in &plan.shortens {
                build::shorten(world, id, fp);
            }
            crate::growth::remove_buildings(world, &plan.clears);
            // Redrawing a road as it is changes nothing (and splits nothing).
            if !preview.pieces.is_empty() {
                build::execute_road(world, &plan);
                world.versions.roads += 1;
            }
            world.economy.money -= plan.cost;
            let tick = world.time.tick;
            world.economy.receipts.issue(tick, preview.road_cost);
        }
        Plan::Kind {
            part,
            kind,
            cost,
            old,
            clears,
            ..
        } => {
            crate::growth::remove_buildings(world, &clears);
            if old != kind {
                build::execute_kind(world, part, kind);
                world.versions.roads += 1;
            }
            world.economy.money -= cost;
            let tick = world.time.tick;
            world.economy.receipts.issue(tick, preview.road_cost);
        }
        Plan::Remove {
            parts, buildings, cost, ..
        } => {
            build::execute_remove(world, &parts);
            if !buildings.is_empty() {
                // Residents of removed buildings leave, their workers lose
                // the job; the zoning stays.
                crate::growth::remove_buildings(world, &buildings);
            }
            world.economy.money -= cost;
            if !parts.is_empty() {
                world.versions.roads += 1;
            }
        }
        Plan::Zone { cells, zone } => {
            for &c in &cells {
                if let Some(x) = world.zoning.cell_mut(c) {
                    x.zone = zone;
                }
                if zone.is_none()
                    && let Some(l) = world.zoning.lattice_mut(c.lattice)
                    && l.cells
                        .get(&(c.i, c.j))
                        .is_some_and(|x| !x.covered && x.building.is_none())
                {
                    l.cells.remove(&(c.i, c.j));
                }
            }
            if !cells.is_empty() {
                world.versions.grid += 1;
                crate::derived::note_zone_cells(world, cells.iter().copied());
                world.zoning.zones_version += 1;
                let areas: Vec<crate::changes::Area> = cells
                    .iter()
                    .filter_map(|&c| {
                        let l = world.zoning.lattice(c.lattice)?;
                        let q = l.cell_corners(c.i, c.j);
                        let lo = q
                            .iter()
                            .fold([f32::INFINITY; 2], |a, p| [a[0].min(p[0]), a[1].min(p[1])]);
                        let hi = q
                            .iter()
                            .fold([f32::NEG_INFINITY; 2], |a, p| [a[0].max(p[0]), a[1].max(p[1])]);
                        Some((lo, hi))
                    })
                    .collect();
                crate::changes::note_all(world, crate::changes::Kind::Grid, &areas);
            }
        }
        Plan::Tax(r) => world.economy.tax_rate = r,
        Plan::Restore { rec, footprint } => {
            crate::restore::execute(world, &rec, footprint);
        }
        Plan::Roundabout {
            change,
            buildings,
            cost,
            ..
        } => {
            crate::growth::remove_buildings(world, &buildings);
            crate::roundabout::set(world, change.node, change.after);
            world.economy.money -= cost;
            // The ring's price can be given back by undo (`Refund`).
            if preview.road_cost > 0 {
                let tick = world.time.tick;
                world.economy.receipts.issue(tick, preview.road_cost);
            }
        }
        Plan::Refund { tick, amount } => {
            if world.economy.receipts.redeem(tick, amount) {
                world.economy.money += amount;
            }
        }
        Plan::Undo { rec, plan } => crate::undo::execute(world, &rec, &plan),
        Plan::Place(p) => {
            crate::services::place(world, &p);
        }
        Plan::Transit(t) => crate::transit::execute(world, t),
        Plan::Funding { building, percent } => {
            if let Some(b) = world.buildings.get_mut(building)
                && let Some(p) = b.placed.as_mut()
            {
                p.funding = percent;
                // Staff places follow the funding (nobody is let go: fewer
                // places only as people leave).
                let want = crate::services::staff_places(*p);
                if let Some(s) = b.uses.iter_mut().find(|s| s.kind == crate::Use::Public) {
                    s.capacity = want.max(s.occupied);
                }
            }
        }
        Plan::Junction { change, .. } => {
            crate::traffic::sync_junctions(world);
            if let Some(j) = world.traffic.junction_states.get_mut(change.node) {
                crate::junction::set_setting(j, change.setting_after);
            }
            world.traffic.control_version += 1;
        }
    }
    preview
}
