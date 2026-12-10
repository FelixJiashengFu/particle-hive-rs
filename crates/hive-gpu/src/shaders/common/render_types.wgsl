// Shared rendering GPU struct layouts matching `hive-gpu::types`.

struct CameraUniformsGpu {
    view: mat4x4<f32>,
    proj: mat4x4<f32>,
    view_proj: mat4x4<f32>,
    inv_proj: mat4x4<f32>,
    cam_pos: vec4<f32>,
    cam_right: vec4<f32>,
    cam_up: vec4<f32>,
    cam_forward: vec4<f32>,
    viewport: vec4<f32>,
};

struct VisualUniformsGpu {
    modes: vec4<u32>,        // [color_mode, colormap, show_bonds, show_hidden_sites]
    select_meta: vec4<u32>,  // [selected_orig_id, has_selected, max_bonds, 0]
    range_params: vec4<f32>, // [color_min, color_max, use_manual_range, bond_radius_scale]
    lighting: vec4<f32>,     // [ambient, fog_strength, sphere_scale, cam_dist]
    bg_color: vec4<f32>,
};

struct BondInstanceGpu {
    pos_a_rad: vec4<f32>,
    pos_b_style: vec4<f32>,
    color: vec4<f32>,
};
