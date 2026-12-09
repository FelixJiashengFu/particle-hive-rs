use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::Path;

use anyhow::{bail, Context, Result};
use hive_core::{BoundaryMode, ParticleSnapshot, SimulationConfig};

use crate::clustering::ClusterResult;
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

fn write_extended_xyz_frame<W: Write>(
    w: &mut W,
    snapshot: &ParticleSnapshot,
    config: &SimulationConfig,
) -> Result<()> {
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
    write_extended_xyz_frame(&mut w, snapshot, config)?;
    w.flush()?;
    Ok(())
}

/// Writes a sequence of snapshots as a multi-frame OVITO-compatible Extended XYZ trajectory.
pub fn write_extended_xyz_trajectory(
    path: &Path,
    snapshots: &[ParticleSnapshot],
    config: &SimulationConfig,
) -> Result<()> {
    if snapshots.is_empty() {
        bail!("cannot export an empty trajectory");
    }
    ensure_parent_dir(path)?;
    let file =
        File::create(path).with_context(|| format!("failed to create {}", path.display()))?;
    let mut w = BufWriter::new(file);
    for snapshot in snapshots {
        write_extended_xyz_frame(&mut w, snapshot, config)?;
    }
    w.flush()?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PropKind {
    Species,
    Pos,
    Velo,
    Force,
    Id,
    PotentialEnergy,
    Other,
}

#[derive(Debug, Clone, Copy)]
struct PropSpec {
    kind: PropKind,
    cols: usize,
}

/// Tokenizes an Extended XYZ comment/header line into `(key, value)` pairs, handling quoted values.
fn parse_extxyz_header_kv(line: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i < len {
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len {
            break;
        }
        let key_start = i;
        while i < len && bytes[i] != b'=' && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let key = line[key_start..i].to_string();
        if i >= len || bytes[i] != b'=' {
            continue;
        }
        i += 1; // skip '='
        if i >= len {
            out.push((key, String::new()));
            break;
        }
        let val = if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            i += 1;
            let val_start = i;
            while i < len && bytes[i] != quote {
                i += 1;
            }
            let v = line[val_start..i].to_string();
            if i < len && bytes[i] == quote {
                i += 1;
            }
            v
        } else {
            let val_start = i;
            while i < len && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            line[val_start..i].to_string()
        };
        out.push((key, val));
    }
    out
}

fn parse_properties_spec(raw: &str) -> Result<Vec<PropSpec>> {
    let parts: Vec<&str> = raw.split(':').collect();
    let (chunks, remainder) = parts.as_chunks::<3>();
    if parts.is_empty() || !remainder.is_empty() {
        bail!("invalid Extended XYZ Properties descriptor `{raw}`");
    }
    let mut specs = Vec::with_capacity(chunks.len());
    for chunk in chunks {
        let name = chunk[0].to_ascii_lowercase();
        let cols: usize = chunk[2]
            .parse()
            .with_context(|| format!("invalid column count `{}` in Properties", chunk[2]))?;
        if cols == 0 {
            bail!("zero column count for property `{}`", chunk[0]);
        }
        let kind = match name.as_str() {
            "species" | "element" | "type" => PropKind::Species,
            "pos" | "position" | "positions" => {
                if cols != 3 {
                    bail!("expected 3 columns for `{}` property, got {cols}", chunk[0]);
                }
                PropKind::Pos
            }
            "velo" | "vel" | "velocity" | "velocities" => {
                if cols != 3 {
                    bail!("expected 3 columns for `{}` property, got {cols}", chunk[0]);
                }
                PropKind::Velo
            }
            "force" | "forces" => {
                if cols != 3 {
                    bail!("expected 3 columns for `{}` property, got {cols}", chunk[0]);
                }
                PropKind::Force
            }
            "id" | "orig_id" => PropKind::Id,
            "pe" | "potential_energy" | "energy" => PropKind::PotentialEnergy,
            _ => PropKind::Other,
        };
        specs.push(PropSpec { kind, cols });
    }
    Ok(specs)
}

