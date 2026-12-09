use anyhow::Context;

/// Synchronously maps `buffer` for reading, passes the mapped bytes to `f`, and always unmaps
/// the buffer once mapped before returning.
pub(crate) fn map_buffer_read_sync<T>(
    device: &wgpu::Device,
    buffer: &wgpu::Buffer,
    label: &str,
    f: impl FnOnce(&[u8]) -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    let slice = buffer.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |res| {
        let _ = tx.send(res);
    });
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    rx.recv()
        .with_context(|| format!("GPU readback `{label}` channel closed"))?
        .with_context(|| format!("Failed to map GPU readback buffer `{label}`"))?;

    let result = match slice
        .get_mapped_range()
        .with_context(|| format!("Failed to get mapped range for GPU readback `{label}`"))
    {
        Ok(mapped) => f(&mapped),
        Err(err) => Err(err),
    };
    buffer.unmap();
    result
}

#[cfg(test)]
mod tests {
    use super::map_buffer_read_sync;
    use pollster::block_on;

    fn headless_device() -> Option<(wgpu::Device, wgpu::Queue)> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            ..Default::default()
        }))
        .ok()?;
        block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("readback_test_device"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            experimental_features: Default::default(),
            memory_hints: Default::default(),
            trace: Default::default(),
        }))
        .ok()
    }

    #[test]
    fn map_buffer_read_sync_propagates_mapping_and_callback_errors() {
        let Some((device, _queue)) = headless_device() else {
            eprintln!("Skipping readback GPU test: no suitable GPU adapter available");
            return;
        };

        // 1. Callback error is propagated and buffer is still unmapped cleanly.
        let readable = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("test_readable"),
            size: 16,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let cb_err = map_buffer_read_sync(
            &device,
            &readable,
            "cb_fail",
            |_bytes| -> anyhow::Result<()> { anyhow::bail!("simulated parse error") },
        )
        .expect_err("callback error should propagate");
        assert!(cb_err.to_string().contains("simulated parse error"));

        // Verify the buffer was unmapped by mapping it again successfully.
        let len = map_buffer_read_sync(&device, &readable, "cb_retry", |bytes| Ok(bytes.len()))
            .expect("buffer should be unmapped and re-mappable");
        assert_eq!(len, 16);

        // 2. Mapping a buffer without MAP_READ returns an error with context instead of panicking.
        let non_mappable = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("test_non_mappable"),
            size: 16,
            usage: wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let map_err = map_buffer_read_sync(&device, &non_mappable, "bad_map", |b| Ok(b.len()))
            .expect_err("mapping non-MAP_READ buffer should fail");
        let _ = block_on(scope.pop());
        assert!(
            map_err.to_string().contains("bad_map"),
            "error should include label context: {map_err:#}"
        );
    }
}
