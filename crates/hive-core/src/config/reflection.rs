use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::bonds::split_pair_name;
use super::schema::{ForceKind, IntegratorMode, SimulationConfig, ThermostatMode};
use super::spatial::BoundaryMode;
use super::MAX_PASSES_PER_FRAME;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveParamSpec {
    pub path: String,
    pub label: String,
    pub min: f32,
    pub max: f32,
    pub default: f32,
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

    fn sim_field_param_value(&self, target: SimField) -> Option<f32> {
        // Iterate in reverse to match `apply_overrides`, where later entries in `BTreeMap` win.
        self.params.iter().rev().find_map(|(path, &val)| {
            let mut parts = path.split('.');
            match (parts.next(), parts.next(), parts.next()) {
                (Some("simulation"), Some(field), None)
                    if parse_sim_field(field) == Some(target) =>
                {
                    Some(val)
                }
                _ => None,
            }
        })
    }
}

fn parse_sim_field(name: &str) -> Option<SimField> {
    match normalize_ident(name).as_str() {
        "count" => Some(SimField::Count),
        "inittemperature" => Some(SimField::InitTemperature),
        "dt" => Some(SimField::Dt),
        "maxvelocity" => Some(SimField::MaxVelocity),
        "maxforce" => Some(SimField::MaxForce),
        "targetvelocity" => Some(SimField::TargetVelocity),
        "targetvelocitystrength" => Some(SimField::TargetVelocityStrength),
        "langevingamma" => Some(SimField::LangevinGamma),
        "wallsigma" => Some(SimField::WallSigma),
        "wallepsilon" => Some(SimField::WallEpsilon),
        "cutoffr" => Some(SimField::CutoffR),
        "cutoffd" => Some(SimField::CutoffD),
        "mingridsize" => Some(SimField::MinGridSize),
        "passesperframe" => Some(SimField::PassesPerFrame),
        "conversionrate" => Some(SimField::ConversionRate),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SimField {
    Count,
    InitTemperature,
    SizeX,
    SizeY,
    SizeZ,
    Dt,
    MaxVelocity,
    MaxForce,
    TargetVelocity,
    TargetVelocityStrength,
    LangevinGamma,
    WallSigma,
    WallEpsilon,
    CutoffR,
    CutoffD,
    MinGridSize,
    PassesPerFrame,
    ConversionRate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParticleField {
    Radius,
    Mass,
    Charge,
    Distribution,
}

enum ParamTarget<'a> {
    Simulation(SimField),
    Particle { index: usize, field: ParticleField },
    Pairwise { index: usize, param: &'a str },
    ThreeBody { index: usize, param: &'a str },
    Individual { index: usize, param: &'a str },
}

impl SimulationConfig {
    /// Whether replacing this configuration invalidates cached forces at fixed positions.
    pub fn force_parameters_differ(&self, other: &Self) -> bool {
        let prev = &self.simulation;
        let next = &other.simulation;
        prev.size != next.size
            || prev.boundary != next.boundary
            || prev.three_dimensions != next.three_dimensions
            || prev.min_grid_size != next.min_grid_size
            || prev.max_force != next.max_force
            || prev.wall_sigma != next.wall_sigma
            || prev.wall_epsilon != next.wall_epsilon
            || prev.cutoff_r != next.cutoff_r
            || prev.cutoff_d != next.cutoff_d
            || self.particles != other.particles
            || self.pairwise != other.pairwise
            || self.three_body != other.three_body
            || self.individual != other.individual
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

    /// Resolves effective `(target_velocity, target_velocity_strength)` at `step`,
    /// combining any active annealing stage with `RuntimeOverrides`.
    ///
    /// Overrides on `target_velocity` and `target_velocity_strength` are resolved
    /// independently across `overrides.params` (matching normalized `simulation.*` keys)
    /// and `overrides.sim`.
    pub fn resolve_thermostat_targets(
        &self,
        step: u64,
        overrides: &RuntimeOverrides,
    ) -> (f32, f32) {
        let override_v2 = overrides
            .sim_field_param_value(SimField::TargetVelocity)
            .or(overrides.sim.target_velocity);
        let override_strength = overrides
            .sim_field_param_value(SimField::TargetVelocityStrength)
            .or(overrides.sim.target_velocity_strength);

        let anneal = self.anneal_target_at_step(step);
        let target_v2 = override_v2
            .or_else(|| anneal.map(|(v2, _, _, _)| v2))
            .unwrap_or(self.simulation.target_velocity);
        let strength = override_strength
            .or_else(|| anneal.map(|(_, s, _, _)| s))
            .unwrap_or(self.simulation.target_velocity_strength);
        (target_v2, strength)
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

    fn resolve_param_path<'a>(&self, path: &'a str) -> Option<ParamTarget<'a>> {
        let parts: Vec<&str> = path.split('.').collect();
        if parts.is_empty() {
            return None;
        }
        if parts[0] == "simulation" && parts.len() == 2 {
            return parse_sim_field(parts[1]).map(ParamTarget::Simulation);
        }
        if parts[0] == "simulation" && parts.len() == 3 && normalize_ident(parts[1]) == "size" {
            let field = match normalize_ident(parts[2]).as_str() {
                "x" | "width" => SimField::SizeX,
                "y" | "height" => SimField::SizeY,
                "z" | "depth" => SimField::SizeZ,
                _ => return None,
            };
            return Some(ParamTarget::Simulation(field));
        }
        if parts[0] == "particles" && parts.len() == 3 {
            let index = self.particles.iter().position(|s| s.name == parts[1])?;
            let field = match normalize_ident(parts[2]).as_str() {
                "radius" => ParticleField::Radius,
                "mass" => ParticleField::Mass,
                "charge" => ParticleField::Charge,
                "distribution" => ParticleField::Distribution,
                _ => return None,
            };
            return Some(ParamTarget::Particle { index, field });
        }
        if parts[0] == "interactions" && parts.len() == 3 {
            let kind = ForceKind::from_yaml_name(parts[1])?;
            if kind.is_individual() {
                let index = self
                    .individual
                    .iter()
                    .position(|rule| rule.kind == kind && rule.target.is_none())?;
                return Some(ParamTarget::Individual {
                    index,
                    param: parts[2],
                });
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
            let param = parts[3];
            if kind.is_pairwise() {
                let names = self.species_names();
                let (a, b) = split_pair_name(scope_str, &names)?;
                let index = self.pairwise.iter().position(|rule| {
                    rule.kind == kind
                        && ((rule.pair[0] == a && rule.pair[1] == b)
                            || (rule.pair[0] == b && rule.pair[1] == a))
                })?;
                return Some(ParamTarget::Pairwise { index, param });
            } else if kind.is_three_body() {
                let names = self.species_names();
                let want = parse_three_body_scope(scope_str, &names)?;
                let index = self.three_body.iter().position(|rule| {
                    let matches_scope = match (&want, &rule.triplet) {
                        (ThreeBodyScopeMatch::Global, None) => true,
                        (ThreeBodyScopeMatch::Triplet(t), Some(r)) => t == r,
                        _ => false,
                    };
                    rule.kind == kind && matches_scope
                })?;
                return Some(ParamTarget::ThreeBody { index, param });
            } else if kind.is_individual() {
                let want_target = if matches!(scope_str, "global" | "all" | "*") {
                    None
                } else {
                    Some(scope_str)
                };
                let index = self
                    .individual
                    .iter()
                    .position(|rule| rule.kind == kind && rule.target.as_deref() == want_target)?;
                return Some(ParamTarget::Individual { index, param });
            }
        }
        None
    }

    pub fn set_param_by_path(&mut self, path: &str, value: f32) -> bool {
        let Some(target) = self.resolve_param_path(path) else {
            return false;
        };
        match target {
            ParamTarget::Simulation(field) => match field {
                SimField::Count => self.simulation.count = value.max(0.0).round() as u32,
                SimField::InitTemperature => {
                    self.simulation.init_temperature = Some(value.max(0.0))
                }
                SimField::SizeX => self.simulation.size.width = value,
                SimField::SizeY => self.simulation.size.height = value,
                SimField::SizeZ => self.simulation.size.depth = value,
                SimField::Dt => self.simulation.dt = value,
                SimField::MaxVelocity => self.simulation.max_velocity = value,
                SimField::MaxForce => self.simulation.max_force = value,
                SimField::TargetVelocity => self.simulation.target_velocity = value,
                SimField::TargetVelocityStrength => {
                    self.simulation.target_velocity_strength = value
                }
                SimField::LangevinGamma => self.simulation.langevin_gamma = value,
                SimField::WallSigma => self.simulation.wall_sigma = value,
                SimField::WallEpsilon => self.simulation.wall_epsilon = value,
                SimField::CutoffR => self.simulation.cutoff_r = value,
                SimField::CutoffD => self.simulation.cutoff_d = value,
                SimField::MinGridSize => self.simulation.min_grid_size = value,
                SimField::PassesPerFrame => {
                    let cur = self.simulation.passes_per_frame;
                    let clamped = if value.is_nan() {
                        cur
                    } else {
                        value.clamp(1.0, MAX_PASSES_PER_FRAME as f32) as u32
                    };
                    self.simulation.passes_per_frame = clamped.clamp(1, MAX_PASSES_PER_FRAME);
                }
                SimField::ConversionRate => self.simulation.conversion_rate = value.max(0.0) as u32,
            },
            ParamTarget::Particle { index, field } => {
                let sp = &mut self.particles[index];
                match field {
                    ParticleField::Radius => sp.def.radius = value,
                    ParticleField::Mass => sp.def.mass = value.max(1e-4),
                    ParticleField::Charge => sp.def.charge = value,
                    ParticleField::Distribution => sp.def.distribution = value.max(0.0),
                }
            }
            ParamTarget::Pairwise { index, param } => {
                set_param_case_insensitive(&mut self.pairwise[index].params, param, value);
            }
            ParamTarget::ThreeBody { index, param } => {
                set_param_case_insensitive(&mut self.three_body[index].params, param, value);
            }
            ParamTarget::Individual { index, param } => {
                set_param_case_insensitive(&mut self.individual[index].params, param, value);
            }
        }
        true
    }

    pub fn get_param_by_path(&self, path: &str) -> Option<f32> {
        match self.resolve_param_path(path)? {
            ParamTarget::Simulation(SimField::InitTemperature) => self.simulation.init_temperature,
            ParamTarget::Simulation(field) => Some(match field {
                SimField::Count => self.simulation.count as f32,
                SimField::InitTemperature => return None,
                SimField::SizeX => self.simulation.size.width,
                SimField::SizeY => self.simulation.size.height,
                SimField::SizeZ => self.simulation.size.depth,
                SimField::Dt => self.simulation.dt,
                SimField::MaxVelocity => self.simulation.max_velocity,
                SimField::MaxForce => self.simulation.max_force,
                SimField::TargetVelocity => self.simulation.target_velocity,
                SimField::TargetVelocityStrength => self.simulation.target_velocity_strength,
                SimField::LangevinGamma => self.simulation.langevin_gamma,
                SimField::WallSigma => self.simulation.wall_sigma,
                SimField::WallEpsilon => self.simulation.wall_epsilon,
                SimField::CutoffR => self.simulation.cutoff_r,
                SimField::CutoffD => self.simulation.cutoff_d,
                SimField::MinGridSize => self.simulation.min_grid_size,
                SimField::PassesPerFrame => self.simulation.passes_per_frame as f32,
                SimField::ConversionRate => self.simulation.conversion_rate as f32,
            }),
            ParamTarget::Particle { index, field } => {
                let sp = &self.particles[index];
                Some(match field {
                    ParticleField::Radius => sp.def.radius,
                    ParticleField::Mass => sp.def.mass,
                    ParticleField::Charge => sp.def.charge,
                    ParticleField::Distribution => sp.def.distribution,
                })
            }
            ParamTarget::Pairwise { index, param } => {
                get_param_case_insensitive(&self.pairwise[index].params, param)
            }
            ParamTarget::ThreeBody { index, param } => {
                get_param_case_insensitive(&self.three_body[index].params, param)
            }
            ParamTarget::Individual { index, param } => {
                get_param_case_insensitive(&self.individual[index].params, param)
            }
        }
    }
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

pub fn normalize_ident(s: &str) -> String {
    s.chars()
        .filter(|c| *c != '_' && *c != '-')
        .flat_map(|c| c.to_lowercase())
        .collect()
}

pub(super) fn get_param_opt(params: &BTreeMap<String, f32>, keys: &[&str]) -> Option<f32> {
    keys.iter()
        .find_map(|k| params.get(*k).copied())
        .or_else(|| {
            let norm_keys: Vec<String> = keys.iter().map(|k| normalize_ident(k)).collect();
            params
                .iter()
                .find(|(k, _)| norm_keys.contains(&normalize_ident(k)))
                .map(|(_, &v)| v)
        })
}

pub(super) fn get_param_any(params: &BTreeMap<String, f32>, keys: &[&str], default: f32) -> f32 {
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
