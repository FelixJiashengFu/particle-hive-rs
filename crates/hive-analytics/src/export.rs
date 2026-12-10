use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::Path;

use anyhow::{bail, Context, Result};
use hive_core::{BoundaryMode, ParticleSnapshot, SimulationConfig};

use crate::clustering::ClusterResult;
use crate::msd::MsdPoint;
use crate::order::OrderMetrics;
use crate::rdf::RdfResult;
use crate::stats::{DensityProfile, StructureFactor};
use crate::thermo::ThermoHistory;
use crate::velocity::VelocityHistogram;

const OPTIONAL_SUMMARY_NULL_KEYS: &[&str] = &[
    "wall_seconds",
    "seed",
    "rel_delta",
    "z_score",
    "preset",
    "config",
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
    "omitted_reason",
    "non_canonical_reason",
    "config_path",
    "preset_id",
    "dbscan_species_filter",
    "drift_significant",
    "rows",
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
                // Runtime overrides are sparse by design: unset fields serialise as null.
                if OPTIONAL_SUMMARY_NULL_KEYS.contains(&k) || path.contains(".overrides.") {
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

/// Sanitizes a CSV column header by stripping quotes and replacing spaces/commas with `_`.
fn sanitize_csv_header(raw: &str, fallback: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for c in raw.trim().chars() {
        if c == '"' || c == '\'' {
            continue;
        } else if c.is_whitespace() || c == ',' {
            if !out.ends_with('_') {
                out.push('_');
            }
        } else {
            out.push(c);
        }
    }
    let trimmed = out.trim_matches('_');
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

/// Sanitizes an Extended XYZ token or property name to remove spaces, commas, quotes, and delimiters.
fn sanitize_xyz_token(raw: &str, fallback: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for c in raw.trim().chars() {
        if c == '"' || c == '\'' {
            continue;
        } else if c.is_whitespace() || c == ',' || c == ':' || c == '=' {
            if !out.ends_with('_') {
                out.push('_');
            }
        } else {
            out.push(c);
        }
    }
    let trimmed = out.trim_matches('_');
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

/// Writes an OVITO-compatible Extended XYZ frame (creating or appending when `append` is true).
///
/// Preserves the leading 5 columns (`species:S:1:pos:R:3:velo:R:3:force:R:3:id:I:1`) and appends
/// optional per-particle columns (`potential_energy`, `unwrapped_pos`, `local_count`, `cluster_id`,
/// and `psi4`/`psi6` in 2D or `q4`/`q6` in 3D) when present.
pub fn write_extended_xyz(
    path: &Path,
    snapshot: &ParticleSnapshot,
    config: &SimulationConfig,
    order: Option<&OrderMetrics>,
    clusters: Option<&ClusterResult>,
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

    let mut indices: Vec<usize> = (0..n).collect();
    indices.sort_by_key(|&i| snapshot.orig_ids.get(i).copied().unwrap_or(i as u32));

    for &i in &indices {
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

    let has_pe = n > 0 && snapshot.potential_energies.len() == n;
    let has_unwrapped = n > 0 && snapshot.unwrapped_positions.len() == n;
    let has_local_count = n > 0 && snapshot.local_counts.len() == n;
    let has_clusters = clusters.is_some()
        || (n > 0 && snapshot.cluster_ids.as_ref().is_some_and(|c| c.len() == n));
    let has_psi4 =
        !snapshot.is_3d && n > 0 && order.is_some_and(|o| o.per_particle_psi4.len() == n);
    let has_psi6 =
        !snapshot.is_3d && n > 0 && order.is_some_and(|o| o.per_particle_psi6.len() == n);
    let has_q4 = snapshot.is_3d && n > 0 && order.is_some_and(|o| o.per_particle_q4.len() == n);
    let has_q6 = snapshot.is_3d && n > 0 && order.is_some_and(|o| o.per_particle_q6.len() == n);

    let mut props = String::from("species:S:1:pos:R:3:velo:R:3:force:R:3:id:I:1");
    if has_pe {
        props.push_str(":potential_energy:R:1");
    }
    if has_unwrapped {
        props.push_str(":unwrapped_pos:R:3");
    }
    if has_local_count {
        props.push_str(":local_count:R:1");
    }
    if has_clusters {
        props.push_str(":cluster_id:I:1");
    }
    if has_psi4 {
        props.push_str(":psi4:R:1");
    }
    if has_psi6 {
        props.push_str(":psi6:R:1");
    }
    if has_q4 {
        props.push_str(":q4:R:1");
    }
    if has_q6 {
        props.push_str(":q6:R:1");
    }

    writeln!(
        w,
        "Lattice=\"{lx:.6} 0.0 0.0 0.0 {ly:.6} 0.0 0.0 0.0 {lz:.6}\" pbc=\"{pbc}\" Properties={props} Step={} Time={:.8}",
        snapshot.step, snapshot.sim_time
    )?;

    for &i in &indices {
        let type_id = snapshot.types.get(i).copied().unwrap_or(0) as usize;
        let raw_name = snapshot
            .species_names
            .get(type_id)
            .or_else(|| config.particles.get(type_id).map(|s| &s.name))
            .map(String::as_str)
            .unwrap_or("X");
        let fallback = format!("S{type_id}");
        let sp_name = sanitize_xyz_token(raw_name, &fallback);

        let pos = snapshot.positions[i];
        let vel = snapshot.velocities.get(i).copied().unwrap_or([0.0; 3]);
        let frc = snapshot.forces.get(i).copied().unwrap_or([0.0; 3]);
        let oid = snapshot.orig_ids.get(i).copied().unwrap_or(i as u32);
        let pz = if snapshot.is_3d { pos[2] } else { 0.0 };
        let vz = if snapshot.is_3d { vel[2] } else { 0.0 };
        let fz = if snapshot.is_3d { frc[2] } else { 0.0 };

        write!(
            w,
            "{sp_name} {:.6} {:.6} {:.6} {:.6} {:.6} {:.6} {:.6} {:.6} {:.6} {oid}",
            pos[0], pos[1], pz, vel[0], vel[1], vz, frc[0], frc[1], fz
        )?;

        if has_pe {
            write!(w, " {:.6}", snapshot.potential_energies[i])?;
        }
        if has_unwrapped {
            let up = snapshot.unwrapped_positions[i];
            let uz = if snapshot.is_3d { up[2] } else { 0.0 };
            write!(w, " {:.6} {:.6} {:.6}", up[0], up[1], uz)?;
        }
        if has_local_count {
            write!(w, " {:.6}", snapshot.local_counts[i])?;
        }
        if has_clusters {
            let cid = if let Some(cl) = clusters {
                cl.assignments_by_orig_id
                    .get(oid as usize)
                    .copied()
                    .unwrap_or(-1)
            } else if let Some(cids) = &snapshot.cluster_ids {
                let raw = cids[i];
                if raw == u32::MAX {
                    -1
                } else {
                    raw as i32
                }
            } else {
                -1
            };
            write!(w, " {cid}")?;
        }
        if let Some(ord) = order {
            if has_psi4 {
                write!(w, " {:.6}", ord.per_particle_psi4[i])?;
            }
            if has_psi6 {
                write!(w, " {:.6}", ord.per_particle_psi6[i])?;
            }
            if has_q4 {
                write!(w, " {:.6}", ord.per_particle_q4[i])?;
            }
            if has_q6 {
                write!(w, " {:.6}", ord.per_particle_q6[i])?;
            }
        }
        writeln!(w)?;
    }

    w.flush()?;
    Ok(())
}

/// Writes thermodynamic time-series history to a CSV file.
///
/// Per-species `<v^2>` columns use sanitized configured species names (`<name>_msqv`),
/// falling back to `species_{s}_msqv` when a name is missing or empty.
pub fn write_thermo_csv(
    path: &Path,
    history: &ThermoHistory,
    species_names: &[String],
) -> Result<()> {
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
        let fallback = format!("species_{s}");
        let name = species_names
            .get(s)
            .map(|raw| sanitize_csv_header(raw, &fallback))
            .unwrap_or(fallback);
        write!(w, ",{name}_msqv")?;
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

/// Writes speed distribution histogram and Maxwell-Boltzmann reference curve to CSV.
pub fn write_velocity_csv(path: &Path, hist: &VelocityHistogram) -> Result<()> {
    ensure_parent_dir(path)?;
    let file =
        File::create(path).with_context(|| format!("failed to create {}", path.display()))?;
    let mut w = BufWriter::new(file);

    writeln!(w, "speed_bin,density,maxwell_boltzmann")?;
    let rows = hist
        .bin_centers
        .len()
        .min(hist.densities.len())
        .min(hist.maxwell_boltzmann.len());
    for i in 0..rows {
        writeln!(
            w,
            "{:.6},{:.6},{:.6}",
            hist.bin_centers[i], hist.densities[i], hist.maxwell_boltzmann[i]
        )?;
    }

    w.flush()?;
    Ok(())
}

/// Writes total and per-species-pair radial distribution functions `g(r)` to CSV.
pub fn write_rdf_csv(path: &Path, rdf: &RdfResult) -> Result<()> {
    ensure_parent_dir(path)?;
    let file =
        File::create(path).with_context(|| format!("failed to create {}", path.display()))?;
    let mut w = BufWriter::new(file);

    write!(w, "r,total_gr")?;
    for (idx, (pair_name, _)) in rdf.pair_gr.iter().enumerate() {
        let fallback = format!("pair_{idx}");
        let header = sanitize_csv_header(pair_name, &fallback);
        write!(w, ",{header}")?;
    }
    writeln!(w)?;

    let rows = rdf.r_bins.len().min(rdf.total_gr.len());
    for i in 0..rows {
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

/// Writes mean-squared displacement and Einstein self-diffusion history to CSV.
pub fn write_msd_csv(path: &Path, history: &[MsdPoint]) -> Result<()> {
    ensure_parent_dir(path)?;
    let file =
        File::create(path).with_context(|| format!("failed to create {}", path.display()))?;
    let mut w = BufWriter::new(file);

    writeln!(w, "time,msd,diffusion_coeff")?;
    for pt in history {
        writeln!(w, "{:.8},{:.6},{:.6}", pt.time, pt.msd, pt.diffusion_coeff)?;
    }

    w.flush()?;
    Ok(())
}

/// Writes global order parameter time-series (`psi6` in 2D, `q6` in 3D) to CSV.
pub fn write_order_history_csv(path: &Path, history: &[[f64; 2]], is_3d: bool) -> Result<()> {
    ensure_parent_dir(path)?;
    let file =
        File::create(path).with_context(|| format!("failed to create {}", path.display()))?;
    let mut w = BufWriter::new(file);

    let col = if is_3d { "q6" } else { "psi6" };
    writeln!(w, "time,{col}")?;
    for &[t, val] in history {
        writeln!(w, "{t:.8},{val:.6}")?;
    }

    w.flush()?;
    Ok(())
}

/// Writes static structure factor `S(q)` to CSV.
pub fn write_structure_factor_csv(path: &Path, sq: &StructureFactor) -> Result<()> {
    ensure_parent_dir(path)?;
    let file =
        File::create(path).with_context(|| format!("failed to create {}", path.display()))?;
    let mut w = BufWriter::new(file);

    writeln!(w, "q,s_q")?;
    let rows = sq.q.len().min(sq.s.len());
    for i in 0..rows {
        writeln!(w, "{:.6},{:.6}", sq.q[i], sq.s[i])?;
    }

    w.flush()?;
    Ok(())
}

/// Writes slab density profile `rho(x)` (total and per-species) to CSV.
pub fn write_density_profile_csv(path: &Path, profile: &DensityProfile) -> Result<()> {
    ensure_parent_dir(path)?;
    let file =
        File::create(path).with_context(|| format!("failed to create {}", path.display()))?;
    let mut w = BufWriter::new(file);

    write!(w, "position,total_density")?;
    for (idx, (sp_name, _)) in profile.per_species.iter().enumerate() {
        let fallback = format!("species_{idx}");
        let header = sanitize_csv_header(sp_name, &fallback);
        write!(w, ",{header}")?;
    }
    writeln!(w)?;

    let rows = profile.centers.len().min(profile.total.len());
    for i in 0..rows {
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

/// Writes `header` as `#` comment lines at the top of `path`, in front of the existing contents.
fn prepend_comment_header(path: &Path, header: Option<&str>) -> Result<()> {
    let Some(header) = header else {
        return Ok(());
    };
    let body = std::fs::read_to_string(path)
        .with_context(|| format!("failed to re-read {}", path.display()))?;
    let mut out = String::with_capacity(body.len() + header.len() + 16);
    for line in header.lines() {
        if line.starts_with('#') {
            out.push_str(line);
        } else {
            out.push_str("# ");
            out.push_str(line);
        }
        out.push('\n');
    }
    out.push_str(&body);
    std::fs::write(path, out).with_context(|| format!("failed to write {}", path.display()))
}

/// Writes thermodynamic history CSV with an optional `#` comment header (provenance).
pub fn write_thermo_csv_with_header(
    path: &Path,
    history: &ThermoHistory,
    species_names: &[String],
    comment_header: Option<&str>,
) -> Result<()> {
    write_thermo_csv(path, history, species_names)?;
    prepend_comment_header(path, comment_header)
}

/// Writes the speed histogram CSV with an optional `#` comment header.
pub fn write_velocity_histogram_csv_with_header(
    path: &Path,
    hist: &VelocityHistogram,
    comment_header: Option<&str>,
) -> Result<()> {
    write_velocity_csv(path, hist)?;
    prepend_comment_header(path, comment_header)
}

/// Writes the RDF CSV with an optional `#` comment header.
pub fn write_rdf_csv_with_header(
    path: &Path,
    rdf: &RdfResult,
    comment_header: Option<&str>,
) -> Result<()> {
    write_rdf_csv(path, rdf)?;
    prepend_comment_header(path, comment_header)
}

/// Writes the structure-factor CSV with an optional `#` comment header.
pub fn write_structure_factor_csv_with_header(
    path: &Path,
    sq: &StructureFactor,
    comment_header: Option<&str>,
) -> Result<()> {
    write_structure_factor_csv(path, sq)?;
    prepend_comment_header(path, comment_header)
}

/// Writes the MSD CSV with an optional `#` comment header.
pub fn write_msd_csv_with_header(
    path: &Path,
    history: &[MsdPoint],
    comment_header: Option<&str>,
) -> Result<()> {
    write_msd_csv(path, history)?;
    prepend_comment_header(path, comment_header)
}

/// Writes the global order-parameter history CSV with an optional `#` comment header.
pub fn write_order_history_csv_with_header(
    path: &Path,
    history: &[[f64; 2]],
    is_3d: bool,
    comment_header: Option<&str>,
) -> Result<()> {
    write_order_history_csv(path, history, is_3d)?;
    prepend_comment_header(path, comment_header)
}

/// Writes the density-profile CSV with an optional `#` comment header.
pub fn write_density_profile_csv_with_header(
    path: &Path,
    profile: &DensityProfile,
    comment_header: Option<&str>,
) -> Result<()> {
    write_density_profile_csv(path, profile)?;
    prepend_comment_header(path, comment_header)
}

/// Writes the per-particle cluster CSV with an optional `#` comment header.
pub fn write_clusters_csv_with_header(
    path: &Path,
    result: &ClusterResult,
    comment_header: Option<&str>,
) -> Result<()> {
    write_clusters_csv(path, result)?;
    prepend_comment_header(path, comment_header)
}
