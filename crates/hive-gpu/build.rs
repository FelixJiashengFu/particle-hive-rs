use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

#[allow(dead_code)]
#[path = "../hive-core/src/gpu_flags.rs"]
mod gpu_flags;

#[allow(dead_code)]
#[path = "src/shader_data.rs"]
mod shader_data;

#[path = "wgsl_preprocessor.rs"]
mod wgsl_preprocessor;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));

    let src_shaders_dir = manifest_dir.join("src").join("shaders");
    let src_common_dir = src_shaders_dir.join("common");
    let out_shaders_dir = out_dir.join("shaders");
    let out_common_dir = out_shaders_dir.join("common");

    fs::create_dir_all(&out_common_dir).expect("create OUT_DIR/shaders/common");

    // Emit rerun-if-changed directives for build script, data sources, and shader directories.
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=wgsl_preprocessor.rs");
    println!("cargo:rerun-if-changed=src/shader_data.rs");
    println!("cargo:rerun-if-changed=../hive-core/src/gpu_flags.rs");
    println!("cargo:rerun-if-changed=src/shaders");
    println!("cargo:rerun-if-changed=src/shaders/common");

    emit_rerun_for_wgsl_files(&src_shaders_dir);
    emit_rerun_for_wgsl_files(&src_common_dir);

    // 1. Generate Rust-sourced WGSL headers into OUT_DIR/shaders/common/.
    let constants_wgsl = generate_constants_wgsl();
    fs::write(
        out_common_dir.join("generated_constants.wgsl"),
        constants_wgsl,
    )
    .expect("write generated_constants.wgsl");

    let colormaps_wgsl = generate_colormaps_wgsl();
    fs::write(
        out_common_dir.join("generated_colormaps.wgsl"),
        colormaps_wgsl,
    )
    .expect("write generated_colormaps.wgsl");

    // 2. Compose all top-level shaders under src/shaders/*.wgsl into OUT_DIR/shaders/*.wgsl.
    let mut shader_files: Vec<String> = fs::read_dir(&src_shaders_dir)
        .expect("read src/shaders")
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_file() && e.path().extension().is_some_and(|ext| ext == "wgsl"))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    shader_files.sort();

    let search_roots = [src_shaders_dir.as_path(), out_shaders_dir.as_path()];

    for shader_name in &shader_files {
        match wgsl_preprocessor::preprocess_shader(shader_name, &search_roots) {
            Ok(composed) => {
                let dst = out_shaders_dir.join(shader_name);
                fs::write(&dst, composed)
                    .unwrap_or_else(|e| panic!("failed to write {}: {e}", dst.display()));
            }
            Err(err) => {
                panic!("WGSL preprocessing failed for {shader_name}: {err}");
            }
        }
    }
}

fn emit_rerun_for_wgsl_files(dir: &Path) {
    if !dir.is_dir() {
        return;
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .expect("read shader dir")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file() && p.extension().is_some_and(|ext| ext == "wgsl"))
        .collect();
    entries.sort();
    for path in entries {
        println!("cargo:rerun-if-changed={}", path.display());
    }
}

fn generate_constants_wgsl() -> String {
    let mut out = String::new();
    out.push_str(
        "// AUTO-GENERATED from crates/hive-core/src/gpu_flags.rs and crates/hive-gpu/src/shader_data.rs\n",
    );
    out.push_str("// Pairwise interaction bitflags (`PairInteractionGpu::p_meta.x`)\n");
    for (name, value) in gpu_flags::PAIR_FLAG_TABLE {
        let _ = writeln!(out, "const {name}: u32 = {value}u;");
    }
    out.push_str("\n// Individual force bitflags (`SpeciesGpu::convert_meta.y`)\n");
    for (name, value) in gpu_flags::INDIV_FLAG_TABLE {
        let _ = writeln!(out, "const {name}: u32 = {value}u;");
    }
    out.push_str("\n// Liquid glass shape array bound (`hive_gpu::MAX_GLASS_SHAPES`)\n");
    let _ = writeln!(
        out,
        "const MAX_GLASS_SHAPES: u32 = {}u;",
        shader_data::MAX_GLASS_SHAPES
    );
    out
}

fn format_wgsl_f32(v: f32) -> String {
    let s = format!("{v:?}");
    if s.contains('.') || s.contains('e') || s.contains('E') {
        s
    } else {
        format!("{s}.0")
    }
}

fn generate_colormaps_wgsl() -> String {
    let mut out = String::new();
    out.push_str("// AUTO-GENERATED from crates/hive-gpu/src/shader_data.rs\n");
    out.push_str(
        "fn eval_ramp(stops: array<vec3<f32>, 6>, t: f32) -> vec3<f32> {\n\
         \x20   let x = clamp(t, 0.0, 1.0) * 5.0;\n\
         \x20   let idx = min(u32(floor(x)), 4u);\n\
         \x20   let f = x - f32(idx);\n\
         \x20   return mix(stops[idx], stops[idx + 1u], f);\n\
         }\n\n",
    );

    out.push_str("fn eval_colormap(cmap: u32, t: f32) -> vec3<f32> {\n");
    let total = shader_data::COLORMAP_STOPS.len();
    for (i, (name, id, stops)) in shader_data::COLORMAP_STOPS.iter().enumerate() {
        if i == 0 {
            let _ = writeln!(out, "    if (cmap == {id}u) {{ // {name}");
        } else if i + 1 < total {
            let _ = writeln!(out, "    }} else if (cmap == {id}u) {{ // {name}");
        } else {
            let _ = writeln!(out, "    }} else {{ // {name} ({id}u)");
        }
        out.push_str("        let s = array<vec3<f32>, 6>(\n");
        for (s_idx, rgb) in stops.iter().enumerate() {
            let comma = if s_idx + 1 < stops.len() { "," } else { "" };
            let _ = writeln!(
                out,
                "            vec3<f32>({}, {}, {}){comma}",
                format_wgsl_f32(rgb[0]),
                format_wgsl_f32(rgb[1]),
                format_wgsl_f32(rgb[2]),
            );
        }
        out.push_str("        );\n");
        out.push_str("        return eval_ramp(s, t);\n");
    }
    out.push_str("    }\n}\n");
    out
}
