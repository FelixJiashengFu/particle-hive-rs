use bytemuck::{Pod, Zeroable};

pub use hive_core::GpuStatsOut;

/// Maximum number of GPU-extracted bonds per frame.
pub const MAX_GPU_BONDS: u32 = 262_144;

/// 7 supported particle coloring modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u32)]
pub enum ColorMode {
    #[default]
    Type = 0,
    Speed = 1,
    Force = 2,
    PotentialEnergy = 3,
    Neighbors = 4,
    Cluster = 5,
    OrderParam = 6,
}

impl ColorMode {
    pub const ALL: [Self; 7] = [
        Self::Type,
        Self::Speed,
        Self::Force,
        Self::PotentialEnergy,
        Self::Neighbors,
        Self::Cluster,
        Self::OrderParam,
    ];

    pub fn as_u32(self) -> u32 {
        self as u32
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Type => "Species Type",
            Self::Speed => "Speed |v|",
            Self::Force => "Force |F|",
            Self::PotentialEnergy => "Potential Energy",
            Self::Neighbors => "Local Neighbors",
            Self::Cluster => "Cluster ID",
            Self::OrderParam => "Order Parameter",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "type" | "species" => Some(Self::Type),
            "speed" | "velocity" => Some(Self::Speed),
            "force" => Some(Self::Force),
            "energy" | "pe" | "potentialenergy" | "potential_energy" => Some(Self::PotentialEnergy),
            "neighbors" | "coord" | "coordination" => Some(Self::Neighbors),
            "cluster" | "clusters" => Some(Self::Cluster),
            "order" | "orderparam" | "order_param" => Some(Self::OrderParam),
            _ => None,
        }
    }
}

/// 6 scientific colormaps implemented identically on CPU (legend) and GPU (WGSL).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u32)]
pub enum Colormap {
    #[default]
    Inferno = 0,
    Viridis = 1,
    Plasma = 2,
    Magma = 3,
    Turbo = 4,
    Coolwarm = 5,
}

impl Colormap {
    pub const ALL: [Self; 6] = [
        Self::Inferno,
        Self::Viridis,
        Self::Plasma,
        Self::Magma,
        Self::Turbo,
        Self::Coolwarm,
    ];

    pub fn as_u32(self) -> u32 {
        self as u32
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Inferno => "Inferno",
            Self::Viridis => "Viridis",
            Self::Plasma => "Plasma",
            Self::Magma => "Magma",
            Self::Turbo => "Turbo",
            Self::Coolwarm => "Coolwarm",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "inferno" => Some(Self::Inferno),
            "viridis" => Some(Self::Viridis),
            "plasma" => Some(Self::Plasma),
            "magma" => Some(Self::Magma),
            "turbo" => Some(Self::Turbo),
            "coolwarm" => Some(Self::Coolwarm),
            _ => None,
        }
    }

    /// Evaluates the sRGB color at `t in [0, 1]` using the same polynomial/stop ramps as WGSL.
    pub fn sample_rgb(self, t: f32) -> [f32; 3] {
        let x = t.clamp(0.0, 1.0);
        let stops: &[[f32; 3]] = match self {
            Self::Inferno => &[
                [0.001, 0.000, 0.014],
                [0.258, 0.039, 0.406],
                [0.578, 0.148, 0.404],
                [0.865, 0.317, 0.226],
                [0.988, 0.645, 0.039],
                [0.988, 0.998, 0.645],
            ],
            Self::Viridis => &[
                [0.267, 0.005, 0.329],
                [0.283, 0.141, 0.458],
                [0.207, 0.372, 0.553],
                [0.128, 0.567, 0.551],
                [0.369, 0.789, 0.383],
                [0.993, 0.906, 0.144],
            ],
            Self::Plasma => &[
                [0.050, 0.030, 0.528],
                [0.417, 0.001, 0.658],
                [0.693, 0.165, 0.565],
                [0.881, 0.393, 0.383],
                [0.988, 0.653, 0.211],
                [0.940, 0.975, 0.131],
            ],
            Self::Magma => &[
                [0.001, 0.000, 0.014],
                [0.233, 0.059, 0.438],
                [0.549, 0.161, 0.506],
                [0.870, 0.289, 0.407],
                [0.994, 0.624, 0.427],
                [0.987, 0.991, 0.749],
            ],
            Self::Turbo => &[
                [0.190, 0.072, 0.232],
                [0.172, 0.470, 0.937],
                [0.101, 0.855, 0.641],
                [0.642, 0.989, 0.235],
                [0.985, 0.533, 0.114],
                [0.480, 0.018, 0.010],
            ],
            Self::Coolwarm => &[
                [0.230, 0.299, 0.754],
                [0.440, 0.573, 0.949],
                [0.672, 0.780, 0.992],
                [0.865, 0.865, 0.865],
                [0.958, 0.604, 0.482],
                [0.706, 0.016, 0.150],
            ],
        };
        let n = (stops.len() - 1) as f32;
        let scaled = x * n;
        let idx = (scaled.floor() as usize).min(stops.len() - 2);
        let frac = scaled - idx as f32;
        let a = stops[idx];
        let b = stops[idx + 1];
        [
            a[0] + (b[0] - a[0]) * frac,
            a[1] + (b[1] - a[1]) * frac,
            a[2] + (b[2] - a[2]) * frac,
        ]
    }
}

