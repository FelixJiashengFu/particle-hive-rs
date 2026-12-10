// Pure Rust shader constants and scientific colormap stop tables shared between `hive-gpu` CPU
// code and `hive-gpu/build.rs` WGSL header generation. Keep this file dependency-free.

/// Most glass shapes one frame can draw.
pub const MAX_GLASS_SHAPES: usize = 32;

pub const INFERNO_STOPS: [[f32; 3]; 6] = [
    [0.001, 0.000, 0.014],
    [0.258, 0.039, 0.406],
    [0.578, 0.148, 0.404],
    [0.865, 0.317, 0.226],
    [0.988, 0.645, 0.039],
    [0.988, 0.998, 0.645],
];

pub const VIRIDIS_STOPS: [[f32; 3]; 6] = [
    [0.267, 0.005, 0.329],
    [0.283, 0.141, 0.458],
    [0.207, 0.372, 0.553],
    [0.128, 0.567, 0.551],
    [0.369, 0.789, 0.383],
    [0.993, 0.906, 0.144],
];

pub const PLASMA_STOPS: [[f32; 3]; 6] = [
    [0.050, 0.030, 0.528],
    [0.417, 0.001, 0.658],
    [0.693, 0.165, 0.565],
    [0.881, 0.393, 0.383],
    [0.988, 0.653, 0.211],
    [0.940, 0.975, 0.131],
];

pub const MAGMA_STOPS: [[f32; 3]; 6] = [
    [0.001, 0.000, 0.014],
    [0.233, 0.059, 0.438],
    [0.549, 0.161, 0.506],
    [0.870, 0.289, 0.407],
    [0.994, 0.624, 0.427],
    [0.987, 0.991, 0.749],
];

pub const TURBO_STOPS: [[f32; 3]; 6] = [
    [0.190, 0.072, 0.232],
    [0.172, 0.470, 0.937],
    [0.101, 0.855, 0.641],
    [0.642, 0.989, 0.235],
    [0.985, 0.533, 0.114],
    [0.480, 0.018, 0.010],
];

pub const COOLWARM_STOPS: [[f32; 3]; 6] = [
    [0.230, 0.299, 0.754],
    [0.440, 0.573, 0.949],
    [0.672, 0.780, 0.992],
    [0.865, 0.865, 0.865],
    [0.958, 0.604, 0.482],
    [0.706, 0.016, 0.150],
];

/// Ordered `(name, id, stops)` table matching `Colormap as u32` discriminants.
pub const COLORMAP_STOPS: &[(&str, u32, [[f32; 3]; 6])] = &[
    ("Inferno", 0, INFERNO_STOPS),
    ("Viridis", 1, VIRIDIS_STOPS),
    ("Plasma", 2, PLASMA_STOPS),
    ("Magma", 3, MAGMA_STOPS),
    ("Turbo", 4, TURBO_STOPS),
    ("Coolwarm", 5, COOLWARM_STOPS),
];
