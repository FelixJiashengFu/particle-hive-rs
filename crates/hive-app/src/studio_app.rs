use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use egui::{Key, Modifiers, RichText, ViewportCommand};
use hive_analytics::{
    compute_order_metrics, compute_rdf, compute_thermo, compute_velocity_histogram,
    dbscan_clusters, ClusterOptions,
};
use hive_core::{
    parse_yaml_config, serialize_yaml_config, ParticleSnapshot, PresetInfo, RuntimeOverrides,
};
use hive_gpu::{
    BrushMode, BrushPreview, BrushState, Camera3D, CameraPreset, GpuSimulation, GpuStatsOut,
    SceneRenderer, VisualOptions,
};

use crate::app_state::{InteractiveTool, LeftTab, RightTab, StudioState};
use crate::cli::GuiArgs;
use crate::config_io::LoadedConfig;
use crate::export_helpers::{
    build_summary_json, save_clusters_csv, save_summary_json, save_thermo_csv, save_xyz,
    SummaryContext,
};
use crate::ui::analytics_tab::{show_analytics_tab, AnalyticsAction, AnalyticsCache};
use crate::ui::annealing_tab::show_annealing_tab;
use crate::ui::i18n::{preset_text, studio_window_title, UiLang};
use crate::ui::inspect_overlay::show_viewport_overlays;
use crate::ui::params_tab::show_params_tab;
use crate::ui::presets_tab::show_presets_tab;
use crate::ui::theme::{apply_studio_theme, ACCENT_CYAN, BG_OBSIDIAN, BG_PANEL, TEXT_PRIMARY};
use crate::ui::top_toolbar::{show_top_toolbar, CameraAction, ToolbarAction};
use crate::ui::visuals_tab::show_visuals_tab;
use crate::ui::yaml_tab::{show_yaml_tab, YamlAction};

static APP_ICON_PNG: &[u8] = include_bytes!("../assets/icon.png");

fn load_app_icon() -> Result<egui::IconData> {
    let img = image::load_from_memory(APP_ICON_PNG)
        .context("Failed to decode embedded assets/icon.png")?
        .to_rgba8();
    let (width, height) = img.dimensions();
    Ok(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

struct ScenePaintCallback {
    sim: Arc<Mutex<GpuSimulation>>,
    camera: Camera3D,
    visual: VisualOptions,
    width_px: u32,
    height_px: u32,
}

impl egui_wgpu::CallbackTrait for ScenePaintCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen_descriptor: &egui_wgpu::ScreenDescriptor,
        egui_encoder: &mut wgpu::CommandEncoder,
        callback_resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Some(renderer) = callback_resources.get_mut::<SceneRenderer>() {
            if let Ok(mut sim) = self.sim.lock() {
                renderer.render_to_offscreen(
                    device,
                    queue,
                    egui_encoder,
                    &mut sim,
                    &self.camera,
                    &self.visual,
                    self.width_px.max(1),
                    self.height_px.max(1),
                );
            }
        }
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        render_pass: &mut wgpu::RenderPass<'static>,
        callback_resources: &egui_wgpu::CallbackResources,
    ) {
        if let Some(renderer) = callback_resources.get::<SceneRenderer>() {
            renderer.blit_to_pass(render_pass);
        }
    }
}

/// Interactive `eframe` + `wgpu` Pro Scientific Studio application.
pub struct StudioApp {
    gpu_sim: Arc<Mutex<GpuSimulation>>,
    render_state: Option<egui_wgpu::RenderState>,
    state: StudioState,
    camera: Camera3D,
    analytics: AnalyticsCache,
    cached_snapshot: Option<ParticleSnapshot>,
    last_stats: GpuStatsOut,
    last_spawn_time: Instant,
    last_analytics_poll: Instant,

    gui_args: GuiArgs,
    screenshot_requested: bool,
    screenshot_saved: Arc<AtomicBool>,
    exit_sent: bool,
}

impl StudioApp {
    pub fn launch(loaded: LoadedConfig, gui_args: GuiArgs, lang: UiLang) -> Result<()> {
        let mut viewport = egui::ViewportBuilder::default()
            .with_inner_size([1480.0, 920.0])
            .with_min_inner_size([960.0, 620.0])
            .with_title(studio_window_title(lang))
            .with_drag_and_drop(true);
        if let Ok(icon) = load_app_icon() {
            viewport = viewport.with_icon(Arc::new(icon));
        }

        let mut native_options = eframe::NativeOptions {
            viewport,
            renderer: eframe::Renderer::Wgpu,
            ..Default::default()
        };
        if let egui_wgpu::WgpuSetup::CreateNew(ref mut create_new) =
            native_options.wgpu_options.wgpu_setup
        {
            create_new.power_preference = wgpu::PowerPreference::HighPerformance;
        }

        let initial_yaml = loaded.yaml_text;
        let initial_preset = loaded.preset_id;
        let initial_file = loaded.file_path;

        eframe::run_native(
            "particle-hive-rs",
            native_options,
            Box::new(move |cc| {
                let app = StudioApp::new(
                    cc,
                    &initial_yaml,
                    initial_preset,
                    initial_file,
                    gui_args,
                    lang,
                )
                .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
                Ok(Box::new(app))
            }),
        )
        .map_err(|e| anyhow::anyhow!("eframe native runtime error: {e}"))?;
        Ok(())
    }

