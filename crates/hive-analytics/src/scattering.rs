//! Direct static structure factors on the simulation cell's reciprocal lattice.
//! See docs/SCATTERING.md for conventions and limits, including the distinction
//! from the finite-range RDF transform in stats::structure_factor.
use std::f64::consts::TAU;

use anyhow::{ensure, Result};
use glam::DVec3;
use rayon::prelude::*;

use crate::trajectory::Trajectory;

const MAX_MODES: usize = 200_000;
const MAX_PHASES: usize = 500_000_000;

#[derive(Debug)]
pub struct Mode {
    pub indices: [i32; 3],
    pub wavevector: DVec3,
    pub magnitude: f64,
    pub s_k: f64,
}

#[derive(Debug)]
pub struct DirectSpectrum {
    pub particles: usize,
    pub k_max: f64,
    /// One representative of each pair ±k, excluding the origin.
    pub modes: Vec<Mode>,
}

#[derive(Debug)]
pub struct Shell {
    pub k_min: f64,
    pub k_max: f64,
    pub k_mean: f64,
    pub modes: usize,
    pub s_k: f64,
}

impl DirectSpectrum {
    /// Equal-width shells over [0, k_max], excluding empty bins.
    pub fn radial_average(&self, bins: usize) -> Result<Vec<Shell>> {
        ensure!((1..=65_536).contains(&bins), "bins must be in 1..=65536");
        let mut sums = vec![(0usize, 0.0, 0.0); bins];
        for mode in &self.modes {
            let x = mode.magnitude / self.k_max * bins as f64;
            // Keep symmetry-related modes on the same side of a bin edge.
            let bin = ((x + 8.0 * f64::EPSILON * x) as usize).min(bins - 1);
            let (count, k, s) = &mut sums[bin];
            *count += 1;
            *k += mode.magnitude;
            *s += mode.s_k;
        }
        let edge = |i: usize| self.k_max * (i as f64 / bins as f64);
        Ok(sums
            .into_iter()
            .enumerate()
            .filter(|(_, (count, _, _))| *count != 0)
            .map(|(i, (modes, k, s))| Shell {
                k_min: edge(i),
                k_max: edge(i + 1),
                k_mean: k / modes as f64,
                modes,
                s_k: s / modes as f64,
            })
            .collect())
    }
}

fn reciprocal_grid(data: &Trajectory, k_max: f64) -> Result<Vec<Mode>> {
    let spacing = DVec3::splat(TAU) / data.cell;
    ensure!(
        spacing.is_finite() && spacing.min_element() > 0.0,
        "invalid reciprocal cell"
    );
    let mut bounds = [0; 3];
    let mut candidates = 1usize;
    for dim in 0..data.dimensions {
        let n = k_max / spacing[dim];
        ensure!(n < (MAX_MODES + 1) as f64, "too many modes, reduce --k-max");
        bounds[dim] = (n + 8.0 * f64::EPSILON * n).floor() as i32;
        candidates = candidates.saturating_mul(2 * bounds[dim] as usize + 1);
    }
    // Bound the search itself, even for an adversarial cutoff and cell aspect ratio.
    ensure!(
        candidates <= 2_000_000,
        "reciprocal grid too large, reduce --k-max"
    );
    let [nx, ny, nz] = bounds;
    let mut modes = Vec::new();
    for h in 0..=nx {
        for k in -ny..=ny {
            for l in -nz..=nz {
                if (h, k, l) <= (0, 0, 0) {
                    continue;
                }
                let wavevector = DVec3::new(h as f64, k as f64, l as f64) * spacing;
                let magnitude = wavevector.length();
                if magnitude > k_max * (1.0 + 8.0 * f64::EPSILON) {
                    continue;
                }
                ensure!(
                    modes.len() < MAX_MODES,
                    "over {MAX_MODES} modes, reduce --k-max"
                );
                modes.push(Mode {
                    indices: [h, k, l],
                    wavevector,
                    magnitude,
                    s_k: 0.0,
                });
            }
        }
    }
    ensure!(
        !modes.is_empty(),
        "no nonzero reciprocal vectors, increase --k-max"
    );
    Ok(modes)
}

