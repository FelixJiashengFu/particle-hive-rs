use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::Path;

use anyhow::{bail, Context, Result};
use hive_core::{BoundaryMode, ParticleSnapshot, SimulationConfig};

use crate::clustering::ClusterResult;
use crate::thermo::ThermoHistory;

const OPTIONAL_SUMMARY_NULL_KEYS: &[&str] = &[
    "wall_seconds",
    "clusters",
    "thermo",
    "cv_per_particle",
    "drift_err",
    "diffusion",
    "alpha",
    "rdf_shells",
    "first_min_r",
    "coordination",
    "structure_factor_peak",
];

fn ensure_finite_f32(val: f32, context: &str) -> Result<()> {
    if !val.is_finite() {
        bail!("non-finite value ({val}) in {context}");
    }
    Ok(())
}

fn ensure_finite_f64(val: f64, context: &str) -> Result<()> {
    if !val.is_finite() {
        bail!("non-finite value ({val}) in {context}");
    }
    Ok(())
}

fn validate_json_value(val: &serde_json::Value, path: &str, key: Option<&str>) -> Result<()> {
    match val {
        serde_json::Value::Null => {
            if let Some(k) = key {
                if OPTIONAL_SUMMARY_NULL_KEYS.contains(&k) {
                    return Ok(());
                }
            }
            bail!(
                "cannot export summary JSON: unexpected null value at '{path}' (possible non-finite float)"
            );
        }
        serde_json::Value::Number(num) => {
            if num.as_f64().is_none_or(|v| !v.is_finite()) {
                bail!("cannot export summary JSON: non-finite number at '{path}'");
            }
            Ok(())
        }
        serde_json::Value::Array(items) => {
            for (idx, item) in items.iter().enumerate() {
                validate_json_value(item, &format!("{path}[{idx}]"), None)?;
            }
            Ok(())
        }
        serde_json::Value::Object(map) => {
            for (k, v) in map {
                let child_path = if path.is_empty() {
                    k.clone()
                } else {
                    format!("{path}.{k}")
                };
                validate_json_value(v, &child_path, Some(k.as_str()))?;
            }
            Ok(())
        }
        serde_json::Value::Bool(_) | serde_json::Value::String(_) => Ok(()),
    }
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
    let n = snapshot.len();
    ensure_finite_f64(snapshot.sim_time, "Extended XYZ snapshot.sim_time")?;
    ensure_finite_f32(snapshot.box_size[0], "Extended XYZ snapshot.box_size[0]")?;
    ensure_finite_f32(snapshot.box_size[1], "Extended XYZ snapshot.box_size[1]")?;
    if snapshot.is_3d {
        ensure_finite_f32(snapshot.box_size[2], "Extended XYZ snapshot.box_size[2]")?;
    }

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
    ensure_finite_f32(lx, "Extended XYZ lattice lx")?;
    ensure_finite_f32(ly, "Extended XYZ lattice ly")?;
    ensure_finite_f32(lz, "Extended XYZ lattice lz")?;

    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|&i| snapshot.orig_ids.get(i).copied().unwrap_or(i as u32));

    for &i in &order {
        let pos = snapshot.positions[i];
        let vel = snapshot.velocities.get(i).copied().unwrap_or([0.0; 3]);
        let frc = snapshot.forces.get(i).copied().unwrap_or([0.0; 3]);
        let oid = snapshot.orig_ids.get(i).copied().unwrap_or(i as u32);
        let pz = if snapshot.is_3d { pos[2] } else { 0.0 };
        let vz = if snapshot.is_3d { vel[2] } else { 0.0 };
        let fz = if snapshot.is_3d { frc[2] } else { 0.0 };
        for (name, v) in [
            ("pos.x", pos[0]),
            ("pos.y", pos[1]),
            ("pos.z", pz),
            ("vel.x", vel[0]),
            ("vel.y", vel[1]),
            ("vel.z", vz),
            ("force.x", frc[0]),
            ("force.y", frc[1]),
            ("force.z", fz),
        ] {
            if !v.is_finite() {
                bail!(
                    "cannot export Extended XYZ: non-finite {name} ({v}) for particle orig_id={oid}"
                );
            }
        }
    }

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

    writeln!(w, "{n}")?;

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
    for (idx, pt) in history.points().iter().enumerate() {
        if !pt.time.is_finite() {
            bail!(
                "cannot export thermo CSV: non-finite time ({}) at sample {idx} (step {})",
                pt.time,
                pt.step
            );
        }
        for (name, v) in [
            ("kinetic_energy", pt.kinetic_energy),
            ("potential_energy", pt.potential_energy),
            ("total_energy", pt.total_energy),
            ("temperature", pt.temperature),
            ("msqv", pt.msqv),
            ("pressure", pt.pressure),
        ] {
            if !v.is_finite() {
                bail!(
                    "cannot export thermo CSV: non-finite {name} ({v}) at sample {idx} (step {})",
                    pt.step
                );
            }
        }
        for (s, &v) in pt.per_species_msqv.iter().enumerate() {
            if !v.is_finite() {
                bail!(
                    "cannot export thermo CSV: non-finite species_{s}_msqv ({v}) at sample {idx} (step {})",
                    pt.step
                );
            }
        }
    }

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
    validate_json_value(summary, "", None)?;
    ensure_parent_dir(path)?;
    let file =
        File::create(path).with_context(|| format!("failed to create {}", path.display()))?;
    let mut w = BufWriter::new(file);
    serde_json::to_writer_pretty(&mut w, summary)?;
    writeln!(w)?;
    w.flush()?;
    Ok(())
}
