use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::Path;

use anyhow::{Context, Result};
use hive_core::{BoundaryMode, ParticleSnapshot, SimulationConfig};

use crate::clustering::ClusterResult;
use crate::msd::MsdPoint;
use crate::rdf::RdfResult;
use crate::stats::{DensityProfile, StructureFactor};
use crate::thermo::ThermoHistory;
use crate::velocity::VelocityHistogram;

fn sanitize_csv_col(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "unnamed".to_string();
    }
    trimmed
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn write_optional_comment_header<W: Write>(w: &mut W, comment_header: Option<&str>) -> Result<()> {
    if let Some(header) = comment_header {
        for line in header.lines() {
            if line.starts_with('#') {
                writeln!(w, "{line}")?;
            } else {
                writeln!(w, "# {line}")?;
            }
        }
    }
    Ok(())
}

fn ensure_parent_dir(path: &Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).with_context(|| {
                format!("failed to create parent directory {}", parent.display())
            })?;
        }
    }
    Ok(())
}

/// Writes an OVITO-compatible Extended XYZ frame (creating or appending when `append` is true).
pub fn write_extended_xyz(
    path: &Path,
    snapshot: &ParticleSnapshot,
    config: &SimulationConfig,
    append: bool,
) -> Result<()> {
    ensure_parent_dir(path)?;
    let file = if append {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .with_context(|| format!("failed to open {} for append", path.display()))?
    } else {
        File::create(path).with_context(|| format!("failed to create {}", path.display()))?
    };
    let mut w = BufWriter::new(file);

    let n = snapshot.len();
    writeln!(w, "{n}")?;

    let lx = if snapshot.box_size[0] > 0.0 {
        snapshot.box_size[0]
    } else {
        config.simulation.size.width.max(1e-3)
    };
    let ly = if snapshot.box_size[1] > 0.0 {
        snapshot.box_size[1]
    } else {
        config.simulation.size.height.max(1e-3)
    };
    let lz = if snapshot.is_3d {
        if snapshot.box_size[2] > 0.0 {
            snapshot.box_size[2]
        } else {
            config.simulation.size.depth.max(1e-3)
        }
    } else {
        1.0
    };

    let pbc = match (snapshot.boundary, snapshot.is_3d) {
        (BoundaryMode::Periodic, true) => "T T T",
        (BoundaryMode::Periodic, false) => "T T F",
        (_, _) => "F F F",
    };

    writeln!(
        w,
        "Lattice=\"{lx:.6} 0.0 0.0 0.0 {ly:.6} 0.0 0.0 0.0 {lz:.6}\" pbc=\"{pbc}\" Properties=species:S:1:pos:R:3:velo:R:3:force:R:3:id:I:1 Step={} Time={:.8}",
        snapshot.step, snapshot.sim_time
    )?;

    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|&i| snapshot.orig_ids.get(i).copied().unwrap_or(i as u32));

    for i in order {
        let type_id = snapshot.types.get(i).copied().unwrap_or(0) as usize;
        let raw_name = snapshot
            .species_names
            .get(type_id)
            .or_else(|| config.particles.get(type_id).map(|s| &s.name))
            .map(String::as_str)
            .unwrap_or("X");
        let sp_name: String = if raw_name.trim().is_empty() {
            format!("S{type_id}")
        } else {
            raw_name
                .chars()
                .map(|c| if c.is_whitespace() { '_' } else { c })
                .collect()
        };

        let pos = snapshot.positions[i];
        let vel = snapshot.velocities.get(i).copied().unwrap_or([0.0; 3]);
        let frc = snapshot.forces.get(i).copied().unwrap_or([0.0; 3]);
        let oid = snapshot.orig_ids.get(i).copied().unwrap_or(i as u32);
        let pz = if snapshot.is_3d { pos[2] } else { 0.0 };
        let vz = if snapshot.is_3d { vel[2] } else { 0.0 };
        let fz = if snapshot.is_3d { frc[2] } else { 0.0 };

        writeln!(
            w,
            "{sp_name} {:.6} {:.6} {:.6} {:.6} {:.6} {:.6} {:.6} {:.6} {:.6} {oid}",
            pos[0], pos[1], pz, vel[0], vel[1], vz, frc[0], frc[1], fz
        )?;
    }

    w.flush()?;
    Ok(())
}

/// Writes thermodynamic time-series history to a CSV file.
pub fn write_thermo_csv(path: &Path, history: &ThermoHistory) -> Result<()> {
    write_thermo_csv_with_header(path, history, None)
}

/// Writes per-particle DBSCAN cluster assignments (`orig_id,cluster_id,cluster_size`) to CSV.
pub fn write_clusters_csv(path: &Path, result: &ClusterResult) -> Result<()> {
    write_clusters_csv_with_header(path, result, None)
}

