use std::collections::{HashMap, HashSet};
use std::io::{self, Write};
use std::path::PathBuf;

use anyhow::{ensure, Context, Result};
use glam::DVec3;
use hive_analytics::scattering::direct_structure_factor;
use hive_analytics::trajectory::{Fields, Frame, Trajectory};
use rayon::prelude::*;

#[derive(Debug, Clone, clap::Args)]
pub struct Window {
    /// Periodic HIVE Extended XYZ file, optionally gzip compressed
    trajectory: PathBuf,
    #[arg(long, default_value_t = 0)]
    start_step: u64,
    #[arg(long)]
    stop_step: Option<u64>,
}

impl Window {
    fn read(&self, fields: Fields) -> Result<Trajectory> {
        Trajectory::read(&self.trajectory, fields, self.start_step, self.stop_step)
    }
}

#[derive(Debug, Clone, clap::Subcommand)]
pub enum Analysis {
    /// Continuous pair survival and endpoint contact probabilities
    ContactSurvival {
        #[command(flatten)]
        window: Window,
        #[arg(long)]
        tracer: String,
        #[arg(long)]
        site: String,
        #[arg(long)]
        cutoff: f64,
        /// Maximum lag in frames (default half the window)
        #[arg(long)]
        max_lag: Option<usize>,
    },
    /// Collective and independent-ion displacements in a neutral cell
    ChargeTransport {
        #[command(flatten)]
        window: Window,
        #[arg(long, required = true, value_name = "SPECIES=Q")]
        charge: Vec<String>,
        /// Thermal energy in model units
        #[arg(long)]
        kbt: f64,
        #[arg(long)]
        max_lag: Option<usize>,
    },
    /// Velocity autocorrelation and moments of unwrapped displacement
    TracerDynamics {
        #[command(flatten)]
        window: Window,
        #[arg(long)]
        species: String,
        #[arg(long)]
        max_lag: Option<usize>,
    },
    /// Direct static S(k) from the periodic cell's nonzero reciprocal vectors
    StructureFactor {
        #[command(flatten)]
        window: Window,
        /// Use only these particles, including for normalization (default all)
        #[arg(long)]
        species: Option<String>,
        /// Maximum angular wavenumber, inclusive (default 6 × 2π / longest side)
        #[arg(long)]
        k_max: Option<f64>,
        /// Radial bins, empty bins omitted
        #[arg(long, default_value_t = 32, value_parser = clap::value_parser!(u32).range(1..=65536))]
        bins: u32,
        /// Write one row per ±k pair, retaining directional information
        #[arg(long, conflicts_with = "bins")]
        per_mode: bool,
    },
    /// Tetrahedral order, coordination and neighbor exchange in 3D
    SiliconOrder {
        #[command(flatten)]
        window: Window,
        #[arg(long, default_value = "Si")]
        species: String,
        #[arg(long, default_value_t = 2.8)]
        cutoff: f64,
        #[arg(long)]
        per_site: bool,
    },
}

pub fn run(analysis: Analysis) -> Result<()> {
    let mut out = io::BufWriter::new(io::stdout().lock());
    match analysis {
        Analysis::ContactSurvival {
            window,
            tracer,
            site,
            cutoff,
            max_lag,
        } => contacts(
            &window.read(Fields::Positions)?,
            &tracer,
            &site,
            cutoff,
            max_lag,
            &mut out,
        )?,
        Analysis::ChargeTransport {
            window,
            charge,
            kbt,
            max_lag,
        } => transport(
            &window.read(Fields::Unwrapped)?,
            &charge,
            kbt,
            max_lag,
            &mut out,
        )?,
        Analysis::TracerDynamics {
            window,
            species,
            max_lag,
        } => dynamics(
            &window.read(Fields::UnwrappedAndVelocity)?,
            &species,
            max_lag,
            &mut out,
        )?,
        Analysis::StructureFactor {
            window,
            species,
            k_max,
            bins,
            per_mode,
        } => {
            let data = window.read(Fields::Positions)?;
            let spectrum = direct_structure_factor(&data, species.as_deref(), k_max)?;
            let frames = data.frames.len();
            let particles = spectrum.particles;
            let dimensions = data.dimensions;
            if per_mode {
                writeln!(
                    out,
                    "h,k,l,kx,ky,kz,k_magnitude,frames,particles,dimensions,s_k"
                )?;
                for mode in spectrum.modes {
                    let [h, k, l] = mode.indices;
                    let [x, y, z] = mode.wavevector.to_array();
                    writeln!(
                        out,
                        "{h},{k},{l},{x},{y},{z},{},{frames},{particles},{dimensions},{}",
                        mode.magnitude, mode.s_k
                    )?;
                }
            } else {
                writeln!(
                    out,
                    "k_min,k_max,k_mean,modes,frames,particles,dimensions,s_k"
                )?;
                for shell in spectrum.radial_average(bins as usize)? {
                    writeln!(
                        out,
                        "{},{},{},{},{frames},{particles},{dimensions},{}",
                        shell.k_min, shell.k_max, shell.k_mean, shell.modes, shell.s_k
                    )?;
                }
            }
        }
        Analysis::SiliconOrder {
            window,
            species,
            cutoff,
            per_site,
        } => silicon(
            &window.read(Fields::Positions)?,
            &species,
            cutoff,
            per_site,
            &mut out,
        )?,
    }
    out.flush()?;
    Ok(())
}

