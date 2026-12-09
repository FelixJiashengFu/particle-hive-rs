//! Parses and validates every WGSL shader with naga, the shader compiler inside wgpu. Runs on
//! CPU only, so CI catches a broken shader without a GPU adapter.

use std::path::{Path, PathBuf};

fn shader_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src/shaders")
}

fn validate(path: &Path) -> Result<(), String> {
    let raw_source = std::fs::read_to_string(path).map_err(|e| format!("read: {e}"))?;
    let file_name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
    let source = hive_gpu::compute::compose_compute_shader(file_name, &raw_source);
    let module = naga::front::wgsl::parse_str(&source)
        .map_err(|e| e.emit_to_string_with_path(&source, &path.display().to_string()))?;
    let mut validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::default(),
    );
    validator
        .validate(&module)
        .map_err(|e| e.emit_to_string_with_path(&source, &path.display().to_string()))?;
    Ok(())
}

#[test]
fn every_wgsl_shader_parses_and_validates() {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(shader_dir())
        .expect("shader dir")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "wgsl"))
        .collect();
    paths.sort();
    assert!(
        paths.len() >= 16,
        "expected all shaders including common_physics.wgsl, found {}",
        paths.len()
    );
    let failures: Vec<String> = paths
        .iter()
        .filter_map(|p| validate(p).err().map(|e| format!("{}:\n{e}", p.display())))
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

#[test]
fn shared_rng_helpers_and_numeric_guards_exist_only_in_common_physics() {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(shader_dir())
        .expect("shader dir")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "wgsl"))
        .collect();
    paths.sort();

    for path in &paths {
        let file_name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let source = std::fs::read_to_string(path).expect("read shader");
        let is_common = file_name == "common_physics.wgsl";
        for needle in ["fn pcg_hash(", "fn rand_f32(", "fn rand_normal2("] {
            if is_common {
                assert!(
                    source.contains(needle),
                    "common_physics.wgsl must define `{needle}`"
                );
            } else {
                assert!(
                    !source.contains(needle),
                    "{file_name} must not duplicate `{needle}` (use common_physics.wgsl)"
                );
            }
        }
    }

    // Verify numeric guard constants in common_physics.wgsl stay aligned with hive_core::potentials
    let common = hive_gpu::compute::COMMON_PHYSICS_WGSL;
    assert!(common.contains("const R_SAFE_MIN: f32 = 1e-4;"));
    assert_eq!(hive_core::potentials::R_SAFE_MIN, 1e-4);
    assert!(common.contains("const SIGMA_RATIO_MAX: f32 = 20.0;"));
    assert_eq!(hive_core::potentials::SIGMA_RATIO_MAX, 20.0);
    assert!(common.contains("const MIE_RATIO_MIN: f32 = 1e-6;"));
    assert_eq!(hive_core::potentials::MIE_RATIO_MIN, 1e-6);
    assert!(common.contains("const EXP_CLAMP_MIN: f32 = -60.0;"));
    assert_eq!(hive_core::potentials::EXP_CLAMP_MIN, -60.0);
    assert!(common.contains("const EXP_CLAMP_MAX: f32 = 60.0;"));
    assert_eq!(hive_core::potentials::EXP_CLAMP_MAX, 60.0);
    assert!(common.contains("const EXP_REPULSIVE_MAX: f32 = 30.0;"));
    assert_eq!(hive_core::potentials::EXP_REPULSIVE_MAX, 30.0);
    assert!(common.contains("const TERSOFF_BZ_MIN: f32 = 1e-12;"));
    assert_eq!(hive_core::potentials::TERSOFF_BZ_MIN, 1e-12);
    assert!(common.contains("const SW_S_MIN: f32 = 1e-4;"));
    assert_eq!(hive_core::potentials::SW_S_MIN, 1e-4);
    assert!(common.contains("const SW_DENOM_EPS: f32 = -1e-3;"));
    assert_eq!(hive_core::potentials::SW_DENOM_EPS, -1e-3);
    assert!(common.contains("const SOFT_WALL_CLAMP_EPS: f32 = 1e-4;"));
    assert_eq!(hive_core::potentials::SOFT_WALL_CLAMP_EPS, 1e-4);
}

#[test]
fn glass_shader_declares_the_entry_points_the_compositor_uses() {
    let source = std::fs::read_to_string(shader_dir().join("glass.wgsl")).unwrap();
    let module = naga::front::wgsl::parse_str(&source).unwrap();
    let names: Vec<&str> = module
        .entry_points
        .iter()
        .map(|e| e.name.as_str())
        .collect();
    assert!(
        names.contains(&"vs_main") && names.contains(&"fs_main"),
        "{names:?}"
    );
    // The shape array length in WGSL must match the Rust constant.
    assert!(source.contains(&format!(
        "const MAX_SHAPES: u32 = {}u;",
        hive_gpu::MAX_GLASS_SHAPES
    )));
}
