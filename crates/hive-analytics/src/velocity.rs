use std::collections::HashMap;

use hive_core::ParticleSnapshot;
use serde::{Deserialize, Serialize};

/// Speed distribution histogram paired with the theoretical Maxwell-Boltzmann curve.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VelocityHistogram {
    pub bin_centers: Vec<f32>,
    pub densities: Vec<f32>,
    pub maxwell_boltzmann: Vec<f32>,
    pub mean_speed: f32,
    pub rms_speed: f32,
}

/// Computes a normalized speed probability density histogram and exact 2D/3D Maxwell-Boltzmann
/// reference curve.
///
/// For homogeneous unit-mass particles (`m = 1`), the reference reduces exactly to:
/// - 2D: `f(v) = (v / T) * exp(-v^2 / (2 T))`
/// - 3D: `f(v) = sqrt(2 / pi) * (v^2 / T^1.5) * exp(-v^2 / (2 T))`
///
/// For mixed or non-unit species masses, it uses the mass-weighted mixture at kinetic `T`.
pub fn compute_velocity_histogram(snapshot: &ParticleSnapshot, bins: usize) -> VelocityHistogram {
    let n = snapshot.len();
    if n == 0 || bins == 0 {
        return VelocityHistogram {
            bin_centers: Vec::new(),
            densities: Vec::new(),
            maxwell_boltzmann: Vec::new(),
            mean_speed: 0.0,
            rms_speed: 0.0,
        };
    }

    let dim = if snapshot.is_3d { 3.0f64 } else { 2.0f64 };
    let mut speeds = Vec::with_capacity(n);
    let mut sum_v = 0.0f64;
    let mut sum_v2 = 0.0f64;
    let mut sum_ke = 0.0f64;
    let mut max_v = 0.0f64;
    let mut mass_counts: HashMap<u32, usize> = HashMap::new();

    for i in 0..n {
        let vel = snapshot.velocities[i];
        let v2 = if snapshot.is_3d {
            (vel[0] as f64) * (vel[0] as f64)
                + (vel[1] as f64) * (vel[1] as f64)
                + (vel[2] as f64) * (vel[2] as f64)
        } else {
            (vel[0] as f64) * (vel[0] as f64) + (vel[1] as f64) * (vel[1] as f64)
        };
        if !v2.is_finite() {
            continue;
        }
        let v = v2.sqrt();
        let type_id = snapshot.types.get(i).copied().unwrap_or(0) as usize;
        let raw_mass = snapshot.species_masses.get(type_id).copied().unwrap_or(1.0);
        let mass = if raw_mass.is_finite() {
            raw_mass.max(1e-6)
        } else {
            1.0
        };
        let ke_i = 0.5 * (mass as f64) * v2;
        if !ke_i.is_finite() {
            continue;
        }

        speeds.push(v);
        sum_v += v;
        sum_v2 += v2;
        sum_ke += ke_i;
        if v > max_v {
            max_v = v;
        }
        *mass_counts.entry(mass.to_bits()).or_insert(0) += 1;
    }

    let valid_n = speeds.len();
    if valid_n == 0 {
        return VelocityHistogram {
            bin_centers: Vec::new(),
            densities: Vec::new(),
            maxwell_boltzmann: Vec::new(),
            mean_speed: 0.0,
            rms_speed: 0.0,
        };
    }

    let mean_speed = (sum_v / valid_n as f64) as f32;
    let rms_speed = (sum_v2 / valid_n as f64).sqrt() as f32;
    let temperature = (2.0 * sum_ke) / (dim * valid_n as f64);

    let v_max = if max_v > 1e-8 { max_v * 1.05 } else { 1.0 };
    let dv = v_max / bins as f64;
    let mut counts = vec![0usize; bins];
    for v in speeds {
        let idx = ((v / dv).floor() as usize).min(bins - 1);
        counts[idx] += 1;
    }

    let mut bin_centers = Vec::with_capacity(bins);
    let mut densities = Vec::with_capacity(bins);
    let mut maxwell_boltzmann = Vec::with_capacity(bins);

    let inv_n_dv = 1.0 / (valid_n as f64 * dv);
    let sqrt_2_over_pi = (2.0 / std::f64::consts::PI).sqrt();

    for (b, &c) in counts.iter().enumerate() {
        let vc = (b as f64 + 0.5) * dv;
        bin_centers.push(vc as f32);
        densities.push((c as f64 * inv_n_dv) as f32);

        let mb = if !temperature.is_finite() || temperature <= 1e-12 {
            0.0
        } else {
            let mut weighted = 0.0f64;
            for (&mass_bits, &sp_count) in &mass_counts {
                let mass = f32::from_bits(mass_bits) as f64;
                let t_eff = temperature / mass;
                if t_eff <= 1e-12 {
                    continue;
                }
                let pdf = if snapshot.is_3d {
                    sqrt_2_over_pi
                        * (vc * vc / (t_eff * t_eff.sqrt()))
                        * (-vc * vc / (2.0 * t_eff)).exp()
                } else {
                    (vc / t_eff) * (-vc * vc / (2.0 * t_eff)).exp()
                };
                if pdf.is_finite() {
                    weighted += (sp_count as f64 / valid_n as f64) * pdf;
                }
            }
            weighted
        };
        maxwell_boltzmann.push(mb as f32);
    }

    VelocityHistogram {
        bin_centers,
        densities,
        maxwell_boltzmann,
        mean_speed,
        rms_speed,
    }
}
