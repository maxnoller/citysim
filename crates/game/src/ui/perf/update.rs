//! Keeping the panel current: which form shows, its figures and graphs, fitting the full panel, toasts placed clear
//! of it.

use super::*;

/// Show the chosen size and tell gfx how much to measure.
#[allow(clippy::type_complexity)]
pub(super) fn show_panels(
    ui: Res<UiState>,
    mut probe: ResMut<PerfProbe>,
    mut frames: ResMut<Frames>,
    mut proc_: ResMut<Proc>,
    mut small: Query<&mut Node, (With<SmallRoot>, Without<FullRoot>)>,
    mut full: Query<&mut Node, (With<FullRoot>, Without<SmallRoot>)>,
    mut toasts: Query<
        &mut Node,
        (
            With<crate::ui::toasts::ToastStack>,
            Without<SmallRoot>,
            Without<FullRoot>,
        ),
    >,
) {
    if probe.detail != ui.perf {
        probe.detail = ui.perf;
        // Fresh figures for the new size (and nothing kept while closed).
        let keep_frames = ui.perf != PerfDetail::Off;
        *frames = Frames {
            times: if keep_frames {
                std::mem::take(&mut frames.times)
            } else {
                VecDeque::new()
            },
            scale: frames.scale,
            ..default()
        };
        if ui.perf != PerfDetail::Full {
            probe.render = None;
            // A CPU figure spans the time between two samples: start over.
            *proc_ = Proc::default();
        }
    }
    let show = |n: &mut Node, on: bool| {
        let d = if on { Display::Flex } else { Display::None };
        if n.display != d {
            n.display = d;
        }
    };
    for mut n in &mut small {
        show(&mut n, ui.perf == PerfDetail::Small);
    }
    for mut n in &mut full {
        show(&mut n, ui.perf == PerfDetail::Full);
    }
    if ui.perf == PerfDetail::Off {
        // Toasts back in their place.
        for mut n in &mut toasts {
            if n.top != px(crate::ui::toasts::STACK_TOP) || n.left != px(0) {
                n.top = px(crate::ui::toasts::STACK_TOP);
                n.left = px(0);
            }
        }
    }
}

pub(super) fn ms_text(ms: f32) -> String {
    if ms < 1.0 {
        format!("{ms:.2} ms")
    } else if ms < 100.0 {
        format!("{ms:.1} ms")
    } else {
        format!("{ms:.0} ms")
    }
}

pub(super) fn bytes_text(b: u64) -> String {
    let gb = b as f64 / (1024.0 * 1024.0 * 1024.0);
    if gb >= 1.0 {
        format!("{gb:.2} GB")
    } else {
        format!("{:.0} MB", b as f64 / (1024.0 * 1024.0))
    }
}

pub(super) fn count_text(n: u64) -> String {
    if n >= 10_000_000 {
        format!("{:.1} M", n as f64 / 1e6)
    } else if n >= 100_000 {
        format!("{:.0} k", n as f64 / 1e3)
    } else {
        crate::ui::format::group(n)
    }
}

