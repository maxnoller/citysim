//! Plans going out: checking the pending plan on the planner thread, sending a checked plan's commands a few
//! milliseconds a frame (the simulation held meanwhile), undo.

use super::*;

pub(super) fn refresh_plan(state: &mut ToolState, sim: &SimWorld, pending: Pending, now: f32) {
    let key = (pending, world_key(sim));
    if state.plan_key.as_ref() == Some(&key) {
        state.plan.stale = false;
        state.stale_since = None;
        return;
    }
    if key.0.ops().is_empty() {
        state.plan = ToolPlan::new(key.0.clone(), Evaluated::default());
        state.plan_key = Some(key);
        state.stale_since = None;
        return;
    }
    let (id, base) = state.scratch_for(sim, false);
    // Wait (a little) only the first frame a plan is asked for.
    let wait = if state.waited.as_ref() == Some(&key) {
        std::time::Duration::ZERO
    } else {
        planner::WAIT
    };
    state.waited = Some(key.clone());
    if let Some(done) = state.planner.request(id, &base, key.0.ops(), false, wait) {
        if done.ms > 8.0 {
            debug!("tool plan took {:.1} ms ({} steps)", done.ms, done.eval.steps.len());
        }
        state.plan = ToolPlan::new(key.0.clone(), done.eval.clone());
        state.plan_key = Some(key);
        state.stale_since = None;
        return;
    }
    // Still being checked: keep showing the last plan of the same tool.
    if std::mem::discriminant(&state.plan.pending) != std::mem::discriminant(&key.0) {
        state.plan = ToolPlan::new(key.0.clone(), Evaluated::default());
        state.plan_key = None;
    }
    state.plan.stale = true;
    state.stale_since.get_or_insert(now);
}

/// Carry on with the action waiting for its plan (once the plan sent
/// before it has all gone out): send it when it is checked.
pub(super) fn drive_job(state: &mut ToolState, sim: &SimWorld, toasts: &mut MessageWriter<Toast>) {
    if !state.outbox.is_empty() {
        return;
    }
    // A refused candidate moves on to the next one within the frame.
    for _ in 0..4 {
        let Some(job) = state.job.take() else { return };
        let ops: Vec<Op> = match &job {
            Job::Commit { cands, idx, .. } => cands[*idx].ops().to_vec(),
            Job::Undo { ops, .. } => ops.clone(),
        };
        let (id, base) = state.scratch_for(sim, true);
        if state.planner.request(id, &base, &ops, true, planner::WAIT).is_none() {
            state.job = Some(job);
            return;
        }
        let done = state.planner.take(id, &ops).expect("just checked");
        match job {
            Job::Commit { cands, idx, then } => {
                if done.eval.first_error().is_some() && idx + 1 < cands.len() {
                    state.job = Some(Job::Commit {
                        cands,
                        idx: idx + 1,
                        then,
                    });
                    continue;
                }
                let pending = cands[idx].clone();
                let (toast, sent) = commit(state, sim, &pending, done);
                if let Some(t) = toast {
                    toasts.write(t);
                }
                if then == Then::Road {
                    if sent {
                        state.reset();
                    } else if state.draft.shape == Shape::Grid {
                        // Refused: keep the corner and width so the player
                        // can fix it.
                        state.draft.points.truncate(2);
                    }
                }
            }
            Job::Undo {
                rec,
                ops,
                mut kept_out,
                filtered,
            } => {
                // Buildings whose lot has changed stay demolished; the rest
                // of the undo (roads, other buildings) still goes ahead.
                let refused: Vec<usize> = done
                    .eval
                    .steps
                    .iter()
                    .filter(|s| {
                        matches!(
                            s.result,
                            Err(CommandError::CannotRestore(_) | CommandError::NoSuchReceipt)
                        )
                    })
                    .map(|s| s.op)
                    .collect();
                if !filtered && !refused.is_empty() && refused.len() < ops.len() {
                    for s in &done.eval.steps {
                        if let Err(e @ CommandError::CannotRestore(_)) = &s.result {
                            kept_out.push(crate::ui::context::error_text(e));
                        }
                    }
                    let ops = ops
                        .into_iter()
                        .enumerate()
                        .filter(|(i, _)| !refused.contains(i))
                        .map(|(_, o)| o)
                        .collect();
                    state.job = Some(Job::Undo {
                        rec,
                        ops,
                        kept_out,
                        filtered: true,
                    });
                    continue;
                }
                toasts.write(finish_undo(state, sim, &rec, &ops, &kept_out, done));
            }
        }
        return;
    }
}

