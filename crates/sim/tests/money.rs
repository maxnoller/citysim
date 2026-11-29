//! Money with consequences: debt cuts services and residents leave, taxes
//! set the pace of growth, demand is valid from the first frame.

mod common;

use citysim_sim::scenarios::GridPlayer;
use citysim_sim::*;
use common::*;

/// A small working town that pays its way.
fn small_town(seed: u64) -> (World, GridPlayer) {
    let mut w = World::new(seed);
    let mut p = GridPlayer::new(&Zone::APART);
    for _ in 0..3 * DAY {
        p.act(&mut w);
        w.step();
    }
    (w, p)
}

#[test]
fn debt_cuts_services_then_residents_leave_and_it_recovers() {
    let (mut w, _) = small_town(3);
    assert_eq!(w.economy.fiscal.state, economy::FiscalState::Healthy);
    let pop0 = w.stats.population;
    assert!(pop0 > 500, "{pop0}");
    let attract0 = demand::target(&w).1;
    // Deep in debt: more than the town earns back in the days watched.
    w.economy.money = -200_000;
    for _ in 0..DAY + 10 {
        w.step();
    }
    let f = w.economy.fiscal;
    assert_eq!(f.state, economy::FiscalState::InDebt);
    assert!(f.service_level < 1.0);
    assert_eq!(f.reason, economy::FiscalReason::ServicesCut);
    assert!(!f.reason.text().is_empty());
    assert!(demand::target(&w).1 < attract0 - 0.2, "services cut: demand falls");
    let mut peak = w.stats.population;
    for _ in 0..3 * DAY {
        w.step();
        peak = peak.max(w.stats.population);
    }
    let f = w.economy.fiscal;
    assert_eq!(f.state, economy::FiscalState::Crisis);
    assert!(f.days_in_debt >= balance::DEBT_CRISIS_DAYS);
    assert!(f.left_last_night > 0);
    assert!(
        w.stats.population < peak * 9 / 10,
        "residents leave: {} of {peak}",
        w.stats.population
    );
    // No sudden game over: the town is still there.
    assert!(w.stats.population > pop0 / 4);
    // Fixed: money back in the black, services recover, nobody leaves.
    w.economy.money = 20_000;
    for _ in 0..4 * DAY {
        w.step();
    }
    let f = w.economy.fiscal;
    assert!(matches!(
        f.state,
        economy::FiscalState::Healthy | economy::FiscalState::Deficit
    ));
    assert!((f.service_level - 1.0).abs() < 1e-6, "{f:?}");
    assert_eq!(f.left_last_night, 0);
    w.check_sim_invariants().unwrap();
}

#[test]
fn zero_tax_is_no_growth_button_and_high_tax_slows_growth() {
    let base = demand::tax_effect(balance::DEFAULT_TAX_RATE);
    assert_eq!(base, 0.0);
    assert!(demand::tax_effect(0.0) <= balance::LOW_TAX_DEMAND_MAX + 1e-6);
    assert!(demand::tax_effect(balance::MAX_TAX_RATE) < -0.5);
    // Independent towns, run side by side (the test's run time): one at
    // zero tax, and one town grown once and then copied to run on at
    // default, zero and maximum tax (a copy runs exactly like a rebuild).
    let (zero_tax_town, [normal, zero, high]) = std::thread::scope(|s| {
        let zero_tax_town = s.spawn(|| {
            let (mut w, _) = small_town(4);
            w.apply(Command::SetTaxRate(0.0)).unwrap();
            let money = w.economy.money;
            for _ in 0..2 * DAY {
                w.step();
            }
            (w, money)
        });
        let town = small_town(5);
        let grow = |(mut w, mut p): (World, GridPlayer), rate: f32| {
            w.apply(Command::SetTaxRate(rate)).unwrap();
            for _ in 0..3 * DAY {
                p.act(&mut w);
                w.step();
            }
            w.stats.population
        };
        let grown = [balance::DEFAULT_TAX_RATE, 0.0, balance::MAX_TAX_RATE].map(|rate| {
            let town = town.clone();
            s.spawn(move || grow(town, rate))
        });
        (zero_tax_town.join().unwrap(), grown.map(|h| h.join().unwrap()))
    });
    // A town at zero tax runs a loss every day and ends up in debt.
    let (w, money) = zero_tax_town;
    assert!(w.economy.money < money);
    assert!(w.economy.history.last().unwrap().budget.net() < 0);
    assert_ne!(w.economy.fiscal.state, economy::FiscalState::Healthy);
    // Growth: the same town at default, zero and maximum tax.
    assert!(high < normal * 9 / 10, "high tax {high} vs {normal}");
    assert!(
        zero < normal * 12 / 10,
        "zero tax {zero} vs {normal}: not a growth button"
    );
}

#[test]
fn demand_is_valid_from_the_first_frame_and_while_paused() {
    let mut w = World::new(1);
    assert!(w.demand.residential > 0.2, "{:?}", w.demand);
    // Paused (no steps): commands still update demand on a new game.
    build(&mut w, (11, 128), (30, 128), RoadKind::Street).unwrap();
    let before = w.demand;
    w.apply(Command::SetTaxRate(balance::MAX_TAX_RATE)).unwrap();
    assert!(w.demand.residential < before.residential - 0.5, "{:?}", w.demand);
    assert_eq!(w.time.tick, 0);
}
