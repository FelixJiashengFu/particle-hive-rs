use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::ops::Deref;

use anyhow::{Context, Result};
use serde_yaml_ng::{Mapping, Value};

use crate::config::{
    split_pair_name, AnnealStage, BondRule, ForceKind, IndividualForceRule, LiveParamSpec,
    PairwiseForceRule, ParticleDef, ReactionDef, RuntimeOverrides, SimSettings, SimulationConfig,
    SpeciesSpec, ThreeBodyForceRule, MAX_GRID_CELLS, MAX_PASSES_PER_FRAME,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidationLevel {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationMessage {
    pub level: ValidationLevel,
    pub message: String,
}

/// Error returned when a `SimulationConfig` fails `validate_config` with one or more `Error` diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationError {
    messages: Vec<ValidationMessage>,
}

impl std::error::Error for ValidationError {}

impl ValidationError {
    pub fn messages(&self) -> &[ValidationMessage] {
        &self.messages
    }

    pub fn errors(&self) -> impl Iterator<Item = &ValidationMessage> {
        self.messages
            .iter()
            .filter(|m| m.level == ValidationLevel::Error)
    }
}

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let errs: Vec<&str> = self.errors().map(|m| m.message.as_str()).collect();
        write!(
            f,
            "Configuration validation failed with {} error(s): {}",
            errs.len(),
            errs.join("; ")
        )
    }
}

/// A `SimulationConfig` guaranteed to have passed `validate_config` with zero `ValidationLevel::Error` diagnostics.
///
/// The only way to construct a `ValidatedConfig` is through `ValidatedConfig::try_new` (or `TryFrom<SimulationConfig>`),
/// ensuring engine boundaries (`init_particles`, `CpuSimulation`, `GpuSimulation`) cannot receive unvalidated configs.
///
/// ```compile_fail
/// use hive_core::{init_particles, SimulationConfig};
/// let raw = SimulationConfig::default();
/// let _ = init_particles(&raw, 42);
/// ```
///
/// ```compile_fail
/// use hive_core::{CpuSimulation, SimulationConfig};
/// let raw = SimulationConfig::default();
/// let _ = CpuSimulation::new(&raw, 42);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct ValidatedConfig {
    config: SimulationConfig,
    diagnostics: Vec<ValidationMessage>,
}

impl ValidatedConfig {
    /// Validates `config` and returns `Ok(ValidatedConfig)` if there are zero `ValidationLevel::Error` messages.
    /// Non-blocking `Warning` and `Info` messages are preserved in `diagnostics()`.
    pub fn try_new(config: SimulationConfig) -> std::result::Result<Self, ValidationError> {
        let diagnostics = validate_config(&config);
        if diagnostics
            .iter()
            .any(|m| m.level == ValidationLevel::Error)
        {
            return Err(ValidationError {
                messages: diagnostics,
            });
        }
        Ok(Self {
            config,
            diagnostics,
        })
    }

    pub fn inner(&self) -> &SimulationConfig {
        &self.config
    }

    pub fn into_inner(self) -> SimulationConfig {
        self.config
    }

    pub fn diagnostics(&self) -> &[ValidationMessage] {
        &self.diagnostics
    }

    /// Applies `overrides` to the inner config and re-validates the resulting configuration.
    pub fn apply_overrides(
        &self,
        overrides: &RuntimeOverrides,
    ) -> std::result::Result<Self, ValidationError> {
        Self::try_new(self.config.apply_overrides(overrides))
    }
}

impl TryFrom<SimulationConfig> for ValidatedConfig {
    type Error = ValidationError;

    fn try_from(config: SimulationConfig) -> std::result::Result<Self, Self::Error> {
        Self::try_new(config)
    }
}

impl Deref for ValidatedConfig {
    type Target = SimulationConfig;

    fn deref(&self) -> &Self::Target {
        &self.config
    }
}

impl AsRef<SimulationConfig> for ValidatedConfig {
    fn as_ref(&self) -> &SimulationConfig {
        &self.config
    }
}

