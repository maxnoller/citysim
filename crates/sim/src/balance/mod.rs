//! Every tunable number in one place.
//!
//! # Time scales
//!
//! The sim runs two clocks off the same fixed tick (`TICKS_PER_SECOND` = 20
//! per real second at 1x):
//!
//! * **Vehicle time is real time.** A tick is 1/20 s for anything that moves:
//!   speeds are real m/s, a street car does 40 km/h = about 0.55 m per tick, so cars
//!   look right on screen. Commute times are reported in these seconds
//!   ("vehicle seconds"; at 1x they are real seconds).
//! * **Calendar time is compressed.** A day is [`TICKS_PER_DAY`] ticks =
//!   [`DAY_MINUTES`] (16) real minutes at 1x, so one in-game hour is 40 real
//!   seconds. Daily things (taxes, upkeep, wages, rent, abandonment, giving
//!   up on the city) happen at midnight; demand, growth and moving in run
//!   continuously.
//!
//! **Trips take the time they take.** A car moves in real time, and the
//! people in it stay in it from departure until arrival, whatever the clock
//! says; their next activity starts when they arrive. A typical drive of
//! 40-90 real seconds is 1-2¼ in-game hours (the price of a compressed
//! calendar), so workers leave home early enough by the door-to-door time
//! their last commute took (`Citizen::commute_ticks`). Only the car share of
//! the car trips (`traffic::car_share`) is drawn on the road, while the
//! vehicle budget (at most [`MAX_VEHICLES`]) allows. Trips made off screen (no
//! free car, outside the share, or the budget used up) take the same time as
//! the drive would ([`OFFSCREEN_CALENDAR_FACTOR`] is 1). Rush hours emerge
//! from the workers' shifts.
//!
//! # Day length
//!
//! The day is [`DAY_SCALE`] (4) times as long as the earlier 4-minute day,
//! which makes a drive a plausible part of a day, and still shows a
//! night every few minutes at the faster speeds (a 30-minute session at
//! 2.5x sees about five days). Every per-day amount of money and every rate
//! per in-game hour or day that sets the pace of the city (growth, moving
//! in, wages, rents, taxes, upkeep, services, exports) is scaled by
//! [`DAY_SCALE`], so the pace per real minute is what it was: a sensible
//! player reaches about 5,000 residents in about 30 real minutes at 2.5x.
//! Routines stay per day (one commute each way, shopping every couple of
//! days, a night out every few days). Ages: one in-game day is one year of
//! age ([`DAYS_PER_YEAR`]), half the earlier pace of life per real minute,
//! so a 30-minute session spans about five years.

mod civic;
mod day;
mod demand;
mod goods;
mod growth;
mod happiness;
mod households;
mod jobs;
mod land;
mod life;
mod map;
mod money;
mod parking;
mod roads;
mod roundabouts;
mod services;
mod signals;
mod time;
mod traffic;
mod transit;

pub use civic::*;
pub use day::*;
pub use demand::*;
pub use goods::*;
pub use growth::*;
pub use happiness::*;
pub use households::*;
pub use jobs::*;
pub use land::*;
pub use life::*;
pub use map::*;
pub use money::*;
pub use parking::*;
pub use roads::*;
pub use roundabouts::*;
pub use services::*;
pub use signals::*;
pub use time::*;
pub use traffic::*;
pub use transit::*;