/// Interactive mouse brush mode applied during physics steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u32)]
pub enum BrushMode {
    #[default]
    Off = 0,
    Attract = 1,
    Repel = 2,
    Vortex = 3,
    Heat = 4,
    Freeze = 5,
}

impl BrushMode {
    pub fn as_u32(self) -> u32 {
        self as u32
    }
}

/// Active interactive mouse brush state uploaded to GPU uniforms.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BrushState {
    pub mode: BrushMode,
    pub position: [f32; 3],
    pub direction: [f32; 3],
    pub radius: f32,
    pub strength: f32,
}

/// Visual preview ring for the interactive brush in the 3D/2D viewport.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BrushPreview {
    pub active: bool,
    pub mode: BrushMode,
    pub position: [f32; 3],
    pub radius: f32,
    pub strength: f32,
}

/// What the scene is drawn on.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum SceneBackground {
    /// One flat colour: `VisualOptions::background_color`.
    #[default]
    Solid,
    /// A vertical gradient from `top` to `VisualOptions::background_color`, with a soft radial
    /// glow (`glow` rgb, `glow[3]` = strength) near the upper middle. Gives liquid glass panels
    /// something to bend even where there are no particles.
    Gradient { top: [f32; 3], glow: [f32; 4] },
    /// A themed backdrop: three gradient stops, a glow and a procedural pattern.
    Styled(BackdropStyle),
}

/// A procedural texture or atmosphere over a styled backdrop (`background.wgsl`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u32)]
pub enum BackdropPattern {
    #[default]
    None = 0,
    Grid = 1,
    Linen = 2,
    PaperGrain = 3,
    Marble = 4,
    WoodDesk = 5,
    Terrazzo = 6,
    Charcoal = 7,
    StarrySky = 8,
    Candlelight = 9,
    RainWindow = 10,
    Tundra = 11,
    Sunset = 12,
    BlankSpace = 13,
}

impl BackdropPattern {
    pub const ALL: [Self; 14] = [
        Self::None,
        Self::Grid,
        Self::Linen,
        Self::PaperGrain,
        Self::Marble,
        Self::WoodDesk,
        Self::Terrazzo,
        Self::Charcoal,
        Self::StarrySky,
        Self::Candlelight,
        Self::RainWindow,
        Self::Tundra,
        Self::Sunset,
        Self::BlankSpace,
    ];
}

/// A themed scene backdrop. Colours are sRGB in `0..=1`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BackdropStyle {
    /// Top, middle and bottom of the vertical gradient.
    pub stops: [[f32; 3]; 3],
    /// Radial glow colour and strength, and its centre in uv (y down).
    pub glow: [f32; 4],
    pub glow_center: [f32; 2],
    pub pattern: BackdropPattern,
    /// Pattern colour and strength (`0..=1`).
    pub pattern_color: [f32; 4],
    /// Physical pixels per pattern unit (the window's pixels per point keeps textures the same
    /// size on every display).
    pub pattern_scale: f32,
    pub seed: u32,
}

impl Default for BackdropStyle {
    fn default() -> Self {
        Self {
            stops: [
                [0.075, 0.105, 0.17],
                [0.05, 0.07, 0.11],
                [0.03, 0.04, 0.062],
            ],
            glow: [0.16, 0.42, 0.62, 0.22],
            glow_center: [0.5, 0.32],
            pattern: BackdropPattern::None,
            pattern_color: [1.0, 1.0, 1.0, 0.0],
            pattern_scale: 1.0,
            seed: 7,
        }
    }
}

impl SceneBackground {
    /// The studio's default backdrop: deep navy fading to near-black with a faint teal glow.
    pub fn studio() -> Self {
        Self::Gradient {
            top: [0.075, 0.105, 0.17],
            glow: [0.16, 0.42, 0.62, 0.22],
        }
    }
}

