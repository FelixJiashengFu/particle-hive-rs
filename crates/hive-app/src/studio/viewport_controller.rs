use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use egui::Rect;
use hive_gpu::{
    BrushMode, BrushPreview, BrushState, Camera3D, GlassCompositor, GlassFrame, GlassShape,
    OffscreenRenderContext, SceneRenderer, VisualOptions,
};

use crate::app_state::{InteractiveTool, StudioState};
use crate::cli::ColorModeChoice;
use crate::orchestration::{
    backdrop_from_appearance, build_visual_options as build_shared_visual_options,
};
use crate::studio::analytics_controller::AnalyticsController;
use crate::studio::camera_controller::CameraController;
use crate::studio::sim_backend::{GpuSimHandle, SimulationBackend};
use crate::ui::glass;

/// GPU objects of the studio, kept in egui_wgpu's callback resources.
pub struct StudioGpu {
    pub scene: SceneRenderer,
    pub glass: GlassCompositor,
}

/// Renders the scene to the whole window, then the liquid glass of this frame over it.
pub struct ScenePaintCallback {
    sim: GpuSimHandle,
    camera: Camera3D,
    visual: VisualOptions,
    glass: Vec<GlassShape>,
    pixels_per_point: f32,
    frost_taps: u32,
    surface: [f32; 3],
}

impl egui_wgpu::CallbackTrait for ScenePaintCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &egui_wgpu::ScreenDescriptor,
        egui_encoder: &mut wgpu::CommandEncoder,
        callback_resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let [w, h] = screen.size_in_pixels;
        let (w, h) = (w.max(1), h.max(1));
        if let Some(gpu) = callback_resources.get_mut::<StudioGpu>() {
            let _ = self.sim.with_sim("render_to_offscreen", |sim| {
                gpu.scene.render_to_offscreen(OffscreenRenderContext {
                    device,
                    queue,
                    encoder: egui_encoder,
                    sim,
                    camera: &self.camera,
                    visual: &self.visual,
                    width: w,
                    height: h,
                });
            });
            let frame = GlassFrame {
                target_px: [w, h],
                scene_rect_px: [0.0, 0.0, w as f32, h as f32],
                pixels_per_point: self.pixels_per_point,
                surface: self.surface,
                frost_taps: self.frost_taps,
            };
            gpu.glass.prepare(
                device,
                queue,
                egui_encoder,
                gpu.scene.color_texture(),
                &frame,
                &self.glass,
            );
        }
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        render_pass: &mut wgpu::RenderPass<'static>,
        callback_resources: &egui_wgpu::CallbackResources,
    ) {
        if let Some(gpu) = callback_resources.get::<StudioGpu>() {
            gpu.scene.blit_to_pass(render_pass);
            gpu.glass.paint(render_pass);
        }
    }
}

/// Owns `egui_wgpu` render state, viewport interaction, visual options, and offscreen PNG export.
pub struct ViewportController {
    render_state: Option<egui_wgpu::RenderState>,
    /// Of the last frame: the backdrop's patterns are drawn in physical pixels.
    pub pixels_per_point: f32,
    last_spawn_time: Instant,
}

impl ViewportController {
    pub fn new(render_state: Option<egui_wgpu::RenderState>, pixels_per_point: f32) -> Self {
        Self {
            render_state,
            pixels_per_point,
            last_spawn_time: Instant::now(),
        }
    }

    pub fn build_visual_options(
        &self,
        state: &StudioState,
        brush_preview: Option<BrushPreview>,
        clusters: Option<&hive_analytics::ClusterResult>,
    ) -> VisualOptions {
        let (bg_color, bg) = backdrop_from_appearance(&state.appearance, self.pixels_per_point);
        let is_3d = state.sim.effective_config.simulation.three_dimensions;
        let base = build_shared_visual_options(
            &state.visuals,
            is_3d,
            bg_color,
            bg,
            state.tool.selected_orig_id,
            brush_preview,
        );
        let v = &state.visuals;
        let is_scalar = !matches!(
            v.color_mode,
            ColorModeChoice::Type | ColorModeChoice::Cluster
        );
        let scalar_filter_mode = if v.range_lock && is_scalar {
            v.scalar_filter_mode
        } else {
            hive_gpu::ScalarFilterMode::Off
        };
        let is_cluster = v.color_mode == ColorModeChoice::Cluster;
        let (plot_brush_mode, plot_brush_min, plot_brush_max) =
            resolve_plot_brush(state.analytics.active_brush, clusters);
        VisualOptions {
            species_visibility_mask: v.species_visibility_mask,
            scalar_filter_mode,
            scalar_filter_min: v.range_min,
            scalar_filter_max: v.range_max,
            hide_cluster_noise: is_cluster && v.hide_cluster_noise,
            isolate_cluster_id: is_cluster.then_some(v.isolate_cluster_id).flatten(),
            slab_axis_mask: v.slab_axis_mask(is_3d),
            slab_min: v.slab_min,
            slab_max: v.slab_max,
            plot_brush_mode,
            plot_brush_min,
            plot_brush_max,
            ..base
        }
    }

