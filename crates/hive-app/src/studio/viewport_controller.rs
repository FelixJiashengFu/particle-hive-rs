use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use egui::Rect;
use hive_gpu::{
    BrushMode, BrushPreview, BrushState, Camera3D, GlassCompositor, GlassFrame, GlassShape,
    SceneRenderer, VisualOptions,
};

use crate::app_state::{InteractiveTool, StudioState};
use crate::cli::ColorModeChoice;
use crate::studio::analytics_controller::AnalyticsController;
use crate::studio::camera_controller::CameraController;
use crate::studio::sim_backend::{GpuSimHandle, SimulationBackend};
use crate::ui::glass;
use crate::ui::visuals_tab::LegendRange;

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
                gpu.scene.render_to_offscreen(
                    device,
                    queue,
                    egui_encoder,
                    sim,
                    &self.camera,
                    &self.visual,
                    w,
                    h,
                );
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
    ) -> VisualOptions {
        let v = &state.visuals;
        let style = state.appearance.backdrop_style(self.pixels_per_point);
        let bg = style.stops[1];
        VisualOptions {
            color_mode: v.color_mode.to_gpu(),
            colormap: v.colormap.to_gpu(),
            sphere_scale: v.sphere_scale,
            bond_radius_scale: v.bond_radius_scale,
            show_bonds: v.show_bonds,
            show_box: v.show_box,
            show_grid: v.show_grid,
            show_hidden_sites: v.show_hidden_sites,
            show_trails: v.show_trails,
            trail_length: v.trail_length,
            ambient: v.ambient,
            fog_strength: if state.sim.effective_config.simulation.three_dimensions {
                v.fog_strength
            } else {
                v.fog_strength * 0.25
            },
            background_color: [bg[0], bg[1], bg[2], 1.0],
            background: hive_gpu::SceneBackground::Styled(style),
            selected_orig_id: state.tool.selected_orig_id,
            brush_preview,
            color_range_min: v.range_lock.then_some(v.range_min),
            color_range_max: v.range_lock.then_some(v.range_max),
        }
    }

    /// The live data range of the current colour mode, from the cached snapshot.
    pub fn legend_range(state: &StudioState, analytics: &AnalyticsController) -> LegendRange {
        let v = &state.visuals;
        if v.range_lock {
            return LegendRange::Locked(v.range_min, v.range_max);
        }
        let Some(snap) = &analytics.cached_snapshot else {
            return LegendRange::Unknown;
        };
        let mag = |a: &[f32; 3]| (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
        let values: Vec<f32> = match v.color_mode {
            ColorModeChoice::Type => return LegendRange::Species,
            ColorModeChoice::Cluster => return LegendRange::Discrete,
            ColorModeChoice::Speed => snap.velocities.iter().map(mag).collect(),
            ColorModeChoice::Force => snap.forces.iter().map(mag).collect(),
            ColorModeChoice::Energy => snap.potential_energies.clone(),
            ColorModeChoice::Neighbors => snap.local_counts.clone(),
            ColorModeChoice::Order => match &analytics.cache.order {
                Some(o) if snap.is_3d => o.per_particle_q6.clone(),
                Some(o) => o.per_particle_psi6.clone(),
                None => return LegendRange::Unknown,
            },
        };
        let (lo, hi) = values
            .iter()
            .copied()
            .filter(|x| x.is_finite())
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), x| {
                (lo.min(x), hi.max(x))
            });
        if lo.is_finite() && hi.is_finite() {
            // The shader keeps order parameters on 0..1 when they fit in it.
            if v.color_mode == ColorModeChoice::Order && lo >= 0.0 && hi <= 1.0 {
                return LegendRange::Auto(0.0, 1.0);
            }
            LegendRange::Auto(lo, hi)
        } else {
            LegendRange::Unknown
        }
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
        let vis = self.build_visual_options(state, None);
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
                match sim.readback_snapshot() {
                    Ok(snap) => {
                        let picked = camera.camera.pick_particle(
                            uv,
                            aspect,
                            &snap,
                            state.visuals.sphere_scale,
                            state.visuals.show_hidden_sites,
                        );
                        if picked != state.tool.selected_orig_id {
                            state.chrome.follow_selected = false;
                        }
                        state.tool.selected_orig_id = picked;
                        analytics.cached_snapshot = Some(Arc::new(snap));
                    }
                    Err(err) => sim.report_lock_error(state, &err),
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
                visual: self.build_visual_options(state, brush_preview),
                glass: glass_layer.to_shapes(&state.chrome.glass, ppp),
                pixels_per_point: ppp,
                frost_taps: state.chrome.glass.frost_taps,
                surface: state.appearance.backdrop().stops[1],
            },
        ));
    }
}
