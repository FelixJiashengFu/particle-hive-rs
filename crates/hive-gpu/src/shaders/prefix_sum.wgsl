// Multi-level GPU Blelloch exclusive prefix sum (512 elements per workgroup, 256 threads).
// Supports 1-level (<= 512), 2-level (<= 262,144), and 3-level (<= 134,217,728) arrays with zero CPU roundtrip.

struct ScanParams {
    count: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
};

@group(0) @binding(0) var<uniform> params: ScanParams;
@group(0) @binding(1) var<storage, read> src: array<u32>;
@group(0) @binding(2) var<storage, read_write> dst: array<u32>;
@group(0) @binding(3) var<storage, read_write> block_sums: array<u32>;

var<workgroup> shared_data: array<u32, 512>;

@compute @workgroup_size(256, 1, 1)
fn scan_blocks(
    @builtin(local_invocation_id) lid_vec: vec3<u32>,
    @builtin(workgroup_id) wg_vec: vec3<u32>,
) {
    let lid = lid_vec.x;
    let wg = wg_vec.x;
    let base = wg * 512u;
    let ai = lid;
    let bi = lid + 256u;
    let gi_a = base + ai;
    let gi_b = base + bi;

    shared_data[ai] = select(0u, src[gi_a], gi_a < params.count);
    shared_data[bi] = select(0u, src[gi_b], gi_b < params.count);

    var offset = 1u;
    for (var d = 256u; d > 0u; d = d >> 1u) {
        workgroupBarrier();
        if (lid < d) {
            let ia = offset * (2u * lid + 1u) - 1u;
            let ib = offset * (2u * lid + 2u) - 1u;
            shared_data[ib] += shared_data[ia];
        }
        offset = offset << 1u;
    }

    if (lid == 0u) {
        block_sums[wg] = shared_data[511u];
        shared_data[511u] = 0u;
    }

    for (var d = 1u; d < 512u; d = d << 1u) {
        offset = offset >> 1u;
        workgroupBarrier();
        if (lid < d) {
            let ia = offset * (2u * lid + 1u) - 1u;
            let ib = offset * (2u * lid + 2u) - 1u;
            let t = shared_data[ia];
            shared_data[ia] = shared_data[ib];
            shared_data[ib] += t;
        }
    }

    workgroupBarrier();
    if (gi_a < params.count) {
        dst[gi_a] = shared_data[ai];
    }
    if (gi_b < params.count) {
        dst[gi_b] = shared_data[bi];
    }
}

@compute @workgroup_size(256, 1, 1)
fn add_offsets(
    @builtin(local_invocation_id) lid_vec: vec3<u32>,
    @builtin(workgroup_id) wg_vec: vec3<u32>,
) {
    let lid = lid_vec.x;
    let wg = wg_vec.x;
    let base = wg * 512u;
    let gi_a = base + lid;
    let gi_b = base + lid + 256u;

    let add_val = block_sums[wg];
    if (gi_a < params.count) {
        dst[gi_a] += add_val;
    }
    if (gi_b < params.count) {
        dst[gi_b] += add_val;
    }
}
