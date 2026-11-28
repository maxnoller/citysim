//! Life in the city over the days: money, ageing and life events,
//! happiness and leaving, and the job search.
//!
//! * **Payday** (every midnight, booked with the city's budget): every
//!   employed citizen earns their daily wage, the city takes its residential
//!   tax from it (`tax rate * wage`), seniors get a pension, and every
//!   household pays its rent.
//! * **Midnight**: goods are used up, everyone ages a day (a year is
//!   `balance::DAYS_PER_YEAR` days), life stages change (13, 18, 65), seniors
//!   may die of old age; couples may have a child if there is room at home;
//!   grown-up children move out when there is a free home; two singles may
//!   move in together. Happiness is recomputed. A household short of money
//!   cuts spending, then moves to a cheaper home, then leaves; households
//!   that stay unhappy, or whose commutes stay hopeless, leave too.
//! * **Job search** (every `balance::JOB_MATCH_INTERVAL_TICKS`): seekers
//!   compare a few random vacancies reachable by road and take the best by
//!   wage and distance; each worker gets a shift of the workplace.

use crate::citizens::{Activity, CitizenId, HouseholdRole, LifeEvent, LifeStage, Location, Shift};
use crate::derived::rect_center;
use crate::households::{self, HouseholdKind};
use crate::people::{self, habit, hours};
use crate::{BuildingId, HouseholdId, World, Zone, balance, geom};

mod happiness;
mod homes;
mod jobs;
mod money;
mod night;
pub use happiness::*;
use homes::*;
pub(crate) use jobs::*;
pub use money::*;
pub(crate) use night::*;

// -------------------------------------------------------------- money ----

// ------------------------------------------------------------- shifts ----

// ---------------------------------------------------------- job search ----

// ----------------------------------------------------------- midnight ----

// ----------------------------------------------------------- happiness ----
