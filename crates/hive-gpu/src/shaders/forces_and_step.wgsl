// Evaluates all 9 pairwise potentials, true 3-body Stillinger-Weber, 5 external forces,
// SoftWall WCA boundaries, and interactive mouse brush; integrates velocities and clamps force/velocity.

// #include "common/sim_types.wgsl"
// #include "common/generated_constants.wgsl"
// #include "common/math_rng.wgsl"
// #include "common/grid_neighbors.wgsl"

@group(0) @binding(0) var<uniform> uniforms: SimUniformsGpu;
@group(0) @binding(1) var<storage, read> particles_in: array<ParticleGpu>;
@group(0) @binding(2) var<storage, read> aux_in: array<AuxParticleGpu>;
@group(0) @binding(3) var<storage, read_write> particles_out: array<ParticleGpu>;
@group(0) @binding(4) var<storage, read> cell_offsets: array<u32>;
@group(0) @binding(5) var<storage, read> cell_counts: array<u32>;
@group(0) @binding(6) var<storage, read> species: array<SpeciesGpu>;
@group(0) @binding(7) var<storage, read> pair_table: array<PairInteractionGpu>;
@group(0) @binding(8) var<storage, read_write> virial_out: array<f32>;

fn min_image(a: vec3<f32>, b: vec3<f32>) -> vec3<f32> {
    return min_image_delta(a, b, uniforms.box_size.xyz, uniforms.counts.w, uniforms.counts.z != 0u);
}

fn tersoff_cutoff(r: f32, cutoff_r: f32, cutoff_d: f32) -> vec2<f32> {
    let d = max(cutoff_d, 1e-5);
    let lower = cutoff_r - d;
    let upper = cutoff_r + d;
    if (r <= lower) {
        return vec2<f32>(1.0, 0.0);
    } else if (r >= upper) {
        return vec2<f32>(0.0, 0.0);
    } else {
        let arg = 1.57079632679 * (r - cutoff_r) / d;
        let fc = 0.5 - 0.5 * sin(arg);
        let dfc = -(0.78539816339 / d) * cos(arg);
        return vec2<f32>(fc, dfc);
    }
}

fn eval_lj(r: f32, sigma: f32, epsilon: f32) -> vec2<f32> {
    let r_safe = max(r, 1e-4);
    let sr = min(sigma / r_safe, 20.0);
    let sr2 = sr * sr;
    let sr6 = sr2 * sr2 * sr2;
    let sr12 = sr6 * sr6;
    let v = 4.0 * epsilon * (sr12 - sr6);
    let f = 24.0 * epsilon * (2.0 * sr12 - sr6) / r_safe;
    return vec2<f32>(v, f);
}

fn eval_wca(r: f32, sigma: f32, epsilon: f32) -> vec2<f32> {
    let r_cut = 1.1224621 * sigma;
    if (r >= r_cut) {
        return vec2<f32>(0.0, 0.0);
    }
    let lj = eval_lj(r, sigma, epsilon);
    return vec2<f32>(lj.x + epsilon, lj.y);
}

fn eval_morse(r: f32, de: f32, a: f32, re: f32) -> vec2<f32> {
    let e = exp(clamp(-a * (r - re), -60.0, 30.0));
    let ome = 1.0 - e;
    let v = de * (ome * ome - 1.0);
    let f = -2.0 * a * de * e * ome;
    return vec2<f32>(v, f);
}

fn eval_tersoff(r: f32, local_count: f32, ta: vec4<f32>, tb: vec4<f32>) -> vec2<f32> {
    let fc_pair = tersoff_cutoff(r, tb.z, tb.w);
    let fc = fc_pair.x;
    let dfc = fc_pair.y;
    if (fc <= 0.0 && dfc == 0.0) {
        return vec2<f32>(0.0, 0.0);
    }
    let z = max(local_count, 0.0);
    let n_safe = max(tb.y, 1e-3);
    let bz = max(tb.x, 0.0) * z;
    var bz_n = 0.0;
    if (bz > 1e-12) {
        bz_n = exp(clamp(n_safe * log(bz), -60.0, 60.0));
    }
    let b_ij = pow(1.0 + bz_n, -1.0 / (2.0 * n_safe));

    let vr = ta.x * exp(clamp(-ta.z * r, -60.0, 30.0));
    let dvr = -ta.z * vr;
    let va = -b_ij * ta.y * exp(clamp(-ta.w * r, -60.0, 30.0));
    let dva = -ta.w * va;

    let inner = vr + va;
    let dinner = dvr + dva;
    let v = fc * inner;
    let f = -(dfc * inner + fc * dinner);
    return vec2<f32>(v, f);
}