/// Visual configuration passed to `SceneRenderer::render_to_offscreen` and `render_to_png`.
#[derive(Debug, Clone, PartialEq)]
pub struct VisualOptions {
    pub color_mode: ColorMode,
    pub colormap: Colormap,
    pub sphere_scale: f32,
    pub bond_radius_scale: f32,
    pub show_bonds: bool,
    pub show_box: bool,
    pub show_grid: bool,
    pub show_hidden_sites: bool,
    pub show_trails: bool,
    pub trail_length: u32,
    pub ambient: f32,
    pub fog_strength: f32,
    pub background_color: [f32; 4],
    pub background: SceneBackground,
    pub selected_orig_id: Option<u32>,
    pub brush_preview: Option<BrushPreview>,
    pub color_range_min: Option<f32>,
    pub color_range_max: Option<f32>,
}

impl Default for VisualOptions {
    fn default() -> Self {
        Self {
            color_mode: ColorMode::Type,
            colormap: Colormap::Inferno,
            sphere_scale: 1.0,
            bond_radius_scale: 1.0,
            show_bonds: true,
            show_box: true,
            show_grid: false,
            show_hidden_sites: false,
            show_trails: false,
            trail_length: 24,
            ambient: 0.24,
            fog_strength: 0.16,
            background_color: [0.035, 0.045, 0.068, 1.0],
            background: SceneBackground::Solid,
            selected_orig_id: None,
            brush_preview: None,
            color_range_min: None,
            color_range_max: None,
        }
    }
}

/// 80-byte GPU uniform struct for coloring, bond extraction, and fragment shading.
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, Pod, Zeroable)]
pub struct VisualUniformsGpu {
    /// `[color_mode, colormap, show_bonds, show_hidden_sites]`
    pub modes: [u32; 4],
    /// `[selected_orig_id, has_selected, max_bonds, 0]`
    pub select_meta: [u32; 4],
    /// `[color_min, color_max, use_manual_range (0/1), bond_radius_scale]`
    pub range_params: [f32; 4],
    /// `[ambient, fog_strength, sphere_scale, 0.0]`
    pub lighting: [f32; 4],
    /// `[r, g, b, a]` in sRGB 0..1
    pub bg_color: [f32; 4],
}

impl VisualUniformsGpu {
    /// Packs `VisualOptions` and the active camera distance into the 80-byte GPU uniform layout.
    pub fn from_options(visual: &VisualOptions, cam_distance: f32) -> Self {
        let use_manual = visual.color_range_min.is_some() && visual.color_range_max.is_some();
        Self {
            modes: [
                visual.color_mode.as_u32(),
                visual.colormap.as_u32(),
                u32::from(visual.show_bonds),
                u32::from(visual.show_hidden_sites),
            ],
            select_meta: [
                visual.selected_orig_id.unwrap_or(u32::MAX),
                u32::from(visual.selected_orig_id.is_some()),
                MAX_GPU_BONDS,
                0,
            ],
            range_params: [
                visual.color_range_min.unwrap_or(0.0),
                visual.color_range_max.unwrap_or(1.0),
                if use_manual { 1.0 } else { 0.0 },
                visual.bond_radius_scale.max(0.1),
            ],
            lighting: [
                visual.ambient,
                visual.fog_strength,
                visual.sphere_scale.max(0.05),
                cam_distance.max(1.0),
            ],
            bg_color: visual.background_color,
        }
    }
}

/// 336-byte GPU camera uniform struct shared across sphere, bond, and line render passes.
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, Pod, Zeroable)]
pub struct CameraUniformsGpu {
    pub view: [[f32; 4]; 4],
    pub proj: [[f32; 4]; 4],
    pub view_proj: [[f32; 4]; 4],
    pub inv_proj: [[f32; 4]; 4],
    /// `[eye_x, eye_y, eye_z, is_ortho (0/1)]`
    pub cam_pos: [f32; 4],
    /// `[right_x, right_y, right_z, ortho_half_height]`
    pub cam_right: [f32; 4],
    /// `[up_x, up_y, up_z, aspect]`
    pub cam_up: [f32; 4],
    /// `[fwd_x, fwd_y, fwd_z, sphere_scale]`
    pub cam_forward: [f32; 4],
    /// `[width, height, near, far]`
    pub viewport: [f32; 4],
}

/// 48-byte instanced GPU bond segment generated by `color_and_bonds.wgsl`.
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, Pod, Zeroable)]
pub struct BondInstanceGpu {
    /// `[ax, ay, az, radius]`
    pub pos_a_rad: [f32; 4],
    /// `[bx, by, bz, f32::from_bits(style)]`
    pub pos_b_style: [f32; 4],
    /// `[r, g, b, a]`
    pub color: [f32; 4],
}