/// A processor's brand string without the marketing words.
pub(super) fn cpu_name(brand: &str) -> String {
    let cut = brand.split(" @ ").next().unwrap_or(brand);
    cut.replace("(R)", "")
        .replace("(TM)", "")
        .split_whitespace()
        .filter(|w| !matches!(*w, "Processor" | "CPU") && !w.ends_with("-Core"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Bevy's pass names in words.
pub(super) fn pass_name(p: &str) -> String {
    let known = match p {
        "main_opaque_pass_3d" => "Opaque",
        "main_transparent_pass_3d" => "Transparent",
        "main_alpha_mask_pass_3d" => "Alpha mask",
        "per_view_shadow_pass" => "Shadows",
        "early prepass" => "Depth prepass",
        "late prepass" => "Late prepass",
        "ssao" => "Ambient occlusion",
        "smaa" => "Anti-aliasing",
        "fxaa" => "Anti-aliasing (FXAA)",
        "bloom" => "Bloom",
        "tonemapping" => "Tone mapping",
        "upscaling" => "Upscaling",
        "clustering" => "Light clusters",
        "early_mesh_preprocessing" => "Mesh preprocessing",
        "ui" | "ui_pass" => "Interface",
        _ => "",
    };
    if !known.is_empty() {
        return known.to_string();
    }
    let s = p.replace('_', " ");
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => s,
    }
}

/// Everything the texts show, worked out once per update.
#[derive(Default)]
pub(super) struct Figures {
    pub(super) texts: Vec<(Txt, String, Color)>,
    pub(super) meters: [(f32, bool); 3],
    pub(super) passes: usize,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn figures(
    ui: &UiState,
    frames: &mut Frames,
    now: f64,
    probe: &PerfProbe,
    proc_: &Proc,
    sim: &SimWorld,
    clock: SimClock,
    entities: usize,
    window: Option<&Window>,
    quality: GraphicsQuality,
) -> Figures {
    let mut f = Figures::default();
    let mut put = |tag: Txt, s: String, c: Color| f.texts.push((tag, s, c));
    let dash = || "\u{2014}".to_string();
    let stats = frame_stats(&frames.times, now);
    let over = |ms: f32| if ms > BUDGET_MS { t::WARNING } else { t::TEXT };
    if let Some(s) = stats {
        put(Txt::SmallFps, format!("{:.0}", s.fps), t::TEXT);
        let small_ms = if s.ms < 100.0 {
            format!("{:.1}", s.ms)
        } else {
            format!("{:.0}", s.ms)
        };
        put(Txt::SmallMs, small_ms, over(s.ms));
        put(Txt::Fps, format!("{:.0}", s.fps), t::TEXT);
        put(Txt::Avg, format!("{:.0} fps", s.fps_avg), t::TEXT);
        put(
            Txt::Low,
            format!("{:.0} fps", s.low_1),
            over(1000.0 / s.low_1.max(1e-3)),
        );
        put(Txt::Ms, ms_text(s.ms), over(s.ms));
        put(
            Txt::Max,
            format!("slowest {}", ms_text(s.max_ms)),
            if s.max_ms > 2.0 * BUDGET_MS {
                t::WARNING
            } else {
                t::TEXT_MUTED
            },
        );
    }
    if ui.perf != PerfDetail::Full {
        return f;
    }
    let frame_ms = stats.map_or(0.0, |s| s.ms);
    // Where the frame goes.
    let main_ms = (frames.main.1 > 0).then(|| (frames.main.0 / frames.main.1 as f64) as f32);
    frames.main = (0.0, 0);
    let render = probe.render.as_ref();
    let render_ms = render.and_then(|r| r.render_cpu_ms);
    let gpu_ms = render.and_then(|r| r.gpu_ms);
    let mut meter = |i: usize, tag: Txt, v: Option<f32>| match v {
        Some(v) => {
            f.meters[i] = ((v / frame_ms.max(v).max(1e-3)).clamp(0.0, 1.0), v > BUDGET_MS);
            f.texts.push((tag, ms_text(v), over(v)));
        }
        None => {
            f.meters[i] = (0.0, false);
            f.texts.push((tag, dash(), t::TEXT_MUTED));
        }
    };
    meter(0, Txt::CpuMain, main_ms);
    meter(1, Txt::CpuRender, render_ms);
    meter(2, Txt::Gpu, gpu_ms);
    let mut put = |tag: Txt, s: String, c: Color| f.texts.push((tag, s, c));
    let limit = match (render, gpu_ms) {
        (None, _) => "Renderer figures need the full game".to_string(),
        (Some(r), None) => format!("GPU time is not measured on {}", r.backend),
        (Some(_), Some(g)) => {
            let cpu = main_ms.unwrap_or(0.0).max(render_ms.unwrap_or(0.0));
            let vsync = window.is_some_and(|w| {
                matches!(
                    w.present_mode,
                    PresentMode::AutoVsync | PresentMode::Fifo | PresentMode::FifoRelaxed
                )
            });
            if frame_ms <= 0.0 {
                String::new()
            } else if g >= 0.85 * frame_ms {
                "The GPU sets the pace".to_string()
            } else if cpu >= 0.85 * frame_ms {
                if main_ms.unwrap_or(0.0) >= render_ms.unwrap_or(0.0) {
                    "The game update sets the pace".to_string()
                } else {
                    "The render thread sets the pace".to_string()
                }
            } else if vsync {
                "Waiting for the display (vsync)".to_string()
            } else {
                "Waiting for the window to present".to_string()
            }
        }
    };
    put(Txt::Limit, limit, t::TEXT_MUTED);
    if let Some(r) = render {
        f.passes = r.passes.len().min(PASSES);
        for (i, (name, ms)) in r.passes.iter().take(PASSES).enumerate() {
            f.texts.push((Txt::PassName(i), pass_name(name), t::TEXT_MUTED));
            f.texts.push((Txt::PassMs(i), ms_text(*ms), t::TEXT));
        }
    }
    let mut put = |tag: Txt, s: String, c: Color| f.texts.push((tag, s, c));
    // Simulation.
    let w = &sim.world;
    if frames.clock != Some(clock) {
        frames.clock = Some(clock);
        frames.ticks.clear();
    }
    frames.ticks.push_back((now, w.time.tick));
    while frames.ticks.front().is_some_and(|s| now - s.0 > RATE_S) {
        frames.ticks.pop_front();
    }
    let steps: Vec<f32> = frames.steps.iter().map(|s| s.1).collect();
    if steps.is_empty() {
        put(Txt::SimStep, dash(), t::TEXT_MUTED);
    } else {
        let avg = steps.iter().sum::<f32>() / steps.len() as f32;
        let max = steps.iter().copied().fold(0.0, f32::max);
        put(
            Txt::SimStep,
            format!("{} · max {}", ms_text(avg), ms_text(max)),
            t::TEXT,
        );
    }
    let target = if clock.paused {
        0.0
    } else {
        (TICKS_PER_SECOND * clock.speed_steps()) as f32
    };
    let rate = match (frames.ticks.front(), frames.ticks.back()) {
        (Some(a), Some(b)) if b.0 - a.0 >= 0.9 => Some((b.1 - a.1) as f32 / (b.0 - a.0) as f32),
        _ => None,
    };
    match rate {
        Some(r) => put(Txt::SimRate, format!("{r:.0} of {target:.0}"), t::TEXT),
        None => put(Txt::SimRate, format!("\u{2014} of {target:.0}"), t::TEXT_MUTED),
    }
    let (state, color) = match rate {
        _ if clock.paused => ("Paused".to_string(), t::TEXT_MUTED),
        None => ("Measuring".to_string(), t::TEXT_MUTED),
        Some(r) if r >= 0.95 * target => ("Yes".to_string(), t::TEXT),
        Some(r) => (
            format!("No · {:.0} % of the speed", 100.0 * r / target.max(1.0)),
            t::WARNING,
        ),
    };
    put(Txt::SimState, state, color);
    // Resources.
    match &proc_.last {
        Some(p) => {
            match p.cores {
                Some(c) => put(
                    Txt::ProcCpu,
                    format!(
                        "{c:.1} of {} cores · {:.0} %",
                        p.threads,
                        100.0 * c / p.threads.max(1) as f32
                    ),
                    t::TEXT,
                ),
                None => put(Txt::ProcCpu, dash(), t::TEXT_MUTED),
            }
            match p.memory {
                Some(m) => put(Txt::ProcMem, bytes_text(m), t::TEXT),
                None => put(Txt::ProcMem, dash(), t::TEXT_MUTED),
            }
            match p.system {
                Some((used, total)) => put(
                    Txt::SysMem,
                    format!("{} of {}", bytes_text(used), bytes_text(total)),
                    t::TEXT,
                ),
                None => put(Txt::SysMem, dash(), t::TEXT_MUTED),
            }
            if !p.cpu_name.is_empty() {
                put(Txt::Cpu, cpu_name(&p.cpu_name), t::TEXT);
            }
        }
        None => {
            let (text, color) = if proc_.unavailable {
                ("not available".to_string(), t::TEXT_FAINT)
            } else {
                (dash(), t::TEXT_MUTED)
            };
            for tag in [Txt::ProcCpu, Txt::ProcMem, Txt::SysMem] {
                put(tag, text.clone(), color);
            }
        }
    }
    match render.and_then(|r| r.gpu_memory) {
        Some((used, _)) => put(Txt::GpuMem, bytes_text(used), t::TEXT),
        None => put(Txt::GpuMem, "not reported".into(), t::TEXT_MUTED),
    }
    // Scene.
    put(Txt::Entities, count_text(entities as u64), t::TEXT);
    match render {
        Some(r) => {
            put(
                Txt::Draws,
                format!("{} · {} shadow", count_text(r.draw_calls.0 as u64), r.draw_calls.1),
                t::TEXT,
            );
            match r.triangles {
                Some(n) => put(Txt::Tris, count_text(n), t::TEXT),
                None => put(Txt::Tris, "not reported".into(), t::TEXT_MUTED),
            }
        }
        None => {
            put(Txt::Draws, dash(), t::TEXT_MUTED);
            put(Txt::Tris, dash(), t::TEXT_MUTED);
        }
    }
    let budget = citysim_sim::traffic::vehicle_budget(w);
    let cars = match render {
        Some(r) => format!(
            "{} of {} · {} seen",
            count_text(r.vehicles.0 as u64),
            count_text(budget as u64),
            count_text(r.vehicles.1 as u64)
        ),
        None => format!(
            "{} of {}",
            count_text(w.vehicles.len() as u64),
            count_text(budget as u64)
        ),
    };
    put(Txt::Cars, cars, t::TEXT);
    put(Txt::Citizens, count_text(w.citizens.len() as u64), t::TEXT);
    put(Txt::Buildings, count_text(w.buildings.len() as u64), t::TEXT);
    // Setup.
    match render {
        Some(r) if !r.adapter.is_empty() => {
            put(Txt::Card, r.adapter.clone(), t::TEXT);
            let api = if r.driver.is_empty() {
                r.backend.clone()
            } else {
                format!("{} · {}", r.backend, r.driver)
            };
            put(Txt::Api, api, t::TEXT);
        }
        _ => {
            put(Txt::Card, dash(), t::TEXT_MUTED);
            put(Txt::Api, dash(), t::TEXT_MUTED);
        }
    }
    if let Some(w) = window {
        let q = match quality {
            GraphicsQuality::Low => "Low",
            GraphicsQuality::Medium => "Medium",
            GraphicsQuality::High => "High",
        };
        let sync = match w.present_mode {
            PresentMode::AutoVsync | PresentMode::Fifo | PresentMode::FifoRelaxed => "vsync",
            _ => "no vsync",
        };
        put(
            Txt::Screen,
            format!("{} \u{00d7} {} · {q} · {sync}", w.physical_width(), w.physical_height()),
            t::TEXT,
        );
    } else {
        put(Txt::Screen, dash(), t::TEXT_MUTED);
    }
    f
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn update_texts(
    time: Res<Time<Real>>,
    ui: Res<UiState>,
    mut frames: ResMut<Frames>,
    probe: Res<PerfProbe>,
    proc_: Res<Proc>,
    sim: Res<SimWorld>,
    clock: Res<SimClock>,
    quality: Res<GraphicsQuality>,
    window: Query<&Window, With<PrimaryWindow>>,
    entities: Query<Entity>,
    mut texts: Query<(&Txt, &mut Text, &mut TextColor, Option<&mut Ellipsis>)>,
    mut meters: Query<(&Meter, &mut Node, &mut BackgroundColor), Without<PassRow>>,
    mut rows: Query<(&PassRow, &mut Node), Without<Meter>>,
    mut heading: Query<
        (&mut Node, Has<LimitLine>),
        (
            Or<(With<PassHeading>, With<LimitLine>)>,
            Without<Meter>,
            Without<PassRow>,
        ),
    >,
) {
    let now = time.elapsed_secs();
    if now - frames.text_t < TEXT_S && frames.text_t > 0.0 {
        return;
    }
    frames.text_t = now;
    let full = ui.perf == PerfDetail::Full;
    let f = figures(
        &ui,
        &mut frames,
        time.elapsed_secs_f64(),
        &probe,
        &proc_,
        &sim,
        *clock,
        if full { entities.iter().count() } else { 0 },
        window.single().ok(),
        *quality,
    );
    for (tag, mut text, mut color, ellipsis) in &mut texts {
        let small = matches!(tag, Txt::SmallFps | Txt::SmallMs);
        if small == full {
            continue;
        }
        if let Some((_, s, c)) = f.texts.iter().find(|(t, ..)| t == tag) {
            match ellipsis {
                Some(mut e) => e.set(&mut text, s),
                None => {
                    if text.0 != *s {
                        text.0 = s.clone();
                    }
                }
            }
            if color.0 != *c {
                color.0 = *c;
            }
        }
    }
    if !full {
        return;
    }
    for (m, mut node, mut bg) in &mut meters {
        let i = match m {
            Meter::CpuMain => 0,
            Meter::CpuRender => 1,
            Meter::Gpu => 2,
        };
        let (v, hot) = f.meters[i];
        let w = percent(v * 100.0);
        if node.width != w {
            node.width = w;
        }
        let c = if hot { t::WARNING } else { t::ACCENT };
        if bg.0 != c {
            bg.0 = c;
        }
    }
    for (r, mut node) in &mut rows {
        let d = if r.0 < f.passes { Display::Flex } else { Display::None };
        if node.display != d {
            node.display = d;
        }
    }
    let limit_empty = f.texts.iter().any(|(t, s, _)| *t == Txt::Limit && s.is_empty());
    for (mut node, limit) in &mut heading {
        let on = if limit { !limit_empty } else { f.passes > 0 };
        let d = if on { Display::Flex } else { Display::None };
        if node.display != d {
            node.display = d;
        }
    }
}

#[allow(clippy::type_complexity)]
pub(super) fn update_graphs(
    time: Res<Time<Real>>,
    ui: Res<UiState>,
    mut frames: ResMut<Frames>,
    graphs: Query<&Graph>,
    mut mats: ResMut<Assets<GraphMaterial>>,
    mut texts: Query<(&Txt, &mut Text)>,
    mut tag: Query<(&mut Node, &mut Visibility), With<BudgetTag>>,
) {
    let now = time.elapsed_secs();
    if now - frames.graph_t < GRAPH_S && frames.graph_t > 0.0 {
        return;
    }
    frames.graph_t = now;
    let at = time.elapsed_secs_f64();
    for g in &graphs {
        if g.detail != ui.perf {
            continue;
        }
        let cols = columns(&frames.times, at, g.span, g.cols);
        let max = cols.iter().copied().fold(0.0, f32::max);
        let scale = graph_scale(max);
        if let Some(mut m) = mats.get_mut(&g.material) {
            m.set(&cols, scale);
        }
        if g.detail == PerfDetail::Full && frames.scale != scale {
            frames.scale = scale;
            for (t, mut text) in &mut texts {
                if *t == Txt::Scale {
                    text.0 = format!("{scale:.0} ms");
                }
            }
            // The budget tag sits on its line (hidden near the edges).
            let k = BUDGET_MS / scale;
            for (mut node, mut vis) in &mut tag {
                let top = px((1.0 - k) * (GRAPH_H - 2.0) - 14.0);
                if node.top != top {
                    node.top = top;
                }
                vis.set_if_neq(if (0.12..0.85).contains(&k) {
                    Visibility::Inherited
                } else {
                    Visibility::Hidden
                });
            }
        }
    }
}

/// Keep the full panel clear of the drawer, the getting-started plate and
/// the bar: shrink it (from its top-left corner) when the window is short.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn fit_full(
    time: Res<Time<Real>>,
    ui: Res<UiState>,
    extent: Res<crate::ui::tray::TrayExtent>,
    window: Query<&Window, With<PrimaryWindow>>,
    scale: Res<UiScale>,
    mut full: Query<(&mut FullRoot, &mut UiTransform, &ComputedNode)>,
    named: Query<(&Name, &ComputedNode), Without<FullRoot>>,
    mut hint: Local<Option<Entity>>,
    names: Query<(Entity, &Name)>,
) {
    let Ok((mut root, mut tf, computed)) = full.single_mut() else {
        return;
    };
    if ui.perf != PerfDetail::Full {
        return;
    }
    let Ok(w) = window.single() else { return };
    let s = scale.0.max(1e-3);
    let height = w.height() / s;
    let mut bottom = t::BAR_H + 10.0;
    if extent.0 > 0.0 {
        bottom += extent.0 + 8.0;
    }
    if ui.hint_visible {
        if hint.is_none() {
            *hint = names
                .iter()
                .find(|(_, n)| n.as_str() == "Getting started")
                .map(|(e, _)| e);
        }
        if let Some(e) = *hint
            && let Ok((_, c)) = named.get(e)
        {
            bottom = bottom.max(t::BAR_H + 150.0 + c.size.y * c.inverse_scale_factor + 8.0);
        }
    }
    let size = computed.size * computed.inverse_scale_factor;
    if size.y <= 0.0 {
        return;
    }
    let want = ((height - TOP - bottom) / size.y).clamp(0.55, 1.0);
    root.fit += (want - root.fit) * approach(time.delta_secs(), 0.06);
    if (want - root.fit).abs() < 0.002 {
        root.fit = want;
    }
    let k = root.fit;
    let scale_v = Vec2::splat(k);
    // UiTransform scales about the node's centre: keep the top-left corner.
    let shift = Val2::px(-(1.0 - k) * size.x * 0.5, -(1.0 - k) * size.y * 0.5);
    if tf.scale != scale_v {
        tf.scale = scale_v;
    }
    if tf.translation != shift {
        tf.translation = shift;
    }
}

/// Toasts leave the panels room: below the small one, beside the full one.
pub(super) fn place_toasts(
    ui: Res<UiState>,
    full: Query<(&FullRoot, &ComputedNode)>,
    mut toasts: Query<&mut Node, With<crate::ui::toasts::ToastStack>>,
) {
    let (top, left) = match ui.perf {
        PerfDetail::Small => (TOP + SMALL_H + 8.0, 0.0),
        PerfDetail::Full => {
            let w = full
                .single()
                .map(|(r, c)| c.size.x * c.inverse_scale_factor * r.fit)
                .unwrap_or(FULL_W);
            (crate::ui::toasts::STACK_TOP, w + 8.0)
        }
        PerfDetail::Off => return,
    };
    for mut n in &mut toasts {
        if n.top != px(top) {
            n.top = px(top);
        }
        if n.left != px(left) {
            n.left = px(left);
        }
    }
}