/// Send queued commands of a plan sent in parts: about
/// [`SEND_BUDGET_MS`] of real applying time a frame (the simulation holds
/// still meanwhile, [`hold_sim`]). `applied`: what last frame's took.
pub(super) fn pump_outbox(state: &mut ToolState, out: &mut MessageWriter<SimCommand>, applied: f32) {
    // How the real world's cost compares with the checks' (it carries the
    // traffic and the people): learnt from the frames sent so far.
    if state.sent_estimate > 0.05 && applied > 0.0 {
        let r = (applied / state.sent_estimate).clamp(0.5, 50.0);
        state.cost_ratio = if state.cost_ratio > 0.0 {
            0.5 * state.cost_ratio + 0.5 * r
        } else {
            r
        };
    }
    state.sent_estimate = 0.0;
    let sending = !state.outbox.is_empty();
    // Before anything was learnt: the real world takes about twice as long.
    let ratio = if state.cost_ratio > 0.0 {
        state.cost_ratio.max(1.0)
    } else {
        2.0
    };
    while let Some(&(_, ms)) = state.outbox.front() {
        if state.sent_estimate > 0.0 && (state.sent_estimate + ms) * ratio > SEND_BUDGET_MS {
            break;
        }
        let (cmd, ms) = state.outbox.pop_front().expect("just looked");
        debug!("tool sends {cmd:?}");
        out.write(SimCommand(cmd));
        state.sent_estimate += ms;
    }
    if sending {
        state.batch_frame = true;
    }
}

/// The simulation holds still from a click until its plan has been checked
/// and every part of it applied (the commands go out over a few frames and
/// are applied in `GameSet::Sim`): the plan is checked on exactly the world
/// its commands meet, and nothing changes between its parts.
pub(super) fn hold_sim(state: Res<ToolState>, mut clock: ResMut<SimClock>) {
    let hold = state.job.is_some() || !state.outbox.is_empty() || state.batch_frame || state.junction_wait.is_some();
    if clock.hold != hold {
        clock.hold = hold;
    }
}