    /// Renders the scene offscreen at `size` and returns tightly packed RGBA8 pixels.
    pub fn render_scene_rgba(
        &self,
        state: &StudioState,
        sim: &GpuSimHandle,
        camera: Camera3D,
        size: [u32; 2],
    ) -> Result<Vec<u8>> {
        let vis = self.build_visual_options(state, None, None);
        let rs = self.render_state.as_ref().context("No render_state")?;
        let mut guard = rs.renderer.write();
        let gpu = guard
            .callback_resources
            .get_mut::<StudioGpu>()
            .context("Studio GPU resources missing")?;
        sim.with_sim("render_scene_rgba", |s| {
            gpu.scene.render_to_rgba(s, &camera, &vis, size[0], size[1])
        })
        .map_err(|e| anyhow::anyhow!("{e}"))?
    }

    /// Renders the scene offscreen at `size` and writes it to `path`.
    pub fn render_scene_png(
        &self,
        state: &StudioState,
        sim: &GpuSimHandle,
        camera: Camera3D,
        path: &Path,
        size: [u32; 2],
    ) -> Result<()> {
        let vis = self.build_visual_options(state, None, None);
        let rs = self.render_state.as_ref().context("No render_state")?;
        let mut guard = rs.renderer.write();
        let gpu = guard
            .callback_resources
            .get_mut::<StudioGpu>()
            .context("Studio GPU resources missing")?;
        sim.with_sim("render_scene_png", |s| {
            gpu.scene
                .render_to_png(s, &camera, &vis, size[0], size[1], path)
        })
        .map_err(|e| anyhow::anyhow!("{e}"))?
    }