/// Writes an arbitrary JSON summary report cleanly formatted to `path`.
pub fn write_summary_json(path: &Path, summary: &serde_json::Value) -> Result<()> {
    ensure_parent_dir(path)?;
    let file =
        File::create(path).with_context(|| format!("failed to create {}", path.display()))?;
    let mut w = BufWriter::new(file);
    serde_json::to_writer_pretty(&mut w, summary)?;
    writeln!(w)?;
    w.flush()?;
    Ok(())
}

/// Writes thermodynamic time-series history to a CSV file with an optional `#` comment header.
pub fn write_thermo_csv_with_header(
    path: &Path,
    history: &ThermoHistory,
    comment_header: Option<&str>,
) -> Result<()> {
    ensure_parent_dir(path)?;
    let file =
        File::create(path).with_context(|| format!("failed to create {}", path.display()))?;
    let mut w = BufWriter::new(file);
    write_optional_comment_header(&mut w, comment_header)?;

    let max_sp = history
        .points()
        .iter()
        .map(|p| p.per_species_msqv.len())
        .max()
        .unwrap_or(0);

    write!(
        w,
        "step,time,kinetic_energy,potential_energy,total_energy,temperature,msqv,pressure"
    )?;
    for s in 0..max_sp {
        write!(w, ",species_{s}_msqv")?;
    }
    writeln!(w)?;

    for pt in history.points() {
        write!(
            w,
            "{},{:.8},{:.6},{:.6},{:.6},{:.6},{:.6},{:.6}",
            pt.step,
            pt.time,
            pt.kinetic_energy,
            pt.potential_energy,
            pt.total_energy,
            pt.temperature,
            pt.msqv,
            pt.pressure
        )?;
        for s in 0..max_sp {
            let v = pt.per_species_msqv.get(s).copied().unwrap_or(0.0);
            write!(w, ",{v:.6}")?;
        }
        writeln!(w)?;
    }

    w.flush()?;
    Ok(())
}

/// Writes per-particle DBSCAN cluster assignments (`orig_id,cluster_id,cluster_size`) with an optional `#` comment header.
pub fn write_clusters_csv_with_header(
    path: &Path,
    result: &ClusterResult,
    comment_header: Option<&str>,
) -> Result<()> {
    ensure_parent_dir(path)?;
    let file =
        File::create(path).with_context(|| format!("failed to create {}", path.display()))?;
    let mut w = BufWriter::new(file);
    write_optional_comment_header(&mut w, comment_header)?;

    writeln!(w, "orig_id,cluster_id,cluster_size")?;
    for (orig_id, &cluster_id) in result.assignments_by_orig_id.iter().enumerate() {
        let size = if cluster_id >= 0 {
            result.sizes.get(cluster_id as usize).copied().unwrap_or(0)
        } else {
            0
        };
        writeln!(w, "{orig_id},{cluster_id},{size}")?;
    }

    w.flush()?;
    Ok(())
}

/// Writes speed distribution histogram and theoretical Maxwell-Boltzmann curve to CSV.
pub fn write_velocity_histogram_csv(path: &Path, hist: &VelocityHistogram) -> Result<()> {
    write_velocity_histogram_csv_with_header(path, hist, None)
}

/// Writes speed distribution histogram to CSV with an optional `#` comment header.
pub fn write_velocity_histogram_csv_with_header(
    path: &Path,
    hist: &VelocityHistogram,
    comment_header: Option<&str>,
) -> Result<()> {
    ensure_parent_dir(path)?;
    let file =
        File::create(path).with_context(|| format!("failed to create {}", path.display()))?;
    let mut w = BufWriter::new(file);
    write_optional_comment_header(&mut w, comment_header)?;

    writeln!(w, "speed,density,maxwell_boltzmann")?;
    let n = hist
        .bin_centers
        .len()
        .min(hist.densities.len())
        .min(hist.maxwell_boltzmann.len());
    for i in 0..n {
        writeln!(
            w,
            "{:.6},{:.6},{:.6}",
            hist.bin_centers[i], hist.densities[i], hist.maxwell_boltzmann[i]
        )?;
    }

    w.flush()?;
    Ok(())
}

/// Writes total and per-pair radial distribution functions `g(r)` to CSV.
pub fn write_rdf_csv(path: &Path, rdf: &RdfResult) -> Result<()> {
    write_rdf_csv_with_header(path, rdf, None)
}