/// Send `pending`, checked as `done` (only when every step is accepted):
/// its commands are queued and go out over the next frames. Returns the
/// toast to show, and whether it was sent.
pub(super) fn commit(state: &mut ToolState, sim: &SimWorld, pending: &Pending, done: Done) -> (Option<Toast>, bool) {
    let Done {
        eval,
        base,
        after,
        step_ms,
        ..
    } = done;
    let after = planner::FreeLater::new(after.expect("asked for with the world after it"));
    let after: &World = &after;
    let base: &World = &base;
    if eval.steps.is_empty() {
        return (pending.hint().map(|h| Toast::new(ToastKind::Info, h)), false);
    }
    if let Some(e) = eval.first_error() {
        return (
            Some(Toast::new(ToastKind::Error, crate::ui::context::error_text(e))),
            false,
        );
    }
    let mut toast = None;
    // Buildings the plan takes down (bulldozed, or on land a new road now
    // needs), recorded from the real world so undo can put them back.
    let lost = || plan::demolished(&sim.world, base, after);
    match pending {
        Pending::Road { curves, grid, .. } => {
            let label = if grid.is_some() {
                "street grid".to_string()
            } else if curves.len() > 1 {
                format!("{}-part road", curves.len())
            } else {
                "road".to_string()
            };
            let lost = lost();
            toast = road_toast(&lost, "Road built");
            push_undo(state, plan::undo_for_roads(base, after, &eval, label, lost));
        }
        Pending::Upgrade { kind, .. } => {
            let label = if *kind == RoadKind::Avenue {
                "upgrade to avenue"
            } else {
                "change to street"
            };
            let lost = lost();
            toast = road_toast(&lost, "Road changed");
            push_undo(state, plan::undo_for_roads(base, after, &eval, label.into(), lost));
        }
        Pending::Bulldoze { .. } => {
            let removed = eval.removed().len();
            let buildings = lost();
            let n = buildings.len();
            if removed > 0 || n > 0 {
                let label = if removed > 0 {
                    "demolition"
                } else if n == 1 {
                    "building demolition"
                } else {
                    "demolition of buildings"
                };
                push_undo(state, plan::undo_for_roads(base, after, &eval, label.into(), buildings));
            }
            if removed == 0 && n > 0 {
                let what = if n == 1 {
                    "Building demolished".to_string()
                } else {
                    format!("{n} buildings demolished")
                };
                toast = Some(Toast::new(ToastKind::Info, format!("{what} · Ctrl+Z puts it back")));
            }
        }
        Pending::Zone { zone, .. } => {
            let cells = eval.zone_cells();
            if cells.is_empty() {
                toast = Some(Toast::new(
                    ToastKind::Info,
                    if zone.is_some() {
                        "Nothing to zone here: already zoned, built on or not beside a road"
                    } else {
                        "Nothing to unzone here"
                    },
                ));
            } else {
                let what = crate::ui::widgets::zone_name(*zone).to_lowercase();
                let label = if zone.is_some() {
                    format!("{what} zoning")
                } else {
                    "de-zoning".into()
                };
                push_undo(state, plan::undo_for_zones(base, &cells, label));
            }
        }
        Pending::None => {}
    }
    state.batch_frame = eval.steps.len() > 1;
    for (st, ms) in eval.steps.iter().zip(step_ms) {
        if let Some(cmd) = &st.cmd {
            state.outbox.push_back((cmd.clone(), ms));
        }
    }
    (toast, true)
}

/// The toast after a road that took buildings down (none when it took
/// nothing: building a road is its own feedback).
pub(super) fn road_toast(lost: &[citysim_sim::BuildingRecord], done: &str) -> Option<Toast> {
    if lost.is_empty() {
        return None;
    }
    let n = lost.len();
    let people: usize = lost.iter().map(|r| r.residents()).sum();
    let mut what = if n == 1 {
        "1 building demolished".to_string()
    } else {
        format!("{n} buildings demolished")
    };
    if people > 0 {
        what.push_str(&format!(
            ", {} {} moved out",
            crate::ui::format::group(people as u64),
            if people == 1 { "resident" } else { "residents" }
        ));
    }
    let kind = if crate::ui::readout::large_loss(n, people) {
        ToastKind::Warning
    } else {
        ToastKind::Info
    };
    Some(Toast::new(
        kind,
        format!(
            "{done} · {what} · Ctrl+Z puts {}",
            if n == 1 { "it back" } else { "them back" }
        ),
    ))
}

pub(super) fn push_undo(state: &mut ToolState, rec: UndoRecord) {
    state.undo.push(rec);
    if state.undo.len() > UNDO_DEPTH {
        state.undo.remove(0);
    }
}

/// Ctrl+Z: take the last action back once its plan is checked
/// ([`drive_job`]). A toast now only when there is nothing to do.
pub(super) fn undo(state: &mut ToolState, sim: &SimWorld) -> Option<Toast> {
    let Some(rec) = state.undo.pop() else {
        return Some(Toast::new(ToastKind::Info, "Nothing to undo"));
    };
    let label = rec.label().to_string();
    let ops = plan::undo_ops(&sim.world, &rec);
    if ops.is_empty() {
        return Some(Toast::new(ToastKind::Info, format!("The {label} is already gone")));
    }
    state.job = Some(Job::Undo {
        rec,
        ops,
        kept_out: Vec::new(),
        filtered: false,
    });
    None
}