/// 16-byte `wgpu` indirect draw arguments (`vertex_count`, `instance_count`, `first_vertex`, `first_instance`).
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, Pod, Zeroable)]
pub struct DrawIndirectArgsGpu {
    pub vertex_count: u32,
    pub instance_count: u32,
    pub first_vertex: u32,
    pub first_instance: u32,
}

/// 32-byte line vertex for simulation box, spatial grid, brush ring, highlight, and trails.
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, Pod, Zeroable)]
pub struct LineVertexGpu {
    pub pos: [f32; 4],
    pub color: [f32; 4],
}

/// 32-byte dynamic GPU thermostat & reduction scratch state.
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, Pod, Zeroable)]
pub struct ThermoStateGpu {
    /// `[nose_hoover_xi, last_scale, last_target_v2, 0.0]`
    pub state: [f32; 4],
    /// `[metric_min, metric_max, 0, 0]` (reserved / debug)
    pub bounds: [f32; 4],
}

/// 112-byte uniform of the scene backdrop pass (`background.wgsl`).
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, Pod, Zeroable)]
pub struct BackgroundUniformsGpu {
    /// `[r, g, b, mode]` sRGB colour at the top; mode 0 = solid, 1 = two stops, 2 = three.
    pub top: [f32; 4],
    /// `[r, g, b, 0]` sRGB colour in the middle (three stops).
    pub mid: [f32; 4],
    /// `[r, g, b, 1]` sRGB colour at the bottom (the solid colour).
    pub bottom: [f32; 4],
    /// `[r, g, b, strength]` radial glow.
    pub glow: [f32; 4],
    /// `[aspect, glow_x, glow_y, glow_radius]` in uv units.
    pub params: [f32; 4],
    /// `[kind, strength, scale, seed]` of the procedural pattern.
    pub pattern: [f32; 4],
    /// `[r, g, b, 0]` pattern colour.
    pub pattern_color: [f32; 4],
}

#[cfg(test)]
mod tests {
    use super::{ColorMode, Colormap, VisualOptions, VisualUniformsGpu, MAX_GPU_BONDS};

    #[test]
    fn visual_uniforms_from_options_packs_defaults_and_clamps() {
        let vis = VisualOptions {
            color_mode: ColorMode::Speed,
            colormap: Colormap::Viridis,
            sphere_scale: 0.01,
            bond_radius_scale: 0.02,
            show_bonds: false,
            show_hidden_sites: true,
            ambient: 0.3,
            fog_strength: 0.45,
            background_color: [0.1, 0.2, 0.3, 1.0],
            selected_orig_id: None,
            color_range_min: Some(-2.0),
            color_range_max: None,
            ..Default::default()
        };

        let u = VisualUniformsGpu::from_options(&vis, 0.25);
        assert_eq!(
            u.modes,
            [ColorMode::Speed.as_u32(), Colormap::Viridis.as_u32(), 0, 1]
        );
        assert_eq!(u.select_meta, [u32::MAX, 0, MAX_GPU_BONDS, 0]);
        assert_eq!(u.range_params, [-2.0, 1.0, 0.0, 0.1]);
        assert_eq!(u.lighting, [0.3, 0.45, 0.05, 1.0]);
        assert_eq!(u.bg_color, [0.1, 0.2, 0.3, 1.0]);
    }

    #[test]
    fn visual_uniforms_from_options_packs_manual_range_and_selection() {
        let vis = VisualOptions {
            color_mode: ColorMode::PotentialEnergy,
            colormap: Colormap::Plasma,
            sphere_scale: 1.5,
            bond_radius_scale: 0.8,
            show_bonds: true,
            show_hidden_sites: false,
            ambient: 0.2,
            fog_strength: 0.1,
            background_color: [0.05, 0.06, 0.07, 1.0],
            selected_orig_id: Some(42),
            color_range_min: Some(-5.0),
            color_range_max: Some(3.5),
            ..Default::default()
        };

        let u = VisualUniformsGpu::from_options(&vis, 28.5);
        assert_eq!(
            u.modes,
            [
                ColorMode::PotentialEnergy.as_u32(),
                Colormap::Plasma.as_u32(),
                1,
                0
            ]
        );
        assert_eq!(u.select_meta, [42, 1, MAX_GPU_BONDS, 0]);
        assert_eq!(u.range_params, [-5.0, 3.5, 1.0, 0.8]);
        assert_eq!(u.lighting, [0.2, 0.1, 1.5, 28.5]);
        assert_eq!(u.bg_color, [0.05, 0.06, 0.07, 1.0]);
    }
}