fn eval_yukawa(r: f32, strength: f32, kappa: f32, cutoff: f32) -> vec2<f32> {
    if (cutoff > 0.0 && r >= cutoff) {
        return vec2<f32>(0.0, 0.0);
    }
    let r_safe = max(r, 1e-4);
    let kap = max(kappa, 0.0);
    let e = exp(clamp(-kap * r_safe, -60.0, 0.0));
    let vr = strength * e / r_safe;
    var v_shift = 0.0;
    if (cutoff > 0.0) {
        v_shift = strength * exp(clamp(-kap * cutoff, -60.0, 0.0)) / cutoff;
    }
    let f = vr * (1.0 / r_safe + kap);
    return vec2<f32>(vr - v_shift, f);
}

fn eval_buckingham(r: f32, a: f32, b: f32, c: f32, r_min: f32) -> vec2<f32> {
    let r_safe = max(r, 1e-4);
    if (r_min > 0.0 && r_safe < r_min) {
        let e_min = exp(clamp(-b * r_min, -60.0, 30.0));
        let rm2 = r_min * r_min;
        let inv6_min = 1.0 / max(rm2 * rm2 * rm2, 1e-18);
        let v_min = a * e_min - c * inv6_min;
        let f_min = a * b * e_min - 6.0 * c * inv6_min / r_min;
        let f_base = max(f_min, 10.0);
        let dr_m = r_min - r_safe;
        let f_wall = f_base + 500.0 * dr_m;
        let v_wall = v_min + f_base * dr_m + 250.0 * dr_m * dr_m;
        return vec2<f32>(v_wall, f_wall);
    }
    let e = exp(clamp(-b * r_safe, -60.0, 30.0));
    let r2 = r_safe * r_safe;
    let inv6 = 1.0 / max(r2 * r2 * r2, 1e-18);
    let v = a * e - c * inv6;
    let f = a * b * e - 6.0 * c * inv6 / r_safe;
    return vec2<f32>(v, f);
}

fn eval_harmonic(r: f32, k: f32, r0: f32, cutoff: f32) -> vec2<f32> {
    if (cutoff > 0.0 && r >= cutoff) {
        return vec2<f32>(0.0, 0.0);
    }
    let dr = r - r0;
    return vec2<f32>(0.5 * k * dr * dr, -k * dr);
}

fn eval_mie(r: f32, sigma: f32, epsilon: f32, n_in: f32, m_in: f32) -> vec2<f32> {
    var n = n_in;
    var m = m_in;
    if (abs(n - m) < 1e-3 || n <= 0.0 || m <= 0.0) {
        n = 12.0;
        m = 6.0;
    }
    let r_safe = max(r, 1e-4);
    let sr = clamp(sigma / r_safe, 1e-6, 20.0);
    let c = (n / (n - m)) * exp(clamp((m / (n - m)) * log(n / m), -60.0, 60.0));
    let log_sr = log(sr);
    let sr_n = exp(clamp(n * log_sr, -60.0, 60.0));
    let sr_m = exp(clamp(m * log_sr, -60.0, 60.0));
    let v = c * epsilon * (sr_n - sr_m);
    let f = c * epsilon * (n * sr_n - m * sr_m) / r_safe;
    return vec2<f32>(v, f);
}

fn eval_gaussian(r: f32, a: f32, sigma: f32, r0: f32) -> vec2<f32> {
    let s2 = max(sigma * sigma, 1e-8);
    let d = r - r0;
    let e = exp(clamp(-0.5 * d * d / s2, -60.0, 0.0));
    return vec2<f32>(a * e, a * (d / s2) * e);
}