    fn new(
        cc: &eframe::CreationContext<'_>,
        yaml: &str,
        preset_id: Option<String>,
        file_path: Option<PathBuf>,
        gui_args: GuiArgs,
        lang: UiLang,
    ) -> Result<Self> {
        apply_studio_theme(&cc.egui_ctx);

        let rs = cc
            .wgpu_render_state
            .clone()
            .context("eframe CreationContext did not provide wgpu_render_state")?;

        let state = StudioState::from_yaml(yaml, preset_id, file_path, 42, lang)?;
        let is_3d = state.effective_config.simulation.three_dimensions;
        let box_arr = state.effective_config.simulation.size.as_array(is_3d);

        let sim = GpuSimulation::new_with_device(
            Arc::new(rs.device.clone()),
            Arc::new(rs.queue.clone()),
            &state.effective_config,
            state.seed,
        )?;
        let snap = sim.readback_snapshot();
        let stats = sim.readback_stats();

        let scene_renderer = SceneRenderer::new(&rs.device, rs.target_format);
        rs.renderer
            .write()
            .callback_resources
            .insert(scene_renderer);

        let mut analytics = AnalyticsCache::new();
        analytics.thermo_history.push(compute_thermo(
            &snap,
            &state.effective_config,
            stats.sum_virial,
        ));
        analytics.msd_tracker.reset(&snap);
        analytics.velocity_hist = Some(compute_velocity_histogram(
            &snap,
            state.analytics.velocity_bins,
        ));
        if state.effective_config.simulation.count <= 8000 {
            analytics.rdf = Some(compute_rdf(
                &snap,
                &state.effective_config,
                state.analytics.rdf_r_max,
                state.analytics.rdf_bins,
            ));
            if state.analytics.auto_order {
                analytics.order = Some(compute_order_metrics(&snap, None));
            }
        }

        let mut cam = Camera3D::for_box(box_arr, is_3d);
        cam.apply_preset(CameraPreset::AutoFit, box_arr, is_3d);

        Ok(Self {
            gpu_sim: Arc::new(Mutex::new(sim)),
            render_state: Some(rs),
            state,
            camera: cam,
            analytics,
            cached_snapshot: Some(snap),
            last_stats: stats,
            last_spawn_time: Instant::now(),
            last_analytics_poll: Instant::now(),
            gui_args,
            screenshot_requested: false,
            screenshot_saved: Arc::new(AtomicBool::new(false)),
            exit_sent: false,
        })
    }

    fn effective_overrides_for_gpu(&self, step: u64) -> RuntimeOverrides {
        let mut ov = self.state.overrides.clone();
        if !self.state.annealing_enabled {
            if ov.sim.target_velocity.is_none() {
                ov.sim.target_velocity = Some(self.state.base_config.simulation.target_velocity);
            }
            if ov.sim.target_velocity_strength.is_none() {
                ov.sim.target_velocity_strength =
                    Some(self.state.base_config.simulation.target_velocity_strength);
            }
        } else if self.state.annealing_stages_dirty {
            if let Some((v2, strength, _, _)) =
                self.state.effective_config.anneal_target_at_step(step)
            {
                if ov.sim.target_velocity.is_none() {
                    ov.sim.target_velocity = Some(v2);
                }
                if ov.sim.target_velocity_strength.is_none() {
                    ov.sim.target_velocity_strength = Some(strength);
                }
            }
        }
        ov
    }

    fn sync_overrides_to_gpu(&mut self) {
        let step = self.gpu_sim.lock().map(|s| s.step_count()).unwrap_or(0);
        let ov = self.effective_overrides_for_gpu(step);
        if let Ok(mut sim) = self.gpu_sim.lock() {
            sim.update_overrides(&ov);
        }
    }

    fn reload_simulation_from_yaml(
        &mut self,
        yaml: &str,
        preset_id: Option<String>,
        file_path: Option<PathBuf>,
        reset_camera: bool,
    ) {
        let lang = self.state.lang;
        match StudioState::from_yaml(yaml, preset_id, file_path, self.state.seed, lang) {
            Ok(mut new_state) => {
                new_state.left_panel_open = self.state.left_panel_open;
                new_state.right_panel_open = self.state.right_panel_open;
                new_state.left_tab = self.state.left_tab;
                new_state.right_tab = self.state.right_tab;
                new_state.fps_calibration = self.state.fps_calibration;
                new_state.target_fps = self.state.target_fps;

                if let Ok(mut sim) = self.gpu_sim.lock() {
                    sim.update_overrides(&RuntimeOverrides::default());
                    sim.reload_config(&new_state.effective_config, new_state.seed);
                    let snap = sim.readback_snapshot();
                    let stats = sim.readback_stats();
                    self.analytics.clear_all();
                    self.analytics.thermo_history.push(compute_thermo(
                        &snap,
                        &new_state.effective_config,
                        stats.sum_virial,
                    ));
                    self.analytics.msd_tracker.reset(&snap);
                    self.analytics.velocity_hist = Some(compute_velocity_histogram(
                        &snap,
                        new_state.analytics.velocity_bins,
                    ));
                    self.cached_snapshot = Some(snap);
                    self.last_stats = stats;
                }

                if reset_camera {
                    let is_3d = new_state.effective_config.simulation.three_dimensions;
                    let box_arr = new_state.effective_config.simulation.size.as_array(is_3d);
                    self.camera
                        .apply_preset(CameraPreset::AutoFit, box_arr, is_3d);
                }
                self.state = new_state;
            }
            Err(err) => {
                self.state.set_status(
                    format!("{}: {err}", lang.tr("YAML 加载失败", "Failed to load YAML")),
                    true,
                );
            }
        }
    }

    fn load_preset(&mut self, preset: &'static PresetInfo) {
        self.reload_simulation_from_yaml(preset.yaml, Some(preset.id.to_string()), None, true);
        let lang = self.state.lang;
        let title = preset_text(lang, preset.id, preset.name, preset.summary).0;
        self.state
            .set_status(format!("{}: {title}", lang.tr("已载入", "Loaded")), false);
    }