/// Escapes `;` and `=` inside unquoted `!param...` YAML tags so `serde_yaml_ng`
/// always parses them cleanly into `Value::Tagged` regardless of flow/block syntax.
fn preprocess_param_tags(input: &str) -> String {
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let mut in_single = false;
    let mut in_double = false;
    let mut in_double_escape = false;
    let mut in_comment = false;
    let mut prev_was_ws = true;

    while let Some(ch) = input[i..].chars().next() {
        let ch_len = ch.len_utf8();
        if ch == '\n' {
            in_comment = false;
            in_single = false;
            in_double = false;
            in_double_escape = false;
            prev_was_ws = true;
            out.push(ch);
            i += ch_len;
            continue;
        }
        if in_comment {
            prev_was_ws = ch.is_whitespace();
            out.push(ch);
            i += ch_len;
            continue;
        }
        if in_double {
            if in_double_escape {
                in_double_escape = false;
            } else if ch == '\\' {
                in_double_escape = true;
            } else if ch == '"' {
                in_double = false;
            }
            prev_was_ws = ch.is_whitespace();
            out.push(ch);
            i += ch_len;
            continue;
        }
        if ch == '\'' {
            in_single = !in_single;
            prev_was_ws = ch.is_whitespace();
            out.push(ch);
            i += ch_len;
            continue;
        }
        if ch == '"' && !in_single {
            in_double = true;
            prev_was_ws = false;
            out.push(ch);
            i += ch_len;
            continue;
        }
        if !in_single {
            if ch == '#' && prev_was_ws {
                in_comment = true;
                prev_was_ws = false;
                out.push(ch);
                i += ch_len;
                continue;
            }
            if input[i..].starts_with("!param") {
                out.push_str("!param");
                i += "!param".len();
                prev_was_ws = false;
                while let Some(tc) = input[i..].chars().next() {
                    if tc.is_whitespace() || tc == ',' || tc == '}' || tc == ']' {
                        break;
                    }
                    match tc {
                        ';' => out.push_str("__SC__"),
                        '=' => out.push_str("__EQ__"),
                        _ => out.push(tc),
                    }
                    prev_was_ws = tc.is_whitespace();
                    i += tc.len_utf8();
                }
                continue;
            }
        }
        prev_was_ws = ch.is_whitespace();
        out.push(ch);
        i += ch_len;
    }
    out
}

fn value_as_f32(v: &Value) -> Option<f32> {
    match v {
        Value::Number(n) => n.as_f64().map(|x| x as f32),
        Value::String(s) => s.trim().parse::<f32>().ok(),
        _ => None,
    }
}

fn parse_param_tag(tag_str: &str, path: &str, default: f32) -> LiveParamSpec {
    let decoded = tag_str.replace("__SC__", ";").replace("__EQ__", "=");
    let parts: Vec<&str> = decoded.trim_start_matches('!').split(';').collect();
    let mut min: Option<f32> = None;
    let mut max: Option<f32> = None;
    let mut label: Option<String> = None;

    for part in parts.iter().skip(1) {
        if let Some(v) = part.strip_prefix("min=") {
            min = v.parse::<f32>().ok();
        } else if let Some(v) = part.strip_prefix("max=") {
            max = v.parse::<f32>().ok();
        } else if let Some(v) = part.strip_prefix("label=") {
            label = Some(v.to_string());
        }
    }

    let min_val = min.unwrap_or(0.0);
    let max_val = max.unwrap_or_else(|| (default.abs() * 2.0).max(100.0));
    let min_final = min_val.min(default);
    let max_final = max_val.max(default);

    let default_label = path
        .split('.')
        .rev()
        .take(2)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join(".");

    LiveParamSpec {
        path: path.to_string(),
        label: label.unwrap_or(default_label),
        min: min_final,
        max: max_final,
        default,
    }
}

