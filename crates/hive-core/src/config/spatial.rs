use serde::{Deserialize, Serialize};

use super::schema::{ForceKind, SimulationConfig};

/// Maximum spatial-hash cell count supported by the multi-level GPU prefix sum.
pub const MAX_GRID_CELLS: u32 = 262_144;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BoxSize {
    pub width: f32,
    pub height: f32,
    pub depth: f32,
}

impl Default for BoxSize {
    fn default() -> Self {
        Self {
            width: 1000.0,
            height: 1000.0,
            depth: 1000.0,
        }
    }
}

impl BoxSize {
    pub fn as_array(&self, is_3d: bool) -> [f32; 3] {
        [
            self.width.max(1e-3),
            self.height.max(1e-3),
            if is_3d { self.depth.max(1e-3) } else { 0.0 },
        ]
    }

    pub fn volume(&self, is_3d: bool) -> f32 {
        if is_3d {
            self.width.max(1e-3) * self.height.max(1e-3) * self.depth.max(1e-3)
        } else {
            self.width.max(1e-3) * self.height.max(1e-3)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BoundaryMode {
    #[serde(alias = "periodic", alias = "Periodic", alias = "pbc")]
    Periodic,
    #[default]
    #[serde(
        alias = "soft_wall",
        alias = "softWall",
        alias = "SoftWall",
        alias = "softwall"
    )]
    SoftWall,
    #[serde(alias = "reflect", alias = "Reflect", alias = "reflective")]
    Reflect,
}

impl BoundaryMode {
    pub fn to_u32(self) -> u32 {
        match self {
            Self::Periodic => 0,
            Self::SoftWall => 1,
            Self::Reflect => 2,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Periodic => "Periodic (PBC)",
            Self::SoftWall => "Soft Wall",
            Self::Reflect => "Reflect",
        }
    }
}

impl SimulationConfig {
    /// Computes effective spatial-hash `(grid_size, [nx, ny, nz])`, scaling `grid_size` up if needed
    /// so that `nx * ny * nz <= MAX_GRID_CELLS` (262,144).
    pub fn effective_grid(&self) -> (f32, [u32; 3]) {
        let is_3d = self.simulation.three_dimensions;
        let bx = self.simulation.size.width.max(1e-3);
        let by = self.simulation.size.height.max(1e-3);
        let bz = if is_3d {
            self.simulation.size.depth.max(1e-3)
        } else {
            1.0
        };
        let mut g = self.simulation.min_grid_size.max(1e-3);

        let compute_cells = |cell_size: f32| -> [u32; 3] {
            let nx = (bx / cell_size).ceil().max(1.0) as u32;
            let ny = (by / cell_size).ceil().max(1.0) as u32;
            let nz = if is_3d {
                (bz / cell_size).ceil().max(1.0) as u32
            } else {
                1
            };
            [nx, ny, nz]
        };

        let mut cells = compute_cells(g);
        let total = |c: [u32; 3]| -> u64 { c[0] as u64 * c[1] as u64 * c[2] as u64 };
        if total(cells) > MAX_GRID_CELLS as u64 {
            let ratio = total(cells) as f64 / MAX_GRID_CELLS as f64;
            let scale = if is_3d { ratio.cbrt() } else { ratio.sqrt() };
            g = (g as f64 * scale * 1.002) as f32;
            cells = compute_cells(g);
            while total(cells) > MAX_GRID_CELLS as u64 {
                g *= 1.02;
                cells = compute_cells(g);
            }
        }
        (g, cells)
    }

    pub fn effective_grid_size(&self) -> f32 {
        self.effective_grid().0
    }

    pub fn effective_grid_cells(&self) -> [u32; 3] {
        self.effective_grid().1
    }

    /// Row-major pair table index: `a * species_count + b`.
    pub fn pair_index(&self, a: usize, b: usize) -> usize {
        a * self.particles.len() + b
    }

    pub fn requires_local_count(&self) -> bool {
        self.pairwise
            .iter()
            .any(|p| p.kind == ForceKind::TersoffSimple)
            || !self.three_body.is_empty()
    }

    pub fn has_stillinger_weber(&self) -> bool {
        self.three_body
            .iter()
            .any(|t| t.kind == ForceKind::StillingerWeber)
    }

    pub fn min_image_delta(&self, pos_a: [f32; 3], pos_b: [f32; 3]) -> [f32; 3] {
        let mut dx = pos_a[0] - pos_b[0];
        let mut dy = pos_a[1] - pos_b[1];
        let mut dz = if self.simulation.three_dimensions {
            pos_a[2] - pos_b[2]
        } else {
            0.0
        };
        if self.simulation.boundary == BoundaryMode::Periodic {
            let w = self.simulation.size.width.max(1e-3);
            let h = self.simulation.size.height.max(1e-3);
            dx -= (dx / w).round() * w;
            dy -= (dy / h).round() * h;
            if self.simulation.three_dimensions {
                let d = self.simulation.size.depth.max(1e-3);
                dz -= (dz / d).round() * d;
            }
        }
        [dx, dy, dz]
    }

    pub fn wrap_position(&self, mut pos: [f32; 3]) -> [f32; 3] {
        let w = self.simulation.size.width.max(1e-3);
        let h = self.simulation.size.height.max(1e-3);
        pos[0] = pos[0].rem_euclid(w);
        pos[1] = pos[1].rem_euclid(h);
        if self.simulation.three_dimensions {
            let d = self.simulation.size.depth.max(1e-3);
            pos[2] = pos[2].rem_euclid(d);
        } else {
            pos[2] = 0.0;
        }
        pos
    }
}