    fn reset_simulation(&mut self) {
        let cfg = self.state.base_config.clone();
        let ov = self.effective_overrides_for_gpu(0);
        if let Ok(mut sim) = self.gpu_sim.lock() {
            sim.update_overrides(&ov);
            sim.reload_config(&cfg, self.state.seed);
            let snap = sim.readback_snapshot();
            let stats = sim.readback_stats();
            self.analytics.clear_all();
            self.analytics.thermo_history.push(compute_thermo(
                &snap,
                &self.state.effective_config,
                stats.sum_virial,
            ));
            self.analytics.msd_tracker.reset(&snap);
            self.cached_snapshot = Some(snap);
            self.last_stats = stats;
        }
        self.state.annealing_stages_dirty = false;
        self.state.selected_orig_id = None;
        let msg = self
            .state
            .lang
            .tr("模拟已重置", "Simulation reset")
            .to_string();
        self.state.set_status(msg, false);
    }

    fn step_once(&mut self) {
        if let Ok(mut sim) = self.gpu_sim.lock() {
            sim.step(1);
            self.last_stats = sim.readback_stats();
            let snap = sim.readback_snapshot();
            self.analytics.thermo_history.push(compute_thermo(
                &snap,
                &self.state.effective_config,
                self.last_stats.sum_virial,
            ));
            self.analytics.msd_tracker.sample(&snap);
            self.cached_snapshot = Some(snap);
        }
    }

    fn refresh_analytics_from_snapshot(&mut self, snap: &ParticleSnapshot, force_heavy: bool) {
        let cfg = &self.state.effective_config;
        self.analytics
            .thermo_history
            .push(compute_thermo(snap, cfg, self.last_stats.sum_virial));
        self.analytics.msd_tracker.sample(snap);
        self.analytics.last_sample_step = snap.step;

        let analytics_visible =
            self.state.right_panel_open && self.state.right_tab == RightTab::Analytics;
        if analytics_visible || force_heavy {
            self.analytics.velocity_hist =
                Some(compute_velocity_histogram(snap, self.analytics_bins_vel()));
            if snap.len() <= 12_000 || force_heavy {
                self.analytics.rdf = Some(compute_rdf(
                    snap,
                    cfg,
                    self.state.analytics.rdf_r_max,
                    self.state.analytics.rdf_bins,
                ));
            }
        }

        let need_order = (self.state.analytics.auto_order && analytics_visible)
            || self.state.visuals.color_mode == crate::cli::ColorModeChoice::Order
            || self.state.selected_orig_id.is_some();
        if need_order && (snap.len() <= 12_000 || force_heavy) {
            let ord = compute_order_metrics(snap, None);
            if let Ok(mut sim) = self.gpu_sim.lock() {
                sim.upload_order_params(&ord.primary_by_orig_id(snap));
            }
            self.analytics.order = Some(ord);
        }

        if self.state.analytics.dbscan_auto && (analytics_visible || force_heavy) {
            self.run_dbscan_on_snapshot(snap);
        }
    }

    fn analytics_bins_vel(&self) -> usize {
        self.state.analytics.velocity_bins.max(8)
    }

    fn run_dbscan_on_snapshot(&mut self, snap: &ParticleSnapshot) {
        let filter = self
            .state
            .analytics
            .dbscan_species
            .map(|idx| vec![idx as u32]);
        let res = dbscan_clusters(
            snap,
            &ClusterOptions {
                species_filter: filter,
                radius: self.state.analytics.dbscan_radius,
                min_points: self.state.analytics.dbscan_min_points,
            },
        );
        if let Ok(mut sim) = self.gpu_sim.lock() {
            sim.upload_clusters(&res.assignments_by_orig_id);
        }
        self.analytics.clusters = Some(res);
    }

    fn handle_yaml_open_dialog(&mut self) {
        let lang = self.state.lang;
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("YAML Config", &["yml", "yaml"])
            .pick_file()
        {
            match std::fs::read_to_string(&path) {
                Ok(text) => {
                    self.reload_simulation_from_yaml(&text, None, Some(path.clone()), true);
                    self.state.set_status(
                        format!("{}: {}", lang.tr("已打开", "Opened"), path.display()),
                        false,
                    );
                }
                Err(e) => self
                    .state
                    .set_status(format!("{}: {e}", lang.tr("打开失败", "Open failed")), true),
            }
        }
    }

    fn handle_yaml_save_dialog(&mut self) {
        let lang = self.state.lang;
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("YAML Config", &["yml", "yaml"])
            .set_file_name("simulation.yml")
            .save_file()
        {
            let text = if self.state.yaml_dirty {
                self.state.yaml_text.clone()
            } else {
                serialize_yaml_config(&self.state.effective_config)
                    .unwrap_or_else(|_| self.state.yaml_text.clone())
            };
            match std::fs::write(&path, text) {
                Ok(()) => {
                    self.state.active_file_path = Some(path.clone());
                    self.state.set_status(
                        format!("{}: {}", lang.tr("已保存", "Saved"), path.display()),
                        false,
                    );
                }
                Err(e) => self
                    .state
                    .set_status(format!("{}: {e}", lang.tr("保存失败", "Save failed")), true),
            }
        }
    }

