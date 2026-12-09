use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::Path;

use anyhow::{Context, Result};
use hive_core::{BoundaryMode, ParticleSnapshot, SimulationConfig};

use crate::clustering::ClusterResult;
use crate::synthesis::ResearchSynthesisReport;
use crate::thermo::ThermoHistory;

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
    ensure_parent_dir(path)?;
    let file =
        File::create(path).with_context(|| format!("failed to create {}", path.display()))?;
    let mut w = BufWriter::new(file);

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

/// Writes per-particle DBSCAN cluster assignments (`orig_id,cluster_id,cluster_size`) to CSV.
pub fn write_clusters_csv(path: &Path, result: &ClusterResult) -> Result<()> {
    ensure_parent_dir(path)?;
    let file =
        File::create(path).with_context(|| format!("failed to create {}", path.display()))?;
    let mut w = BufWriter::new(file);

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

/// Writes a typed, versioned [`ResearchSynthesisReport`] as pretty-printed JSON to `path`.
pub fn write_synthesis_json(path: &Path, report: &ResearchSynthesisReport) -> Result<()> {
    ensure_parent_dir(path)?;
    let file =
        File::create(path).with_context(|| format!("failed to create {}", path.display()))?;
    let mut w = BufWriter::new(file);
    serde_json::to_writer_pretty(&mut w, report)?;
    writeln!(w)?;
    w.flush()?;
    Ok(())
}

/// Writes a deterministic Markdown research report generated from [`ResearchSynthesisReport`] to `path`.
pub fn write_synthesis_markdown(path: &Path, report: &ResearchSynthesisReport) -> Result<()> {
    ensure_parent_dir(path)?;
    let file =
        File::create(path).with_context(|| format!("failed to create {}", path.display()))?;
    let mut w = BufWriter::new(file);
    w.write_all(report.to_markdown().as_bytes())?;
    w.flush()?;
    Ok(())
}