    /// Viewport interaction (camera, brushes, picking) over the whole window, under the glass.
    pub fn viewport(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        state: &mut StudioState,
        sim: &GpuSimHandle,
        camera: &mut CameraController,
        analytics: &mut AnalyticsController,
    ) {
        let resp = ui.allocate_rect(rect, egui::Sense::click_and_drag());
        let aspect = (rect.width() / rect.height().max(1.0)).max(1e-3);
        let is_3d = state.sim.effective_config.simulation.three_dimensions;

        let mut brush_preview: Option<BrushPreview> = None;
        let mut active_brush = BrushState::default();

        if let Some(hover_pos) = resp.hover_pos() {
            let uv = [
                ((hover_pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0),
                ((hover_pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0),
            ];
            let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll_y.abs() > 0.01 {
                if state.tool.active_tool.is_brush() {
                    let factor = (1.0 - scroll_y * 0.002).clamp(0.75, 1.35);
                    state.tool.brush_radius = (state.tool.brush_radius * factor).clamp(1.0, 200.0);
                } else {
                    camera.cancel_glide();
                    let zoom_factor = (1.0 - scroll_y * 0.0022).clamp(0.65, 1.45);
                    camera.camera.zoom(zoom_factor);
                }
            }

            if state.tool.active_tool.is_brush() {
                if let Some(hit) = camera.camera.brush_plane_hit(uv, aspect, is_3d) {
                    let gpu_mode = match state.tool.active_tool {
                        InteractiveTool::Attract => BrushMode::Attract,
                        InteractiveTool::Repel => BrushMode::Repel,
                        InteractiveTool::Vortex => BrushMode::Vortex,
                        InteractiveTool::Heat => BrushMode::Heat,
                        InteractiveTool::Freeze => BrushMode::Freeze,
                        _ => BrushMode::Off,
                    };
                    brush_preview = Some(BrushPreview {
                        active: true,
                        mode: gpu_mode,
                        position: hit,
                        radius: state.tool.brush_radius,
                        strength: state.tool.brush_strength,
                    });
                    let primary_down = ui.input(|i| i.pointer.primary_down());
                    if (primary_down && (resp.is_pointer_button_down_on() || resp.dragged()))
                        || resp.clicked()
                    {
                        if state.tool.active_tool == InteractiveTool::Spawn {
                            if resp.clicked()
                                || self.last_spawn_time.elapsed() >= Duration::from_millis(45)
                            {
                                if let Err(err) =
                                    sim.spawn_particle(state.tool.spawn_species_idx, hit, [0.0; 3])
                                {
                                    sim.report_lock_error(state, &err);
                                }
                                self.last_spawn_time = Instant::now();
                            }
                        } else {
                            let (view_dir, _, _, _) = camera.camera.basis();
                            active_brush = BrushState {
                                mode: gpu_mode,
                                position: hit,
                                direction: [view_dir.x, view_dir.y, view_dir.z],
                                radius: state.tool.brush_radius,
                                strength: state.tool.brush_strength,
                            };
                        }
                    }
                }
            }
        }

        if let Err(err) = sim.set_brush(active_brush) {
            sim.report_lock_error(state, &err);
        }

        let drag = resp.drag_delta();
        if resp.dragged_by(egui::PointerButton::Secondary)
            || resp.dragged_by(egui::PointerButton::Middle)
        {
            camera.cancel_glide();
            if is_3d
                && resp.dragged_by(egui::PointerButton::Secondary)
                && state.tool.active_tool.is_brush()
            {
                camera.camera.orbit(-drag.x * 0.008, drag.y * 0.008);
            } else {
                state.chrome.follow_selected = false;
                camera.camera.pan_screen(
                    drag.x / rect.width().max(1.0),
                    drag.y / rect.height().max(1.0),
                    aspect,
                );
            }
        } else if resp.dragged_by(egui::PointerButton::Primary)
            && !state.tool.active_tool.is_brush()
        {
            camera.cancel_glide();
            if is_3d && state.tool.active_tool == InteractiveTool::Orbit {
                camera.camera.orbit(-drag.x * 0.008, drag.y * 0.008);
            } else {
                state.chrome.follow_selected = false;
                camera.camera.pan_screen(
                    drag.x / rect.width().max(1.0),
                    drag.y / rect.height().max(1.0),
                    aspect,
                );
            }
        }

        if resp.clicked()
            && matches!(
                state.tool.active_tool,
                InteractiveTool::Orbit | InteractiveTool::Inspect
            )
        {
            if let Some(pos) = resp.interact_pointer_pos() {
                let uv = [
                    ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0),
                    ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0),
                ];
                if let Some(snap) = analytics.cached_snapshot.clone() {
                    let vis_pick =
                        self.build_visual_options(state, None, analytics.cache.clusters.as_ref());
                    let picked = camera.camera.pick_particle(uv, aspect, &snap, &vis_pick);
                    if picked != state.tool.selected_orig_id {
                        state.chrome.follow_selected = false;
                        analytics.inspected_particle = None;
                    }
                    state.tool.selected_orig_id = picked;
                    if let Some(oid) = picked {
                        analytics.request_particle_readback(state, sim, oid);
                        let targets = analytics.picked_targets(state);
                        analytics.dispatch_targeted(state, sim, targets);
                    }
                }
            }
        }

        let glass_layer = glass::take_layer(ui.ctx());
        let ppp = ui.ctx().pixels_per_point();
        ui.painter().add(egui_wgpu::Callback::new_paint_callback(
            rect,
            ScenePaintCallback {
                sim: sim.clone(),
                camera: camera.camera,
                visual: self.build_visual_options(
                    state,
                    brush_preview,
                    analytics.cache.clusters.as_ref(),
                ),
                glass: glass_layer.to_shapes(&state.chrome.glass, ppp),
                pixels_per_point: ppp,
                frost_taps: state.chrome.glass.frost_taps,
                surface: state.appearance.backdrop().stops[1],
            },
        ));
    }
}

