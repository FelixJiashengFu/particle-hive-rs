use hive_core::{ParticleSnapshot, SimulationConfig};
use serde::{Deserialize, Serialize};

use crate::spatial::effective_box_volume;

const DEFAULT_HISTORY_CAPACITY: usize = 2048;

/// Thermodynamic summary computed from a particle snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThermoPoint {
    pub step: u64,
    pub time: f64,
    pub kinetic_energy: f32,
    pub potential_energy: f32,
    pub total_energy: f32,
    pub temperature: f32,
    pub msqv: f32,
    pub pressure: f32,
    pub per_species_msqv: Vec<f32>,
}

/// Bounded buffer of thermodynamic time-series samples.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThermoHistory {
    points: Vec<ThermoPoint>,
    capacity: usize,
}

impl Default for ThermoHistory {
    fn default() -> Self {
        Self::new(DEFAULT_HISTORY_CAPACITY)
    }
}

impl ThermoHistory {
    /// Creates a new history buffer retaining at most `capacity` recent points.
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            points: Vec::with_capacity(cap.min(4096)),
            capacity: cap,
        }
    }

    pub fn push(&mut self, point: ThermoPoint) {
        if let Some(last) = self.points.last() {
            if point.step < last.step || point.time < last.time {
                // Step or time moved backward: a reset or a new preset.
                self.points.clear();
            } else if point.step <= last.step && point.time <= last.time {
                return;
            }
        }
        self.points.push(point);
        if self.points.len() > self.capacity {
            let excess = self.points.len() - self.capacity;
            self.points.drain(0..excess);
        }
    }

    pub fn clear(&mut self) {
        self.points.clear();
    }

    pub fn points(&self) -> &[ThermoPoint] {
        &self.points
    }

    pub fn latest(&self) -> Option<&ThermoPoint> {
        self.points.last()
    }

    pub fn len(&self) -> usize {
        self.points.len()
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn set_capacity(&mut self, capacity: usize) {
        self.capacity = capacity.max(1);
        if self.points.len() > self.capacity {
            let excess = self.points.len() - self.capacity;
            self.points.drain(0..excess);
        }
    }
}

/// Computes instantaneous kinetic/potential/total energy, temperature, mean-squared velocity,
/// per-species mean-squared velocities, and virial pressure in reduced MD units (`k_B = 1`).
pub fn compute_thermo(
    snapshot: &ParticleSnapshot,
    config: &SimulationConfig,
    virial: f32,
) -> ThermoPoint {
    let n = snapshot.len();
    let max_type = snapshot
        .types
        .iter()
        .copied()
        .max()
        .map_or(0, |t| t as usize + 1);
    let num_species = snapshot
        .species_names
        .len()
        .max(config.species_count())
        .max(max_type);

    let mut sp_v2_sum = vec![0.0f64; num_species];
    let mut sp_counts = vec![0usize; num_species];
    let mut sum_ke = 0.0f64;
    let mut sum_v2 = 0.0f64;
    let mut sum_pe = 0.0f64;
    let mut finite_vel_count = 0usize;

    for i in 0..n {
        let v = snapshot.velocities[i];
        let v2 = if snapshot.is_3d {
            (v[0] as f64) * (v[0] as f64)
                + (v[1] as f64) * (v[1] as f64)
                + (v[2] as f64) * (v[2] as f64)
        } else {
            (v[0] as f64) * (v[0] as f64) + (v[1] as f64) * (v[1] as f64)
        };

        let type_id = snapshot.types.get(i).copied().unwrap_or(0) as usize;
        let raw_mass = snapshot
            .species_masses
            .get(type_id)
            .copied()
            .or_else(|| config.species_def(type_id).map(|d| d.mass))
            .unwrap_or(1.0);
        let mass = if raw_mass.is_finite() {
            raw_mass.max(1e-6) as f64
        } else {
            1.0
        };

        if v2.is_finite() {
            let ke_i = 0.5 * mass * v2;
            if ke_i.is_finite() {
                sum_v2 += v2;
                sum_ke += ke_i;
                finite_vel_count += 1;
                if type_id < num_species {
                    sp_v2_sum[type_id] += v2;
                    sp_counts[type_id] += 1;
                }
            }
        }
        if let Some(&pe) = snapshot.potential_energies.get(i) {
            if pe.is_finite() {
                sum_pe += pe as f64;
            }
        }
    }

    let dim = if snapshot.is_3d { 3.0f64 } else { 2.0f64 };
    let dof = dim * (finite_vel_count as f64);
    let temperature = if dof > 0.0 {
        (2.0 * sum_ke / dof) as f32
    } else {
        0.0
    };
    let msqv = if finite_vel_count > 0 {
        (sum_v2 / finite_vel_count as f64) as f32
    } else {
        0.0
    };

    let per_species_msqv = sp_v2_sum
        .iter()
        .zip(sp_counts.iter())
        .map(|(&s, &c)| if c > 0 { (s / c as f64) as f32 } else { 0.0 })
        .collect();

    let vol = effective_box_volume(snapshot, config.simulation.size.volume(snapshot.is_3d)) as f64;
    let vir = if virial.is_finite() {
        virial as f64
    } else {
        0.0
    };
    let pressure = if vol > 0.0 && n > 0 {
        ((2.0 * sum_ke + vir) / (dim * vol)) as f32
    } else {
        0.0
    };

    let ke = sum_ke as f32;
    let pe = sum_pe as f32;

    ThermoPoint {
        step: snapshot.step,
        time: snapshot.sim_time,
        kinetic_energy: ke,
        potential_energy: pe,
        total_energy: ke + pe,
        temperature,
        msqv,
        pressure,
        per_species_msqv,
    }
}