fn parse_f32_finite(tok: &str, field: &str, line_no: usize) -> Result<f32> {
    let v: f32 = tok
        .parse()
        .with_context(|| format!("line {line_no}: invalid float for {field}: `{tok}`"))?;
    if !v.is_finite() {
        bail!("line {line_no}: non-finite float for {field}: `{tok}`");
    }
    Ok(v)
}

fn parse_pbc_token(tok: &str) -> Option<bool> {
    match tok.to_ascii_lowercase().as_str() {
        "t" | "true" | "1" => Some(true),
        "f" | "false" | "0" => Some(false),
        _ => None,
    }
}

/// Reads a multi-frame Extended XYZ trajectory from a `BufRead` stream into `Vec<ParticleSnapshot>`.
pub fn read_extended_xyz_from_reader<R: BufRead>(mut reader: R) -> Result<Vec<ParticleSnapshot>> {
    let mut frames = Vec::new();
    let mut species_map: HashMap<String, u32> = HashMap::new();
    let mut species_names: Vec<String> = Vec::new();
    let mut line_buf = String::new();
    let mut line_no = 0usize;

    loop {
        // 1. Read particle count line, skipping blank lines between frames.
        let count_line = loop {
            line_buf.clear();
            let nread = reader.read_line(&mut line_buf)?;
            if nread == 0 {
                break None;
            }
            line_no += 1;
            let trimmed = line_buf.trim();
            if !trimmed.is_empty() {
                break Some(trimmed.to_string());
            }
        };

        let Some(count_str) = count_line else {
            break;
        };

        let n_particles: usize = count_str.parse().with_context(|| {
            format!("line {line_no}: expected particle count integer, got `{count_str}`")
        })?;

        // 2. Read comment / header line.
        line_buf.clear();
        let header_bytes = reader.read_line(&mut line_buf)?;
        if header_bytes == 0 {
            bail!(
                "frame {}: unexpected EOF while reading header line after particle count {n_particles}",
                frames.len() + 1
            );
        }
        line_no += 1;
        let header_line = line_buf.trim().to_string();
        let kvs = parse_extxyz_header_kv(&header_line);

        let mut lattice: Option<[f32; 3]> = None;
        let mut pbc_flags: Option<[bool; 3]> = None;
        let mut step_val: Option<u64> = None;
        let mut time_val: Option<f64> = None;
        let mut props: Option<Vec<PropSpec>> = None;

        for (k, v) in &kvs {
            match k.to_ascii_lowercase().as_str() {
                "lattice" => {
                    let nums: Vec<f32> = v
                        .split_whitespace()
                        .map(|t| t.parse::<f32>())
                        .collect::<std::result::Result<Vec<_>, _>>()
                        .with_context(|| format!("line {line_no}: invalid Lattice values `{v}`"))?;
                    if nums.len() != 9 || nums.iter().any(|x| !x.is_finite()) {
                        bail!(
                            "line {line_no}: Lattice must contain 9 finite numbers, got {}",
                            nums.len()
                        );
                    }
                    let lx = (nums[0] * nums[0] + nums[1] * nums[1] + nums[2] * nums[2]).sqrt();
                    let ly = (nums[3] * nums[3] + nums[4] * nums[4] + nums[5] * nums[5]).sqrt();
                    let lz = (nums[6] * nums[6] + nums[7] * nums[7] + nums[8] * nums[8]).sqrt();
                    lattice = Some([lx, ly, lz]);
                }
                "pbc" => {
                    let toks: Vec<&str> = v.split_whitespace().collect();
                    if toks.len() == 3 {
                        if let (Some(a), Some(b), Some(c)) = (
                            parse_pbc_token(toks[0]),
                            parse_pbc_token(toks[1]),
                            parse_pbc_token(toks[2]),
                        ) {
                            pbc_flags = Some([a, b, c]);
                        }
                    }
                }
                "step" => {
                    if let Ok(s) = v.parse::<u64>() {
                        step_val = Some(s);
                    }
                }
                "time" => {
                    if let Ok(t) = v.parse::<f64>() {
                        if t.is_finite() {
                            time_val = Some(t);
                        }
                    }
                }
                "properties" => {
                    props = Some(parse_properties_spec(v)?);
                }
                _ => {}
            }
        }

        let prop_specs = props.unwrap_or_else(|| {
            vec![
                PropSpec {
                    kind: PropKind::Species,
                    cols: 1,
                },
                PropSpec {
                    kind: PropKind::Pos,
                    cols: 3,
                },
            ]
        });
        let required_cols: usize = prop_specs.iter().map(|s| s.cols).sum();

        let mut positions = Vec::with_capacity(n_particles);
        let mut velocities = Vec::with_capacity(n_particles);
        let mut forces = Vec::with_capacity(n_particles);
        let mut potential_energies = Vec::with_capacity(n_particles);
        let mut types = Vec::with_capacity(n_particles);
        let mut orig_ids = Vec::with_capacity(n_particles);
        let mut has_nonzero_z = false;

        for idx in 0..n_particles {
            line_buf.clear();
            let nread = reader.read_line(&mut line_buf)?;
            if nread == 0 {
                bail!(
                    "frame {}: truncated trajectory (expected {n_particles} particles, got {idx})",
                    frames.len() + 1
                );
            }
            line_no += 1;
            let tokens: Vec<&str> = line_buf.split_whitespace().collect();
            if tokens.len() < required_cols {
                bail!(
                    "line {line_no}: expected at least {required_cols} columns, got {}",
                    tokens.len()
                );
            }

            let mut col = 0usize;
            let mut sp_id = 0u32;
            let mut pos = [0.0f32; 3];
            let mut vel = [0.0f32; 3];
            let mut frc = [0.0f32; 3];
            let mut pe = 0.0f32;
            let mut oid = idx as u32;

            for spec in &prop_specs {
                match spec.kind {
                    PropKind::Species => {
                        let sp_name = tokens[col];
                        sp_id = if let Some(&existing) = species_map.get(sp_name) {
                            existing
                        } else {
                            let new_id = species_names.len() as u32;
                            species_names.push(sp_name.to_string());
                            species_map.insert(sp_name.to_string(), new_id);
                            new_id
                        };
                    }
                    PropKind::Pos => {
                        pos[0] = parse_f32_finite(tokens[col], "pos.x", line_no)?;
                        pos[1] = parse_f32_finite(tokens[col + 1], "pos.y", line_no)?;
                        pos[2] = parse_f32_finite(tokens[col + 2], "pos.z", line_no)?;
                        if pos[2].abs() > 1e-6 {
                            has_nonzero_z = true;
                        }
                    }
                    PropKind::Velo => {
                        vel[0] = parse_f32_finite(tokens[col], "velo.x", line_no)?;
                        vel[1] = parse_f32_finite(tokens[col + 1], "velo.y", line_no)?;
                        vel[2] = parse_f32_finite(tokens[col + 2], "velo.z", line_no)?;
                        if vel[2].abs() > 1e-6 {
                            has_nonzero_z = true;
                        }
                    }
                    PropKind::Force => {
                        frc[0] = parse_f32_finite(tokens[col], "force.x", line_no)?;
                        frc[1] = parse_f32_finite(tokens[col + 1], "force.y", line_no)?;
                        frc[2] = parse_f32_finite(tokens[col + 2], "force.z", line_no)?;
                    }
                    PropKind::Id => {
                        oid = tokens[col].parse::<u32>().with_context(|| {
                            format!("line {line_no}: invalid particle id `{}`", tokens[col])
                        })?;
                    }
                    PropKind::PotentialEnergy => {
                        pe = parse_f32_finite(tokens[col], "pe", line_no)?;
                    }
                    PropKind::Other => {}
                }
                col += spec.cols;
            }

            positions.push(pos);
            velocities.push(vel);
            forces.push(frc);
            potential_energies.push(pe);
            types.push(sp_id);
            orig_ids.push(oid);
        }

        let boundary = match pbc_flags {
            Some([true, _, _]) | Some([_, true, _]) => BoundaryMode::Periodic,
            _ => BoundaryMode::SoftWall,
        };

        let is_3d = match pbc_flags {
            Some([true, true, true]) => true,
            Some([true, true, false]) => false,
            _ => has_nonzero_z || lattice.is_some_and(|l| l[2] > 1.0 + 1e-4),
        };

        let box_size = if let Some(l) = lattice {
            [
                l[0].max(1e-3),
                l[1].max(1e-3),
                if is_3d { l[2].max(1e-3) } else { 0.0 },
            ]
        } else if !positions.is_empty() {
            let mut max_p = [10.0f32; 3];
            for p in &positions {
                max_p[0] = max_p[0].max(p[0].abs() + 2.0);
                max_p[1] = max_p[1].max(p[1].abs() + 2.0);
                max_p[2] = max_p[2].max(p[2].abs() + 2.0);
            }
            [max_p[0], max_p[1], if is_3d { max_p[2] } else { 0.0 }]
        } else {
            [100.0, 100.0, if is_3d { 100.0 } else { 0.0 }]
        };

        let unwrapped_positions = positions.clone();
        let step = step_val.unwrap_or(frames.len() as u64);
        let sim_time = time_val.unwrap_or(0.0);

        frames.push(ParticleSnapshot {
            positions,
            velocities,
            forces,
            potential_energies,
            unwrapped_positions,
            types,
            orig_ids,
            local_counts: vec![0.0; n_particles],
            cluster_ids: None,
            step,
            sim_time,
            box_size,
            is_3d,
            boundary,
            species_names: Vec::new(),
            species_masses: Vec::new(),
            species_radii: Vec::new(),
        });
    }

    if frames.is_empty() {
        bail!("Extended XYZ file contains no frames");
    }

    if species_names.is_empty() {
        species_names.push("A".to_string());
    }
    let num_species = species_names.len();
    let masses = vec![1.0f32; num_species];
    let radii = vec![1.5f32; num_species];
    for frame in &mut frames {
        frame.species_names = species_names.clone();
        frame.species_masses = masses.clone();
        frame.species_radii = radii.clone();
    }

    Ok(frames)
}

