use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use crate::limits::{
    GpuLimitError, GpuLimitsValidator, MAX_PREFIX_SUM_ELEMENTS, PREFIX_SUM_BLOCK_ELEMS,
};

const BLOCK_ELEMS: u32 = PREFIX_SUM_BLOCK_ELEMS;

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, Pod, Zeroable)]
struct ScanParams {
    count: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
}

/// Multi-level GPU Blelloch exclusive prefix sum pipeline (`<= 512^3` elements, zero CPU roundtrip).
pub struct PrefixSumPipeline {
    scan_pipeline: wgpu::ComputePipeline,
    add_pipeline: wgpu::ComputePipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    params_l0: wgpu::Buffer,
    params_l1: wgpu::Buffer,
    params_l2: wgpu::Buffer,
    sums_l1: wgpu::Buffer,
    scanned_l1: wgpu::Buffer,
    sums_l2: wgpu::Buffer,
    scanned_l2: wgpu::Buffer,
    sums_l3: wgpu::Buffer,
    max_elements: u32,
    cached_count: u32,
}

impl PrefixSumPipeline {
    pub fn new(device: &wgpu::Device, max_elements: u32) -> Result<Self, GpuLimitError> {
        let max_elems = max_elements.max(1);
        let validator = GpuLimitsValidator::from_device(device);
        let (max_l1, max_l2) = validator.validate_prefix_sum(max_elems, MAX_PREFIX_SUM_ELEMENTS)?;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("prefix_sum_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/prefix_sum.wgsl").into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("prefix_sum_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("prefix_sum_layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let scan_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("prefix_sum_scan_blocks"),
            layout: Some(&pipeline_layout),
            module: &shader,
            entry_point: Some("scan_blocks"),
            compilation_options: Default::default(),
            cache: None,
        });

        let add_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("prefix_sum_add_offsets"),
            layout: Some(&pipeline_layout),
            module: &shader,
            entry_point: Some("add_offsets"),
            compilation_options: Default::default(),
            cache: None,
        });

        let mk_uniform = |label: &str| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: bytemuck::bytes_of(&ScanParams::default()),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            })
        };

        let mk_u32_buf = |label: &str, count: u32| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: (count.max(1) as u64) * 4,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            })
        };

        Ok(Self {
            scan_pipeline,
            add_pipeline,
            bind_group_layout,
            params_l0: mk_uniform("prefix_sum_p0"),
            params_l1: mk_uniform("prefix_sum_p1"),
            params_l2: mk_uniform("prefix_sum_p2"),
            sums_l1: mk_u32_buf("prefix_sum_l1", max_l1),
            scanned_l1: mk_u32_buf("prefix_sum_scanned_l1", max_l1),
            sums_l2: mk_u32_buf("prefix_sum_l2", max_l2),
            scanned_l2: mk_u32_buf("prefix_sum_scanned_l2", max_l2),
            sums_l3: mk_u32_buf("prefix_sum_l3", 4),
            max_elements: max_elems,
            cached_count: u32::MAX,
        })
    }

    pub fn prepare_bind_groups(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        src: &wgpu::Buffer,
        dst: &wgpu::Buffer,
        count: u32,
    ) -> Result<PrefixSumDispatch, GpuLimitError> {
        let validator = GpuLimitsValidator::from_device(device);
        let (num_l1, num_l2) = validator.validate_prefix_sum(count, self.max_elements)?;
        let n = count.max(1);

        if self.cached_count != n {
            queue.write_buffer(
                &self.params_l0,
                0,
                bytemuck::bytes_of(&ScanParams {
                    count: n,
                    ..Default::default()
                }),
            );
            queue.write_buffer(
                &self.params_l1,
                0,
                bytemuck::bytes_of(&ScanParams {
                    count: num_l1,
                    ..Default::default()
                }),
            );
            queue.write_buffer(
                &self.params_l2,
                0,
                bytemuck::bytes_of(&ScanParams {
                    count: num_l2,
                    ..Default::default()
                }),
            );
            self.cached_count = n;
        }

        let mk_bg = |label: &str,
                     params: &wgpu::Buffer,
                     s: &wgpu::Buffer,
                     d: &wgpu::Buffer,
                     bs: &wgpu::Buffer| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &self.bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: params.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: s.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: d.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: bs.as_entire_binding(),
                    },
                ],
            })
        };

        let bg_l0 = mk_bg("ps_bg_l0", &self.params_l0, src, dst, &self.sums_l1);
        let bg_l1 = mk_bg(
            "ps_bg_l1",
            &self.params_l1,
            &self.sums_l1,
            &self.scanned_l1,
            &self.sums_l2,
        );
        let bg_l2 = mk_bg(
            "ps_bg_l2",
            &self.params_l2,
            &self.sums_l2,
            &self.scanned_l2,
            &self.sums_l3,
        );
        let bg_add_l1 = mk_bg(
            "ps_bg_add_l1",
            &self.params_l1,
            src,
            &self.scanned_l1,
            &self.scanned_l2,
        );
        let bg_add_l0 = mk_bg("ps_bg_add_l0", &self.params_l0, src, dst, &self.scanned_l1);

        Ok(PrefixSumDispatch {
            count,
            num_l1,
            num_l2,
            bg_l0,
            bg_l1,
            bg_l2,
            bg_add_l1,
            bg_add_l0,
        })
    }

    pub fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        d: &PrefixSumDispatch,
    ) -> Result<(), GpuLimitError> {
        if d.count == 0 {
            return Ok(());
        }
        if d.num_l2 > 1 {
            let num_l3 = d.num_l2.div_ceil(BLOCK_ELEMS);
            if num_l3 > 1 {
                return Err(GpuLimitError::PrefixSumElementsExceeded {
                    requested: d.count,
                    max_supported: MAX_PREFIX_SUM_ELEMENTS,
                });
            }
        }
        let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("prefix_sum_pass"),
            timestamp_writes: None,
        });
        cpass.set_pipeline(&self.scan_pipeline);
        cpass.set_bind_group(0, &d.bg_l0, &[]);
        cpass.dispatch_workgroups(d.num_l1, 1, 1);

        if d.num_l1 > 1 {
            cpass.set_bind_group(0, &d.bg_l1, &[]);
            cpass.dispatch_workgroups(d.num_l2, 1, 1);

            if d.num_l2 > 1 {
                cpass.set_bind_group(0, &d.bg_l2, &[]);
                cpass.dispatch_workgroups(1, 1, 1);

                cpass.set_pipeline(&self.add_pipeline);
                cpass.set_bind_group(0, &d.bg_add_l1, &[]);
                cpass.dispatch_workgroups(d.num_l2, 1, 1);
            }

            cpass.set_pipeline(&self.add_pipeline);
            cpass.set_bind_group(0, &d.bg_add_l0, &[]);
            cpass.dispatch_workgroups(d.num_l1, 1, 1);
        }
        Ok(())
    }
}

