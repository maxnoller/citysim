# CitySim: notes for agents

An original 3D city-builder: free-form roads, zoning, individual citizens with their days, agent traffic and people on
foot. Rust 2024, Bevy 0.20.1. Two crates:
- `crates/sim` (`citysim_sim`): all state and rules, deterministic, no Bevy.
- `crates/game` (binary `citysim`): `gfx/` draws, `ui/` is the interface, `shared/` is the contract between them,
  `dev/` is tooling.

How it fits together, and what is known to be wrong with it, is in `docs/architecture.md`. Read it before a
structural change.

## Build, test, run (fastest correct way first; times on the owner's 12-core desktop)

**A new checkout.** Run `scripts/dev-setup.sh --build` first.
- It writes a git-ignored `.cargo/config.toml` (the linker flags that work here, `jobs` = half the cores).
- It copies the machine's compiled dependencies (the seed, `~/.cache/citysim/seed`) into `target/`.
- It builds the game and every test, and saves a seed if there was none.
- Time: ≈1.5 min with a seed, 11–27 min without.
- `--build-release` also builds the release game.
- After that, plain `cargo ...`. No exported `RUSTFLAGS` (it replaces the file's flags and rebuilds everything), no
  `-j`, no shared `CARGO_TARGET_DIR`. Never commit `.cargo/config.toml`.

**Profiles.** Use `dev` for everything: tests, demo towns, pictures, play. The game crate builds at opt-level 0,
Bevy and the simulation at opt-level 3. Use `--release` only to play at full speed or to measure performance.

**Simulation edit → tests.**
- After each edit: `cargo nextest run -p citysim_sim -P quick` (≈9 s). It runs every test except those that grow
  cities for 10 s or more; they are listed in `.config/nextest.toml`, and a new slow test goes on that list.
- One test: `cargo nextest run -p citysim_sim NAME`.
- Before pushing: `cargo nextest run -p citysim_sim` (≈90 s).
- Tests that grow several cities grow them side by side (`common::par_map`).
- A simulation-only change never needs the game built.

**Game edit → picture.** `cargo build -p citysim` (≈5 s), then a windowless still:
`CITYSIM_DEMO=organic CITYSIM_STILLS=/tmp/s CITYSIM_STILLS_LIST="a=wide;b=street" target/debug/citysim` (≈7 s
with the demo cached). Interface states with hover or tools need `CITYSIM_UI_SHOTS` under Xvfb. Everything else is
in `docs/dev-tools.md`.

**Balance edit → numbers.** `cargo run -p citysim_sim --release --example headless -- --seeds 10 hierarchy` (one
seed per core, ≈8 min on 8 cores for ten 18,000-resident cities).

**Before pushing.**
- `scripts/ci-local.sh` runs what CI runs (≈3 min). `--full` adds clippy on the game in all three feature sets.
- `cargo fmt --all --check` (width 120).
- Clippy warning-free; CI's clippy is the latest stable.
- Lints beyond clippy's defaults (`Cargo.toml`, the crate roots): no `dbg!`, `todo!` or `unimplemented!`; no `unwrap`
  in either crate's own code (tests may unwrap): use an error, or `expect` naming the invariant.
- The ownership check: `cargo clippy -p citysim --no-default-features --features gfx` and `... --features ui` must
  both build without warnings.

## Rules that are never broken

**The simulation** (`crates/sim`)
- It holds all state and rules. It is mutated only through `World::apply(Command)` and `World::step()`.
  `preview(cmd)` is Ok exactly when `apply(cmd)` would be; both run the same `command::plan`.
- It is deterministic:
  - the only randomness is `world.rng`;
  - no hash-map iteration order reaches the state;
  - float maths that feeds the state goes through `libm`.
- The pinned checksum in `crates/sim/tests/determinism.rs` moves with any rule change, any change in the order of
  random draws or float operations, and any change to the save layout. Update it only deliberately, with the change
  that moves it.
- Saves stay loadable both ways. A new field that must be saved goes into a new extension block (`save/mod.rs`),
  never into the body. Every format version that loads today keeps loading.
- No Bevy. Serde on all state.

**The game** (`crates/game`)
- `gfx/` and `ui/` never import each other. They talk only through `crate::shared` (`shared/`, by concern; the table
  in `shared/mod.rs` says who writes and who reads each item). Change the contract deliberately.
- gfx and ui read the simulation through its public fields and view functions (`inspect`, `junction::junction_view`,
  `drive::vehicle_pose`, `walk::walker_of`, ...). Rules stay in the sim.
- `ui/theme.rs` is the only place for the interface's colours, sizes and fonts.
- Performance rules (`docs/performance.md`):
  - never change a material many meshes use;
  - no frame rebuilds the whole city: spread the work with `gfx/budget.rs`;
  - nothing on the frame waits on the planner for more than 1 ms.

**Git.**
- `main` changes only through pull requests, squash-merged; the PR title becomes the commit, one plain sentence
  about what changes. Both CI jobs must pass, and merged branches are deleted.
- The repository is public: nothing private (paths, names, keys) in commits, pull requests or docs.
- Dependabot opens dependency updates daily.
- CI is `.github/workflows/ci.yml`:
  - sim: fmt, clippy `-D warnings`, `cargo test`;
  - game: `cargo check` of all three feature sets, plus tests;
  - about 6 minutes.

## Traps

- **Never open a window on the owner's desktop.** Use the windowless modes (stills, bench, record) or
  `xvfb-run -a -s "-screen 0 1920x1080x24" env -u WAYLAND_DISPLAY -u XDG_SESSION_TYPE ...`.
- **Segment ids can vanish on road edits** (a split keeps the id for the `a` half): always re-check.
- **Zoning cells are not map cells.** Use `world.zoning` (`cell_corners`, `cell_shape`). A curved road's lattice is a
  strip: never use `u` on a strip.
- **The demo cache.** Demo towns are cached in `~/.cache/citysim/demos`, keyed on a hash of the simulation's sources
  (`crates/game/build.rs`). A sim edit rebuilds them once.
- **Splitting a module into a directory with glob re-exports.** A child's item can now collide with a glob from
  `bevy::prelude` (e.g. `Inset`). Re-export such a name explicitly.
- **Bevy 0.20** (verify in `~/.cargo/registry/src/*/bevy*-0.20.1`):
  - Events between systems are `Message`s (`#[derive(Message)]`, `add_message`, `MessageWriter::write`); `AppExit`
    too. Observers take `On<E>`.
  - Screenshot: `spawn(Screenshot::primary_window()).observe(save_to_disk(p))`.
  - `shadow_maps_enabled`. Ambient light is the resource `bevy::light::GlobalAmbientLight`.
  - `PerspectiveProjection` has `near_clip_plane` (use `..default()`).
  - Text: `FontSize::Px(18.0)`; lengths `px(8)`. `WindowResolution::new(u32, u32)`.
  - `single()` returns `Result`; there is a `Single<D, F>` param.
  - Mesh types: `bevy::mesh::{Indices, PrimitiveTopology}`, `bevy::asset::RenderAssetUsages`.
  - UI picking is on by default: `bevy::picking::hover::HoverMap`.
  - Never `remove::<Mesh3d>()` to hide something and re-insert it later: such an entity is not drawn again. Toggle
    `Visibility` and keep the mesh.
  - `Window::set_cursor_position` also warps the OS cursor.
  - `Mesh3d` brings `Visibility`; `MeshMaterial3d` alone does not, so spawn `Visibility` explicitly if you query it
    before a mesh exists.
  - Features: `default-features = false, features = ["3d", "ui"]`. The workspace drops `rust_2018_idioms`.

## Where everything else is written down

| subject | file |
|---|---|
| Architecture: crates, modules, a step, a command, a frame, saves, determinism; the assessment and plan | `docs/architecture.md` |
| The simulation contract by subject: roads, junctions, roundabouts, traffic, people on foot, zoning, buildings, people, money, demand, undo, saves, view functions | `docs/simulation.md` |
| The game's contract between gfx and ui (`shared/`) | `docs/game-contract.md` |
| Graphics: modules, caches, models and levels of detail, shaders, roads, land, what moves | `docs/graphics.md` |
| Interface: modules, the tool pipeline, panels, the look, keys | `docs/interface.md` |
| Development tools and flags: demos, stills, UI captures, benchmark, recorder, play scripts, sim examples | `docs/dev-tools.md` |
| Performance rules and targets | `docs/performance.md` |
| The design for a city of a million (map, citizens by level of detail, traffic, drawing, memory, stages) | `docs/scale.md` |
| Bundled font licences | `THIRD_PARTY_NOTICES.md` (licence files stay next to the fonts) |

The README's pictures in `docs/` (`screenshot.png`, `night.png`, `road-tool.png`, `people.png`,
`traffic-overlay.png`) are all taken from the real game.