/// Writes total and per-pair radial distribution functions `g(r)` to CSV with an optional `#` comment header.
pub fn write_rdf_csv_with_header(
    path: &Path,
    rdf: &RdfResult,
    comment_header: Option<&str>,
) -> Result<()> {
    ensure_parent_dir(path)?;
    let file =
        File::create(path).with_context(|| format!("failed to create {}", path.display()))?;
    let mut w = BufWriter::new(file);
    write_optional_comment_header(&mut w, comment_header)?;

    write!(w, "r,total_gr")?;
    for (label, _) in &rdf.pair_gr {
        write!(w, ",pair_{}", sanitize_csv_col(label))?;
    }
    writeln!(w)?;

    let n = rdf.r_bins.len().min(rdf.total_gr.len());
    for i in 0..n {
        write!(w, "{:.6},{:.6}", rdf.r_bins[i], rdf.total_gr[i])?;
        for (_, vals) in &rdf.pair_gr {
            let v = vals.get(i).copied().unwrap_or(0.0);
            write!(w, ",{v:.6}")?;
        }
        writeln!(w)?;
    }

    w.flush()?;
    Ok(())
}

/// Writes static structure factor `S(q)` curve to CSV.
pub fn write_structure_factor_csv(path: &Path, sq: &StructureFactor) -> Result<()> {
    write_structure_factor_csv_with_header(path, sq, None)
}

/// Writes static structure factor `S(q)` curve to CSV with an optional `#` comment header.
pub fn write_structure_factor_csv_with_header(
    path: &Path,
    sq: &StructureFactor,
    comment_header: Option<&str>,
) -> Result<()> {
    ensure_parent_dir(path)?;
    let file =
        File::create(path).with_context(|| format!("failed to create {}", path.display()))?;
    let mut w = BufWriter::new(file);
    write_optional_comment_header(&mut w, comment_header)?;

    writeln!(w, "q,s_q")?;
    let n = sq.q.len().min(sq.s.len());
    for i in 0..n {
        writeln!(w, "{:.6},{:.6}", sq.q[i], sq.s[i])?;
    }

    w.flush()?;
    Ok(())
}

/// Writes mean-squared displacement time series to CSV.
pub fn write_msd_csv(path: &Path, msd: &[MsdPoint]) -> Result<()> {
    write_msd_csv_with_header(path, msd, None)
}

/// Writes mean-squared displacement time series to CSV with an optional `#` comment header.
pub fn write_msd_csv_with_header(
    path: &Path,
    msd: &[MsdPoint],
    comment_header: Option<&str>,
) -> Result<()> {
    ensure_parent_dir(path)?;
    let file =
        File::create(path).with_context(|| format!("failed to create {}", path.display()))?;
    let mut w = BufWriter::new(file);
    write_optional_comment_header(&mut w, comment_header)?;

    writeln!(w, "time,msd,diffusion_coeff")?;
    for pt in msd {
        writeln!(w, "{:.8},{:.6},{:.6}", pt.time, pt.msd, pt.diffusion_coeff)?;
    }

    w.flush()?;
    Ok(())
}

/// Writes global order parameter history (`time,order_parameter`) to CSV.
pub fn write_order_history_csv(path: &Path, order_history: &[[f64; 2]]) -> Result<()> {
    write_order_history_csv_with_header(path, order_history, None)
}

/// Writes global order parameter history to CSV with an optional `#` comment header.
pub fn write_order_history_csv_with_header(
    path: &Path,
    order_history: &[[f64; 2]],
    comment_header: Option<&str>,
) -> Result<()> {
    ensure_parent_dir(path)?;
    let file =
        File::create(path).with_context(|| format!("failed to create {}", path.display()))?;
    let mut w = BufWriter::new(file);
    write_optional_comment_header(&mut w, comment_header)?;

    writeln!(w, "time,order_parameter")?;
    for &[t, val] in order_history {
        writeln!(w, "{t:.8},{val:.6}")?;
    }

    w.flush()?;
    Ok(())
}

/// Writes slab density profile along the configured axis to CSV.
pub fn write_density_profile_csv(path: &Path, profile: &DensityProfile) -> Result<()> {
    write_density_profile_csv_with_header(path, profile, None)
}

/// Writes slab density profile to CSV with an optional `#` comment header.
pub fn write_density_profile_csv_with_header(
    path: &Path,
    profile: &DensityProfile,
    comment_header: Option<&str>,
) -> Result<()> {
    ensure_parent_dir(path)?;
    let file =
        File::create(path).with_context(|| format!("failed to create {}", path.display()))?;
    let mut w = BufWriter::new(file);
    write_optional_comment_header(&mut w, comment_header)?;

    write!(w, "coord,total_density")?;
    for (name, _) in &profile.per_species {
        write!(w, ",species_{}", sanitize_csv_col(name))?;
    }
    writeln!(w)?;

    let n = profile.centers.len().min(profile.total.len());
    for i in 0..n {
        write!(w, "{:.6},{:.6}", profile.centers[i], profile.total[i])?;
        for (_, vals) in &profile.per_species {
            let v = vals.get(i).copied().unwrap_or(0.0);
            write!(w, ",{v:.6}")?;
        }
        writeln!(w)?;
    }

    w.flush()?;
    Ok(())
}