fn extract_tags_and_strip(val: &mut Value, path: &str, specs: &mut Vec<LiveParamSpec>) {
    match val {
        Value::Tagged(tagged) => {
            let tag_str = tagged.tag.to_string();
            extract_tags_and_strip(&mut tagged.value, path, specs);
            if tag_str.starts_with("!param") {
                if let Some(default) = value_as_f32(&tagged.value) {
                    specs.push(parse_param_tag(&tag_str, path, default));
                }
            }
            *val = tagged.value.clone();
        }
        Value::Mapping(map) => {
            for (k, v) in map.iter_mut() {
                let key_str = k.as_str().unwrap_or("?");
                let child_path = if path.is_empty() {
                    key_str.to_string()
                } else {
                    format!("{path}.{key_str}")
                };
                extract_tags_and_strip(v, &child_path, specs);
            }
        }
        Value::Sequence(seq) => {
            for (idx, item) in seq.iter_mut().enumerate() {
                let child_path = format!("{path}[{idx}]");
                extract_tags_and_strip(item, &child_path, specs);
            }
        }
        _ => {}
    }
}

fn mapping_to_ordered_particles(map: &Mapping) -> Result<Vec<(String, ParticleDef)>> {
    let mut out = Vec::with_capacity(map.len());
    for (k, v) in map {
        let name = k
            .as_str()
            .context("Particle key must be a string")?
            .to_string();
        let def: ParticleDef = serde_yaml_ng::from_value(v.clone())
            .with_context(|| format!("Invalid particle `{name}`"))?;
        out.push((name, def));
    }
    Ok(out)
}

fn extract_params_map(v: &Value) -> BTreeMap<String, f32> {
    let mut params = BTreeMap::new();
    if let Value::Mapping(map) = v {
        for (pk, pv) in map {
            if let Some(name) = pk.as_str() {
                if let Some(num) = value_as_f32(pv) {
                    params.insert(name.to_string(), num);
                } else if let Value::Sequence(seq) = pv {
                    // Support vector syntax like `vector: [0, -9.8, 0]` or `center: [50, 50, 0]`
                    let lower = name.to_lowercase();
                    let prefixes = if lower.contains("center") {
                        ["cx", "cy", "cz"]
                    } else if lower.contains("electric") {
                        ["ex", "ey", "ez"]
                    } else if lower.contains("magnetic") {
                        ["bx", "by", "bz"]
                    } else {
                        ["fx", "fy", "fz"]
                    };
                    for (idx, item) in seq.iter().take(3).enumerate() {
                        if let Some(num) = value_as_f32(item) {
                            params.insert(prefixes[idx].to_string(), num);
                        }
                    }
                }
            }
        }
    }
    params
}

