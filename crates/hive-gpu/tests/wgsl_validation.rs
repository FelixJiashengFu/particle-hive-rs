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
fn reactions_shader_clamps_rxn_count_to_storage_buffer_length() {
    let source = std::fs::read_to_string(shader_dir().join("reactions.wgsl")).unwrap();
    assert!(
        source.contains("min(uniforms.flags.w, arrayLength(&reactions))"),
        "reactions.wgsl must clamp rxn_count against arrayLength(&reactions)"
    );
}