fn check_radius(data: &Trajectory, radius: f64) -> Result<()> {
    let limit = data.cell.to_array()[..data.dimensions]
        .iter()
        .copied()
        .fold(f64::INFINITY, f64::min);
    ensure!(
        radius > 0.0 && radius <= limit / 2.0,
        "cutoff must be positive and at most half the shortest periodic length"
    );
    Ok(())
}

fn minimum_image(dr: DVec3, cell: DVec3) -> DVec3 {
    dr - cell * (dr / cell).map(f64::round_ties_even)
}

fn ratio(numerator: f64, denominator: f64) -> Result<String> {
    if denominator == 0.0 {
        return Ok(String::new());
    }
    let value = numerator / denominator;
    ensure!(value.is_finite(), "non-finite ratio");
    Ok(value.to_string())
}

fn contacts(
    data: &Trajectory,
    tracer: &str,
    site: &str,
    cutoff: f64,
    max_lag: Option<usize>,
    out: &mut impl Write,
) -> Result<()> {
    check_radius(data, cutoff)?;
    ensure!(tracer != site, "choose two different species");
    let left = data.species(tracer)?;
    let right = data.species(site)?;
    let (max, dt) = data.lag_grid(max_lag)?;
    let history: Vec<_> = data
        .frames
        .par_iter()
        .map(|frame| {
            let mut pairs = HashSet::new();
            for &i in &left {
                for &j in &right {
                    let dr = minimum_image(frame.positions[i] - frame.positions[j], data.cell);
                    if dr.length_squared() <= cutoff * cutoff {
                        pairs.insert((i, j));
                    }
                }
            }
            pairs
        })
        .collect();
    let mut counts = vec![(0u64, 0u64, 0u64); max + 1];
    for (origin, initial) in history.iter().enumerate() {
        let mut alive = initial.clone();
        for (current, (total, continuous, endpoint)) in history[origin..].iter().zip(&mut counts) {
            alive.retain(|pair| current.contains(pair));
            *total += initial.len() as u64;
            *continuous += alive.len() as u64;
            *endpoint += initial.intersection(current).count() as u64;
        }
    }
    writeln!(out, "lag_frames,lag_time,origins,pair_origins,continuous_pairs,endpoint_pairs,survival,endpoint_probability")?;
    for (lag, (total, continuous, endpoint)) in counts.into_iter().enumerate() {
        writeln!(
            out,
            "{lag},{},{},{total},{continuous},{endpoint},{},{}",
            lag as f64 * dt,
            history.len() - lag,
            ratio(continuous as f64, total as f64)?,
            ratio(endpoint as f64, total as f64)?
        )?;
    }
    Ok(())
}

fn charged_particles(data: &Trajectory, entries: &[String]) -> Result<Vec<(usize, f64)>> {
    let mut mapping = HashMap::new();
    for entry in entries {
        let (name, raw) = entry
            .split_once('=')
            .context("expected --charge Species=value")?;
        let q: f64 = raw.parse()?;
        ensure!(
            q.is_finite() && mapping.insert(name, q).is_none(),
            "invalid or duplicate charge for {name}"
        );
    }
    let mut ions = Vec::new();
    let mut species = HashSet::new();
    for (i, (_, name)) in data.identities.iter().enumerate() {
        species.insert(name);
        let &q = mapping
            .get(name.as_str())
            .with_context(|| format!("missing charge for {name}"))?;
        if q != 0.0 {
            ions.push((i, q));
        }
    }
    ensure!(
        species.len() == mapping.len() && !ions.is_empty(),
        "supply charges for exactly the species present, including neutrals"
    );
    let net: f64 = ions.iter().map(|(_, q)| q).sum();
    let total: f64 = ions.iter().map(|(_, q)| q.abs()).sum();
    ensure!(
        total.is_finite() && net.abs() <= 1e-12 * total,
        "non-neutral cell"
    );
    Ok(ions)
}

