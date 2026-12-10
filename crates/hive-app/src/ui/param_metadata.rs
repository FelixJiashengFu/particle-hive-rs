use hive_core::config::normalize_ident;
use hive_core::SimulationConfig;

#[derive(Debug, Clone, PartialEq)]
pub struct EditableForceParam {
    pub path: String,
    pub group: String,
    pub label: String,
    pub value: f32,
    pub min: f32,
    pub max: f32,
}

pub fn list_editable_force_params(config: &SimulationConfig) -> Vec<EditableForceParam> {
    let mut out = Vec::new();
    for rule in &config.pairwise {
        let group = format!(
            "{} ({}-{})",
            rule.kind.canonical_name(),
            rule.pair[0],
            rule.pair[1]
        );
        for (k, &v) in &rule.params {
            let (min, max) = suggest_param_bounds(k, v);
            out.push(EditableForceParam {
                path: SimulationConfig::canonical_pair_param_path(&rule.pair, rule.kind, k),
                group: group.clone(),
                label: k.clone(),
                value: v,
                min,
                max,
            });
        }
    }
    for rule in &config.three_body {
        let scope = match &rule.triplet {
            Some([a, b, c]) => format!("{a}-{b}-{c}"),
            None => "global".to_string(),
        };
        let group = format!("{} ({})", rule.kind.canonical_name(), scope);
        for (k, &v) in &rule.params {
            let (min, max) = suggest_param_bounds(k, v);
            out.push(EditableForceParam {
                path: SimulationConfig::canonical_sw_param_path(rule.triplet.as_ref(), k),
                group: group.clone(),
                label: k.clone(),
                value: v,
                min,
                max,
            });
        }
    }
    for rule in &config.individual {
        let tgt = rule.target.as_deref().unwrap_or("global");
        let group = format!("{} ({})", rule.kind.canonical_name(), tgt);
        for (k, &v) in &rule.params {
            let (min, max) = suggest_param_bounds(k, v);
            out.push(EditableForceParam {
                path: SimulationConfig::canonical_indiv_param_path(
                    rule.target.as_deref(),
                    rule.kind,
                    k,
                ),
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

pub fn suggest_param_bounds(param: &str, value: f32) -> (f32, f32) {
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
