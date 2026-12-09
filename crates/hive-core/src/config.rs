use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};

use crate::gpu_types::{
    PairInteractionGpu, ReactionRuleGpu, SimUniformsGpu, SpeciesGpu, INDIV_ELECTRIC, INDIV_GRAVITY,
    INDIV_HARMONIC_TRAP, INDIV_MAGNETIC, INDIV_VORTEX, PAIR_BUCKINGHAM, PAIR_GAUSSIAN,
    PAIR_HARMONIC, PAIR_LENNARD_JONES, PAIR_MIE, PAIR_MORSE, PAIR_STILLINGER_WEBER,
    PAIR_TERSOFF_SIMPLE, PAIR_WCA, PAIR_YUKAWA,
};

/// Maximum spatial-hash cell count supported by the multi-level GPU prefix sum.
pub const MAX_GRID_CELLS: u32 = 262_144;

/// Maximum simulation passes per rendered frame allowed by validation and GUI.
pub const MAX_PASSES_PER_FRAME: u32 = 200;

fn default_box_dim() -> f32 {
    1000.0
}
fn default_count() -> u32 {
    1000
}
fn default_conversion_rate() -> u32 {
    100
}
fn default_min_grid_size() -> f32 {
    5.0
}
fn default_dt() -> f32 {
    0.002
}
fn default_max_velocity() -> f32 {
    20.0
}
fn default_max_force() -> f32 {
    100_000.0
}
fn default_passes_per_frame() -> u32 {
    50
}
fn default_langevin_gamma() -> f32 {
    1.0
}
fn default_wall_sigma() -> f32 {
    5.0
}
fn default_wall_epsilon() -> f32 {
    0.0001
}
fn default_cutoff_r() -> f32 {
    3.0
}
fn default_cutoff_d() -> f32 {
    0.2
}
fn default_color_hex() -> String {
    "ffffff".to_string()
}
fn default_radius() -> f32 {
    1.5
}
fn default_one() -> f32 {
    1.0
}
fn default_true() -> bool {
    true
}
fn default_anneal_strength() -> f32 {
    3.0
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BoxSize {
    #[serde(default = "default_box_dim")]
    pub width: f32,
    #[serde(default = "default_box_dim")]
    pub height: f32,
    #[serde(default = "default_box_dim")]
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum IntegratorMode {
    #[default]
    #[serde(
        alias = "velocity_verlet",
        alias = "velocityVerlet",
        alias = "VelocityVerlet",
        alias = "verlet"
    )]
    VelocityVerlet,
    #[serde(alias = "langevin", alias = "Langevin", alias = "baoab")]
    Langevin,
    #[serde(alias = "minimize", alias = "Minimize", alias = "steepest_descent")]
    Minimize,
}