    fn handle_save_png_dialog(&mut self) {
        let lang = self.state.lang;
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("PNG Image", &["png"])
            .set_file_name("render.png")
            .save_file()
        {
            let vis = self.build_visual_options(None);
            let res = if let Some(rs) = &self.render_state {
                let mut guard = rs.renderer.write();
                if let Some(renderer) = guard.callback_resources.get_mut::<SceneRenderer>() {
                    if let Ok(mut sim) = self.gpu_sim.lock() {
                        renderer.render_to_png(&mut sim, &self.camera, &vis, 1920, 1080, &path)
                    } else {
                        Err(anyhow::anyhow!("GPU simulation locked"))
                    }
                } else {
                    Err(anyhow::anyhow!("SceneRenderer missing"))
                }
            } else {
                Err(anyhow::anyhow!("No render_state"))
            };
            match res {
                Ok(()) => self.state.set_status(
                    format!("{}: {}", lang.tr("已保存截图", "Saved PNG"), path.display()),
                    false,
                ),
                Err(e) => self.state.set_status(
                    format!("{}: {e}", lang.tr("截图保存失败", "PNG save failed")),
                    true,
                ),
            }
        }
    }

    fn handle_export_xyz(&mut self) {
        let lang = self.state.lang;
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Extended XYZ", &["xyz"])
            .set_file_name("particles.xyz")
            .save_file()
        {
            let snap = if let Ok(sim) = self.gpu_sim.lock() {
                sim.readback_snapshot()
            } else {
                return;
            };
            match save_xyz(&path, &snap, &self.state.effective_config, false) {
                Ok(()) => self.state.set_status(
                    format!("{}: {}", lang.tr("已导出", "Exported"), path.display()),
                    false,
                ),
                Err(e) => self.state.set_status(
                    format!("{}: {e}", lang.tr("XYZ 导出失败", "XYZ export failed")),
                    true,
                ),
            }
        }
    }

    fn handle_export_csv(&mut self) {
        let lang = self.state.lang;
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("CSV", &["csv"])
            .set_file_name("thermodynamics.csv")
            .save_file()
        {
            match save_thermo_csv(&path, &self.analytics.thermo_history) {
                Ok(()) => self.state.set_status(
                    format!("{}: {}", lang.tr("已导出", "Exported"), path.display()),
                    false,
                ),
                Err(e) => self.state.set_status(
                    format!("{}: {e}", lang.tr("CSV 导出失败", "CSV export failed")),
                    true,
                ),
            }
        }
    }

    fn handle_export_json(&mut self) {
        let lang = self.state.lang;
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("JSON", &["json"])
            .set_file_name("summary.json")
            .save_file()
        {
            let snap = if let Ok(sim) = self.gpu_sim.lock() {
                sim.readback_snapshot()
            } else {
                return;
            };
            let summary = build_summary_json(&SummaryContext {
                config: &self.state.effective_config,
                snapshot: &snap,
                history: &self.analytics.thermo_history,
                virial: self.last_stats.sum_virial,
                order: self.analytics.order.as_ref(),
                clusters: self.analytics.clusters.as_ref(),
                backend: "gpu",
                wall_secs: None,
            });
            match save_summary_json(&path, &summary) {
                Ok(()) => self.state.set_status(
                    format!("{}: {}", lang.tr("已导出", "Exported"), path.display()),
                    false,
                ),
                Err(e) => self.state.set_status(
                    format!("{}: {e}", lang.tr("JSON 导出失败", "JSON export failed")),
                    true,
                ),
            }
        }
    }

    fn handle_export_clusters_csv(&mut self) {
        let lang = self.state.lang;
        let Some(cl) = &self.analytics.clusters else {
            return;
        };
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("CSV", &["csv"])
            .set_file_name("clusters.csv")
            .save_file()
        {
            match save_clusters_csv(&path, cl) {
                Ok(()) => self.state.set_status(
                    format!("{}: {}", lang.tr("已导出", "Exported"), path.display()),
                    false,
                ),
                Err(e) => self.state.set_status(
                    format!(
                        "{}: {e}",
                        lang.tr("聚类 CSV 导出失败", "Clusters CSV failed")
                    ),
                    true,
                ),
            }
        }
    }

    fn handle_camera_action(&mut self, action: CameraAction) {
        let is_3d = self.state.effective_config.simulation.three_dimensions;
        let box_arr = self.state.effective_config.simulation.size.as_array(is_3d);
        let preset = match action {
            CameraAction::Iso => CameraPreset::Iso,
            CameraAction::Xy => CameraPreset::TopXY,
            CameraAction::Xz => CameraPreset::FrontXZ,
            CameraAction::Yz => CameraPreset::SideYZ,
            CameraAction::Fit => CameraPreset::AutoFit,
        };
        self.camera.apply_preset(preset, box_arr, is_3d);
    }

    fn build_visual_options(&self, brush_preview: Option<BrushPreview>) -> VisualOptions {
        VisualOptions {
            color_mode: self.state.visuals.color_mode.to_gpu(),
            colormap: self.state.visuals.colormap.to_gpu(),
            sphere_scale: self.state.visuals.sphere_scale,
            bond_radius_scale: self.state.visuals.bond_radius_scale,
            show_bonds: self.state.visuals.show_bonds,
            show_box: self.state.visuals.show_box,
            show_grid: self.state.visuals.show_grid,
            show_hidden_sites: self.state.visuals.show_hidden_sites,
            show_trails: self.state.visuals.show_trails,
            trail_length: self.state.visuals.trail_length,
            ambient: self.state.visuals.ambient,
            fog_strength: if self.state.effective_config.simulation.three_dimensions {
                self.state.visuals.fog_strength
            } else {
                self.state.visuals.fog_strength * 0.25
            },
            selected_orig_id: self.state.selected_orig_id,
            brush_preview,
            ..Default::default()
        }
    }