/// Reads a multi-frame OVITO-compatible Extended XYZ trajectory from `path`.
pub fn read_extended_xyz(path: &Path) -> Result<Vec<ParticleSnapshot>> {
    let file = File::open(path).with_context(|| format!("failed to open {}", path.display()))?;
    read_extended_xyz_from_reader(BufReader::new(file))
        .with_context(|| format!("failed to parse Extended XYZ file {}", path.display()))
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn sample_snapshot(
        step: u64,
        sim_time: f64,
        is_3d: bool,
        boundary: BoundaryMode,
    ) -> ParticleSnapshot {
        ParticleSnapshot {
            positions: vec![
                [1.25, 2.5, if is_3d { 3.75 } else { 0.0 }],
                [4.0, 5.5, if is_3d { 6.25 } else { 0.0 }],
            ],
            velocities: vec![
                [0.1, -0.2, if is_3d { 0.3 } else { 0.0 }],
                [-0.4, 0.5, if is_3d { -0.6 } else { 0.0 }],
            ],
            forces: vec![
                [1.0, -1.0, if is_3d { 0.5 } else { 0.0 }],
                [-1.0, 1.0, if is_3d { -0.5 } else { 0.0 }],
            ],
            potential_energies: vec![-0.5, -0.5],
            unwrapped_positions: vec![
                [1.25, 2.5, if is_3d { 3.75 } else { 0.0 }],
                [4.0, 5.5, if is_3d { 6.25 } else { 0.0 }],
            ],
            types: vec![0, 1],
            orig_ids: vec![10, 20],
            local_counts: vec![0.0, 0.0],
            cluster_ids: None,
            step,
            sim_time,
            box_size: [20.0, 25.0, if is_3d { 30.0 } else { 0.0 }],
            is_3d,
            boundary,
            species_names: vec!["Ar".to_string(), "Ne".to_string()],
            species_masses: vec![1.0, 1.0],
            species_radii: vec![1.5, 1.5],
        }
    }

    #[test]
    fn round_trip_multiframe_3d_periodic_trajectory() {
        let cfg = SimulationConfig::default();
        let f0 = sample_snapshot(0, 0.0, true, BoundaryMode::Periodic);
        let f1 = sample_snapshot(50, 0.125, true, BoundaryMode::Periodic);
        let tmp = std::env::temp_dir().join("hive_analytics_extxyz_rt_3d.xyz");
        write_extended_xyz_trajectory(&tmp, &[f0.clone(), f1.clone()], &cfg)
            .expect("write trajectory");

        let parsed = read_extended_xyz(&tmp).expect("read trajectory");
        let _ = fs::remove_file(&tmp);

        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].step, 0);
        assert!((parsed[0].sim_time - 0.0).abs() < 1e-6);
        assert_eq!(parsed[1].step, 50);
        assert!((parsed[1].sim_time - 0.125).abs() < 1e-6);
        assert!(parsed[0].is_3d);
        assert_eq!(parsed[0].boundary, BoundaryMode::Periodic);
        assert_eq!(parsed[0].box_size, [20.0, 25.0, 30.0]);
        assert_eq!(parsed[0].species_names, vec!["Ar", "Ne"]);
        assert_eq!(parsed[0].types, vec![0, 1]);
        assert_eq!(parsed[0].orig_ids, vec![10, 20]);
        for i in 0..2 {
            for k in 0..3 {
                assert!((parsed[0].positions[i][k] - f0.positions[i][k]).abs() < 1e-5);
                assert!((parsed[0].velocities[i][k] - f0.velocities[i][k]).abs() < 1e-5);
                assert!((parsed[0].forces[i][k] - f0.forces[i][k]).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn round_trip_2d_softwall_trajectory() {
        let cfg = SimulationConfig::default();
        let f0 = sample_snapshot(10, 0.02, false, BoundaryMode::SoftWall);
        let tmp = std::env::temp_dir().join("hive_analytics_extxyz_rt_2d.xyz");
        write_extended_xyz(&tmp, &f0, &cfg, false).expect("write 2d frame");

        let parsed = read_extended_xyz(&tmp).expect("read 2d frame");
        let _ = fs::remove_file(&tmp);

        assert_eq!(parsed.len(), 1);
        assert!(!parsed[0].is_3d);
        assert_eq!(parsed[0].boundary, BoundaryMode::SoftWall);
        assert_eq!(parsed[0].box_size, [20.0, 25.0, 0.0]);
    }

    #[test]
    fn missing_velocity_and_force_columns_default_to_zero() {
        let data = "\
2
Lattice=\"10 0 0 0 10 0 0 0 10\" pbc=\"T T T\" Properties=species:S:1:pos:R:3 Step=5 Time=0.5
O 1.0 2.0 3.0
H 4.0 5.0 6.0
";
        let frames = read_extended_xyz_from_reader(Cursor::new(data)).expect("parse minimal xyz");
        assert_eq!(frames.len(), 1);
        let f = &frames[0];
        assert_eq!(f.len(), 2);
        assert_eq!(f.step, 5);
        assert_eq!(f.velocities, vec![[0.0; 3], [0.0; 3]]);
        assert_eq!(f.forces, vec![[0.0; 3], [0.0; 3]]);
        assert_eq!(f.orig_ids, vec![0, 1]);
        assert_eq!(f.species_names, vec!["O", "H"]);
    }

    #[test]
    fn rejects_truncated_or_malformed_xyz() {
        let truncated = "\
3
Lattice=\"10 0 0 0 10 0 0 0 10\" Properties=species:S:1:pos:R:3
A 1.0 2.0 3.0
A 4.0 5.0 6.0
";
        assert!(read_extended_xyz_from_reader(Cursor::new(truncated)).is_err());

        let bad_count = "not_a_number\nProperties=species:S:1:pos:R:3\n";
        assert!(read_extended_xyz_from_reader(Cursor::new(bad_count)).is_err());

        let empty = "   \n  \n";
        assert!(read_extended_xyz_from_reader(Cursor::new(empty)).is_err());

        let bad_float = "\
1
Properties=species:S:1:pos:R:3
A 1.0 NaN 3.0
";
        assert!(read_extended_xyz_from_reader(Cursor::new(bad_float)).is_err());
    }
}