fn eval_sw_two_body(r: f32, sw_two: vec4<f32>, sw_three: vec4<f32>) -> vec2<f32> {
    let eps = sw_two.x;
    let sig = max(sw_two.y, 1e-4);
    let a_cut = sw_two.z;
    let big_a = sw_two.w;
    let big_b = sw_three.x;
    let p = sw_three.y;
    let q = sw_three.z;

    let r_cut = a_cut * sig;
    if (r >= r_cut) {
        return vec2<f32>(0.0, 0.0);
    }
    let denom = r - r_cut;
    if (denom >= -1e-3) {
        return vec2<f32>(0.0, 0.0);
    }
    let r_safe = max(r, 1e-4);
    let s = max(r_safe / sig, 1e-4);
    let log_s = log(s);
    let sp = exp(clamp(-p * log_s, -60.0, 60.0));
    let sq = exp(clamp(-q * log_s, -60.0, 60.0));
    let g = big_b * sp - sq;
    let dg = (-p * big_b * (sp / s) + q * (sq / s)) / sig;
    let exp_term = exp(clamp(sig / denom, -60.0, 0.0));
    let dexp = exp_term * (-sig / (denom * denom));
    let pref = eps * big_a;
    let v = pref * g * exp_term;
    let f = -pref * (dg * exp_term + g * dexp);
    return vec2<f32>(v, f);
}

fn eval_pairwise(entry: PairInteractionGpu, r: f32, local_count: f32, max_f_pair: f32) -> vec2<f32> {
    let flags = entry.p_meta.x;
    if (flags == 0u) {
        return vec2<f32>(0.0, 0.0);
    }
    var total_v = 0.0;
    var total_f = 0.0;

    if ((flags & PAIR_LENNARD_JONES) != 0u) {
        let vf = eval_lj(r, entry.lj_wca.x, entry.lj_wca.y);
        total_v += vf.x;
        total_f += clamp(vf.y, -max_f_pair, max_f_pair);
    }
    if ((flags & PAIR_MORSE) != 0u) {
        let vf = eval_morse(r, entry.morse.x, entry.morse.y, entry.morse.z);
        total_v += vf.x;
        total_f += clamp(vf.y, -max_f_pair, max_f_pair);
    }
    if ((flags & PAIR_TERSOFF_SIMPLE) != 0u) {
        let vf = eval_tersoff(r, local_count, entry.tersoff_a, entry.tersoff_b);
        total_v += vf.x;
        total_f += clamp(vf.y, -max_f_pair, max_f_pair);
    }
    if ((flags & PAIR_YUKAWA) != 0u) {
        let vf = eval_yukawa(r, entry.yukawa_harm.x, entry.yukawa_harm.y, entry.yukawa_harm.z);
        total_v += vf.x;
        total_f += clamp(vf.y, -max_f_pair, max_f_pair);
    }
    if ((flags & PAIR_WCA) != 0u) {
        let vf = eval_wca(r, entry.lj_wca.z, entry.lj_wca.w);
        total_v += vf.x;
        total_f += clamp(vf.y, -max_f_pair, max_f_pair);
    }
    if ((flags & PAIR_BUCKINGHAM) != 0u) {
        let vf = eval_buckingham(r, entry.buckingham.x, entry.buckingham.y, entry.buckingham.z, entry.sw_angle.z);
        total_v += vf.x;
        total_f += clamp(vf.y, -max_f_pair, max_f_pair);
    }
    if ((flags & PAIR_HARMONIC) != 0u) {
        let vf = eval_harmonic(r, entry.yukawa_harm.w, entry.harm_gauss.x, entry.harm_gauss.y);
        total_v += vf.x;
        total_f += clamp(vf.y, -max_f_pair, max_f_pair);
    }
    if ((flags & PAIR_MIE) != 0u) {
        let vf = eval_mie(r, entry.mie_gauss.x, entry.mie_gauss.y, entry.mie_gauss.z, entry.mie_gauss.w);
        total_v += vf.x;
        total_f += clamp(vf.y, -max_f_pair, max_f_pair);
    }
    if ((flags & PAIR_GAUSSIAN) != 0u) {
        let vf = eval_gaussian(r, entry.harm_gauss.z, entry.harm_gauss.w, entry.buckingham.w);
        total_v += vf.x;
        total_f += clamp(vf.y, -max_f_pair, max_f_pair);
    }
    if ((flags & PAIR_STILLINGER_WEBER) != 0u) {
        let vf = eval_sw_two_body(r, entry.sw_two, entry.sw_three);
        total_v += vf.x;
        total_f += clamp(vf.y, -max_f_pair, max_f_pair);
    }

    return vec2<f32>(total_v, total_f);
}