    fn process_global_inputs(&mut self, ctx: &egui::Context) {
        let lang = self.state.lang;
        // 1. Drag-and-drop .yml loading
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        if let Some(path) = dropped.into_iter().find(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("yml") || e.eq_ignore_ascii_case("yaml"))
        }) {
            match std::fs::read_to_string(&path) {
                Ok(text) => {
                    self.reload_simulation_from_yaml(&text, None, Some(path.clone()), true);
                    self.state.set_status(
                        format!(
                            "{}: {}",
                            lang.tr("已拖入加载", "Loaded dropped"),
                            path.display()
                        ),
                        false,
                    );
                }
                Err(e) => self.state.set_status(
                    format!("{}: {e}", lang.tr("拖入读取失败", "Drop read failed")),
                    true,
                ),
            }
        }

        // 2. Keyboard shortcuts (when not typing into text fields)
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let (toggle_pause, do_reset, do_step, clear_sel, new_tool) = ctx.input(|i| {
            let toggle_pause = i.key_pressed(Key::Space);
            let do_reset = i.key_pressed(Key::R) && i.modifiers == Modifiers::NONE;
            let do_step = i.key_pressed(Key::Period);
            let clear_sel = i.key_pressed(Key::Escape);
            let tool_keys = [
                (Key::Num1, InteractiveTool::Orbit),
                (Key::Num2, InteractiveTool::Inspect),
                (Key::Num3, InteractiveTool::Attract),
                (Key::Num4, InteractiveTool::Repel),
                (Key::Num5, InteractiveTool::Vortex),
                (Key::Num6, InteractiveTool::Heat),
                (Key::Num7, InteractiveTool::Freeze),
                (Key::Num8, InteractiveTool::Spawn),
            ];
            let new_tool = tool_keys
                .into_iter()
                .find_map(|(k, t)| i.key_pressed(k).then_some(t));
            (toggle_pause, do_reset, do_step, clear_sel, new_tool)
        });

        if toggle_pause {
            self.state.paused = !self.state.paused;
        }
        if do_reset {
            self.reset_simulation();
        }
        if do_step {
            self.step_once();
        }
        if clear_sel {
            self.state.selected_orig_id = None;
        }
        if let Some(t) = new_tool {
            self.state.active_tool = t;
        }
    }

    fn handle_automated_exit_and_screenshot(&mut self, ctx: &egui::Context) {
        let Some(target_frames) = self.gui_args.exit_after_frames else {
            return;
        };
        ctx.request_repaint();

        if let Some(ref shot_path) = self.gui_args.screenshot {
            let trigger_frame = target_frames.saturating_sub(2).max(1);
            if !self.screenshot_requested && self.state.frame_count >= trigger_frame {
                self.screenshot_requested = true;
                let path = shot_path.clone();
                let flag = Arc::clone(&self.screenshot_saved);
                let ctx_c = ctx.clone();
                ctx.request_screenshot(move |img: Arc<egui::ColorImage>| {
                    if let Err(err) = save_color_image_png(&path, &img) {
                        log::error!(
                            "Failed to save GUI screenshot `{}`: {err:#}",
                            path.display()
                        );
                    } else {
                        log::info!("Saved GUI screenshot `{}`", path.display());
                        flag.store(true, Ordering::Release);
                    }
                    ctx_c.request_repaint();
                });
            }

            let saved = self.screenshot_saved.load(Ordering::Acquire);
            if !self.exit_sent
                && ((saved && self.state.frame_count >= target_frames)
                    || self.state.frame_count >= target_frames.saturating_add(45))
            {
                if !saved {
                    let vis = self.build_visual_options(None);
                    if let Some(rs) = &self.render_state {
                        let mut guard = rs.renderer.write();
                        if let Some(renderer) = guard.callback_resources.get_mut::<SceneRenderer>()
                        {
                            if let Ok(mut sim) = self.gpu_sim.lock() {
                                let _ = renderer.render_to_png(
                                    &mut sim,
                                    &self.camera,
                                    &vis,
                                    1440,
                                    900,
                                    shot_path,
                                );
                            }
                        }
                    }
                }
                self.exit_sent = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        } else if !self.exit_sent && self.state.frame_count >= target_frames {
            self.exit_sent = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }
}

impl eframe::App for StudioApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [
            BG_OBSIDIAN.r() as f32 / 255.0,
            BG_OBSIDIAN.g() as f32 / 255.0,
            BG_OBSIDIAN.b() as f32 / 255.0,
            1.0,
        ]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.process_global_inputs(&ctx);

        // 1. Advance GPU simulation if running
        let mut passes_executed = 0u32;
        if !self.state.paused {
            if self.state.annealing_enabled && self.state.annealing_stages_dirty {
                self.sync_overrides_to_gpu();
            }
            let passes = self.state.effective_config.simulation.passes_per_frame;
            if let Ok(mut sim) = self.gpu_sim.lock() {
                sim.step(passes);
                passes_executed = passes;
                self.last_stats = sim.readback_stats();
            }
            ctx.request_repaint();
        }

        if self.state.record_frame_timing(passes_executed) {
            self.sync_overrides_to_gpu();
        }

        // Throttled snapshot readback for inspection HUD & Analytics
        let (cur_step, cur_time, cur_count) = if let Ok(sim) = self.gpu_sim.lock() {
            (
                sim.step_count(),
                sim.sim_time(),
                sim.particle_count() as usize,
            )
        } else {
            (0, 0.0, 0)
        };

        let analytics_interval = if cur_count > 20_000 {
            Duration::from_millis(450)
        } else {
            Duration::from_millis(160)
        };
        let need_inspect_live = self.state.selected_orig_id.is_some() && !self.state.paused;
        let need_periodic_analytics = (!self.state.paused || self.state.frame_count == 2)
            && self.last_analytics_poll.elapsed() >= analytics_interval;

        if need_inspect_live || need_periodic_analytics {
            let snap_opt = if let Ok(sim) = self.gpu_sim.lock() {
                Some(sim.readback_snapshot())
            } else {
                None
            };
            if let Some(snap) = snap_opt {
                if need_periodic_analytics {
                    self.refresh_analytics_from_snapshot(&snap, false);
                    self.last_analytics_poll = Instant::now();
                }
                self.cached_snapshot = Some(snap);
            }
        }

        // 2. Top Toolbar Panel
        let toolbar_frame = egui::Frame::new()
            .fill(BG_PANEL)
            .inner_margin(egui::Margin::symmetric(10, 6));
        let mut toolbar_action = ToolbarAction::None;
        egui::Panel::top("studio_top_toolbar")
            .frame(toolbar_frame)
            .show(ui, |ui| {
                toolbar_action =
                    show_top_toolbar(ui, &mut self.state, cur_step, cur_time, cur_count);
            });

        match toolbar_action {
            ToolbarAction::None => {}
            ToolbarAction::StepOnce => self.step_once(),
            ToolbarAction::ResetSim => self.reset_simulation(),
            ToolbarAction::PassesChanged => self.sync_overrides_to_gpu(),
            ToolbarAction::SelectPreset(p) => self.load_preset(p),
            ToolbarAction::OpenYaml => self.handle_yaml_open_dialog(),
            ToolbarAction::SaveYaml => self.handle_yaml_save_dialog(),
            ToolbarAction::SavePng => self.handle_save_png_dialog(),
            ToolbarAction::ExportXyz => self.handle_export_xyz(),
            ToolbarAction::ExportCsv => self.handle_export_csv(),
            ToolbarAction::ExportJson => self.handle_export_json(),
            ToolbarAction::Camera(cam_act) => self.handle_camera_action(cam_act),
            ToolbarAction::LanguageToggled => {
                ctx.send_viewport_cmd(ViewportCommand::Title(
                    studio_window_title(self.state.lang).to_string(),
                ));
            }
        }

        let lang = self.state.lang;

        // 3. Left Sidebar (Presets | Live Params | Annealing | YAML Editor)
        if self.state.left_panel_open {
            egui::Panel::left("studio_left_sidebar")
                .default_size(345.0)
                .min_size(260.0)
                .max_size(520.0)
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (tab, label) in [
                            (LeftTab::Presets, lang.tr("预设库", "Presets")),
                            (LeftTab::LiveParams, lang.tr("实时参数", "Live Params")),
                            (LeftTab::Annealing, lang.tr("退火调度", "Annealing")),
                            (LeftTab::YamlEditor, lang.tr("YAML 编辑", "YAML Editor")),
                        ] {
                            let active = self.state.left_tab == tab;
                            if ui
                                .selectable_label(
                                    active,
                                    RichText::new(label).strong().color(if active {
                                        ACCENT_CYAN
                                    } else {
                                        TEXT_PRIMARY
                                    }),
                                )
                                .clicked()
                            {
                                self.state.left_tab = tab;
                            }
                        }
                    });
                    ui.separator();

                    match self.state.left_tab {
                        LeftTab::Presets => {
                            if let Some(p) =
                                show_presets_tab(ui, lang, self.state.active_preset_id.as_deref())
                            {
                                self.load_preset(p);
                            }
                        }
                        LeftTab::LiveParams => {
                            if show_params_tab(ui, &mut self.state) {
                                self.sync_overrides_to_gpu();
                            }
                        }
                        LeftTab::Annealing => {
                            if show_annealing_tab(ui, &mut self.state, cur_step) {
                                self.state.annealing_stages_dirty = true;
                                self.sync_overrides_to_gpu();
                            }
                        }
                        LeftTab::YamlEditor => match show_yaml_tab(ui, &mut self.state) {
                            YamlAction::None => {}
                            YamlAction::ApplyHotReload => {
                                let yaml = self.state.yaml_text.clone();
                                let file = self.state.active_file_path.clone();
                                if parse_yaml_config(&yaml).is_ok() {
                                    self.reload_simulation_from_yaml(&yaml, None, file, false);
                                    self.state.set_status(
                                        lang.tr(
                                            "YAML 配置已热重载",
                                            "Hot-reloaded YAML configuration",
                                        ),
                                        false,
                                    );
                                }
                            }
                            YamlAction::OpenFileDialog => self.handle_yaml_open_dialog(),
                            YamlAction::SaveFileDialog => self.handle_yaml_save_dialog(),
                            YamlAction::RevertToActive => {
                                if let Ok(yaml) = serialize_yaml_config(&self.state.base_config) {
                                    self.state.yaml_text = yaml;
                                    self.state.revalidate_yaml_buffer();
                                    self.state.yaml_dirty = false;
                                }
                            }
                        },
                    }
                });
        }

        // 4. Right Sidebar (Visuals | Analytics)
        if self.state.right_panel_open {
            egui::Panel::right("studio_right_sidebar")
                .default_size(365.0)
                .min_size(280.0)
                .max_size(560.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (tab, label) in [
                            (RightTab::Visuals, lang.tr("视觉渲染", "Visuals")),
                            (RightTab::Analytics, lang.tr("统计分析", "Analytics")),
                        ] {
                            let active = self.state.right_tab == tab;
                            if ui
                                .selectable_label(
                                    active,
                                    RichText::new(label).strong().color(if active {
                                        ACCENT_CYAN
                                    } else {
                                        TEXT_PRIMARY
                                    }),
                                )
                                .clicked()
                            {
                                self.state.right_tab = tab;
                            }
                        }
                    });
                    ui.separator();

                    match self.state.right_tab {
                        RightTab::Visuals => {
                            let prev_mode = self.state.visuals.color_mode;
                            show_visuals_tab(ui, &mut self.state);
                            if self.state.visuals.color_mode != prev_mode {
                                if let Some(snap) = self.cached_snapshot.clone() {
                                    match self.state.visuals.color_mode {
                                        crate::cli::ColorModeChoice::Order => {
                                            let ord = compute_order_metrics(&snap, None);
                                            if let Ok(mut sim) = self.gpu_sim.lock() {
                                                sim.upload_order_params(
                                                    &ord.primary_by_orig_id(&snap),
                                                );
                                            }
                                            self.analytics.order = Some(ord);
                                        }
                                        crate::cli::ColorModeChoice::Cluster => {
                                            self.run_dbscan_on_snapshot(&snap);
                                        }
                                        _ => {}
                                    }
                                }
                            }
                        }
                        RightTab::Analytics => {
                            match show_analytics_tab(ui, &mut self.state, &self.analytics) {
                                AnalyticsAction::None => {}
                                AnalyticsAction::ClearThermo => {
                                    self.analytics.thermo_history.clear();
                                }
                                AnalyticsAction::RefreshDistributions => {
                                    let snap_opt = if let Ok(sim) = self.gpu_sim.lock() {
                                        Some(sim.readback_snapshot())
                                    } else {
                                        None
                                    };
                                    if let Some(snap) = snap_opt {
                                        self.refresh_analytics_from_snapshot(&snap, true);
                                        self.cached_snapshot = Some(snap);
                                    }
                                }
                                AnalyticsAction::ResetMsd => {
                                    if let Ok(sim) = self.gpu_sim.lock() {
                                        let snap = sim.readback_snapshot();
                                        self.analytics.msd_tracker.reset(&snap);
                                        self.cached_snapshot = Some(snap);
                                    }
                                }
                                AnalyticsAction::ComputeOrder => {
                                    if let Ok(mut sim) = self.gpu_sim.lock() {
                                        let snap = sim.readback_snapshot();
                                        let ord = compute_order_metrics(&snap, None);
                                        sim.upload_order_params(&ord.primary_by_orig_id(&snap));
                                        self.analytics.order = Some(ord);
                                        self.cached_snapshot = Some(snap);
                                    }
                                }
                                AnalyticsAction::ComputeClusters => {
                                    let snap_opt = if let Ok(sim) = self.gpu_sim.lock() {
                                        Some(sim.readback_snapshot())
                                    } else {
                                        None
                                    };
                                    if let Some(snap) = snap_opt {
                                        self.run_dbscan_on_snapshot(&snap);
                                        self.cached_snapshot = Some(snap);
                                    }
                                }
                                AnalyticsAction::SaveClustersCsv => {
                                    self.handle_export_clusters_csv();
                                }
                            }
                        }
                    }
                });
        }

        // 5. Central 3D/2D Viewport (MUST BE LAST!)
        egui::CentralPanel::no_frame().show(ui, |ui| {
            let rect = ui.available_rect_before_wrap();
            let resp = ui.allocate_rect(rect, egui::Sense::click_and_drag());
            let aspect = (rect.width() / rect.height().max(1.0)).max(1e-3);
            let is_3d = self.state.effective_config.simulation.three_dimensions;

            // Mouse hover & brush projection
            let mut brush_preview: Option<BrushPreview> = None;
            let mut active_brush = BrushState::default();

            if let Some(hover_pos) = resp.hover_pos() {
                let uv = [
                    ((hover_pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0),
                    ((hover_pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0),
                ];

                // Scroll wheel handling
                let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
                if scroll_y.abs() > 0.01 {
                    if self.state.active_tool.is_brush() {
                        let factor = (1.0 - scroll_y * 0.002).clamp(0.75, 1.35);
                        self.state.brush_radius =
                            (self.state.brush_radius * factor).clamp(1.0, 200.0);
                    } else {
                        let zoom_factor = (1.0 - scroll_y * 0.0022).clamp(0.65, 1.45);
                        self.camera.zoom(zoom_factor);
                    }
                }

                if self.state.active_tool.is_brush() {
                    if let Some(hit) = self.camera.brush_plane_hit(uv, aspect, is_3d) {
                        let gpu_mode = match self.state.active_tool {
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
                            radius: self.state.brush_radius,
                            strength: self.state.brush_strength,
                        });

                        let primary_down = ui.input(|i| i.pointer.primary_down());
                        if (primary_down && (resp.is_pointer_button_down_on() || resp.dragged()))
                            || resp.clicked()
                        {
                            if self.state.active_tool == InteractiveTool::Spawn {
                                if resp.clicked()
                                    || self.last_spawn_time.elapsed() >= Duration::from_millis(45)
                                {
                                    if let Ok(mut sim) = self.gpu_sim.lock() {
                                        sim.spawn_particle(
                                            self.state.spawn_species_idx,
                                            hit,
                                            [0.0, 0.0, 0.0],
                                        );
                                    }
                                    self.last_spawn_time = Instant::now();
                                }
                            } else {
                                let (view_dir, _, _, _) = self.camera.basis();
                                active_brush = BrushState {
                                    mode: gpu_mode,
                                    position: hit,
                                    direction: [view_dir.x, view_dir.y, view_dir.z],
                                    radius: self.state.brush_radius,
                                    strength: self.state.brush_strength,
                                };
                            }
                        }
                    }
                }
            }

            if let Ok(mut sim) = self.gpu_sim.lock() {
                sim.set_brush(active_brush);
            }

            // Camera Orbit / Pan / Pick
            if resp.dragged_by(egui::PointerButton::Secondary)
                || resp.dragged_by(egui::PointerButton::Middle)
            {
                let d = resp.drag_delta();
                if is_3d
                    && resp.dragged_by(egui::PointerButton::Secondary)
                    && self.state.active_tool.is_brush()
                {
                    self.camera.orbit(-d.x * 0.008, d.y * 0.008);
                } else {
                    self.camera.pan_screen(
                        d.x / rect.width().max(1.0),
                        d.y / rect.height().max(1.0),
                        aspect,
                    );
                }
            } else if resp.dragged_by(egui::PointerButton::Primary)
                && !self.state.active_tool.is_brush()
            {
                let d = resp.drag_delta();
                if is_3d && self.state.active_tool == InteractiveTool::Orbit {
                    self.camera.orbit(-d.x * 0.008, d.y * 0.008);
                } else {
                    self.camera.pan_screen(
                        d.x / rect.width().max(1.0),
                        d.y / rect.height().max(1.0),
                        aspect,
                    );
                }
            }

            if resp.clicked()
                && matches!(
                    self.state.active_tool,
                    InteractiveTool::Orbit | InteractiveTool::Inspect
                )
            {
                if let Some(pos) = resp.interact_pointer_pos() {
                    let uv = [
                        ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0),
                        ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0),
                    ];
                    let snap = if let Ok(sim) = self.gpu_sim.lock() {
                        let s = sim.readback_snapshot();
                        self.cached_snapshot = Some(s.clone());
                        Some(s)
                    } else {
                        self.cached_snapshot.clone()
                    };
                    if let Some(ref snap) = snap {
                        self.state.selected_orig_id = self.camera.pick_particle(
                            uv,
                            aspect,
                            snap,
                            self.state.visuals.sphere_scale,
                            self.state.visuals.show_hidden_sites,
                        );
                    }
                }
            }

            // Render GPU scene into CentralPanel
            let ppp = ctx.pixels_per_point();
            let width_px = (rect.width() * ppp).round().max(1.0) as u32;
            let height_px = (rect.height() * ppp).round().max(1.0) as u32;
            let visual_options = self.build_visual_options(brush_preview);

            ui.painter().add(egui_wgpu::Callback::new_paint_callback(
                rect,
                ScenePaintCallback {
                    sim: Arc::clone(&self.gpu_sim),
                    camera: self.camera,
                    visual: visual_options,
                    width_px,
                    height_px,
                },
            ));

            // Particle Inspection & Viewport Hint HUD Overlays
            show_viewport_overlays(
                ui,
                rect,
                &mut self.state,
                self.cached_snapshot.as_ref(),
                self.analytics.order.as_ref(),
                self.analytics.clusters.as_ref(),
            );
        });

        self.handle_automated_exit_and_screenshot(&ctx);
    }
}

