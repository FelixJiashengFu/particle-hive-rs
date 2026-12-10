use serde::{Deserialize, Deserializer, Serialize};

use super::schema::{ParticleDef, SimulationConfig};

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

impl SimulationConfig {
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
}

impl ParticleDef {
    pub fn color_rgba(&self) -> [f32; 4] {
        parse_hex_color(&self.color)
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