fn parse_interactions(
    raw_interactions: &Value,
    species_names: &[String],
) -> (
    Vec<PairwiseForceRule>,
    Vec<ThreeBodyForceRule>,
    Vec<IndividualForceRule>,
) {
    let mut pairwise = Vec::new();
    let mut three_body = Vec::new();
    let mut individual = Vec::new();

    let Some(top_map) = raw_interactions.as_mapping() else {
        return (pairwise, three_body, individual);
    };

    let push_force = |kind: ForceKind,
                      scope: &str,
                      raw_name: &str,
                      val: &Value,
                      pairwise: &mut Vec<PairwiseForceRule>,
                      three_body: &mut Vec<ThreeBodyForceRule>,
                      individual: &mut Vec<IndividualForceRule>| {
        let mut params = extract_params_map(val);
        // Handle `coulomb` alias -> Yukawa with default kappa=0.0
        if raw_name.eq_ignore_ascii_case("coulomb") {
            params.entry("kappa".to_string()).or_insert(0.0);
        }

        if kind.is_pairwise() {
            if let Some((a, b)) = split_pair_name(scope, species_names) {
                pairwise.push(PairwiseForceRule {
                    pair: [a, b],
                    kind,
                    params,
                });
            }
        } else if kind.is_three_body() {
            let parts: Vec<&str> = scope.split('-').map(str::trim).collect();
            let triplet = if matches!(scope, "global" | "all" | "*") {
                None
            } else if parts.len() == 3 {
                Some([
                    parts[0].to_string(),
                    parts[1].to_string(),
                    parts[2].to_string(),
                ])
            } else if parts.len() == 2 {
                Some([
                    parts[0].to_string(),
                    parts[1].to_string(),
                    parts[1].to_string(),
                ])
            } else if species_names.iter().any(|s| s == scope) {
                Some([scope.to_string(), scope.to_string(), scope.to_string()])
            } else {
                None
            };
            three_body.push(ThreeBodyForceRule {
                triplet,
                kind,
                params,
            });
        } else if kind.is_individual() {
            let target = if matches!(scope, "global" | "all" | "*") {
                None
            } else {
                Some(scope.to_string())
            };
            individual.push(IndividualForceRule {
                target,
                kind,
                params,
            });
        }
    };

    for (k_val, v_val) in top_map {
        let Some(top_key) = k_val.as_str() else {
            continue;
        };
        // Layout A: interactions -> force_name -> scope_name -> { params }
        // (Or for individual forces: interactions -> gravity -> { force: -0.05 } globally)
        if let Some(kind) = ForceKind::from_yaml_name(top_key) {
            if let Some(sub_map) = v_val.as_mapping() {
                let looks_like_direct_params = sub_map.values().all(|sv| {
                    matches!(sv, Value::Number(_) | Value::Sequence(_) | Value::String(_))
                });
                if kind.is_individual() && looks_like_direct_params && !sub_map.is_empty() {
                    push_force(
                        kind,
                        "global",
                        top_key,
                        v_val,
                        &mut pairwise,
                        &mut three_body,
                        &mut individual,
                    );
                } else {
                    for (sk, sv) in sub_map {
                        if let Some(scope) = sk.as_str() {
                            push_force(
                                kind,
                                scope,
                                top_key,
                                sv,
                                &mut pairwise,
                                &mut three_body,
                                &mut individual,
                            );
                        }
                    }
                }
            }
            continue;
        }

        // Layout B: interactions -> pair_or_species -> force_name -> { params }
        if let Some(sub_map) = v_val.as_mapping() {
            for (fk, fv) in sub_map {
                if let Some(force_name) = fk.as_str() {
                    if let Some(kind) = ForceKind::from_yaml_name(force_name) {
                        push_force(
                            kind,
                            top_key,
                            force_name,
                            fv,
                            &mut pairwise,
                            &mut three_body,
                            &mut individual,
                        );
                    }
                }
            }
        }
    }

    (pairwise, three_body, individual)
}

/// Parses any `particle-hive` or `particle-hive-rs` YAML configuration string.
pub fn parse_yaml_config(yaml_str: &str) -> Result<SimulationConfig> {
    let cleaned = preprocess_param_tags(yaml_str);
    let mut root: Value =
        serde_yaml_ng::from_str(&cleaned).context("Failed to parse YAML document")?;

    let mut live_params = Vec::new();
    extract_tags_and_strip(&mut root, "", &mut live_params);

    let root_map = root
        .as_mapping()
        .context("Top-level YAML value must be a mapping")?;

    let name = root_map
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let description = root_map
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let simulation: SimSettings = match root_map.get("simulation") {
        Some(v) => serde_yaml_ng::from_value(v.clone()).context("Invalid `simulation` section")?,
        None => SimSettings::default(),
    };

    let particles_ordered = match root_map.get("particles") {
        Some(Value::Mapping(m)) => mapping_to_ordered_particles(m)?,
        Some(_) => anyhow::bail!("`particles` must be a YAML mapping"),
        None => Vec::new(),
    };
    let particles: Vec<SpeciesSpec> = particles_ordered
        .into_iter()
        .map(|(name, def)| SpeciesSpec { name, def })
        .collect();
    let species_names: Vec<String> = particles.iter().map(|s| s.name.clone()).collect();

    let (pairwise, three_body, individual) = match root_map.get("interactions") {
        Some(v) => parse_interactions(v, &species_names),
        None => (Vec::new(), Vec::new(), Vec::new()),
    };

    let annealing: Vec<AnnealStage> = match root_map.get("annealing") {
        Some(v) => serde_yaml_ng::from_value(v.clone()).context("Invalid `annealing` section")?,
        None => Vec::new(),
    };

    let reactions: Vec<ReactionDef> = match root_map.get("reactions") {
        Some(v) => serde_yaml_ng::from_value(v.clone()).context("Invalid `reactions` section")?,
        None => Vec::new(),
    };

    let bond_val = root_map
        .get("bond_rules")
        .or_else(|| root_map.get("bondRules"));
    let bond_rules: Vec<BondRule> = match bond_val {
        Some(v) => serde_yaml_ng::from_value(v.clone()).context("Invalid `bond_rules` section")?,
        None => Vec::new(),
    };

    let cfg = SimulationConfig {
        name,
        description,
        simulation,
        particles,
        pairwise,
        three_body,
        individual,
        annealing,
        reactions,
        bond_rules,
        live_params: Vec::new(),
    };

    // Normalize live_params paths to canonical form so RuntimeOverrides match editable sliders.
    let mut normalized_live = Vec::with_capacity(live_params.len());
    for mut spec in live_params {
        if let Some(canon) = canonicalize_param_path(&spec.path, &cfg) {
            spec.path = canon;
        }
        normalized_live.push(spec);
    }

    let mut cfg = cfg;
    cfg.live_params = normalized_live;
    Ok(cfg)
}

