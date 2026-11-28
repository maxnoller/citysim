//! The frame-time graph, drawn by a UI material (`assets/ui/shaders/perf_graph.wesl`).

use super::*;

/// The frame-time graph (`assets/ui/shaders/perf_graph.wesl`).
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct GraphMaterial {
    #[uniform(0)]
    pub(super) values: [Vec4; 32],
    #[uniform(0)]
    pub(super) bar: LinearRgba,
    #[uniform(0)]
    pub(super) warn: LinearRgba,
    #[uniform(0)]
    pub(super) back: LinearRgba,
    #[uniform(0)]
    pub(super) line: LinearRgba,
    /// Columns, budget line, warning threshold (fractions of the scale),
    /// grid lines.
    #[uniform(0)]
    pub(super) params: Vec4,
}

impl UiMaterial for GraphMaterial {
    fn fragment_shader() -> ShaderRef {
        "ui/shaders/perf_graph.wesl".into()
    }
}

impl GraphMaterial {
    pub(super) fn new(cols: usize, grid: f32) -> GraphMaterial {
        GraphMaterial {
            values: [Vec4::splat(-1.0); 32],
            bar: t::ACCENT.to_linear(),
            warn: t::WARNING.to_linear(),
            back: t::WELL.to_linear(),
            line: t::alpha(t::TEXT_MUTED, 0.75).to_linear(),
            params: Vec4::new(cols as f32, 0.0, 2.0, grid),
        }
    }

    pub(super) fn set(&mut self, cols: &[f32], scale: f32) {
        let mut v = [Vec4::splat(-1.0); 32];
        for (i, &c) in cols.iter().take(128).enumerate() {
            v[i / 4][i % 4] = if c < 0.0 { -1.0 } else { c / scale };
        }
        self.values = v;
        self.params.y = BUDGET_MS / scale;
        self.params.z = BUDGET_MS / scale;
    }
}