fn transport(
    data: &Trajectory,
    charges: &[String],
    kbt: f64,
    max_lag: Option<usize>,
    out: &mut impl Write,
) -> Result<()> {
    ensure!(
        kbt.is_finite() && kbt > 0.0,
        "kbt must be positive and finite"
    );
    let ions = charged_particles(data, charges)?;
    let (max, dt) = data.lag_grid(max_lag)?;
    let dim = data.dimensions;
    let volume = data.cell.element_product();
    let frames = &data.frames;
    writeln!(out, "lag_frames,lag_time,origins,dimensions,cell_measure,kbt,charged_particles,collective_msd,self_msd,distinct_msd,collective_over_self,sigma_collective_lag,sigma_self_lag")?;
    for lag in 1..=max {
        let origins = frames.len() - lag;
        let time = lag as f64 * dt;
        let mut collective = 0.0;
        let mut independent = 0.0;
        for (a, b) in frames.iter().zip(&frames[lag..]) {
            let mut moment = DVec3::ZERO;
            for &(i, q) in &ions {
                let displacement = (b.positions[i] - a.positions[i]) * q;
                moment += displacement;
                independent += displacement.length_squared();
            }
            collective += moment.length_squared();
        }
        collective /= origins as f64;
        independent /= origins as f64;
        let denom = 2.0 * dim as f64 * volume * kbt * time;
        ensure!(
            denom.is_finite() && denom > 0.0 && collective.is_finite() && independent.is_finite(),
            "invalid transport result"
        );
        writeln!(
            out,
            "{lag},{time},{origins},{dim},{volume},{kbt},{},{collective},{independent},{},{},{},{}",
            ions.len(),
            collective - independent,
            ratio(collective, independent)?,
            ratio(collective, denom)?,
            ratio(independent, denom)?
        )?;
    }
    Ok(())
}

fn dynamics(
    data: &Trajectory,
    species: &str,
    max_lag: Option<usize>,
    out: &mut impl Write,
) -> Result<()> {
    let indices = data.species(species)?;
    let (max, dt) = data.lag_grid(max_lag)?;
    let frames = &data.frames;
    let d = data.dimensions as f64;
    let mut initial = 0.0;
    let mut previous = 0.0;
    let mut integral = 0.0;
    writeln!(out, "lag_frames,lag_time,origins,particles,dimensions,msd,fourth_moment,alpha2,vacf,normalized_vacf,diffusion_vacf_running,diffusion_msd_lag")?;
    for lag in 0..=max {
        let time = lag as f64 * dt;
        let origins = frames.len() - lag;
        let samples = (indices.len() * origins) as f64;
        let (mut msd, mut fourth, mut vacf) = (0.0, 0.0, 0.0);
        for (a, b) in frames.iter().zip(&frames[lag..]) {
            for &i in &indices {
                let r2 = a.positions[i].distance_squared(b.positions[i]);
                msd += r2;
                fourth += r2 * r2;
                vacf += a.velocities[i].dot(b.velocities[i]);
            }
        }
        msd /= samples;
        fourth /= samples;
        vacf /= samples;
        if lag == 0 {
            initial = vacf;
        } else {
            integral += (previous + vacf) * dt / (2.0 * d);
        }
        previous = vacf;
        let alpha = if msd == 0.0 {
            String::new()
        } else {
            let value = d * fourth / ((d + 2.0) * msd.powi(2)) - 1.0;
            ensure!(value.is_finite(), "invalid non-Gaussian parameter");
            value.to_string()
        };
        ensure!(
            vacf.is_finite() && integral.is_finite() && fourth.is_finite(),
            "invalid dynamics result"
        );
        writeln!(
            out,
            "{lag},{time},{origins},{},{d},{msd},{fourth},{alpha},{vacf},{},{integral},{}",
            indices.len(),
            ratio(vacf, initial)?,
            ratio(msd, 2.0 * d * time)?
        )?;
    }
    Ok(())
}