fn canonicalize_param_path(raw_path: &str, cfg: &SimulationConfig) -> Option<String> {
    let parts: Vec<&str> = raw_path.split('.').collect();
    if parts.len() == 4 && parts[0] == "interactions" {
        let (kind, scope_str) = if let Some(k) = ForceKind::from_yaml_name(parts[1]) {
            (k, parts[2])
        } else {
            let k = ForceKind::from_yaml_name(parts[2])?;
            (k, parts[1])
        };
        let param = parts[3];
        if kind.is_pairwise() {
            let names = cfg.species_names();
            if let Some((a, b)) = split_pair_name(scope_str, &names) {
                return Some(SimulationConfig::canonical_pair_param_path(
                    &[a, b],
                    kind,
                    param,
                ));
            }
        } else if kind.is_three_body() {
            return Some(format!(
                "interactions.{}.{}.{}",
                kind.canonical_name(),
                scope_str,
                param
            ));
        } else if kind.is_individual() {
            let tgt = if matches!(scope_str, "global" | "all" | "*") {
                None
            } else {
                Some(scope_str)
            };
            return Some(SimulationConfig::canonical_indiv_param_path(
                tgt, kind, param,
            ));
        }
    }
    None
}

/// Serializes a `SimulationConfig` back to clean YAML (used when saving configs or presets).
pub fn serialize_yaml_config(config: &SimulationConfig) -> Result<String> {
    let mut root = Mapping::new();
    if !config.name.is_empty() {
        root.insert(
            Value::String("name".into()),
            Value::String(config.name.clone()),
        );
    }
    if !config.description.is_empty() {
        root.insert(
            Value::String("description".into()),
            Value::String(config.description.clone()),
        );
    }
    root.insert(
        Value::String("simulation".into()),
        serde_yaml_ng::to_value(&config.simulation)?,
    );

    let mut pmap = Mapping::new();
    for sp in &config.particles {
        pmap.insert(
            Value::String(sp.name.clone()),
            serde_yaml_ng::to_value(&sp.def)?,
        );
    }
    root.insert(Value::String("particles".into()), Value::Mapping(pmap));

    let mut imap = Mapping::new();
    for rule in &config.pairwise {
        let fkey = Value::String(rule.kind.canonical_name().into());
        let entry = imap
            .entry(fkey)
            .or_insert_with(|| Value::Mapping(Mapping::new()));
        if let Value::Mapping(ref mut m) = entry {
            let pkey = Value::String(format!("{}-{}", rule.pair[0], rule.pair[1]));
            m.insert(pkey, serde_yaml_ng::to_value(&rule.params)?);
        }
    }
    for rule in &config.three_body {
        let fkey = Value::String(rule.kind.canonical_name().into());
        let entry = imap
            .entry(fkey)
            .or_insert_with(|| Value::Mapping(Mapping::new()));
        if let Value::Mapping(ref mut m) = entry {
            let tkey = match &rule.triplet {
                Some([a, b, c]) => format!("{a}-{b}-{c}"),
                None => "global".to_string(),
            };
            m.insert(Value::String(tkey), serde_yaml_ng::to_value(&rule.params)?);
        }
    }
    for rule in &config.individual {
        let fkey = Value::String(rule.kind.canonical_name().into());
        let entry = imap
            .entry(fkey)
            .or_insert_with(|| Value::Mapping(Mapping::new()));
        if let Value::Mapping(ref mut m) = entry {
            let tkey = rule.target.clone().unwrap_or_else(|| "global".to_string());
            m.insert(Value::String(tkey), serde_yaml_ng::to_value(&rule.params)?);
        }
    }
    root.insert(Value::String("interactions".into()), Value::Mapping(imap));

    if !config.annealing.is_empty() {
        root.insert(
            Value::String("annealing".into()),
            serde_yaml_ng::to_value(&config.annealing)?,
        );
    }
    if !config.reactions.is_empty() {
        root.insert(
            Value::String("reactions".into()),
            serde_yaml_ng::to_value(&config.reactions)?,
        );
    }
    if !config.bond_rules.is_empty() {
        root.insert(
            Value::String("bond_rules".into()),
            serde_yaml_ng::to_value(&config.bond_rules)?,
        );
    }

    Ok(serde_yaml_ng::to_string(&Value::Mapping(root))?)
}