fn save_color_image_png(path: &Path, img: &egui::ColorImage) -> Result<()> {
    let w = img.width() as u32;
    let h = img.height() as u32;
    if w == 0 || h == 0 {
        anyhow::bail!("Screenshot image has zero dimensions ({w}x{h})");
    }
    let bg = [
        BG_OBSIDIAN.r() as u16,
        BG_OBSIDIAN.g() as u16,
        BG_OBSIDIAN.b() as u16,
    ];
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for px in img.pixels() {
        let a = px.a() as u16;
        let inv_a = 255u16.saturating_sub(a);
        let r = (px.r() as u16 + (bg[0] * inv_a + 127) / 255).min(255) as u8;
        let g = (px.g() as u16 + (bg[1] * inv_a + 127) / 255).min(255) as u8;
        let b = (px.b() as u16 + (bg[2] * inv_a + 127) / 255).min(255) as u8;
        rgba.extend_from_slice(&[r, g, b, 255]);
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let out = image::RgbaImage::from_raw(w, h, rgba)
        .context("Failed to create RgbaImage from egui screenshot")?;
    out.save(path)
        .with_context(|| format!("Failed to save screenshot PNG `{}`", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_color_image_png_writes_valid_opaque_png() {
        let pixels = vec![
            egui::Color32::from_rgba_unmultiplied(200, 100, 50, 255),
            egui::Color32::from_rgba_unmultiplied(10, 20, 30, 128),
            egui::Color32::from_rgba_unmultiplied(0, 255, 255, 255),
            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 0),
        ];
        let img = egui::ColorImage::new([2, 2], pixels);
        let tmp = std::env::temp_dir().join("hive_app_screenshot_unit_test.png");
        save_color_image_png(&tmp, &img).expect("save png");

        let decoded = image::open(&tmp).expect("read png").to_rgba8();
        assert_eq!(decoded.dimensions(), (2, 2));
        for p in decoded.pixels() {
            assert_eq!(p[3], 255);
        }
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn embedded_app_icon_has_transparent_corners_and_opaque_center() {
        let icon = load_app_icon().expect("decode embedded app icon");
        assert_eq!(icon.width, 256);
        assert_eq!(icon.height, 256);
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
        // Top-left corner (0, 0) must be fully transparent
        assert_eq!(icon.rgba[3], 0, "top-left corner alpha must be 0");
        // Center (128, 128) must be fully opaque
        let center_alpha = icon.rgba[(128 * 256 + 128) * 4 + 3];
        assert_eq!(center_alpha, 255, "center alpha must be 255");
    }
}