struct SwThreeResult {
    energy: f32,
    f_apex: vec3<f32>,
    f_arm_u: vec3<f32>,
    f_arm_v: vec3<f32>,
};

// u = pos_arm1 - pos_apex, v = pos_arm2 - pos_apex
fn eval_sw_three_body(u: vec3<f32>, v: vec3<f32>, entry: PairInteractionGpu) -> SwThreeResult {
    var out = SwThreeResult(0.0, vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0));
    let eps = entry.sw_two.x;
    let sig = max(entry.sw_two.y, 1e-4);
    let r_cut = entry.sw_two.z * sig;
    let lambda = entry.sw_three.w;
    let gamma = entry.sw_angle.x;
    let cos_theta0 = entry.sw_angle.y;

    let r_ij = length(u);
    let r_ik = length(v);
    if (r_ij < 1e-5 || r_ik < 1e-5 || r_ij >= r_cut || r_ik >= r_cut) {
        return out;
    }
    let denom_ij = r_ij - r_cut;
    let denom_ik = r_ik - r_cut;
    if (denom_ij >= -1e-3 || denom_ik >= -1e-3) {
        return out;
    }

    let u_hat = u / r_ij;
    let v_hat = v / r_ik;
    let cos_t = clamp(dot(u_hat, v_hat), -1.0, 1.0);
    let dc = cos_t - cos_theta0;

    let e_ij = exp(clamp(gamma * sig / denom_ij, -60.0, 0.0));
    let e_ik = exp(clamp(gamma * sig / denom_ik, -60.0, 0.0));
    let pref = eps * lambda * e_ij * e_ik;
    let energy = pref * dc * dc;

    let alpha_ij = -gamma * sig / (denom_ij * denom_ij);
    let alpha_ik = -gamma * sig / (denom_ik * denom_ik);

    let grad_j = u_hat * (energy * alpha_ij) + (v_hat - u_hat * cos_t) * (2.0 * pref * dc / r_ij);
    let grad_k = v_hat * (energy * alpha_ik) + (u_hat - v_hat * cos_t) * (2.0 * pref * dc / r_ik);

    out.energy = energy;
    out.f_arm_u = -grad_j;
    out.f_arm_v = -grad_k;
    out.f_apex = -(out.f_arm_u + out.f_arm_v);
    return out;
}

struct ForceEvalResult {
    force: vec3<f32>,
    pe: f32,
    virial: f32,
};

