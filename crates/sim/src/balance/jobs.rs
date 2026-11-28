//! Jobs: tiers, wages, shifts and the job search.

/// Job search: a vacancy's score is its wage times `1 - min(distance /
/// this, 0.9)` (nearby and better paid wins).
pub const JOB_DIST_SCALE_M: f32 = 1000.0;
/// Shift starts (hours) per workplace: industry, offices (commercial level
/// 3) and shops (early shift; the late shift starts
/// [`LATE_SHIFT_OFFSET_H`] later).
pub const INDUSTRY_START_H: [f32; 2] = [6.5, 8.5];
pub const OFFICE_START_H: [f32; 2] = [8.5, 9.5];
pub const SHOP_START_H: [f32; 2] = [8.0, 9.5];
pub const LATE_SHIFT_OFFSET_H: f32 = 4.0;
/// The late shift's personal offset, +- hours (triangular; narrower than
/// [`SHIFT_PERSONAL_SPREAD_H`]: it starts after the lunch hour and ends
/// after the evening rush, soon after the shops close; starting an hour
/// earlier put its commute into the midday of a small town still busy with
/// the morning's).
pub const LATE_SHIFT_SPREAD_H: f32 = 0.75;
/// Shop workers on the late shift (shops stay staffed into the evening).
pub const LATE_SHIFT_SHARE: f32 = 0.35;
/// Industrial workers on the night shift (from ~21:00).
pub const NIGHT_SHIFT_SHARE: f32 = 0.08;
/// Shift lengths, hours.
pub const SHIFT_H: f32 = 8.5;
pub const PART_TIME_SHIFT_H: f32 = 4.0;
/// Personal offset from the workplace's start, +- hours (triangular).
pub const SHIFT_PERSONAL_SPREAD_H: f32 = 1.8;
/// Day-to-day wobble of a shift start, +- hours.
pub const SHIFT_DAILY_WOBBLE_H: f32 = 0.4;
/// Workers leave home the expected door-to-door time of the trip before
/// their shift starts (their last commute's, `Citizen::commute_ticks`, times
/// [`COMMUTE_TIME_MARGIN`]; the estimate before the first), plus this much
/// slack and up to [`COMMUTE_LEAD_SPREAD_H`] more (personal).
pub const COMMUTE_LEAD_H: f32 = 0.15;
pub const COMMUTE_LEAD_SPREAD_H: f32 = 0.5;
pub const COMMUTE_TIME_MARGIN: f32 = 1.1;
/// A shift is skipped when less than this would be left of it.
pub const MIN_WORK_H: f32 = 1.0;
