//! Parses and validates every WGSL shader with naga, the shader compiler inside wgpu. Runs on
//! CPU only, so CI catches a broken shader without a GPU adapter.

use std::path::{Path, PathBuf};

fn shader_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src/shaders")
}

fn validate(path: &Path) -> Result<(), String> {
    let source = std::fs::read_to_string(path).map_err(|e| format!("read: {e}"))?;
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
        paths.len() >= 15,
        "expected all shaders, found {}",
        paths.len()
    );
    let failures: Vec<String> = paths
        .iter()
        .filter_map(|p| validate(p).err().map(|e| format!("{}:\n{e}", p.display())))
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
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

#[test]
fn visual_uniforms_gpu_layout_matches_all_wgsl_shaders() {
    use hive_gpu::VisualUniformsGpu;

    let rust_size = std::mem::size_of::<VisualUniformsGpu>();
    assert_eq!(
        rust_size, 144,
        "VisualUniformsGpu must be 9 * 16 = 144 bytes"
    );
    assert_eq!(
        rust_size % 16,
        0,
        "VisualUniformsGpu must be 16-byte aligned"
    );

    let expected_members: [(&str, u32); 9] = [
        (
            "modes",
            std::mem::offset_of!(VisualUniformsGpu, modes) as u32,
        ),
        (
            "select_meta",
            std::mem::offset_of!(VisualUniformsGpu, select_meta) as u32,
        ),
        (
            "range_params",
            std::mem::offset_of!(VisualUniformsGpu, range_params) as u32,
        ),
        (
            "lighting",
            std::mem::offset_of!(VisualUniformsGpu, lighting) as u32,
        ),
        (
            "bg_color",
            std::mem::offset_of!(VisualUniformsGpu, bg_color) as u32,
        ),
        (
            "filter_meta",
            std::mem::offset_of!(VisualUniformsGpu, filter_meta) as u32,
        ),
        (
            "filter_bounds",
            std::mem::offset_of!(VisualUniformsGpu, filter_bounds) as u32,
        ),
        (
            "slab_min",
            std::mem::offset_of!(VisualUniformsGpu, slab_min) as u32,
        ),
        (
            "slab_max",
            std::mem::offset_of!(VisualUniformsGpu, slab_max) as u32,
        ),
    ];

    for shader_name in [
        "impostor_sphere.wgsl",
        "color_and_bonds.wgsl",
        "extract_bonds.wgsl",
        "bonds.wgsl",
    ] {
        let path = shader_dir().join(shader_name);
        let source = std::fs::read_to_string(&path).expect("read shader");
        let module = naga::front::wgsl::parse_str(&source).expect("parse shader");
        let (_, ty) = module
            .types
            .iter()
            .find(|(_, t)| t.name.as_deref() == Some("VisualUniformsGpu"))
            .unwrap_or_else(|| panic!("{shader_name} missing VisualUniformsGpu"));
        match &ty.inner {
            naga::TypeInner::Struct { members, span } => {
                assert_eq!(
                    *span as usize, rust_size,
                    "{shader_name}: WGSL span ({span}) != Rust size ({rust_size})"
                );
                assert_eq!(
                    members.len(),
                    expected_members.len(),
                    "{shader_name}: member count mismatch"
                );
                for (m, (name, offset)) in members.iter().zip(expected_members.iter()) {
                    assert_eq!(
                        m.name.as_deref(),
                        Some(*name),
                        "{shader_name}: member name mismatch"
                    );
                    assert_eq!(
                        m.offset, *offset,
                        "{shader_name}: member {name} offset mismatch"
                    );
                }
            }
            other => panic!("{shader_name}: expected struct, got {other:?}"),
        }
    }
}