fn compute_particle_forces(id: u32, p_i: ParticleGpu, local_i: f32) -> ForceEvalResult {
    let is_3d = uniforms.counts.z != 0u;
    let boundary = uniforms.counts.w;
    let num_species = max(uniforms.counts.y, 1u);
    let grid_cells = vec3<u32>(
        max(uniforms.grid_cells.x, 1u),
        max(uniforms.grid_cells.y, 1u),
        max(uniforms.grid_cells.z, 1u),
    );
    let g = max(uniforms.box_size.w, 1e-3);
    let max_f = max(uniforms.step_params.z, 100.0);
    let sw_enabled = uniforms.flags.y != 0u;

    let pos_i = p_i.pos_radius.xyz;
    let vel_i = p_i.vel_inv_mass.xyz;
    let type_i = p_i.p_meta.x;

    let cell = grid_cell_coord(pos_i, grid_cells, g, is_3d);
    let nr = grid_neighbor_range(grid_cells, boundary, is_3d);

    var total_force = vec3<f32>(0.0, 0.0, 0.0);
    var total_pe = 0.0;
    var total_virial = 0.0;

    // Cache up to 32 Stillinger-Weber neighbors for apex & arm evaluation without atomics
    var sw_u: array<vec3<f32>, 32>;
    var sw_pos_j: array<vec3<f32>, 32>;
    var sw_idx_j: array<u32, 32>;
    var sw_type_j: array<u32, 32>;
    var sw_count = 0u;

    for (var dz = nr.min_off.z; dz <= nr.max_off.z; dz += 1) {
        let ncz = select(0, grid_resolve_axis(cell.z + dz, grid_cells.z, boundary), is_3d);
        if (ncz < 0) { continue; }
        for (var dy = nr.min_off.y; dy <= nr.max_off.y; dy += 1) {
            let ncy = grid_resolve_axis(cell.y + dy, grid_cells.y, boundary);
            if (ncy < 0) { continue; }
            for (var dx = nr.min_off.x; dx <= nr.max_off.x; dx += 1) {
                let ncx = grid_resolve_axis(cell.x + dx, grid_cells.x, boundary);
                if (ncx < 0) { continue; }
                let cid = grid_cell_id(vec3<i32>(ncx, ncy, ncz), grid_cells);
                let start = cell_offsets[cid];
                let end = start + cell_counts[cid];
                for (var j = start; j < end; j += 1u) {
                    if (j == id) {
                        continue;
                    }
                    let pj = particles_in[j];
                    let dr = min_image(pos_i, pj.pos_radius.xyz);
                    let dist_sq = dot(dr, dr);
                    if (dist_sq < 1e-10) {
                        continue;
                    }
                    let r = sqrt(dist_sq);
                    let type_j = pj.p_meta.x;
                    let entry = pair_table[type_i * num_species + type_j];

                    if (entry.p_meta.x != 0u) {
                        let vf = eval_pairwise(entry, r, local_i, max_f);
                        let dir = dr / r;
                        total_force += dir * vf.y;
                        total_pe += 0.5 * vf.x;
                        total_virial += 0.5 * r * vf.y;
                    }

                    if (sw_enabled && (entry.p_meta.x & PAIR_STILLINGER_WEBER) != 0u) {
                        let sw_cut = entry.sw_two.z * max(entry.sw_two.y, 1e-4);
                        if (r < sw_cut && sw_count < 32u) {
                            sw_u[sw_count] = -dr; // pos_j - pos_i
                            sw_pos_j[sw_count] = pj.pos_radius.xyz;
                            sw_idx_j[sw_count] = j;
                            sw_type_j[sw_count] = type_j;
                            sw_count += 1u;
                        }
                    }
                }
            }
        }
    }

    // True 3-body Stillinger-Weber evaluation (apex + arm contributions)
    if (sw_enabled && sw_count > 0u) {
        // 1) id as apex over unordered pairs (a < b)
        for (var a = 0u; a < sw_count; a += 1u) {
            let entry_a = pair_table[type_i * num_species + sw_type_j[a]];
            for (var b = a + 1u; b < sw_count; b += 1u) {
                let sw_res = eval_sw_three_body(sw_u[a], sw_u[b], entry_a);
                total_force += sw_res.f_apex;
                total_pe += sw_res.energy / 3.0;
                total_virial += dot(sw_u[a], sw_res.f_arm_u) + dot(sw_u[b], sw_res.f_arm_v);
            }
        }

        // 2) id as arm around each SW neighbor j
        for (var a = 0u; a < sw_count; a += 1u) {
            let j = sw_idx_j[a];
            let pos_j = sw_pos_j[a];
            let type_j = sw_type_j[a];
            let entry_ji = pair_table[type_j * num_species + type_i];
            let sw_cut = entry_ji.sw_two.z * max(entry_ji.sw_two.y, 1e-4);
            let u_vec = -sw_u[a]; // pos_id - pos_j

            let jcell = grid_cell_coord(pos_j, grid_cells, g, is_3d);

            for (var dz = nr.min_off.z; dz <= nr.max_off.z; dz += 1) {
                let ncz = select(0, grid_resolve_axis(jcell.z + dz, grid_cells.z, boundary), is_3d);
                if (ncz < 0) { continue; }
                for (var dy = nr.min_off.y; dy <= nr.max_off.y; dy += 1) {
                    let ncy = grid_resolve_axis(jcell.y + dy, grid_cells.y, boundary);
                    if (ncy < 0) { continue; }
                    for (var dx = nr.min_off.x; dx <= nr.max_off.x; dx += 1) {
                        let ncx = grid_resolve_axis(jcell.x + dx, grid_cells.x, boundary);
                        if (ncx < 0) { continue; }
                        let cid = grid_cell_id(vec3<i32>(ncx, ncy, ncz), grid_cells);
                        let start = cell_offsets[cid];
                        let end = start + cell_counts[cid];
                        for (var m = start; m < end; m += 1u) {
                            if (m == id || m == j) {
                                continue;
                            }
                            let pm = particles_in[m];
                            let entry_jm = pair_table[type_j * num_species + pm.p_meta.x];
                            if ((entry_jm.p_meta.x & PAIR_STILLINGER_WEBER) == 0u) {
                                continue;
                            }
                            let v_vec = min_image(pm.pos_radius.xyz, pos_j);
                            let vm_d2 = dot(v_vec, v_vec);
                            if (vm_d2 < 1e-10 || vm_d2 >= sw_cut * sw_cut) {
                                continue;
                            }
                            let sw_arm = eval_sw_three_body(u_vec, v_vec, entry_ji);
                            total_force += sw_arm.f_arm_u;
                            total_pe += sw_arm.energy / 3.0;
                        }
                    }
                }
            }
        }
    }

    // 5 individual / external forces from SpeciesGpu
    if (type_i < num_species) {
        let sp = species[type_i];
        let indiv_flags = u32(sp.convert_meta.y);
        if (indiv_flags != 0u) {
            let mass = sp.phys.y;
            let charge = sp.phys.w;
            let q_eff = select(1.0, charge, abs(charge) > 1e-6);

            if ((indiv_flags & INDIV_GRAVITY) != 0u) {
                let fg = sp.gravity_vec.xyz * mass;
                total_force += fg;
                total_pe -= dot(fg, pos_i);
            }
            if ((indiv_flags & INDIV_ELECTRIC) != 0u) {
                let fe = sp.electric_vec.xyz * q_eff;
                total_force += fe;
                total_pe -= dot(fe, pos_i);
            }
            if ((indiv_flags & INDIV_MAGNETIC) != 0u) {
                total_force += cross(vel_i, sp.magnetic_vec.xyz) * q_eff;
            }
            if ((indiv_flags & INDIV_VORTEX) != 0u) {
                let d_v = pos_i - sp.vortex_params.xyz;
                let r_xy = vec3<f32>(d_v.x, d_v.y, 0.0);
                let dist = sqrt(max(dot(r_xy, r_xy), 1.0));
                let tang = vec3<f32>(-d_v.y, d_v.x, 0.0) / dist;
                total_force += tang * sp.vortex_params.w - r_xy * (sp.gravity_vec.w / dist);
            }
            if ((indiv_flags & INDIV_HARMONIC_TRAP) != 0u) {
                var d_t = pos_i - sp.trap_params.xyz;
                if (!is_3d) {
                    d_t.z = 0.0;
                }
                let k = sp.trap_params.w;
                total_force -= d_t * k;
                total_pe += 0.5 * k * dot(d_t, d_t);
            }
        }
    }

    // SoftWall WCA boundaries
    if (boundary == 1u) {
        let w_sig = uniforms.wall_cutoff.x;
        let w_eps = uniforms.wall_cutoff.y;
        let bx = max(uniforms.box_size.x, 1e-3);
        let by = max(uniforms.box_size.y, 1e-3);
        let bz = max(uniforms.box_size.z, 1e-3);

        let w0 = eval_wca(max(pos_i.x, -0.09) + 0.1, w_sig, w_eps);
        total_force.x += clamp(w0.y, -max_f, max_f);
        total_pe += w0.x;

        let w1 = eval_wca(max(bx - pos_i.x, -0.09) + 0.1, w_sig, w_eps);
        total_force.x -= clamp(w1.y, -max_f, max_f);
        total_pe += w1.x;

        let w2 = eval_wca(max(pos_i.y, -0.09) + 0.1, w_sig, w_eps);
        total_force.y += clamp(w2.y, -max_f, max_f);
        total_pe += w2.x;

        let w3 = eval_wca(max(by - pos_i.y, -0.09) + 0.1, w_sig, w_eps);
        total_force.y -= clamp(w3.y, -max_f, max_f);
        total_pe += w3.x;

        if (is_3d) {
            let w4 = eval_wca(max(pos_i.z, -0.09) + 0.1, w_sig, w_eps);
            total_force.z += clamp(w4.y, -max_f, max_f);
            total_pe += w4.x;

            let w5 = eval_wca(max(bz - pos_i.z, -0.09) + 0.1, w_sig, w_eps);
            total_force.z -= clamp(w5.y, -max_f, max_f);
            total_pe += w5.x;
        }
    }

    if (!is_3d) {
        total_force.z = 0.0;
    }

    return ForceEvalResult(total_force, total_pe, total_virial);
}