fn check_finite(msgs: &mut Vec<ValidationMessage>, label: &str, value: f32) {
    if !value.is_finite() {
        msgs.push(ValidationMessage {
            level: ValidationLevel::Error,
            message: format!("`{label}` must be a finite number (got {value})."),
        });
    }
}

/// Validates a `SimulationConfig` for structural errors and physics/numerical stability warnings.
pub fn validate_config(cfg: &SimulationConfig) -> Vec<ValidationMessage> {
    let mut msgs = Vec::new();
    let names: HashSet<&str> = cfg.particles.iter().map(|s| s.name.as_str()).collect();

    if cfg.particles.is_empty() {
        msgs.push(ValidationMessage {
            level: ValidationLevel::Error,
            message: "No particle species defined under `particles`.".into(),
        });
    } else if cfg.simulation.count > 0
        && cfg
            .particles
            .iter()
            .all(|s| !s.def.distribution.is_finite() || s.def.distribution <= 0.0)
    {
        msgs.push(ValidationMessage {
            level: ValidationLevel::Error,
            message: "All species have `distribution <= 0`; cannot spawn particles.".into(),
        });
    }

    if !cfg.simulation.dt.is_finite() || cfg.simulation.dt <= 0.0 {
        msgs.push(ValidationMessage {
            level: ValidationLevel::Error,
            message: "`simulation.dT` must be finite and > 0.".into(),
        });
    } else if cfg.simulation.dt > 0.02 {
        msgs.push(ValidationMessage {
            level: ValidationLevel::Warning,
            message: format!(
                "`simulation.dT = {}` is large; steep potentials may become unstable.",
                cfg.simulation.dt
            ),
        });
    }

    if cfg.simulation.passes_per_frame == 0
        || cfg.simulation.passes_per_frame > MAX_PASSES_PER_FRAME
    {
        msgs.push(ValidationMessage {
            level: ValidationLevel::Error,
            message: format!(
                "`simulation.passesPerFrame` must be in 1..={MAX_PASSES_PER_FRAME}, got {}.",
                cfg.simulation.passes_per_frame
            ),
        });
    }

    if !cfg.simulation.min_grid_size.is_finite() || cfg.simulation.min_grid_size <= 0.0 {
        msgs.push(ValidationMessage {
            level: ValidationLevel::Error,
            message: "`simulation.minGridSize` must be finite and > 0.".into(),
        });
    }

    check_finite(
        &mut msgs,
        "simulation.maxVelocity",
        cfg.simulation.max_velocity,
    );
    check_finite(&mut msgs, "simulation.maxForce", cfg.simulation.max_force);
    check_finite(
        &mut msgs,
        "simulation.targetVelocity",
        cfg.simulation.target_velocity,
    );
    check_finite(
        &mut msgs,
        "simulation.targetVelocityStrength",
        cfg.simulation.target_velocity_strength,
    );
    check_finite(
        &mut msgs,
        "simulation.langevinGamma",
        cfg.simulation.langevin_gamma,
    );
    check_finite(&mut msgs, "simulation.wallSigma", cfg.simulation.wall_sigma);
    check_finite(
        &mut msgs,
        "simulation.wallEpsilon",
        cfg.simulation.wall_epsilon,
    );
    check_finite(&mut msgs, "simulation.cutoffR", cfg.simulation.cutoff_r);
    check_finite(&mut msgs, "simulation.cutoffD", cfg.simulation.cutoff_d);
    if let Some(temp) = cfg.simulation.init_temperature {
        check_finite(&mut msgs, "simulation.initTemperature", temp);
    }

    let box_valid = cfg.simulation.size.width.is_finite()
        && cfg.simulation.size.height.is_finite()
        && cfg.simulation.size.depth.is_finite()
        && cfg.simulation.size.width > 0.0
        && cfg.simulation.size.height > 0.0
        && (!cfg.simulation.three_dimensions || cfg.simulation.size.depth > 0.0);
    if !box_valid {
        msgs.push(ValidationMessage {
            level: ValidationLevel::Error,
            message: "Active `simulation.size` dimensions must be finite and > 0.".into(),
        });
    }

    for sp in &cfg.particles {
        if !sp.def.mass.is_finite() || sp.def.mass <= 0.0 {
            msgs.push(ValidationMessage {
                level: ValidationLevel::Error,
                message: format!(
                    "Species `{}` has non-positive or non-finite mass {}.",
                    sp.name, sp.def.mass
                ),
            });
        }
        check_finite(
            &mut msgs,
            &format!("particles.{}.radius", sp.name),
            sp.def.radius,
        );
        check_finite(
            &mut msgs,
            &format!("particles.{}.distribution", sp.name),
            sp.def.distribution,
        );
        check_finite(
            &mut msgs,
            &format!("particles.{}.charge", sp.name),
            sp.def.charge,
        );
        if let Some(conv) = &sp.def.convert_to {
            if !names.contains(conv.target_type.as_str()) {
                msgs.push(ValidationMessage {
                    level: ValidationLevel::Error,
                    message: format!(
                        "Species `{}` convertTo references unknown species `{}`.",
                        sp.name, conv.target_type
                    ),
                });
            }
            check_finite(
                &mut msgs,
                &format!("particles.{}.convertTo.chance", sp.name),
                conv.chance,
            );
        }
    }

    for rule in &cfg.pairwise {
        for p in &rule.pair {
            if !names.contains(p.as_str()) {
                msgs.push(ValidationMessage {
                    level: ValidationLevel::Error,
                    message: format!(
                        "Pairwise interaction `{}` references unknown species `{p}`.",
                        rule.kind.canonical_name()
                    ),
                });
            }
        }
        for (k, &v) in &rule.params {
            check_finite(
                &mut msgs,
                &format!(
                    "interactions.{}.{}-{}.{k}",
                    rule.kind.canonical_name(),
                    rule.pair[0],
                    rule.pair[1]
                ),
                v,
            );
        }
        if rule.kind == ForceKind::Mie {
            let n = rule.params.get("n").copied().unwrap_or(12.0);
            let m = rule.params.get("m").copied().unwrap_or(6.0);
            if n.is_finite() && m.is_finite() && n <= m {
                msgs.push(ValidationMessage {
                    level: ValidationLevel::Warning,
                    message: format!(
                        "Mie potential requires repulsive exponent n ({n}) > m ({m})."
                    ),
                });
            }
        }
    }

    for rule in &cfg.three_body {
        let scope = match &rule.triplet {
            Some([a, b, c]) => format!("{a}-{b}-{c}"),
            None => "global".to_string(),
        };
        for (k, &v) in &rule.params {
            check_finite(
                &mut msgs,
                &format!("interactions.{}.{scope}.{k}", rule.kind.canonical_name()),
                v,
            );
        }
    }

    for rule in &cfg.individual {
        if let Some(t) = &rule.target {
            if !names.contains(t.as_str()) {
                msgs.push(ValidationMessage {
                    level: ValidationLevel::Error,
                    message: format!(
                        "Individual force `{}` references unknown species `{t}`.",
                        rule.kind.canonical_name()
                    ),
                });
            }
        }
        let scope = rule.target.as_deref().unwrap_or("global");
        for (k, &v) in &rule.params {
            check_finite(
                &mut msgs,
                &format!("interactions.{}.{scope}.{k}", rule.kind.canonical_name()),
                v,
            );
        }
    }

    for (idx, rxn) in cfg.reactions.iter().enumerate() {
        for r in rxn.reactants.iter().chain(rxn.products.iter()) {
            if !names.contains(r.as_str()) {
                msgs.push(ValidationMessage {
                    level: ValidationLevel::Error,
                    message: format!("Reaction references unknown species `{r}`."),
                });
            }
        }
        check_finite(&mut msgs, &format!("reactions[{idx}].cutoff"), rxn.cutoff);
        check_finite(
            &mut msgs,
            &format!("reactions[{idx}].probability"),
            rxn.probability,
        );
        check_finite(
            &mut msgs,
            &format!("reactions[{idx}].energyBarrier"),
            rxn.energy_barrier,
        );
    }

    let species_list = cfg.species_names();
    for (idx, br) in cfg.bond_rules.iter().enumerate() {
        if split_pair_name(&br.pair, &species_list).is_none() {
            msgs.push(ValidationMessage {
                level: ValidationLevel::Warning,
                message: format!("Bond rule `{}` does not match two known species.", br.pair),
            });
        }
        check_finite(&mut msgs, &format!("bond_rules[{idx}].cutoff"), br.cutoff);
        if let Some(radius) = br.radius {
            check_finite(&mut msgs, &format!("bond_rules[{idx}].radius"), radius);
        }
        if let Some(color) = br.color {
            for (c_idx, &ch) in color.iter().enumerate() {
                check_finite(&mut msgs, &format!("bond_rules[{idx}].color[{c_idx}]"), ch);
            }
        }
    }

    for (idx, stage) in cfg.annealing.iter().enumerate() {
        check_finite(
            &mut msgs,
            &format!("annealing[{idx}].startTargetV2"),
            stage.start_target_v2,
        );
        check_finite(
            &mut msgs,
            &format!("annealing[{idx}].endTargetV2"),
            stage.end_target_v2,
        );
        check_finite(
            &mut msgs,
            &format!("annealing[{idx}].strength"),
            stage.strength,
        );
    }

    for (idx, lp) in cfg.live_params.iter().enumerate() {
        check_finite(&mut msgs, &format!("live_params[{idx}].min"), lp.min);
        check_finite(&mut msgs, &format!("live_params[{idx}].max"), lp.max);
        check_finite(
            &mut msgs,
            &format!("live_params[{idx}].default"),
            lp.default,
        );
    }

    // Grid cell cap info check (only when box and minGridSize are finite and positive)
    if box_valid && cfg.simulation.min_grid_size.is_finite() && cfg.simulation.min_grid_size > 0.0 {
        let is_3d = cfg.simulation.three_dimensions;
        let bx = cfg.simulation.size.width.max(1e-3) as f64;
        let by = cfg.simulation.size.height.max(1e-3) as f64;
        let bz = if is_3d {
            cfg.simulation.size.depth.max(1e-3) as f64
        } else {
            1.0
        };
        let min_g = cfg.simulation.min_grid_size.max(1e-3) as f64;
        let raw_nx = (bx / min_g).ceil().max(1.0) as u128;
        let raw_ny = (by / min_g).ceil().max(1.0) as u128;
        let raw_nz = if is_3d {
            (bz / min_g).ceil().max(1.0) as u128
        } else {
            1u128
        };
        let raw_total = raw_nx.saturating_mul(raw_ny).saturating_mul(raw_nz);
        if raw_total > MAX_GRID_CELLS as u128 {
            let eff = cfg.effective_grid_size();
            msgs.push(ValidationMessage {
                level: ValidationLevel::Info,
                message: format!(
                    "Spatial grid auto-scaled from minGridSize={} to {:.2} to fit within {MAX_GRID_CELLS} cells.",
                    cfg.simulation.min_grid_size, eff
                ),
            });
        }
    }

    msgs
}