struct Site {
    q: f64,
    fourth: f64,
    shell: HashSet<usize>,
}

fn tetrahedron(
    frame: &Frame,
    i: usize,
    indices: &[usize],
    cell: DVec3,
    cutoff: f64,
) -> Result<Site> {
    let mut shell = HashSet::new();
    // Keep just four neighbors in order. Scanning aligned IDs makes ties deterministic.
    let mut nearest = [(f64::INFINITY, DVec3::ZERO); 4];
    for &j in indices {
        if j == i {
            continue;
        }
        let dr = minimum_image(frame.positions[j] - frame.positions[i], cell);
        let r2 = dr.length_squared();
        ensure!(
            r2.is_finite() && r2 > 0.0,
            "invalid or coincident particles at step {}",
            frame.step
        );
        if r2 < cutoff * cutoff {
            shell.insert(j);
        }
        let rank = nearest.partition_point(|(distance, _)| *distance <= r2);
        if rank < 4 {
            nearest.copy_within(rank..3, rank + 1);
            nearest[rank] = (r2, dr);
        }
    }
    let directions = nearest.map(|(r2, dr)| dr / r2.sqrt());
    let mut q = 1.0;
    for (j, direction) in directions.iter().enumerate() {
        for other in &directions[..j] {
            q -= 0.375 * (direction.dot(*other) + 1.0 / 3.0).powi(2);
        }
    }
    Ok(Site {
        q,
        fourth: nearest[3].0.sqrt(),
        shell,
    })
}

fn silicon(
    data: &Trajectory,
    species: &str,
    cutoff: f64,
    per_site: bool,
    out: &mut impl Write,
) -> Result<()> {
    ensure!(
        data.dimensions == 3,
        "tetrahedral analysis requires a periodic 3D cell"
    );
    check_radius(data, cutoff)?;
    let indices = data.species(species)?;
    ensure!(indices.len() >= 5, "need at least four like neighbors");
    let count = indices.len() as f64;
    if per_site {
        writeln!(
            out,
            "step,time,id,coordination,tetrahedral_q,fourth_distance,previous_step,gained,lost"
        )?;
    } else {
        writeln!(out, "step,time,particles,mean_tetrahedral_q,mean_coordination,under_four_fraction,four_neighbors_fraction,over_four_fraction,previous_step,mean_gained,mean_lost")?;
    }
    let mut previous: Vec<Site> = Vec::new();
    let mut previous_step = String::new();
    for frame in &data.frames {
        let sites: Vec<_> = indices
            .par_iter()
            .map(|&i| tetrahedron(frame, i, &indices, data.cell, cutoff))
            .collect::<Result<_>>()?;
        let mut gained = 0;
        let mut lost = 0;
        let mut bins = [0usize; 3];
        let mut coordination = 0;
        let mut order = 0.0;
        for (k, site) in sites.iter().enumerate() {
            let n = site.shell.len();
            bins[if n < 4 {
                0
            } else if n == 4 {
                1
            } else {
                2
            }] += 1;
            coordination += n;
            order += site.q;
            let exchange = previous.get(k).map(|prev| {
                let new = site.shell.difference(&prev.shell).count();
                let gone = prev.shell.difference(&site.shell).count();
                gained += new;
                lost += gone;
                (new, gone)
            });
            if per_site {
                let changes = exchange.map_or_else(|| ",".to_owned(), |(a, b)| format!("{a},{b}"));
                writeln!(
                    out,
                    "{},{},{},{n},{},{},{previous_step},{changes}",
                    frame.step, frame.time, data.identities[indices[k]].0, site.q, site.fourth
                )?;
            }
        }
        if !per_site {
            let changes = if previous.is_empty() {
                ",".to_owned()
            } else {
                format!("{},{}", gained as f64 / count, lost as f64 / count)
            };
            let [under, four, over] = bins.map(|n| n as f64 / count);
            writeln!(
                out,
                "{},{},{count},{},{},{under},{four},{over},{previous_step},{changes}",
                frame.step,
                frame.time,
                order / count,
                coordination as f64 / count
            )?;
        }
        previous_step = frame.step.to_string();
        previous = sites;
    }
    Ok(())
}