@compute @workgroup_size(64, 1, 1)
fn compute_forces_only(@builtin(global_invocation_id) gid: vec3<u32>) {
    let id = gid.x;
    if (id >= uniforms.counts.x) {
        return;
    }
    var p = particles_in[id];
    let local_i = aux_in[id].unwrapped_local.w;
    let res = compute_particle_forces(id, p, local_i);

    let f_max = max(uniforms.step_params.z, 1e-3);
    var force = res.force;
    let f_len = length(force);
    if (f_len > f_max) {
        force *= (f_max / f_len);
    }

    p.force_pot = vec4<f32>(force, res.pe);
    particles_out[id] = p;
    virial_out[id] = res.virial;
}

@compute @workgroup_size(64, 1, 1)
fn compute_forces_and_step(@builtin(global_invocation_id) gid: vec3<u32>) {
    let id = gid.x;
    if (id >= uniforms.counts.x) {
        return;
    }

    var p = particles_in[id];
    let local_i = aux_in[id].unwrapped_local.w;
    let res = compute_particle_forces(id, p, local_i);

    let is_3d = uniforms.counts.z != 0u;
    let integrator = uniforms.modes.x;
    let dt = uniforms.step_params.x;
    let v_max = max(uniforms.step_params.y, 1e-3);
    let f_max = max(uniforms.step_params.z, 1e-3);
    let inv_mass = p.vel_inv_mass.w;
    let mass = 1.0 / max(inv_mass, 1e-6);

    var force = res.force;
    var vel = p.vel_inv_mass.xyz;

    // Interactive mouse brush
    let brush_mode = uniforms.flags.x;
    let brush_r = uniforms.brush_pos.w;
    let brush_str = uniforms.brush_dir.w;
    if (brush_mode != 0u && brush_r > 1e-4) {
        var d_b = min_image(p.pos_radius.xyz, uniforms.brush_pos.xyz);
        if (!is_3d) {
            d_b.z = 0.0;
        }
        let d2 = dot(d_b, d_b);
        if (d2 < brush_r * brush_r) {
            let dist = sqrt(max(d2, 1e-6));
            let falloff = 1.0 - dist / brush_r;
            if (brush_mode == 1u) {
                // Attract
                force -= (d_b / dist) * (brush_str * falloff * mass);
            } else if (brush_mode == 2u) {
                // Repel
                force += (d_b / dist) * (brush_str * falloff * mass);
            } else if (brush_mode == 3u) {
                // Vortex
                var axis = uniforms.brush_dir.xyz;
                if (!is_3d || dot(axis, axis) < 1e-6) {
                    axis = vec3<f32>(0.0, 0.0, 1.0);
                } else {
                    axis = normalize(axis);
                }
                let tang = cross(axis, d_b / dist);
                force += tang * (brush_str * falloff * mass);
            } else if (brush_mode == 4u) {
                // Heat: thermal kick
                let mix0 = pcg_hash(p.p_meta.y ^ (uniforms.modes.z * 747796405u) ^ uniforms.modes.w ^ 0x41c64e6du);
                let mix1 = pcg_hash(mix0 ^ 0x9e3779b9u);
                let mix2 = pcg_hash(mix1 ^ 0x85ebca6bu);
                let mix3 = pcg_hash(mix2 ^ 0xc2b2ae35u);
                let g01 = rand_normal2(mix0, mix1);
                let g23 = rand_normal2(mix2, mix3);
                let kick = vec3<f32>(g01.x, g01.y, select(0.0, g23.x, is_3d));
                vel += kick * (brush_str * falloff * sqrt(max(dt, 1e-5)) * 0.4);
            } else if (brush_mode == 5u) {
                // Freeze
                let damp = max(1.0 - clamp(brush_str * falloff * dt * 2.0, 0.0, 0.95), 0.0);
                vel *= damp;
            }
        }
    }

    if (!is_3d) {
        force.z = 0.0;
    }
    let f_len = length(force);
    if (f_len > f_max) {
        force *= (f_max / f_len);
    }

    if (integrator == 2u) {
        vel = vec3<f32>(0.0, 0.0, 0.0);
    } else {
        vel += 0.5 * dt * force * inv_mass;
    }

    if (!is_3d) {
        vel.z = 0.0;
    }
    let v_len = length(vel);
    if (v_len > v_max) {
        vel *= (v_max / v_len);
    }

    p.vel_inv_mass = vec4<f32>(vel, inv_mass);
    p.force_pot = vec4<f32>(force, res.pe);
    particles_out[id] = p;
    virial_out[id] = res.virial;
}