/// Average the instantaneous squared density amplitudes using unit weights.
/// Selecting a species also restricts the normalization to that population.
/// See https://freud.readthedocs.io/en/stable/modules/diffraction.html#freud.diffraction.StaticStructureFactorDirect
pub fn direct_structure_factor(
    data: &Trajectory,
    species: Option<&str>,
    k_max: Option<f64>,
) -> Result<DirectSpectrum> {
    ensure!(
        matches!(data.dimensions, 2 | 3) && !data.frames.is_empty() && !data.identities.is_empty(),
        "expected a nonempty 2D or 3D trajectory"
    );
    let selected = match species {
        Some(name) => data.species(name)?,
        None => (0..data.identities.len()).collect(),
    };
    let longest = data.cell.to_array()[..data.dimensions]
        .iter()
        .copied()
        .fold(0.0, f64::max);
    let k_max = k_max.unwrap_or(6.0 * TAU / longest);
    ensure!(
        k_max > 0.0 && k_max.powi(2).is_normal(),
        "k-max must be positive and finite with representable square"
    );
    let mut modes = reciprocal_grid(data, k_max)?;
    let particles = selected.len();
    let samples = particles.saturating_mul(data.frames.len());
    ensure!(
        samples.saturating_mul(modes.len()) <= MAX_PHASES,
        "over {MAX_PHASES} phase evaluations, reduce --k-max or select fewer frames or particles"
    );
    // Reduce coordinates modulo the box before evaluating phases. Shifting
    // any one particle by a lattice vector leaves every density mode unchanged.
    let mut positions = Vec::with_capacity(samples);
    for frame in &data.frames {
        ensure!(
            frame.positions.len() == data.identities.len(),
            "missing positions"
        );
        positions.extend(selected.iter().map(|&i| frame.positions[i] % data.cell));
    }
    modes.par_iter_mut().try_for_each(|mode| -> Result<()> {
        let mut power = 0.0;
        for frame in positions.chunks_exact(particles) {
            let (mut re, mut im) = (0.0, 0.0);
            for &r in frame {
                let (sin, cos) = mode.wavevector.dot(r).sin_cos();
                re += cos;
                im += sin;
            }
            power += re * re + im * im;
        }
        ensure!(power.is_finite(), "invalid density amplitude");
        mode.s_k = power / samples as f64;
        Ok(())
    })?;
    Ok(DirectSpectrum {
        particles,
        k_max,
        modes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trajectory::Frame;
    use std::f64::consts::PI;

    fn film() -> Trajectory {
        Trajectory {
            dimensions: 2,
            cell: DVec3::new(2.0, 2.0, 1.0),
            identities: vec![(1, "A".into()), (2, "B".into())],
            frames: [0.0, 1.0]
                .into_iter()
                .enumerate()
                .map(|(i, y)| Frame {
                    step: i as u64,
                    time: y,
                    positions: vec![DVec3::new(0., y, 0.), DVec3::new(-1., y + 2., 0.)],
                    velocities: vec![],
                })
                .collect(),
        }
    }

    #[test]
    fn opposing_sites_cancel_odd_x_modes_but_keep_transverse_power() {
        // Frames differ by a half-box translation. Averaging amplitudes
        // before squaring would incorrectly erase y's fundamental.
        let result = direct_structure_factor(&film(), None, Some(TAU)).unwrap();
        assert_eq!(result.modes.len(), 6);
        for mode in &result.modes {
            let [h, _, l] = mode.indices;
            assert_eq!(l, 0);
            let expected = if h % 2 == 0 { 2.0 } else { 0.0 };
            assert!((mode.s_k - expected).abs() < 1e-14);
        }
        let shells = result.radial_average(2).unwrap();
        assert_eq!(shells.len(), 1); // π belongs to the upper bin
        assert_eq!(shells[0].modes, 6);
        assert_eq!(shells[0].k_min, PI);
        assert_eq!(shells[0].k_max, TAU);
        assert!((shells[0].s_k - 1.0).abs() < 1e-14);
    }

    #[test]
    fn one_particle_has_unit_intensity_for_every_bulk_mode() {
        let mut data = film();
        data.dimensions = 3;
        let result = direct_structure_factor(&data, Some("B"), Some(TAU)).unwrap();
        assert_eq!(result.particles, 1);
        assert_eq!(result.modes.len(), 7);
        assert!(result.modes.iter().any(|m| m.indices == [0, 0, 1]));
        assert!(result.modes.iter().all(|m| (m.s_k - 1.0).abs() < 1e-14));
    }

    #[test]
    fn invalid_or_excessive_requests_are_errors() {
        let data = film();
        for k in [f64::NAN, f64::INFINITY, 0.0, PI - 1e-6, 1e12, 1e4] {
            assert!(direct_structure_factor(&data, None, Some(k)).is_err());
        }
        assert!(direct_structure_factor(&data, Some("Z"), None).is_err());
        let result = direct_structure_factor(&data, None, None).unwrap();
        assert_eq!(result.k_max, 6.0 * PI);
        assert!(result.radial_average(0).is_err());
        assert!(result.radial_average(usize::MAX).is_err());
    }
}
