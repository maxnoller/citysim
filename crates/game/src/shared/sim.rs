//! Driving the simulation: the world, the clock (pause, speed, hold), commands and their results, and the systems
//! that step the world and apply commands.

use super::*;

/// The simulation. Read it anywhere; change it via `SimCommand` (or
/// [`SimWorld::replace`] for loading a save / new game).
#[derive(Resource)]
pub struct SimWorld {
    pub world: World,
    /// Bumped whenever `world` is replaced wholesale, so caches keyed on
    /// `world.versions` also notice a reload.
    pub generation: u64,
}

impl SimWorld {
    /// Render-cache key for one of `world.versions`' counters.
    pub fn key(&self, version: u64) -> (u64, u64) {
        (self.generation, version)
    }

    /// Swap in a different world (load / new game).
    pub fn replace(&mut self, world: World) {
        let old = std::mem::replace(&mut self.world, world);
        self.generation += 1;
        // Freeing a big city takes milliseconds: not in this frame.
        std::thread::spawn(move || drop(old));
    }
}

/// Steps per fixed update for speed levels 1 to 4 (a day is 16 minutes at
/// 1x, 80 seconds at 12x).
pub const SPEEDS: [u32; 4] = [1, 3, 6, 12];

/// Most fixed updates a second: the steps of a fast speed are spread over
/// several smaller fixed updates (so no single frame carries all of a
/// tick's steps), up to this rate.
pub const MAX_FIXED_HZ: u32 = 120;

/// Pause and speed. The fixed timestep runs at `TICKS_PER_SECOND` times
/// `fixed_per_tick()`; each fixed update performs `steps_per_tick()` sim
/// steps, so a second of real time is always `TICKS_PER_SECOND` times the
/// speed in steps.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SimClock {
    pub paused: bool,
    /// Index into [`SPEEDS`] (0 = 1x).
    pub speed: usize,
    /// ui is sending a plan in parts over a few frames: no steps until it
    /// has all been applied (so nothing changes between its parts; not
    /// shown as a pause).
    pub hold: bool,
}

impl SimClock {
    /// Sim steps per real-time tick (`1/TICKS_PER_SECOND` s) at this speed.
    pub fn speed_steps(&self) -> u32 {
        SPEEDS[self.speed.min(SPEEDS.len() - 1)]
    }

    /// Fixed updates per real-time tick: the largest divisor of the speed
    /// that keeps the fixed rate at most [`MAX_FIXED_HZ`].
    pub fn fixed_per_tick(&self) -> u32 {
        let s = self.speed_steps();
        (1..=s)
            .rev()
            .find(|k| s.is_multiple_of(*k) && k * TICKS_PER_SECOND <= MAX_FIXED_HZ)
            .unwrap_or(1)
    }

    /// Sim steps per fixed update (0 while paused).
    pub fn steps_per_tick(&self) -> u32 {
        if self.paused || self.hold {
            0
        } else {
            self.speed_steps() / self.fixed_per_tick()
        }
    }
}

/// Keep the fixed timestep at the rate the speed asks for.
pub(super) fn fixed_rate(clock: Res<SimClock>, mut fixed: ResMut<Time<Fixed>>) {
    if clock.is_changed() {
        let hz = (TICKS_PER_SECOND * clock.fixed_per_tick()) as f64;
        if (fixed.timestep().as_secs_f64() - 1.0 / hz).abs() > 1e-9 {
            fixed.set_timestep_hz(hz);
        }
    }
}

/// A command for the sim; applied in `GameSet::Sim`, result in `LastCommand`.
#[derive(Message, Debug, Clone)]
pub struct SimCommand(pub Command);

/// Result of the most recently applied `SimCommand`.
#[derive(Resource, Default, Debug)]
pub struct LastCommand {
    pub result: Option<(Command, Result<Outcome, CommandError>)>,
}

/// Real time `apply_commands` took this frame (ms, 0 when nothing was
/// sent): ui sends a plan in parts by it, the benchmark records it.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Default)]
pub struct CommandTime(pub f32);

/// True once the 3D scene's shaders are built and it really draws (written
/// by gfx; ui shows a loading card until then). Starts false.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SceneReady(pub bool);

pub(super) fn step_sim(mut sim: ResMut<SimWorld>, clock: Res<SimClock>) {
    for _ in 0..clock.steps_per_tick() {
        sim.world.step();
    }
}

pub(super) fn apply_commands(
    mut sim: ResMut<SimWorld>,
    mut cmds: MessageReader<SimCommand>,
    mut last: ResMut<LastCommand>,
    mut took: ResMut<CommandTime>,
) {
    let started = std::time::Instant::now();
    let mut any = false;
    for SimCommand(cmd) in cmds.read() {
        any = true;
        let res = sim.world.apply(cmd.clone());
        if let Err(e) = &res {
            debug!("command {cmd:?} rejected: {e}");
        }
        last.result = Some((cmd.clone(), res));
    }
    let ms = if any {
        started.elapsed().as_secs_f32() * 1e3
    } else {
        0.0
    };
    took.set_if_neq(CommandTime(ms));
}