/// Send the undo of `rec` checked as `done` (operations `ops`), or say why
/// it cannot be done.
pub(super) fn finish_undo(
    state: &mut ToolState,
    sim: &SimWorld,
    rec: &UndoRecord,
    ops: &[Op],
    kept_out: &[String],
    done: Done,
) -> Toast {
    let label = rec.label().to_string();
    let restores = match rec {
        UndoRecord::Roads { buildings, .. } | UndoRecord::Junction { buildings, .. } => buildings.len(),
        UndoRecord::Zones { .. } => 0,
    };
    let _after = done.after.map(planner::FreeLater::new);
    let eval = done.eval;
    if let Some(e) = eval.first_error() {
        if let CommandError::BuildingInTheWay { at, building } = e {
            let b = sim.world.buildings.get(*building);
            debug!(
                "undo refused: building {building:?} in the way at {at:?}: {:?} ops {:?}",
                b.map(|b| (b.center(), b.footprint, b.created_tick)),
                ops.iter()
                    .filter(|o| !matches!(o, Op::Cmd(Command::RestoreBuilding(_))))
                    .collect::<Vec<_>>()
            );
        }
        return Toast::new(
            ToastKind::Warning,
            format!("Can't undo the {label}: {}", crate::ui::context::error_text(e)),
        );
    }
    state.batch_frame = true;
    for (st, ms) in eval.steps.iter().zip(done.step_ms) {
        if let Some(cmd) = &st.cmd {
            state.outbox.push_back((cmd.clone(), ms));
        }
    }
    let mut extra = String::new();
    let back: Vec<&citysim_sim::BuildingRecord> = ops
        .iter()
        .filter_map(|o| match o {
            Op::Cmd(Command::RestoreBuilding(r)) => Some(&**r),
            _ => None,
        })
        .collect();
    let refunded: i64 = ops
        .iter()
        .filter_map(|o| match o {
            Op::Cmd(Command::Refund { amount, .. }) => Some(*amount),
            _ => None,
        })
        .sum();
    let road_cost: i64 = eval.cost + back.iter().map(|r| r.building.footprint.area() as i64).sum::<i64>() + refunded;
    if refunded > 0 {
        extra = format!(" · {} refunded", crate::ui::format::money(refunded));
    } else if road_cost > 0 && back.len() < ops.len() {
        extra = format!(" (the road costs {})", crate::ui::format::money(road_cost));
    }
    if !back.is_empty() {
        let people: usize = back.iter().map(|r| r.residents()).sum();
        let staff: usize = back.iter().map(|r| r.workers.len()).sum();
        let what = if back.len() == 1 {
            "building back".to_string()
        } else {
            format!("{} buildings back", back.len())
        };
        extra.push_str(&format!(" · {what}"));
        if people > 0 {
            extra.push_str(&format!(
                ", {people} {}",
                if people == 1 { "resident" } else { "residents" }
            ));
        } else if staff > 0 {
            extra.push_str(&format!(", {staff} on the staff"));
        }
    }
    if !kept_out.is_empty() {
        let n = kept_out.len();
        let first = kept_out[0].trim_end_matches('.').to_string();
        let msg = if n == restores {
            format!("Undid the {label}{extra}, but the buildings can't come back: {first}")
        } else {
            format!(
                "Undid the {label}{extra}; {n} {} can't come back: {first}",
                if n == 1 { "building" } else { "buildings" }
            )
        };
        return Toast::new(ToastKind::Warning, msg);
    }
    Toast::new(ToastKind::Success, format!("Undid the {label}{extra}"))
}