impl IntegratorMode {
    pub fn to_u32(self) -> u32 {
        match self {
            Self::VelocityVerlet => 0,
            Self::Langevin => 1,
            Self::Minimize => 2,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::VelocityVerlet => "Velocity Verlet",
            Self::Langevin => "Langevin (BAOAB)",
            Self::Minimize => "Energy Minimize",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThermostatMode {
    #[serde(alias = "none", alias = "None", alias = "nve")]
    None,
    #[default]
    #[serde(alias = "berendsen", alias = "Berendsen")]
    Berendsen,
    #[serde(alias = "langevin", alias = "Langevin")]
    Langevin,
    #[serde(
        alias = "nose_hoover",
        alias = "noseHoover",
        alias = "NoseHoover",
        alias = "nh"
    )]
    NoseHoover,
}

impl ThermostatMode {
    pub fn to_u32(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Berendsen => 1,
            Self::Langevin => 2,
            Self::NoseHoover => 3,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None (NVE)",
            Self::Berendsen => "Berendsen",
            Self::Langevin => "Langevin",
            Self::NoseHoover => "Nose-Hoover",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SimSettings {
    #[serde(default = "default_count")]
    pub count: u32,
    #[serde(alias = "conversionRate", default = "default_conversion_rate")]
    pub conversion_rate: u32,
    #[serde(alias = "minGridSize", default = "default_min_grid_size")]
    pub min_grid_size: f32,
    #[serde(alias = "dT", default = "default_dt")]
    pub dt: f32,
    #[serde(alias = "maxVelocity", default = "default_max_velocity")]
    pub max_velocity: f32,
    #[serde(alias = "maxForce", default = "default_max_force")]
    pub max_force: f32,
    #[serde(alias = "targetVelocity", default)]
    pub target_velocity: f32,
    #[serde(alias = "targetVelocityStrength", default)]
    pub target_velocity_strength: f32,
    #[serde(alias = "threeDimensions", default)]
    pub three_dimensions: bool,
    #[serde(alias = "passesPerFrame", default = "default_passes_per_frame")]
    pub passes_per_frame: u32,
    #[serde(default)]
    pub size: BoxSize,
    #[serde(default)]
    pub boundary: BoundaryMode,
    #[serde(default)]
    pub integrator: IntegratorMode,
    #[serde(default)]
    pub thermostat: ThermostatMode,
    #[serde(alias = "langevinGamma", default = "default_langevin_gamma")]
    pub langevin_gamma: f32,
    #[serde(alias = "wallSigma", default = "default_wall_sigma")]
    pub wall_sigma: f32,
    #[serde(alias = "wallEpsilon", default = "default_wall_epsilon")]
    pub wall_epsilon: f32,
    #[serde(alias = "initTemperature", default)]
    pub init_temperature: Option<f32>,
    #[serde(alias = "cutoffR", default = "default_cutoff_r")]
    pub cutoff_r: f32,
    #[serde(alias = "cutoffD", default = "default_cutoff_d")]
    pub cutoff_d: f32,
}

impl Default for SimSettings {
    fn default() -> Self {
        Self {
            count: default_count(),
            conversion_rate: default_conversion_rate(),
            min_grid_size: default_min_grid_size(),
            dt: default_dt(),
            max_velocity: default_max_velocity(),
            max_force: default_max_force(),
            target_velocity: 0.0,
            target_velocity_strength: 0.0,
            three_dimensions: false,
            passes_per_frame: default_passes_per_frame(),
            size: BoxSize::default(),
            boundary: BoundaryMode::default(),
            integrator: IntegratorMode::default(),
            thermostat: ThermostatMode::default(),
            langevin_gamma: default_langevin_gamma(),
            wall_sigma: default_wall_sigma(),
            wall_epsilon: default_wall_epsilon(),
            init_temperature: None,
            cutoff_r: default_cutoff_r(),
            cutoff_d: default_cutoff_d(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConversionDef {
    #[serde(alias = "type")]
    pub target_type: String,
    #[serde(default)]
    pub chance: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParticleDef {
    #[serde(default = "default_color_hex")]
    pub color: String,
    #[serde(default = "default_radius")]
    pub radius: f32,
    #[serde(default = "default_one")]
    pub distribution: f32,
    #[serde(default = "default_one")]
    pub mass: f32,
    #[serde(default)]
    pub charge: f32,
    #[serde(alias = "convertTo", default)]
    pub convert_to: Option<ConversionDef>,
}

impl Default for ParticleDef {
    fn default() -> Self {
        Self {
            color: default_color_hex(),
            radius: default_radius(),
            distribution: 1.0,
            mass: 1.0,
            charge: 0.0,
            convert_to: None,
        }
    }
}

impl ParticleDef {
    pub fn color_rgba(&self) -> [f32; 4] {
        parse_hex_color(&self.color)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeciesSpec {
    pub name: String,
    #[serde(flatten)]
    pub def: ParticleDef,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnnealStage {
    #[serde(default)]
    pub name: String,
    #[serde(alias = "durationSteps")]
    pub duration_steps: u64,
    #[serde(alias = "startTargetV2", alias = "startTargetVelocity")]
    pub start_target_v2: f32,
    #[serde(alias = "endTargetV2", alias = "endTargetVelocity")]
    pub end_target_v2: f32,
    #[serde(default = "default_anneal_strength")]
    pub strength: f32,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReactionDef {
    pub reactants: [String; 2],
    pub products: [String; 2],
    pub cutoff: f32,
    pub probability: f32,
    #[serde(alias = "energyBarrier", default)]
    pub energy_barrier: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BondStyle {
    #[default]
    #[serde(alias = "solid", alias = "Solid")]
    Solid,
    #[serde(alias = "dashed", alias = "Dashed")]
    Dashed,
    #[serde(alias = "glow", alias = "Glow")]
    Glow,
}

impl BondStyle {
    pub fn to_u32(self) -> u32 {
        match self {
            Self::Solid => 0,
            Self::Dashed => 1,
            Self::Glow => 2,
        }
    }
}

fn deserialize_optional_color<'de, D>(deserializer: D) -> Result<Option<[f32; 4]>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum ColorInput {
        Hex(String),
        Rgba([f32; 4]),
        Rgb([f32; 3]),
    }

    let opt = Option::<ColorInput>::deserialize(deserializer)?;
    Ok(opt.map(|c| match c {
        ColorInput::Hex(s) => parse_hex_color(&s),
        ColorInput::Rgba(v) => v,
        ColorInput::Rgb(v) => [v[0], v[1], v[2], 1.0],
    }))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BondRule {
    pub pair: String,
    pub cutoff: f32,
    #[serde(default)]
    pub style: BondStyle,
    #[serde(default, deserialize_with = "deserialize_optional_color")]
    pub color: Option<[f32; 4]>,
    #[serde(default)]
    pub radius: Option<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedBondRule {
    pub species_a: usize,
    pub species_b: usize,
    pub cutoff: f32,
    pub style: BondStyle,
    pub color: [f32; 4],
    pub radius: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveParamSpec {
    pub path: String,
    pub label: String,
    pub min: f32,
    pub max: f32,
    pub default: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ForceKind {
    // 9 pairwise potentials
    LennardJones,
    Morse,
    TersoffSimple,
    Yukawa,
    Wca,
    Buckingham,
    Harmonic,
    Mie,
    Gaussian,
    // 1 true three-body angular potential
    StillingerWeber,
    // 5 individual / external forces
    Gravity,
    ElectricField,
    MagneticField,
    Vortex,
    HarmonicTrap,
}

impl ForceKind {
    pub fn is_pairwise(self) -> bool {
        matches!(
            self,
            Self::LennardJones
                | Self::Morse
                | Self::TersoffSimple
                | Self::Yukawa
                | Self::Wca
                | Self::Buckingham
                | Self::Harmonic
                | Self::Mie
                | Self::Gaussian
        )
    }

    pub fn is_three_body(self) -> bool {
        matches!(self, Self::StillingerWeber)
    }

    pub fn is_individual(self) -> bool {
        matches!(
            self,
            Self::Gravity
                | Self::ElectricField
                | Self::MagneticField
                | Self::Vortex
                | Self::HarmonicTrap
        )
    }

    pub fn canonical_name(self) -> &'static str {
        match self {
            Self::LennardJones => "lennardJones",
            Self::Morse => "morse",
            Self::TersoffSimple => "tersoff_simple",
            Self::Yukawa => "yukawa",
            Self::Wca => "wca",
            Self::Buckingham => "buckingham",
            Self::Harmonic => "harmonic",
            Self::Mie => "mie",
            Self::Gaussian => "gaussian",
            Self::StillingerWeber => "stillinger_weber",
            Self::Gravity => "gravity",
            Self::ElectricField => "electric_field",
            Self::MagneticField => "magnetic_field",
            Self::Vortex => "vortex",
            Self::HarmonicTrap => "harmonic_trap",
        }
    }

    pub fn from_yaml_name(raw: &str) -> Option<Self> {
        let norm: String = raw
            .chars()
            .filter(|c| *c != '_' && *c != '-')
            .flat_map(|c| c.to_lowercase())
            .collect();
        match norm.as_str() {
            "lennardjones" | "lj" => Some(Self::LennardJones),
            "morse" => Some(Self::Morse),
            "tersoffsimple" | "tersoff" => Some(Self::TersoffSimple),
            "yukawa" | "coulomb" => Some(Self::Yukawa),
            "wca" | "weeksChandlerAndersen" | "weekschandlerandersen" => Some(Self::Wca),
            "buckingham" => Some(Self::Buckingham),
            "harmonic" | "spring" => Some(Self::Harmonic),
            "mie" => Some(Self::Mie),
            "gaussian" => Some(Self::Gaussian),
            "stillingerweber" | "sw" => Some(Self::StillingerWeber),
            "gravity" | "constantforce" => Some(Self::Gravity),
            "electricfield" | "electric" => Some(Self::ElectricField),
            "magneticfield" | "magnetic" => Some(Self::MagneticField),
            "vortex" => Some(Self::Vortex),
            "harmonictrap" | "trap" => Some(Self::HarmonicTrap),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PairwiseForceRule {
    pub pair: [String; 2],
    pub kind: ForceKind,
    #[serde(default)]
    pub params: BTreeMap<String, f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThreeBodyForceRule {
    #[serde(default)]
    pub triplet: Option<[String; 3]>,
    pub kind: ForceKind,
    #[serde(default)]
    pub params: BTreeMap<String, f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IndividualForceRule {
    #[serde(default)]
    pub target: Option<String>,
    pub kind: ForceKind,
    #[serde(default)]
    pub params: BTreeMap<String, f32>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SimSettingsOverrides {
    pub dt: Option<f32>,
    pub max_velocity: Option<f32>,
    pub max_force: Option<f32>,
    pub target_velocity: Option<f32>,
    pub target_velocity_strength: Option<f32>,
    pub passes_per_frame: Option<u32>,
    pub boundary: Option<BoundaryMode>,
    pub integrator: Option<IntegratorMode>,
    pub thermostat: Option<ThermostatMode>,
    pub langevin_gamma: Option<f32>,
    pub wall_sigma: Option<f32>,
    pub wall_epsilon: Option<f32>,
    pub cutoff_r: Option<f32>,
    pub cutoff_d: Option<f32>,
}

impl SimSettingsOverrides {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RuntimeOverrides {
    pub sim: SimSettingsOverrides,
    pub params: BTreeMap<String, f32>,
}

impl RuntimeOverrides {
    pub fn is_empty(&self) -> bool {
        self.sim.is_empty() && self.params.is_empty()
    }

    pub fn clear(&mut self) {
        self.sim = SimSettingsOverrides::default();
        self.params.clear();
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EditableForceParam {
    pub path: String,
    pub group: String,
    pub label: String,
    pub value: f32,
    pub min: f32,
    pub max: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct SimulationConfig {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub simulation: SimSettings,
    #[serde(default)]
    pub particles: Vec<SpeciesSpec>,
    #[serde(default)]
    pub pairwise: Vec<PairwiseForceRule>,
    #[serde(default)]
    pub three_body: Vec<ThreeBodyForceRule>,
    #[serde(default)]
    pub individual: Vec<IndividualForceRule>,
    #[serde(default)]
    pub annealing: Vec<AnnealStage>,
    #[serde(default)]
    pub reactions: Vec<ReactionDef>,
    #[serde(default)]
    pub bond_rules: Vec<BondRule>,
    #[serde(default)]
    pub live_params: Vec<LiveParamSpec>,
}

impl SimulationConfig {
    pub fn species_count(&self) -> usize {
        self.particles.len()
    }

    pub fn species_names(&self) -> Vec<String> {
        self.particles.iter().map(|s| s.name.clone()).collect()
    }

    pub fn species_index(&self, name: &str) -> Option<usize> {
        self.particles.iter().position(|s| s.name == name)
    }

    pub fn species_def(&self, idx: usize) -> Option<&ParticleDef> {
        self.particles.get(idx).map(|s| &s.def)
    }

    /// Row-major pair table index: `a * species_count + b`.
    pub fn pair_index(&self, a: usize, b: usize) -> usize {
        a * self.particles.len() + b
    }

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

        let total = |c: [u32; 3]| -> u128 { c[0] as u128 * c[1] as u128 * c[2] as u128 };
        let max_cells = MAX_GRID_CELLS as u128;

        let scale_for_raw = |cell_size: f32| -> f64 {
            let raw_nx = (bx as f64 / cell_size as f64).ceil().max(1.0);
            let raw_ny = (by as f64 / cell_size as f64).ceil().max(1.0);
            let raw_nz = if is_3d {
                (bz as f64 / cell_size as f64).ceil().max(1.0)
            } else {
                1.0
            };
            let ratio = (raw_nx * raw_ny * raw_nz) / MAX_GRID_CELLS as f64;
            let active_dims =
                (raw_nx > 1.0) as u32 + (raw_ny > 1.0) as u32 + (is_3d && raw_nz > 1.0) as u32;
            match active_dims {
                3 => ratio.cbrt(),
                2 => ratio.sqrt(),
                _ => ratio,
            }
        };

        let mut cells = compute_cells(g);
        if total(cells) > max_cells {
            let scale = scale_for_raw(g);
            let next_g = (g as f64 * scale * 1.002) as f32;
            if next_g.is_finite() && next_g > g {
                g = next_g;
            } else if !next_g.is_finite() {
                g = f32::MAX;
            }
            cells = compute_cells(g);
            while total(cells) > max_cells {
                let step_scale = scale_for_raw(g).max(1.02);
                let candidate = (g as f64 * step_scale) as f32;
                if !candidate.is_finite() || candidate <= g {
                    g = f32::MAX;
                    cells = compute_cells(g);
                    if total(cells) > max_cells {
                        cells = [1, 1, 1];
                    }
                    break;
                }
                g = candidate;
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

    /// Evaluates active annealing stage at `step`, returning `(target_v2, strength, stage_index, progress_0_1)`.
    pub fn anneal_target_at_step(&self, step: u64) -> Option<(f32, f32, usize, f32)> {
        let mut elapsed = 0u64;
        let mut last_enabled: Option<(usize, &AnnealStage)> = None;
        for (idx, stage) in self.annealing.iter().enumerate() {
            if !stage.enabled || stage.duration_steps == 0 {
                continue;
            }
            last_enabled = Some((idx, stage));
            let end = elapsed.saturating_add(stage.duration_steps);
            if step < end {
                let t = (step - elapsed) as f32 / stage.duration_steps as f32;
                let v2 = stage.start_target_v2 + (stage.end_target_v2 - stage.start_target_v2) * t;
                return Some((v2, stage.strength, idx, t));
            }
            elapsed = end;
        }
        last_enabled.map(|(idx, s)| (s.end_target_v2, s.strength, idx, 1.0))
    }

    pub fn apply_overrides(&self, overrides: &RuntimeOverrides) -> Self {
        let mut cfg = self.clone();
        let s = &mut cfg.simulation;
        let o = &overrides.sim;
        if let Some(v) = o.dt {
            s.dt = v;
        }
        if let Some(v) = o.max_velocity {
            s.max_velocity = v;
        }
        if let Some(v) = o.max_force {
            s.max_force = v;
        }
        if let Some(v) = o.target_velocity {
            s.target_velocity = v;
        }
        if let Some(v) = o.target_velocity_strength {
            s.target_velocity_strength = v;
        }
        if let Some(v) = o.passes_per_frame {
            s.passes_per_frame = v;
        }
        s.passes_per_frame = s.passes_per_frame.clamp(1, MAX_PASSES_PER_FRAME);
        if let Some(v) = o.boundary {
            s.boundary = v;
        }
        if let Some(v) = o.integrator {
            s.integrator = v;
        }
        if let Some(v) = o.thermostat {
            s.thermostat = v;
        }
        if let Some(v) = o.langevin_gamma {
            s.langevin_gamma = v;
        }
        if let Some(v) = o.wall_sigma {
            s.wall_sigma = v;
        }
        if let Some(v) = o.wall_epsilon {
            s.wall_epsilon = v;
        }
        if let Some(v) = o.cutoff_r {
            s.cutoff_r = v;
        }
        if let Some(v) = o.cutoff_d {
            s.cutoff_d = v;
        }
        for (path, val) in &overrides.params {
            cfg.set_param_by_path(path, *val);
        }
        cfg
    }

    pub fn canonical_pair_param_path(pair: &[String; 2], kind: ForceKind, param: &str) -> String {
        format!(
            "interactions.{}.{}-{}.{}",
            kind.canonical_name(),
            pair[0],
            pair[1],
            param
        )
    }

    pub fn canonical_indiv_param_path(
        target: Option<&str>,
        kind: ForceKind,
        param: &str,
    ) -> String {
        format!(
            "interactions.{}.{}.{}",
            kind.canonical_name(),
            target.unwrap_or("global"),
            param
        )
    }

    pub fn canonical_sw_param_path(triplet: Option<&[String; 3]>, param: &str) -> String {
        let tgt = match triplet {
            Some([a, b, c]) => format!("{a}-{b}-{c}"),
            None => "global".to_string(),
        };
        format!(
            "interactions.{}.{}.{}",
            ForceKind::StillingerWeber.canonical_name(),
            tgt,
            param
        )
    }

    pub fn set_param_by_path(&mut self, path: &str, value: f32) -> bool {
        let parts: Vec<&str> = path.split('.').collect();
        if parts.is_empty() {
            return false;
        }
        if parts[0] == "simulation" && parts.len() == 2 {
            let key = normalize_ident(parts[1]);
            match key.as_str() {
                "count" => self.simulation.count = value.max(0.0).round() as u32,
                "dt" => self.simulation.dt = value,
                "maxvelocity" => self.simulation.max_velocity = value,
                "maxforce" => self.simulation.max_force = value,
                "targetvelocity" => self.simulation.target_velocity = value,
                "targetvelocitystrength" => self.simulation.target_velocity_strength = value,
                "inittemperature" => self.simulation.init_temperature = Some(value.max(0.0)),
                "langevingamma" => self.simulation.langevin_gamma = value,
                "wallsigma" => self.simulation.wall_sigma = value,
                "wallepsilon" => self.simulation.wall_epsilon = value,
                "cutoffr" => self.simulation.cutoff_r = value,
                "cutoffd" => self.simulation.cutoff_d = value,
                "mingridsize" => self.simulation.min_grid_size = value,
                "passesperframe" => {
                    self.simulation.passes_per_frame = if value.is_nan() {
                        self.simulation
                            .passes_per_frame
                            .clamp(1, MAX_PASSES_PER_FRAME)
                    } else {
                        (value.clamp(1.0, MAX_PASSES_PER_FRAME as f32) as u32)
                            .clamp(1, MAX_PASSES_PER_FRAME)
                    };
                }
                "conversionrate" => self.simulation.conversion_rate = value.max(1.0) as u32,
                _ => return false,
            }
            return true;
        }
        if parts[0] == "simulation" && parts.len() == 3 && normalize_ident(parts[1]) == "size" {
            match normalize_ident(parts[2]).as_str() {
                "x" | "width" => self.simulation.size.width = value,
                "y" | "height" => self.simulation.size.height = value,
                "z" | "depth" => self.simulation.size.depth = value,
                _ => return false,
            }
            return true;
        }
        if parts[0] == "particles" && parts.len() == 3 {
            if let Some(sp) = self.particles.iter_mut().find(|s| s.name == parts[1]) {
                match normalize_ident(parts[2]).as_str() {
                    "radius" => sp.def.radius = value,
                    "mass" => sp.def.mass = value.max(1e-4),
                    "charge" => sp.def.charge = value,
                    "distribution" => sp.def.distribution = value.max(0.0),
                    _ => return false,
                }
                return true;
            }
            return false;
        }
        if parts[0] == "interactions" && parts.len() == 3 {
            if let Some(kind) = ForceKind::from_yaml_name(parts[1]) {
                if kind.is_individual() {
                    let param_key = parts[2];
                    for rule in &mut self.individual {
                        if rule.kind == kind && rule.target.is_none() {
                            set_param_case_insensitive(&mut rule.params, param_key, value);
                            return true;
                        }
                    }
                }
            }
            return false;
        }
        if parts[0] == "interactions" && parts.len() == 4 {
            let p1 = parts[1];
            let p2 = parts[2];
            let param_key = parts[3];
            let (kind, scope_str) = if let Some(k) = ForceKind::from_yaml_name(p1) {
                (k, p2)
            } else if let Some(k) = ForceKind::from_yaml_name(p2) {
                (k, p1)
            } else {
                return false;
            };

            if kind.is_pairwise() {
                let names = self.species_names();
                if let Some((a, b)) = split_pair_name(scope_str, &names) {
                    for rule in &mut self.pairwise {
                        if rule.kind == kind
                            && ((rule.pair[0] == a && rule.pair[1] == b)
                                || (rule.pair[0] == b && rule.pair[1] == a))
                        {
                            set_param_case_insensitive(&mut rule.params, param_key, value);
                            return true;
                        }
                    }
                }
            } else if kind.is_three_body() {
                let names = self.species_names();
                if let Some(want) = parse_three_body_scope(scope_str, &names) {
                    for rule in &mut self.three_body {
                        let matches_scope = match (&want, &rule.triplet) {
                            (ThreeBodyScopeMatch::Global, None) => true,
                            (ThreeBodyScopeMatch::Triplet(t), Some(r)) => t == r,
                            _ => false,
                        };
                        if rule.kind == kind && matches_scope {
                            set_param_case_insensitive(&mut rule.params, param_key, value);
                            return true;
                        }
                    }
                }
            } else if kind.is_individual() {
                let want_target = if matches!(scope_str, "global" | "all" | "*") {
                    None
                } else {
                    Some(scope_str)
                };
                for rule in &mut self.individual {
                    if rule.kind == kind && rule.target.as_deref() == want_target {
                        set_param_case_insensitive(&mut rule.params, param_key, value);
                        return true;
                    }
                }
            }
        }
        false
    }

    pub fn get_param_by_path(&self, path: &str) -> Option<f32> {
        let parts: Vec<&str> = path.split('.').collect();
        if parts.is_empty() {
            return None;
        }
        if parts[0] == "simulation" && parts.len() == 2 {
            return match normalize_ident(parts[1]).as_str() {
                "count" => Some(self.simulation.count as f32),
                "dt" => Some(self.simulation.dt),
                "maxvelocity" => Some(self.simulation.max_velocity),
                "maxforce" => Some(self.simulation.max_force),
                "targetvelocity" => Some(self.simulation.target_velocity),
                "targetvelocitystrength" => Some(self.simulation.target_velocity_strength),
                "inittemperature" => self.simulation.init_temperature,
                "langevingamma" => Some(self.simulation.langevin_gamma),
                "wallsigma" => Some(self.simulation.wall_sigma),
                "wallepsilon" => Some(self.simulation.wall_epsilon),
                "cutoffr" => Some(self.simulation.cutoff_r),
                "cutoffd" => Some(self.simulation.cutoff_d),
                "mingridsize" => Some(self.simulation.min_grid_size),
                "passesperframe" => Some(self.simulation.passes_per_frame as f32),
                "conversionrate" => Some(self.simulation.conversion_rate as f32),
                _ => None,
            };
        }
        if parts[0] == "simulation" && parts.len() == 3 && normalize_ident(parts[1]) == "size" {
            return match normalize_ident(parts[2]).as_str() {
                "x" | "width" => Some(self.simulation.size.width),
                "y" | "height" => Some(self.simulation.size.height),
                "z" | "depth" => Some(self.simulation.size.depth),
                _ => None,
            };
        }
        if parts[0] == "particles" && parts.len() == 3 {
            let sp = self.particles.iter().find(|s| s.name == parts[1])?;
            return match normalize_ident(parts[2]).as_str() {
                "radius" => Some(sp.def.radius),
                "mass" => Some(sp.def.mass),
                "charge" => Some(sp.def.charge),
                "distribution" => Some(sp.def.distribution),
                _ => None,
            };
        }
        if parts[0] == "interactions" && parts.len() == 3 {
            let kind = ForceKind::from_yaml_name(parts[1])?;
            if kind.is_individual() {
                let param_key = parts[2];
                for rule in &self.individual {
                    if rule.kind == kind && rule.target.is_none() {
                        return get_param_case_insensitive(&rule.params, param_key);
                    }
                }
            }
            return None;
        }
        if parts[0] == "interactions" && parts.len() == 4 {
            let (kind, scope_str) = if let Some(k) = ForceKind::from_yaml_name(parts[1]) {
                (k, parts[2])
            } else {
                let k = ForceKind::from_yaml_name(parts[2])?;
                (k, parts[1])
            };
            let param_key = parts[3];
            if kind.is_pairwise() {
                let names = self.species_names();
                let (a, b) = split_pair_name(scope_str, &names)?;
                for rule in &self.pairwise {
                    if rule.kind == kind
                        && ((rule.pair[0] == a && rule.pair[1] == b)
                            || (rule.pair[0] == b && rule.pair[1] == a))
                    {
                        return get_param_case_insensitive(&rule.params, param_key);
                    }
                }
            } else if kind.is_three_body() {
                let names = self.species_names();
                let want = parse_three_body_scope(scope_str, &names)?;
                for rule in &self.three_body {
                    let matches_scope = match (&want, &rule.triplet) {
                        (ThreeBodyScopeMatch::Global, None) => true,
                        (ThreeBodyScopeMatch::Triplet(t), Some(r)) => t == r,
                        _ => false,
                    };
                    if rule.kind == kind && matches_scope {
                        return get_param_case_insensitive(&rule.params, param_key);
                    }
                }
            } else if kind.is_individual() {
                let want_target = if matches!(scope_str, "global" | "all" | "*") {
                    None
                } else {
                    Some(scope_str)
                };
                for rule in &self.individual {
                    if rule.kind == kind && rule.target.as_deref() == want_target {
                        return get_param_case_insensitive(&rule.params, param_key);
                    }
                }
            }
        }
        None
    }

    pub fn list_editable_force_params(&self) -> Vec<EditableForceParam> {
        let mut out = Vec::new();
        for rule in &self.pairwise {
            let group = format!(
                "{} ({}-{})",
                rule.kind.canonical_name(),
                rule.pair[0],
                rule.pair[1]
            );
            for (k, &v) in &rule.params {
                let (min, max) = suggest_param_bounds(k, v);
                out.push(EditableForceParam {
                    path: Self::canonical_pair_param_path(&rule.pair, rule.kind, k),
                    group: group.clone(),
                    label: k.clone(),
                    value: v,
                    min,
                    max,
                });
            }
        }
        for rule in &self.three_body {
            let scope = match &rule.triplet {
                Some([a, b, c]) => format!("{a}-{b}-{c}"),
                None => "global".to_string(),
            };
            let group = format!("{} ({})", rule.kind.canonical_name(), scope);
            for (k, &v) in &rule.params {
                let (min, max) = suggest_param_bounds(k, v);
                out.push(EditableForceParam {
                    path: Self::canonical_sw_param_path(rule.triplet.as_ref(), k),
                    group: group.clone(),
                    label: k.clone(),
                    value: v,
                    min,
                    max,
                });
            }
        }
        for rule in &self.individual {
            let tgt = rule.target.as_deref().unwrap_or("global");
            let group = format!("{} ({})", rule.kind.canonical_name(), tgt);
            for (k, &v) in &rule.params {
                let (min, max) = suggest_param_bounds(k, v);
                out.push(EditableForceParam {
                    path: Self::canonical_indiv_param_path(rule.target.as_deref(), rule.kind, k),
                    group: group.clone(),
                    label: k.clone(),
                    value: v,
                    min,
                    max,
                });
            }
        }
        out
    }

    pub fn resolve_bond_rules(&self) -> Vec<ResolvedBondRule> {
        let names = self.species_names();
        let mut out = Vec::new();
        for rule in &self.bond_rules {
            if let Some((a_name, b_name)) = split_pair_name(&rule.pair, &names) {
                if let (Some(a), Some(b)) =
                    (self.species_index(&a_name), self.species_index(&b_name))
                {
                    let ra = self.particles[a].def.radius.max(0.2);
                    let rb = self.particles[b].def.radius.max(0.2);
                    let default_radius = (0.24 * ra.min(rb)).clamp(0.12, 0.45);
                    let default_color = match rule.style {
                        BondStyle::Solid => [0.78, 0.84, 0.92, 0.95],
                        BondStyle::Dashed => [0.35, 0.85, 1.00, 0.78],
                        BondStyle::Glow => [1.00, 0.78, 0.30, 0.88],
                    };
                    out.push(ResolvedBondRule {
                        species_a: a,
                        species_b: b,
                        cutoff: rule.cutoff.max(0.0),
                        style: rule.style,
                        color: rule.color.unwrap_or(default_color),
                        radius: rule.radius.unwrap_or(default_radius),
                    });
                }
            }
        }
        out
    }

    pub fn to_gpu_uniforms(&self, step_index: u64, rng_seed: u32) -> SimUniformsGpu {
        let (grid_size, cells) = self.effective_grid();
        let total_cells = cells[0].saturating_mul(cells[1]).saturating_mul(cells[2]);
        let box_arr = self
            .simulation
            .size
            .as_array(self.simulation.three_dimensions);
        let mut u = SimUniformsGpu {
            grid_cells: [cells[0], cells[1], cells[2], total_cells],
            counts: [
                self.simulation.count,
                self.particles.len() as u32,
                u32::from(self.simulation.three_dimensions),
                self.simulation.boundary.to_u32(),
            ],
            modes: [
                self.simulation.integrator.to_u32(),
                self.simulation.thermostat.to_u32(),
                step_index as u32,
                rng_seed,
            ],
            flags: [
                0, // brush_mode
                u32::from(self.has_stillinger_weber()),
                u32::from(self.requires_local_count()),
                self.reactions.len() as u32,
            ],
            box_size: [box_arr[0], box_arr[1], box_arr[2], grid_size],
            step_params: [
                self.simulation.dt,
                self.simulation.max_velocity,
                self.simulation.max_force,
                self.simulation.langevin_gamma,
            ],
            thermo_params: [
                self.simulation.target_velocity,
                self.simulation.target_velocity_strength,
                0.0,
                100.0,
            ],
            wall_cutoff: [
                self.simulation.wall_sigma,
                self.simulation.wall_epsilon,
                self.simulation.cutoff_r,
                self.simulation.cutoff_d,
            ],
            ..Default::default()
        };

        // Pack global individual forces (target == None)
        let mut g_flags = 0u32;
        for rule in &self.individual {
            if rule.target.is_some() {
                continue;
            }
            match rule.kind {
                ForceKind::Gravity => {
                    g_flags |= INDIV_GRAVITY;
                    let g = extract_gravity_vec(&rule.params);
                    u.global_gravity[0] += g[0];
                    u.global_gravity[1] += g[1];
                    u.global_gravity[2] += g[2];
                }
                ForceKind::ElectricField => {
                    g_flags |= INDIV_ELECTRIC;
                    let e = extract_vec3(&rule.params, "ex", "ey", "ez", "e");
                    u.global_efield[0] += e[0];
                    u.global_efield[1] += e[1];
                    u.global_efield[2] += e[2];
                }
                ForceKind::MagneticField => {
                    g_flags |= INDIV_MAGNETIC;
                    let b = extract_vec3(&rule.params, "bx", "by", "bz", "b");
                    u.global_bfield[0] += b[0];
                    u.global_bfield[1] += b[1];
                    u.global_bfield[2] += b[2];
                }
                ForceKind::Vortex => {
                    g_flags |= INDIV_VORTEX;
                    let c = extract_center(&rule.params, box_arr);
                    let strength =
                        get_param_any(&rule.params, &["strength", "omega", "force"], 1.0);
                    let inward = get_param_any(&rule.params, &["inward", "pull"], 0.0);
                    u.global_vortex = [c[0], c[1], c[2], strength];
                    u.global_gravity[3] += inward;
                }
                ForceKind::HarmonicTrap => {
                    g_flags |= INDIV_HARMONIC_TRAP;
                    let c = extract_center(&rule.params, box_arr);
                    let k = get_param_any(&rule.params, &["k", "stiffness", "strength"], 1.0);
                    u.global_trap = [c[0], c[1], c[2], k];
                }
                _ => {}
            }
        }
        u.global_gravity[3] = f32::from_bits(g_flags);
        u.global_efield[3] = self
            .individual
            .iter()
            .filter(|r| r.target.is_none() && r.kind == ForceKind::Vortex)
            .map(|r| get_param_any(&r.params, &["inward", "pull"], 0.0))
            .sum();
        u
    }

    pub fn to_gpu_species(&self) -> Vec<SpeciesGpu> {
        let box_arr = self
            .simulation
            .size
            .as_array(self.simulation.three_dimensions);
        self.particles
            .iter()
            .enumerate()
            .map(|(idx, sp)| {
                let mass = sp.def.mass.max(1e-4);
                let conv_type = sp
                    .def
                    .convert_to
                    .as_ref()
                    .and_then(|c| self.species_index(&c.target_type))
                    .map(|i| i as i32)
                    .unwrap_or(-1);
                let conv_chance = sp
                    .def
                    .convert_to
                    .as_ref()
                    .map(|c| c.chance.clamp(0.0, 1.0))
                    .unwrap_or(0.0);

                let mut indiv_flags = 0u32;
                let mut grav = [0.0f32; 4];
                let mut elec = [0.0f32; 4];
                let mut mag = [0.0f32; 4];
                let mut vortex = [box_arr[0] * 0.5, box_arr[1] * 0.5, box_arr[2] * 0.5, 0.0];
                let mut trap = [box_arr[0] * 0.5, box_arr[1] * 0.5, box_arr[2] * 0.5, 0.0];

                for rule in &self.individual {
                    let applies = match &rule.target {
                        None => true,
                        Some(t) => t == &sp.name || self.species_index(t) == Some(idx),
                    };
                    if !applies {
                        continue;
                    }
                    match rule.kind {
                        ForceKind::Gravity => {
                            indiv_flags |= INDIV_GRAVITY;
                            let g = extract_gravity_vec(&rule.params);
                            grav[0] += g[0];
                            grav[1] += g[1];
                            grav[2] += g[2];
                        }
                        ForceKind::ElectricField => {
                            indiv_flags |= INDIV_ELECTRIC;
                            let e = extract_vec3(&rule.params, "ex", "ey", "ez", "e");
                            elec[0] += e[0];
                            elec[1] += e[1];
                            elec[2] += e[2];
                        }
                        ForceKind::MagneticField => {
                            indiv_flags |= INDIV_MAGNETIC;
                            let b = extract_vec3(&rule.params, "bx", "by", "bz", "b");
                            mag[0] += b[0];
                            mag[1] += b[1];
                            mag[2] += b[2];
                        }
                        ForceKind::Vortex => {
                            indiv_flags |= INDIV_VORTEX;
                            let c = extract_center(&rule.params, box_arr);
                            let s =
                                get_param_any(&rule.params, &["strength", "omega", "force"], 1.0);
                            let inward = get_param_any(&rule.params, &["inward", "pull"], 0.0);
                            vortex = [c[0], c[1], c[2], s];
                            grav[3] += inward;
                        }
                        ForceKind::HarmonicTrap => {
                            indiv_flags |= INDIV_HARMONIC_TRAP;
                            let c = extract_center(&rule.params, box_arr);
                            let k =
                                get_param_any(&rule.params, &["k", "stiffness", "strength"], 1.0);
                            trap = [c[0], c[1], c[2], k];
                        }
                        _ => {}
                    }
                }

                SpeciesGpu {
                    color: sp.def.color_rgba(),
                    phys: [sp.def.radius, mass, 1.0 / mass, sp.def.charge],
                    convert_meta: [conv_type, indiv_flags as i32, 0, 0],
                    convert_params: [conv_chance, 0.0, 0.0, 0.0],
                    gravity_vec: grav,
                    electric_vec: elec,
                    magnetic_vec: mag,
                    vortex_params: vortex,
                    trap_params: trap,
                }
            })
            .collect()
    }

    pub fn to_gpu_pair_table(&self) -> Vec<PairInteractionGpu> {
        let n = self.particles.len();
        if n == 0 {
            return Vec::new();
        }
        let mut table = vec![PairInteractionGpu::default(); n * n];

        for rule in &self.pairwise {
            let Some(a) = self.species_index(&rule.pair[0]) else {
                continue;
            };
            let Some(b) = self.species_index(&rule.pair[1]) else {
                continue;
            };
            let indices = if a == b {
                vec![self.pair_index(a, b)]
            } else {
                vec![self.pair_index(a, b), self.pair_index(b, a)]
            };
            let qa = self.particles[a].def.charge;
            let qb = self.particles[b].def.charge;

            for idx in indices {
                let entry = &mut table[idx];
                match rule.kind {
                    ForceKind::LennardJones => {
                        entry.meta[0] |= PAIR_LENNARD_JONES;
                        entry.lj_wca[0] = get_param_any(&rule.params, &["sigma"], 1.0);
                        entry.lj_wca[1] = get_param_any(&rule.params, &["epsilon"], 1.0);
                    }
                    ForceKind::Wca => {
                        entry.meta[0] |= PAIR_WCA;
                        entry.lj_wca[2] = get_param_any(&rule.params, &["sigma"], 1.0);
                        entry.lj_wca[3] = get_param_any(&rule.params, &["epsilon"], 1.0);
                    }
                    ForceKind::Morse => {
                        entry.meta[0] |= PAIR_MORSE;
                        entry.morse[0] = get_param_any(&rule.params, &["De", "de"], 1.0);
                        entry.morse[1] = get_param_any(&rule.params, &["a", "alpha"], 1.0);
                        entry.morse[2] = get_param_any(&rule.params, &["re", "r0"], 1.0);
                    }
                    ForceKind::TersoffSimple => {
                        entry.meta[0] |= PAIR_TERSOFF_SIMPLE;
                        entry.tersoff_a = [
                            get_param_any(&rule.params, &["A", "a"], 3264.7),
                            get_param_any(&rule.params, &["B", "b"], 95.373),
                            get_param_any(&rule.params, &["lambda1", "lambda_1"], 3.2394),
                            get_param_any(&rule.params, &["lambda2", "lambda_2"], 1.3258),
                        ];
                        entry.tersoff_b = [
                            get_param_any(&rule.params, &["beta"], 0.33675),
                            get_param_any(&rule.params, &["n"], 22.956),
                            get_param_any(
                                &rule.params,
                                &["cutoffR", "cutoffStart", "cutoff_r"],
                                self.simulation.cutoff_r,
                            ),
                            get_param_any(
                                &rule.params,
                                &["cutoffD", "cutoffEnd", "cutoff_d"],
                                self.simulation.cutoff_d,
                            ),
                        ];
                    }
                    ForceKind::Yukawa => {
                        entry.meta[0] |= PAIR_YUKAWA;
                        let explicit = get_param_opt(&rule.params, &["strength", "A", "amplitude"]);
                        let strength = match explicit {
                            Some(s) => s,
                            None => {
                                let k = get_param_any(&rule.params, &["k", "coulombK", "ke"], 1.0);
                                k * qa * qb
                            }
                        };
                        entry.yukawa_harm[0] = strength;
                        entry.yukawa_harm[1] =
                            get_param_any(&rule.params, &["kappa", "screening"], 0.0);
                        entry.yukawa_harm[2] =
                            get_param_any(&rule.params, &["cutoff", "rcut"], 0.0);
                    }
                    ForceKind::Harmonic => {
                        entry.meta[0] |= PAIR_HARMONIC;
                        entry.yukawa_harm[3] =
                            get_param_any(&rule.params, &["k", "stiffness"], 10.0);
                        entry.harm_gauss[0] = get_param_any(&rule.params, &["r0", "re"], 2.0);
                        entry.harm_gauss[1] = get_param_any(&rule.params, &["cutoff", "rcut"], 0.0);
                    }
                    ForceKind::Gaussian => {
                        entry.meta[0] |= PAIR_GAUSSIAN;
                        entry.harm_gauss[2] =
                            get_param_any(&rule.params, &["A", "a", "amplitude", "epsilon"], 1.0);
                        entry.harm_gauss[3] = get_param_any(&rule.params, &["sigma", "width"], 1.0);
                        entry.buckingham[3] = get_param_any(&rule.params, &["r0", "center"], 0.0);
                    }
                    ForceKind::Mie => {
                        entry.meta[0] |= PAIR_MIE;
                        entry.mie_gauss = [
                            get_param_any(&rule.params, &["sigma"], 1.0),
                            get_param_any(&rule.params, &["epsilon"], 1.0),
                            get_param_any(&rule.params, &["n", "repulsiveExp"], 12.0),
                            get_param_any(&rule.params, &["m", "attractiveExp"], 6.0),
                        ];
                    }
                    ForceKind::Buckingham => {
                        entry.meta[0] |= PAIR_BUCKINGHAM;
                        entry.buckingham[0] = get_param_any(&rule.params, &["A", "a"], 100.0);
                        entry.buckingham[1] =
                            get_param_any(&rule.params, &["B", "b", "rho_inv"], 2.0);
                        entry.buckingham[2] = get_param_any(&rule.params, &["C", "c"], 10.0);
                        entry.sw_angle[2] = get_param_any(&rule.params, &["r_min", "rMin"], 0.5);
                    }
                    _ => {}
                }
            }
        }

        // Stillinger-Weber parameters apply to matching triplets or globally across species
        for rule in &self.three_body {
            if rule.kind != ForceKind::StillingerWeber {
                continue;
            }
            let sw_eps = get_param_any(&rule.params, &["epsilon"], 1.0);
            let sw_sig = get_param_any(&rule.params, &["sigma"], 2.0);
            let sw_a_cut = get_param_any(&rule.params, &["a", "a_cut", "cutoffFactor"], 1.8);
            let sw_big_a = get_param_any(&rule.params, &["A", "bigA"], 7.049_556);
            let sw_big_b = get_param_any(&rule.params, &["B", "bigB"], 0.602_224_6);
            let sw_p = get_param_any(&rule.params, &["p"], 4.0);
            let sw_q = get_param_any(&rule.params, &["q"], 0.0);
            let sw_lambda = get_param_any(&rule.params, &["lambda"], 21.0);
            let sw_gamma = get_param_any(&rule.params, &["gamma"], 1.2);
            let sw_cos_theta0 =
                get_param_any(&rule.params, &["cosTheta0", "cos_theta0"], -1.0 / 3.0);

            for a in 0..n {
                for b in 0..n {
                    let matches = match &rule.triplet {
                        None => true,
                        Some([t0, t1, _]) => {
                            let s_a = &self.particles[a].name;
                            let s_b = &self.particles[b].name;
                            (s_a == t0 && s_b == t1) || (s_a == t1 && s_b == t0)
                        }
                    };
                    if matches {
                        let entry = &mut table[self.pair_index(a, b)];
                        entry.meta[0] |= PAIR_STILLINGER_WEBER;
                        entry.sw_two = [sw_eps, sw_sig, sw_a_cut, sw_big_a];
                        entry.sw_three = [sw_big_b, sw_p, sw_q, sw_lambda];
                        entry.sw_angle[0] = sw_gamma;
                        entry.sw_angle[1] = sw_cos_theta0;
                    }
                }
            }
        }

        // Bond visualization rules
        for bond in self.resolve_bond_rules() {
            let indices = if bond.species_a == bond.species_b {
                vec![self.pair_index(bond.species_a, bond.species_b)]
            } else {
                vec![
                    self.pair_index(bond.species_a, bond.species_b),
                    self.pair_index(bond.species_b, bond.species_a),
                ]
            };
            for idx in indices {
                let entry = &mut table[idx];
                entry.meta[1] = bond.style.to_u32();
                entry.meta[2] = 1;
                entry.bond_params = [bond.cutoff, bond.radius, 0.0, 0.0];
                entry.bond_color = bond.color;
            }
        }

        table
    }

    pub fn to_gpu_reactions(&self) -> Vec<ReactionRuleGpu> {
        self.reactions
            .iter()
            .filter_map(|r| {
                let ra = self.species_index(&r.reactants[0])? as u32;
                let rb = self.species_index(&r.reactants[1])? as u32;
                let pa = self.species_index(&r.products[0])? as u32;
                let pb = self.species_index(&r.products[1])? as u32;
                Some(ReactionRuleGpu {
                    types: [ra, rb, pa, pb],
                    params: [
                        r.cutoff,
                        r.probability.clamp(0.0, 1.0),
                        r.energy_barrier,
                        0.0,
                    ],
                })
            })
            .collect()
    }
}

pub fn parse_hex_color(raw: &str) -> [f32; 4] {
    let s = raw.trim().trim_start_matches('#');
    let parse_byte =
        |i: usize| -> f32 { u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(255) as f32 / 255.0 };
    if s.len() == 6 && s.is_ascii() {
        [parse_byte(0), parse_byte(2), parse_byte(4), 1.0]
    } else if s.len() == 8 && s.is_ascii() {
        [parse_byte(0), parse_byte(2), parse_byte(4), parse_byte(6)]
    } else if s.len() == 3 && s.is_ascii() {
        let nibble = |i: usize| -> f32 {
            let v = u8::from_str_radix(&s[i..i + 1], 16).unwrap_or(15);
            ((v << 4) | v) as f32 / 255.0
        };
        [nibble(0), nibble(1), nibble(2), 1.0]
    } else {
        [1.0, 1.0, 1.0, 1.0]
    }
}

pub fn normalize_ident(s: &str) -> String {
    s.chars()
        .filter(|c| *c != '_' && *c != '-')
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Parsed three-body scope matching `parse_interactions` semantics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ThreeBodyScopeMatch {
    Global,
    Triplet([String; 3]),
}

/// Parses a three-body scope string (`"global"`, `"all"`, `"*"`, `"A-B-C"`, `"A-B"`, or `"A"`).
pub(crate) fn parse_three_body_scope(
    scope: &str,
    species_names: &[String],
) -> Option<ThreeBodyScopeMatch> {
    if matches!(scope, "global" | "all" | "*") {
        return Some(ThreeBodyScopeMatch::Global);
    }
    let parts: Vec<&str> = scope.split('-').map(str::trim).collect();
    if parts.len() == 3 && parts.iter().all(|p| !p.is_empty()) {
        Some(ThreeBodyScopeMatch::Triplet([
            parts[0].to_string(),
            parts[1].to_string(),
            parts[2].to_string(),
        ]))
    } else if parts.len() == 2 && parts.iter().all(|p| !p.is_empty()) {
        Some(ThreeBodyScopeMatch::Triplet([
            parts[0].to_string(),
            parts[1].to_string(),
            parts[1].to_string(),
        ]))
    } else if parts.len() == 1 && species_names.iter().any(|s| s == scope) {
        Some(ThreeBodyScopeMatch::Triplet([
            scope.to_string(),
            scope.to_string(),
            scope.to_string(),
        ]))
    } else {
        None
    }
}

/// Splits `"A-B"` into two known species names, handling species names that may themselves contain `-`.
pub fn split_pair_name(pair: &str, species_names: &[String]) -> Option<(String, String)> {
    for (idx, ch) in pair.char_indices() {
        if ch == '-' {
            let left = pair[..idx].trim();
            let right = pair[idx + 1..].trim();
            if species_names.iter().any(|s| s == left) && species_names.iter().any(|s| s == right) {
                return Some((left.to_string(), right.to_string()));
            }
        }
    }
    let parts: Vec<&str> = pair.split('-').collect();
    if parts.len() == 2 {
        Some((parts[0].trim().to_string(), parts[1].trim().to_string()))
    } else {
        None
    }
}

fn get_param_opt(params: &BTreeMap<String, f32>, keys: &[&str]) -> Option<f32> {
    for k in keys {
        if let Some(&v) = params.get(*k) {
            return Some(v);
        }
    }
    let norm_keys: Vec<String> = keys.iter().map(|k| normalize_ident(k)).collect();
    for (k, &v) in params {
        if norm_keys.contains(&normalize_ident(k)) {
            return Some(v);
        }
    }
    None
}

fn get_param_any(params: &BTreeMap<String, f32>, keys: &[&str], default: f32) -> f32 {
    get_param_opt(params, keys).unwrap_or(default)
}

fn get_param_case_insensitive(params: &BTreeMap<String, f32>, key: &str) -> Option<f32> {
    if let Some(&v) = params.get(key) {
        return Some(v);
    }
    let norm = normalize_ident(key);
    params
        .iter()
        .find(|(k, _)| normalize_ident(k) == norm)
        .map(|(_, &v)| v)
}

fn set_param_case_insensitive(params: &mut BTreeMap<String, f32>, key: &str, val: f32) {
    if let Some(slot) = params.get_mut(key) {
        *slot = val;
        return;
    }
    let norm = normalize_ident(key);
    if let Some(existing_key) = params.keys().find(|k| normalize_ident(k) == norm).cloned() {
        params.insert(existing_key, val);
    } else {
        params.insert(key.to_string(), val);
    }
}

fn extract_gravity_vec(params: &BTreeMap<String, f32>) -> [f32; 3] {
    let has_xyz = params
        .keys()
        .any(|k| matches!(k.as_str(), "fx" | "fy" | "fz" | "gx" | "gy" | "gz"));
    if has_xyz {
        [
            get_param_any(params, &["fx", "gx"], 0.0),
            get_param_any(params, &["fy", "gy", "force"], 0.0),
            get_param_any(params, &["fz", "gz"], 0.0),
        ]
    } else {
        // Matches 0ffz/particle-hive ConstantForce: scalar `force` acts along Y.
        [0.0, get_param_any(params, &["force", "g"], -0.05), 0.0]
    }
}

fn extract_vec3(
    params: &BTreeMap<String, f32>,
    kx: &str,
    ky: &str,
    kz: &str,
    scalar_k: &str,
) -> [f32; 3] {
    let has_components = params.keys().any(|k| {
        let nk = normalize_ident(k);
        nk == kx || nk == ky || nk == kz
    });
    if has_components {
        [
            get_param_any(params, &[kx], 0.0),
            get_param_any(params, &[ky], 0.0),
            get_param_any(params, &[kz], 0.0),
        ]
    } else {
        [
            0.0,
            get_param_any(params, &[scalar_k, "strength", "force"], 0.0),
            0.0,
        ]
    }
}

fn extract_center(params: &BTreeMap<String, f32>, box_arr: [f32; 3]) -> [f32; 3] {
    [
        get_param_any(params, &["cx", "x"], box_arr[0] * 0.5),
        get_param_any(params, &["cy", "y"], box_arr[1] * 0.5),
        get_param_any(params, &["cz", "z"], box_arr[2] * 0.5),
    ]
}

fn suggest_param_bounds(param: &str, value: f32) -> (f32, f32) {
    let norm = normalize_ident(param);
    match norm.as_str() {
        "de" | "epsilon" => (0.0, (value.abs() * 4.0).max(20.0)),
        "sigma" | "re" | "r0" | "cutoff" => (0.05, (value.abs() * 3.0).max(15.0)),
        "a" | "alpha" | "kappa" | "gamma" => (0.0, (value.abs() * 4.0).max(12.0)),
        "strength" | "force" | "fx" | "fy" | "fz" | "ex" | "ey" | "ez" | "bx" | "by" | "bz" => {
            let span = (value.abs() * 4.0).max(10.0);
            (-span, span)
        }
        "costheta0" => (-1.0, 1.0),
        _ => {
            if value < 0.0 {
                let span = (value.abs() * 3.0).max(5.0);
                (-span, span)
            } else {
                (0.0, (value * 3.0).max(10.0))
            }
        }
    }
}