/// Maps the UI's active 2D plot brush selection to GPU shader uniform parameters.
fn resolve_plot_brush(
    brush: Option<crate::app_state::ActivePlotBrush>,
    clusters: Option<&hive_analytics::ClusterResult>,
) -> (hive_gpu::PlotBrushMode, f32, f32) {
    use crate::app_state::ActivePlotBrush;
    use hive_gpu::PlotBrushMode;
    match brush {
        None => (PlotBrushMode::None, 0.0, 0.0),
        Some(ActivePlotBrush::Velocity { min, max }) => {
            (PlotBrushMode::Speed, min.min(max), min.max(max))
        }
        Some(ActivePlotBrush::Density { axis, min, max }) => {
            let mode = match axis {
                0 => PlotBrushMode::PosX,
                1 => PlotBrushMode::PosY,
                _ => PlotBrushMode::PosZ,
            };
            (mode, min.min(max), min.max(max))
        }
        Some(ActivePlotBrush::ClusterSize { min_size, max_size }) => {
            let lo_sz = min_size.min(max_size);
            let hi_sz = min_size.max(max_size);
            if let Some(cl) = clusters {
                // `cl.sizes` is sorted descending by cluster size, so any contiguous size
                // interval maps to a single contiguous range of cluster IDs `[cid_lo, cid_hi]`.
                let mut cid_lo: Option<usize> = None;
                let mut cid_hi: Option<usize> = None;
                for (cid, &sz) in cl.sizes.iter().enumerate() {
                    let s = sz as f32;
                    if s >= lo_sz && s <= hi_sz {
                        cid_lo.get_or_insert(cid);
                        cid_hi = Some(cid);
                    }
                }
                if let (Some(lo), Some(hi)) = (cid_lo, cid_hi) {
                    (PlotBrushMode::ClusterIdRange, lo as f32, hi as f32)
                } else {
                    // Empty match while brush is active -> dims all particles.
                    (PlotBrushMode::ClusterIdRange, 1.0, 0.0)
                }
            } else {
                (PlotBrushMode::None, 0.0, 0.0)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_plot_brush_maps_cluster_sizes_to_contiguous_cid_range() {
        use crate::app_state::ActivePlotBrush;
        use hive_gpu::PlotBrushMode;

        let cl = hive_analytics::ClusterResult {
            assignments_by_orig_id: vec![],
            // Descending order as guaranteed by dbscan_clusters
            sizes: vec![50, 50, 20, 12, 12, 5, 3],
            num_clusters: 7,
            noise_count: 0,
            size_histogram: vec![(3, 1), (5, 1), (12, 2), (20, 1), (50, 2)],
            mean_size: 21.7,
            largest_cluster: 50,
        };
        assert_eq!(
            resolve_plot_brush(
                Some(ActivePlotBrush::ClusterSize {
                    min_size: 11.5,
                    max_size: 12.5,
                }),
                Some(&cl),
            ),
            (PlotBrushMode::ClusterIdRange, 3.0, 4.0)
        );
        assert_eq!(
            resolve_plot_brush(
                Some(ActivePlotBrush::ClusterSize {
                    min_size: 10.0,
                    max_size: 25.0,
                }),
                Some(&cl),
            ),
            (PlotBrushMode::ClusterIdRange, 2.0, 4.0)
        );
        // Empty size range returns inverted bounds so all particles dim cleanly.
        assert_eq!(
            resolve_plot_brush(
                Some(ActivePlotBrush::ClusterSize {
                    min_size: 30.0,
                    max_size: 40.0,
                }),
                Some(&cl),
            ),
            (PlotBrushMode::ClusterIdRange, 1.0, 0.0)
        );
        assert_eq!(
            resolve_plot_brush(Some(ActivePlotBrush::Velocity { min: 2.5, max: 1.0 }), None,),
            (PlotBrushMode::Speed, 1.0, 2.5)
        );
        assert_eq!(
            resolve_plot_brush(
                Some(ActivePlotBrush::Density {
                    axis: 2,
                    min: 10.0,
                    max: 20.0,
                }),
                None,
            ),
            (PlotBrushMode::PosZ, 10.0, 20.0)
        );
    }

    #[test]
    fn species_visibility_toggle_and_isolate_roundtrip() {
        let mut vis = crate::app_state::VisualSettingsState::default();
        assert!(!vis.any_species_hidden(3));
        vis.toggle_species(1);
        assert!(vis.is_species_visible(0));
        assert!(!vis.is_species_visible(1));
        assert!(vis.is_species_visible(2));
        assert!(vis.any_species_hidden(3));

        // Alt-click isolate species 2
        vis.isolate_species(2, 3);
        assert!(!vis.is_species_visible(0));
        assert!(!vis.is_species_visible(1));
        assert!(vis.is_species_visible(2));

        // Alt-click species 2 again restores all
        vis.isolate_species(2, 3);
        assert!(!vis.any_species_hidden(3));
    }
}