pub struct PrefixSumDispatch {
    pub count: u32,
    pub num_l1: u32,
    pub num_l2: u32,
    bg_l0: wgpu::BindGroup,
    bg_l1: wgpu::BindGroup,
    bg_l2: wgpu::BindGroup,
    bg_add_l1: wgpu::BindGroup,
    bg_add_l0: wgpu::BindGroup,
}

#[cfg(test)]
mod tests {
    use super::*;
    use pollster::block_on;

    fn run_gpu_scan(input: &[u32]) -> Vec<u32> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            ..Default::default()
        }))
        .expect("GPU adapter required");
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("prefix_sum_test_dev"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            experimental_features: Default::default(),
            memory_hints: Default::default(),
            trace: Default::default(),
        }))
        .expect("GPU device required");

        let n = input.len() as u32;
        let mut pipeline = PrefixSumPipeline::new(&device, n.max(1)).expect("valid prefix sum");

        let src = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("ps_src"),
            contents: bytemuck::cast_slice(input),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let dst = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ps_dst"),
            size: (input.len() as u64) * 4,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ps_readback"),
            size: (input.len() as u64) * 4,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let dispatch = pipeline
            .prepare_bind_groups(&device, &queue, &src, &dst, n)
            .expect("prepare prefix sum");
        let mut encoder = device.create_command_encoder(&Default::default());
        pipeline
            .encode(&mut encoder, &dispatch)
            .expect("encode prefix sum");
        encoder.copy_buffer_to_buffer(&dst, 0, &readback, 0, (input.len() as u64) * 4);
        queue.submit(Some(encoder.finish()));

        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv().unwrap().unwrap();
        let data = slice.get_mapped_range().unwrap();
        let out: Vec<u32> = bytemuck::cast_slice(&data).to_vec();
        drop(data);
        readback.unmap();
        out
    }

    #[test]
    fn gpu_prefix_sum_matches_cpu_scan() {
        for &size in &[1usize, 63, 256, 4097, 65536, 262144] {
            let input: Vec<u32> = (0..size).map(|i| ((i * 17 + 3) % 13) as u32).collect();
            let mut expected = Vec::with_capacity(size);
            let mut acc = 0u32;
            for &x in &input {
                expected.push(acc);
                acc += x;
            }
            let got = run_gpu_scan(&input);
            assert_eq!(got, expected, "mismatch for size={size}");
        }
    }
}
