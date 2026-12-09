use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use egui::{Key, Modifiers, Pos2, Rect, ViewportCommand};
use hive_analytics::{
    compute_order_metrics, compute_rdf, compute_thermo, compute_velocity_histogram,
    dbscan_clusters, density_profile, number_density, rdf_shells, structure_factor, ClusterOptions,
    ClusterResult, DensityProfile, OrderMetrics, RdfResult, RdfShells, StructureFactor,
    VelocityHistogram,
};
use hive_core::{
    parse_yaml_config, serialize_yaml_config, IntegratorMode, ParticleSnapshot, PresetInfo,
    RuntimeOverrides, SimulationConfig, ThermostatMode, MAX_PASSES_PER_FRAME,
};
use hive_gpu::{
    BrushMode, BrushPreview, BrushState, Camera3D, CameraPreset, GlassCompositor, GlassFrame,
    GlassShape, GpuSimulation, GpuStatsOut, SceneRenderer, VisualOptions,
};

use crate::actions::{CameraAction, StudioAction};
use crate::app_state::{InteractiveTool, LeftTab, RecordingState, RightTab, StudioState, UiPrefs};
use crate::cli::{ColorModeChoice, GuiArgs, UiDemo};
use crate::config_io::{read_yaml_file_bounded, LoadedConfig};
use crate::export_helpers::{
    build_summary_json, save_clusters_csv, save_summary_json, save_thermo_csv, save_xyz,
    SummaryContext,
};
use crate::ui::analytics_tab::{show_analytics_tab, AnalyticsAction, AnalyticsCache};
use crate::ui::annealing_tab::show_annealing_tab;
use crate::ui::appearance_tab::show_appearance_tab;
use crate::ui::dock::{self, StudioLayout, Telemetry, GAP};
use crate::ui::glass::{self, GlassKind};
use crate::ui::i18n::{preset_text, studio_window_title, UiLang};
use crate::ui::inspect_overlay::{show_inspector, InspectAction};
use crate::ui::palette::{show_help, show_palette, ModalFocusState, PaletteState};
use crate::ui::panels::{self, DockSide, PanelId};
use crate::ui::params_tab::show_params_tab;
use crate::ui::presets_tab::show_presets_tab;
use crate::ui::theme::{apply_palette, install_fonts, BG_OBSIDIAN};
use crate::ui::themes::{find_theme, Palette, UiTone};
use crate::ui::toasts::{show_toasts, ToastKind};
use crate::ui::visuals_tab::{show_visuals_tab, LegendRange};
use crate::ui::yaml_tab::{show_yaml_tab, YamlAction};

static APP_ICON_PNG: &[u8] = include_bytes!("../assets/icon.png");

/// The NVE energy-drift readout measures from the first sample at or after this step.
const ENERGY_REFERENCE_STEP: u64 = 200;

/// Particle count cap for automatic / distribution-refresh heavy analytics (RDF, order).
const HEAVY_ANALYTICS_PARTICLE_CAP: usize = 12_000;

/// How long a camera move (fit, view presets) glides.
const CAMERA_GLIDE: Duration = Duration::from_millis(480);

struct AnalyticsJob {
    sim_generation: u64,
    snapshot: Arc<ParticleSnapshot>,
    config: SimulationConfig,
    compute_distributions: bool,
    compute_rdf: bool,
    velocity_bins: usize,
    rdf_r_max: f32,
    rdf_bins: usize,
    density_axis: usize,
    density_bins: usize,
    compute_order: bool,
    compute_clusters: bool,
    cluster_options: ClusterOptions,
}

struct OrderJobOutput {
    order: OrderMetrics,
    primary_by_orig_id: Vec<f32>,
    orig_ids: Vec<u32>,
    sim_time: f64,
    is_3d: bool,
}

struct AnalyticsJobResult {
    sim_generation: u64,
    velocity_hist: Option<VelocityHistogram>,
    rdf: Option<(RdfResult, Option<RdfShells>, Option<StructureFactor>)>,
    density: Option<DensityProfile>,
    order: Option<OrderJobOutput>,
    clusters: Option<ClusterResult>,
}

struct AnalyticsWorker {
    job_tx: mpsc::Sender<AnalyticsJob>,
    result_rx: mpsc::Receiver<AnalyticsJobResult>,
    generation: Arc<AtomicU64>,
}

impl AnalyticsWorker {
    fn spawn(egui_ctx: Option<egui::Context>) -> Self {
        let (job_tx, job_rx) = mpsc::channel::<AnalyticsJob>();
        let (result_tx, result_rx) = mpsc::channel::<AnalyticsJobResult>();
        let generation = Arc::new(AtomicU64::new(0));
        let worker_gen = Arc::clone(&generation);

        let _ = thread::Builder::new()
            .name("hive-analytics-worker".into())
            .spawn(move || Self::worker_loop(job_rx, result_tx, worker_gen, egui_ctx));

        Self {
            job_tx,
            result_rx,
            generation,
        }
    }

    fn current_generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    fn bump_generation(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::AcqRel) + 1
    }

    fn submit(&self, job: AnalyticsJob) {
        let _ = self.job_tx.send(job);
    }

    fn try_recv(&self) -> std::result::Result<AnalyticsJobResult, mpsc::TryRecvError> {
        self.result_rx.try_recv()
    }

    fn worker_loop(
        job_rx: mpsc::Receiver<AnalyticsJob>,
        result_tx: mpsc::Sender<AnalyticsJobResult>,
        generation: Arc<AtomicU64>,
        egui_ctx: Option<egui::Context>,
    ) {
        while let Ok(first_job) = job_rx.recv() {
            let cur_gen = generation.load(Ordering::Acquire);
            let mut active: Option<AnalyticsJob> =
                (first_job.sim_generation == cur_gen).then_some(first_job);

            // Coalesce queued jobs so rapid polling/slider updates do not build a backlog,
            // while preserving any requested work flags for the current simulation generation.
            while let Ok(next_job) = job_rx.try_recv() {
                let latest_gen = generation.load(Ordering::Acquire);
                if next_job.sim_generation != latest_gen {
                    continue;
                }
                active = match active {
                    Some(prev) if prev.sim_generation == latest_gen => {
                        let mut merged = next_job;
                        merged.compute_distributions |= prev.compute_distributions;
                        merged.compute_rdf |= prev.compute_rdf;
                        merged.compute_order |= prev.compute_order;
                        merged.compute_clusters |= prev.compute_clusters;
                        Some(merged)
                    }
                    _ => Some(next_job),
                };
            }

            let Some(job) = active else {
                continue;
            };
            let is_stale = || generation.load(Ordering::Acquire) != job.sim_generation;
            if is_stale() {
                continue;
            }

            let mut out = AnalyticsJobResult {
                sim_generation: job.sim_generation,
                velocity_hist: None,
                rdf: None,
                density: None,
                order: None,
                clusters: None,
            };

            if job.compute_distributions {
                out.velocity_hist =
                    Some(compute_velocity_histogram(&job.snapshot, job.velocity_bins));
                if is_stale() {
                    continue;
                }
                if job.compute_rdf {
                    let rdf = compute_rdf(&job.snapshot, &job.config, job.rdf_r_max, job.rdf_bins);
                    let rho = number_density(&job.snapshot);
                    let shells = rdf_shells(&rdf.r_bins, &rdf.total_gr, rho, job.snapshot.is_3d);
                    let structure =
                        structure_factor(&rdf.r_bins, &rdf.total_gr, rho, job.snapshot.is_3d, 140);
                    out.rdf = Some((rdf, shells, structure));
                    if is_stale() {
                        continue;
                    }
                }
                out.density = density_profile(&job.snapshot, job.density_axis, job.density_bins);
                if is_stale() {
                    continue;
                }
            }

            if job.compute_order {
                let order = compute_order_metrics(&job.snapshot, None);
                let primary_by_orig_id = order.primary_by_orig_id(&job.snapshot);
                out.order = Some(OrderJobOutput {
                    order,
                    primary_by_orig_id,
                    orig_ids: job.snapshot.orig_ids.clone(),
                    sim_time: job.snapshot.sim_time,
                    is_3d: job.snapshot.is_3d,
                });
                if is_stale() {
                    continue;
                }
            }

            if job.compute_clusters {
                out.clusters = Some(dbscan_clusters(&job.snapshot, &job.cluster_options));
                if is_stale() {
                    continue;
                }
            }

            if result_tx.send(out).is_err() {
                break;
            }
            if let Some(ctx) = &egui_ctx {
                ctx.request_repaint();
            }
        }
    }
}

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

/// GPU objects of the studio, kept in egui_wgpu's callback resources.
struct StudioGpu {
    scene: SceneRenderer,
    glass: GlassCompositor,
}

/// Renders the scene to the whole window, then the liquid glass of this frame over it.
struct ScenePaintCallback {
    sim: Arc<Mutex<GpuSimulation>>,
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
            match self.sim.lock() {
                Ok(mut sim) => {
                    gpu.scene.render_to_offscreen(
                        device,
                        queue,
                        egui_encoder,
                        &mut sim,
                        &self.camera,
                        &self.visual,
                        w,
                        h,
                    );
                }
                Err(poisoned) => {
                    log::error!(
                        "GPU simulation mutex poisoned during ScenePaintCallback::prepare: {poisoned}"
                    );
                }
            }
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

#[derive(Debug, Clone, Copy)]
struct CameraGlide {
    from: Camera3D,
    to: Camera3D,
    start: Instant,
}

type PendingResult = Arc<Mutex<Option<std::result::Result<PathBuf, String>>>>;

/// Panels glide into place on this spring when docked, undocked or dropped.
const SPRING_DOCK: (f32, f32) = (19.0, 0.86);

/// A panel held by its grip.
#[derive(Debug, Clone, Copy)]
struct PanelDrag {
    id: PanelId,
    /// Where the pointer holds the ghost: x as a share of its width, y in points from its top.
    grab: egui::Vec2,
    size: egui::Vec2,
    start: Pos2,
    ghost: Rect,
}

/// Interactive `eframe` + `wgpu` Liquid Glass Studio application.
pub struct StudioApp {
    gpu_sim: Arc<Mutex<GpuSimulation>>,
    render_state: Option<egui_wgpu::RenderState>,
    state: StudioState,
    camera: Camera3D,
    camera_glide: Option<CameraGlide>,
    /// Frame the camera into the free space once the layout is known (startup, new preset).
    pending_fit: bool,
    layout: Option<StudioLayout>,
    /// The panel being dragged by its grip.
    panel_drag: Option<PanelDrag>,
    /// The panel drawn on top: the last one touched.
    front_panel: PanelId,
    /// The palette egui was last styled with (restyled only when the theme changes).
    applied_palette: Option<Palette>,
    /// Of the last frame: the backdrop's patterns are drawn in physical pixels.
    pixels_per_point: f32,
    /// The free region the panels settle on (normalised centre and size): when it changes,
    /// the camera glides so the scene keeps its place in it.
    settled_free: Option<([f32; 2], [f32; 2])>,
    analytics: AnalyticsCache,
    analytics_worker: AnalyticsWorker,
    cached_snapshot: Option<Arc<ParticleSnapshot>>,
    last_stats: GpuStatsOut,
    last_telemetry: (u64, f64, usize),
    pending_analytics_snapshot: bool,
    last_spawn_time: Instant,
    last_analytics_poll: Instant,
    last_inspect_poll: Instant,
    palette: PaletteState,
    help_focus: ModalFocusState,
    studio_shot: PendingResult,

    gui_args: GuiArgs,
    screenshot_requested: bool,
    screenshot_saved: Arc<AtomicBool>,
    exit_sent: bool,
}

impl StudioApp {
    pub fn launch(loaded: LoadedConfig, gui_args: GuiArgs, lang: Option<UiLang>) -> Result<()> {
        let title_lang = lang.unwrap_or_else(UiLang::detect_system);
        let mut viewport = egui::ViewportBuilder::default()
            .with_inner_size([1480.0, 920.0])
            .with_min_inner_size([960.0, 620.0])
            .with_title(studio_window_title(title_lang))
            .with_app_id("particle-hive-rs")
            .with_drag_and_drop(true);
        if let Ok(icon) = load_app_icon() {
            viewport = viewport.with_icon(Arc::new(icon));
        }

        let mut native_options = eframe::NativeOptions {
            viewport,
            renderer: eframe::Renderer::Wgpu,
            persist_window: !gui_args.fresh && gui_args.exit_after_frames.is_none(),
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
        lang: Option<UiLang>,
    ) -> Result<Self> {
        install_fonts(&cc.egui_ctx);

        let rs = cc
            .wgpu_render_state
            .clone()
            .context("eframe CreationContext did not provide wgpu_render_state")?;

        let use_saved = !gui_args.fresh && gui_args.exit_after_frames.is_none();
        if !use_saved {
            // eframe restores egui's own memory (scroll offsets, popups, areas) regardless:
            // a fresh or automated session starts from none of it.
            cc.egui_ctx.memory_mut(|m| *m = egui::Memory::default());
        }
        let saved: Option<UiPrefs> = if use_saved {
            cc.storage
                .and_then(|s| eframe::get_value(s, UiPrefs::STORAGE_KEY))
        } else {
            None
        };
        let lang = lang
            .or_else(|| saved.as_ref().and_then(UiPrefs::saved_lang))
            .unwrap_or_else(UiLang::detect_system);
        cc.egui_ctx.send_viewport_cmd(ViewportCommand::Title(
            studio_window_title(lang).to_string(),
        ));

        let mut state = StudioState::from_yaml(yaml, preset_id, file_path, 42, lang)?;
        if let Some(prefs) = &saved {
            prefs.apply_to(&mut state);
        }
        if let Some(theme) = &gui_args.theme {
            match find_theme(theme) {
                Some(t) => state.appearance.theme_id = t.id.to_string(),
                None => log::warn!("unknown theme {theme:?}; see `particle-hive-rs themes`"),
            }
        }
        if let Some(layout) = gui_args.layout {
            state.panels.apply_preset(layout.to_preset());
        }
        let mut palette = PaletteState::default();
        let mut help_focus = ModalFocusState::default();
        match gui_args.ui_demo {
            Some(UiDemo::Palette) => palette.open(&cc.egui_ctx),
            Some(UiDemo::Help) => {
                state.help_open = true;
                help_focus.on_open(&cc.egui_ctx);
            }
            Some(UiDemo::Analytics) => state.right_tab = RightTab::Analytics,
            Some(UiDemo::Brush) => state.active_tool = InteractiveTool::Vortex,
            Some(UiDemo::Appearance) => state.right_tab = RightTab::Appearance,
            Some(UiDemo::Stats) => {
                state.right_tab = RightTab::Analytics;
                state.analytics.jump_to = Some(1);
            }
            Some(UiDemo::Inspect) | None => {}
        }
        let is_3d = state.effective_config.simulation.three_dimensions;
        let box_arr = state.effective_config.simulation.size.as_array(is_3d);

        let sim = GpuSimulation::new_with_device(
            Arc::new(rs.device.clone()),
            Arc::new(rs.queue.clone()),
            &state.effective_config,
            state.seed,
        )?;
        let snap = sim.readback_snapshot();
        let stats = sim.readback_stats()?;
        let initial_telemetry = (
            sim.step_count(),
            sim.sim_time(),
            sim.particle_count() as usize,
        );
        if gui_args.ui_demo == Some(UiDemo::Inspect) && !snap.is_empty() {
            state.selected_orig_id = Some(snap.orig_ids[snap.len() / 2]);
        }

        rs.renderer.write().callback_resources.insert(StudioGpu {
            scene: SceneRenderer::new(&rs.device, rs.target_format),
            glass: GlassCompositor::new(&rs.device, rs.target_format),
        });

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
        analytics.n_particles = snap.len();
        analytics.set_density(
            &snap,
            state.analytics.density_axis,
            state.analytics.density_bins,
        );
        if state.effective_config.simulation.count <= 8000 {
            let rdf = compute_rdf(
                &snap,
                &state.effective_config,
                state.analytics.rdf_r_max,
                state.analytics.rdf_bins,
            );
            analytics.set_rdf(rdf, &snap);
            if state.analytics.auto_order {
                let ord = compute_order_metrics(&snap, None);
                analytics.set_order(ord, &snap);
            }
        }

        let mut cam = Camera3D::for_box(box_arr, is_3d);
        cam.apply_preset(CameraPreset::AutoFit, box_arr, is_3d);

        let analytics_worker = AnalyticsWorker::spawn(Some(cc.egui_ctx.clone()));

        let mut app = Self {
            gpu_sim: Arc::new(Mutex::new(sim)),
            render_state: Some(rs),
            state,
            camera: cam,
            camera_glide: None,
            pending_fit: true,
            layout: None,
            panel_drag: None,
            front_panel: PanelId::Inspector,
            applied_palette: None,
            pixels_per_point: cc.egui_ctx.pixels_per_point(),
            settled_free: None,
            analytics,
            analytics_worker,
            cached_snapshot: Some(Arc::new(snap)),
            last_stats: stats,
            last_telemetry: initial_telemetry,
            pending_analytics_snapshot: false,
            last_spawn_time: Instant::now(),
            last_analytics_poll: Instant::now(),
            last_inspect_poll: Instant::now(),
            palette,
            help_focus,
            studio_shot: Arc::new(Mutex::new(None)),
            gui_args,
            screenshot_requested: false,
            screenshot_saved: Arc::new(AtomicBool::new(false)),
            exit_sent: false,
        };
        // A saved colour mode may need order parameters or clusters before its first frame.
        app.on_color_mode_changed();
        Ok(app)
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

    fn with_gpu_sim<R>(
        &mut self,
        context: &str,
        f: impl FnOnce(&mut GpuSimulation) -> R,
    ) -> Option<R> {
        let mut guard = lock_gpu_sim_with_state(&self.gpu_sim, &mut self.state, context)?;
        Some(f(&mut guard))
    }

    fn recover_poisoned_sim(&mut self, cfg: &hive_core::SimulationConfig) -> Result<()> {
        let rs = self
            .render_state
            .as_ref()
            .context("Cannot recover GPU simulation: render_state unavailable")?;
        let new_sim = GpuSimulation::new_with_device(
            Arc::new(rs.device.clone()),
            Arc::new(rs.queue.clone()),
            cfg,
            self.state.seed,
        )?;
        self.gpu_sim = Arc::new(Mutex::new(new_sim));
        self.state.gpu_fault = None;
        self.pending_analytics_snapshot = false;
        Ok(())
    }

    fn sync_overrides_to_gpu(&mut self) {
        let Some(step) = self.with_gpu_sim("sync_overrides_step", |s| s.step_count()) else {
            return;
        };
        let ov = self.effective_overrides_for_gpu(step);
        self.with_gpu_sim("sync_overrides", |sim| {
            sim.update_overrides(&ov);
        });
    }

    /// Fresh analytics for a just-(re)initialised simulation: thermo, MSD origin and velocity
    /// histogram. (The drift readout takes its reference once the start-up has relaxed.)
    fn restart_analytics(&mut self, snap: &ParticleSnapshot, stats: GpuStatsOut) {
        self.analytics_worker.bump_generation();
        self.analytics.clear_all();
        self.analytics.thermo_history.push(compute_thermo(
            snap,
            &self.state.effective_config,
            stats.sum_virial,
        ));
        self.analytics.msd_tracker.reset(snap);
        self.analytics.velocity_hist = Some(compute_velocity_histogram(
            snap,
            self.state.analytics.velocity_bins.max(8),
        ));
        self.analytics.n_particles = snap.len();
        self.analytics.set_density(
            snap,
            self.state.analytics.density_axis,
            self.state.analytics.density_bins,
        );
        self.last_stats = stats;
    }

    fn reload_simulation_from_yaml(
        &mut self,
        yaml: &str,
        preset_id: Option<String>,
        file_path: Option<PathBuf>,
        reset_camera: bool,
    ) -> bool {
        let lang = self.state.lang;
        match StudioState::from_yaml(yaml, preset_id, file_path, self.state.seed, lang) {
            Ok(mut new_state) => {
                self.state.carry_interface_to(&mut new_state);
                if self.gpu_sim.is_poisoned() {
                    if let Err(err) = self.recover_poisoned_sim(&new_state.effective_config) {
                        self.state.set_status(
                            format!(
                                "{}: {err}",
                                lang.tr("GPU 重新加载失败", "Failed to reload GPU simulation")
                            ),
                            true,
                        );
                        return false;
                    }
                } else {
                    let cfg = new_state.effective_config.clone();
                    let seed = new_state.seed;
                    let reload_res = self.with_gpu_sim("reload_config", |sim| {
                        sim.update_overrides(&RuntimeOverrides::default());
                        sim.reload_config(&cfg, seed)
                    });
                    match reload_res {
                        Some(Ok(())) => {}
                        Some(Err(err)) => {
                            self.state.set_status(
                                format!(
                                    "{}: {err}",
                                    lang.tr("GPU 配置超出限制", "Simulation exceeds GPU limits")
                                ),
                                true,
                            );
                            return false;
                        }
                        None => return false,
                    }
                }

                self.state = new_state;
                self.pending_analytics_snapshot = false;
                let snap_stats = self.with_gpu_sim("reload_initial_readback", |sim| {
                    let telem = (
                        sim.step_count(),
                        sim.sim_time(),
                        sim.particle_count() as usize,
                    );
                    (sim.readback_snapshot(), sim.readback_stats(), telem)
                });
                if let Some((snap, stats_res, telem)) = snap_stats {
                    self.last_telemetry = telem;
                    match stats_res {
                        Ok(stats) => self.restart_analytics(&snap, stats),
                        Err(err) => {
                            log::error!("Initial stats readback failed after reload: {err}");
                            self.state.set_status(
                                format!(
                                    "{}: {err}",
                                    lang.tr("统计回读失败", "Stats readback failed")
                                ),
                                true,
                            );
                            self.restart_analytics(&snap, GpuStatsOut::default());
                        }
                    }
                    self.cached_snapshot = Some(Arc::new(snap));
                }
                if reset_camera {
                    self.frame_camera(CameraPreset::AutoFit, false);
                    self.pending_fit = true;
                }
                true
            }
            Err(err) => {
                self.state.set_status(
                    format!("{}: {err}", lang.tr("YAML 加载失败", "Failed to load YAML")),
                    true,
                );
                false
            }
        }
    }

    fn load_preset(&mut self, preset: &'static PresetInfo) {
        if self.reload_simulation_from_yaml(preset.yaml, Some(preset.id.to_string()), None, true) {
            let lang = self.state.lang;
            let title = preset_text(lang, preset.id, preset.name, preset.summary).0;
            self.state.notify(
                format!("{}: {title}", lang.tr("已载入", "Loaded")),
                ToastKind::Success,
            );
        }
    }

    fn reset_simulation(&mut self) {
        let cfg = self.state.base_config.clone();
        let ov = self.effective_overrides_for_gpu(0);
        let lang = self.state.lang;

        if self.gpu_sim.is_poisoned() {
            let effective = cfg.apply_overrides(&ov);
            if let Err(err) = self.recover_poisoned_sim(&effective) {
                self.state.set_status(
                    format!("{}: {err}", lang.tr("GPU 重置失败", "GPU reset failed")),
                    true,
                );
                return;
            }
        } else {
            let seed = self.state.seed;
            let reload_res = self.with_gpu_sim("reset_simulation", |sim| {
                sim.update_overrides(&ov);
                sim.reload_config(&cfg, seed)
            });
            match reload_res {
                Some(Ok(())) => {}
                Some(Err(err)) => {
                    self.state.set_status(
                        format!(
                            "{}: {err}",
                            lang.tr("模拟重置失败", "Simulation reset failed")
                        ),
                        true,
                    );
                    return;
                }
                None => return,
            }
        }

        self.pending_analytics_snapshot = false;
        let snap_stats = self.with_gpu_sim("reset_initial_readback", |sim| {
            let telem = (
                sim.step_count(),
                sim.sim_time(),
                sim.particle_count() as usize,
            );
            (sim.readback_snapshot(), sim.readback_stats(), telem)
        });
        if let Some((snap, stats_res, telem)) = snap_stats {
            self.last_telemetry = telem;
            let stats = match stats_res {
                Ok(s) => s,
                Err(err) => {
                    log::error!("Stats readback failed after reset: {err}");
                    self.state.set_status(
                        format!(
                            "{}: {err}",
                            lang.tr("统计回读失败", "Stats readback failed")
                        ),
                        true,
                    );
                    GpuStatsOut::default()
                }
            };
            self.restart_analytics(&snap, stats);
            let snap = Arc::new(snap);
            if self.state.analytics.auto_order && snap.len() <= HEAVY_ANALYTICS_PARTICLE_CAP {
                self.enqueue_order_job(Arc::clone(&snap));
            }
            self.cached_snapshot = Some(snap);
        }
        self.state.annealing_stages_dirty = false;
        self.state.selected_orig_id = None;
        self.state.follow_selected = false;
        let msg = self
            .state
            .lang
            .tr("模拟已重置", "Simulation reset")
            .to_string();
        self.state.set_status(msg, false);
    }

    fn step_once(&mut self) {
        let lang = self.state.lang;
        let stepped = self.with_gpu_sim("step_once", |sim| {
            sim.step(1);
            let stats_res = sim.readback_stats();
            let snap = sim.readback_snapshot();
            let telem = (
                sim.step_count(),
                sim.sim_time(),
                sim.particle_count() as usize,
            );
            (stats_res, snap, telem)
        });
        if let Some((stats_res, snap, telem)) = stepped {
            self.last_telemetry = telem;
            match stats_res {
                Ok(stats) => self.last_stats = stats,
                Err(err) => {
                    log::error!("GPU stats readback failed during step_once: {err}");
                    self.state.set_status(
                        format!(
                            "{}: {err}",
                            lang.tr("统计回读失败", "Stats readback failed")
                        ),
                        true,
                    );
                }
            }
            self.analytics.thermo_history.push(compute_thermo(
                &snap,
                &self.state.effective_config,
                self.last_stats.sum_virial,
            ));
            self.analytics.msd_tracker.sample(&snap);
            self.cached_snapshot = Some(Arc::new(snap));
        }
    }

    fn sample_time_series(&mut self, snap: &ParticleSnapshot) {
        let cfg = &self.state.effective_config;
        let point = compute_thermo(snap, cfg, self.last_stats.sum_virial);
        // Random starts overlap and relax violently (forces are clipped, so energy is not
        // conserved then): the NVE drift is measured from the first sample after that.
        if self.analytics.energy_reference.is_none() && snap.step >= ENERGY_REFERENCE_STEP {
            self.analytics.energy_reference = Some(point.total_energy as f64);
        }
        self.analytics.thermo_history.push(point);
        self.analytics.msd_tracker.sample(snap);
        self.analytics.last_sample_step = snap.step;
        self.analytics.n_particles = snap.len();
    }

    fn build_cluster_options(&self) -> ClusterOptions {
        let filter = self
            .state
            .analytics
            .dbscan_species
            .map(|idx| vec![idx as u32]);
        ClusterOptions {
            species_filter: filter,
            radius: self.state.analytics.dbscan_radius,
            min_points: self.state.analytics.dbscan_min_points,
        }
    }

    fn enqueue_distribution_refresh(&self, snap: Arc<ParticleSnapshot>) {
        let compute_rdf = snap.len() <= HEAVY_ANALYTICS_PARTICLE_CAP;
        self.analytics_worker.submit(AnalyticsJob {
            sim_generation: self.analytics_worker.current_generation(),
            snapshot: snap,
            config: self.state.effective_config.clone(),
            compute_distributions: true,
            compute_rdf,
            velocity_bins: self.analytics_bins_vel(),
            rdf_r_max: self.state.analytics.rdf_r_max,
            rdf_bins: self.state.analytics.rdf_bins,
            density_axis: self.state.analytics.density_axis,
            density_bins: self.state.analytics.density_bins,
            compute_order: false,
            compute_clusters: false,
            cluster_options: self.build_cluster_options(),
        });
    }

    fn enqueue_periodic_analytics(&self, snap: Arc<ParticleSnapshot>) {
        let analytics_visible =
            self.state.panels.inspector.open && self.state.right_tab == RightTab::Analytics;
        let compute_distributions = analytics_visible;
        let compute_rdf = analytics_visible && snap.len() <= HEAVY_ANALYTICS_PARTICLE_CAP;
        let need_order = (self.state.analytics.auto_order && analytics_visible)
            || self.state.visuals.color_mode == ColorModeChoice::Order
            || self.state.selected_orig_id.is_some();
        let compute_order = need_order && snap.len() <= HEAVY_ANALYTICS_PARTICLE_CAP;
        let compute_clusters = self.state.analytics.dbscan_auto && analytics_visible;

        if !(compute_distributions || compute_order || compute_clusters) {
            return;
        }
        self.analytics_worker.submit(AnalyticsJob {
            sim_generation: self.analytics_worker.current_generation(),
            snapshot: snap,
            config: self.state.effective_config.clone(),
            compute_distributions,
            compute_rdf,
            velocity_bins: self.analytics_bins_vel(),
            rdf_r_max: self.state.analytics.rdf_r_max,
            rdf_bins: self.state.analytics.rdf_bins,
            density_axis: self.state.analytics.density_axis,
            density_bins: self.state.analytics.density_bins,
            compute_order,
            compute_clusters,
            cluster_options: self.build_cluster_options(),
        });
    }

    fn enqueue_order_job(&self, snap: Arc<ParticleSnapshot>) {
        self.analytics_worker.submit(AnalyticsJob {
            sim_generation: self.analytics_worker.current_generation(),
            snapshot: snap,
            config: self.state.effective_config.clone(),
            compute_distributions: false,
            compute_rdf: false,
            velocity_bins: self.analytics_bins_vel(),
            rdf_r_max: self.state.analytics.rdf_r_max,
            rdf_bins: self.state.analytics.rdf_bins,
            density_axis: self.state.analytics.density_axis,
            density_bins: self.state.analytics.density_bins,
            compute_order: true,
            compute_clusters: false,
            cluster_options: self.build_cluster_options(),
        });
    }

    fn enqueue_cluster_job(&self, snap: Arc<ParticleSnapshot>) {
        self.analytics_worker.submit(AnalyticsJob {
            sim_generation: self.analytics_worker.current_generation(),
            snapshot: snap,
            config: self.state.effective_config.clone(),
            compute_distributions: false,
            compute_rdf: false,
            velocity_bins: self.analytics_bins_vel(),
            rdf_r_max: self.state.analytics.rdf_r_max,
            rdf_bins: self.state.analytics.rdf_bins,
            density_axis: self.state.analytics.density_axis,
            density_bins: self.state.analytics.density_bins,
            compute_order: false,
            compute_clusters: true,
            cluster_options: self.build_cluster_options(),
        });
    }

    fn poll_analytics_worker(&mut self, ctx: &egui::Context) {
        let cur_gen = self.analytics_worker.current_generation();
        let mut updated = false;
        while let Ok(res) = self.analytics_worker.try_recv() {
            if res.sim_generation != cur_gen {
                continue;
            }
            if let Some(vh) = res.velocity_hist {
                self.analytics.velocity_hist = Some(vh);
                updated = true;
            }
            if let Some((rdf, shells, structure)) = res.rdf {
                self.analytics.rdf = Some(rdf);
                self.analytics.shells = shells;
                self.analytics.structure = structure;
                updated = true;
            }
            if let Some(density) = res.density {
                self.analytics.density = Some(density);
                updated = true;
            }
            if let Some(ord) = res.order {
                self.with_gpu_sim("upload_order_params", |sim| {
                    sim.upload_order_params(&ord.primary_by_orig_id);
                });
                self.analytics
                    .set_order_values(ord.order, ord.orig_ids, ord.sim_time, ord.is_3d);
                updated = true;
            }
            if let Some(clusters) = res.clusters {
                self.with_gpu_sim("upload_clusters", |sim| {
                    sim.upload_clusters(&clusters.assignments_by_orig_id);
                });
                self.analytics.clusters = Some(clusters);
                updated = true;
            }
        }
        if updated {
            ctx.request_repaint();
        }
    }

    fn analytics_bins_vel(&self) -> usize {
        self.state.analytics.velocity_bins.max(8)
    }

    fn run_dbscan_on_snapshot(&mut self, snap: &ParticleSnapshot) {
        let res = dbscan_clusters(snap, &self.build_cluster_options());
        self.with_gpu_sim("upload_clusters", |sim| {
            sim.upload_clusters(&res.assignments_by_orig_id);
        });
        self.analytics.clusters = Some(res);
    }

    fn handle_yaml_open_dialog(&mut self) {
        let lang = self.state.lang;
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("YAML Config", &["yml", "yaml"])
            .pick_file()
        {
            match read_yaml_file_bounded(&path) {
                Ok(text) => {
                    self.reload_simulation_from_yaml(&text, None, Some(path.clone()), true);
                    self.state.notify(
                        format!("{}: {}", lang.tr("已打开", "Opened"), path.display()),
                        ToastKind::Success,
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
                    self.state.notify(
                        format!("{}: {}", lang.tr("已保存", "Saved"), path.display()),
                        ToastKind::Success,
                    );
                }
                Err(e) => self
                    .state
                    .set_status(format!("{}: {e}", lang.tr("保存失败", "Save failed")), true),
            }
        }
    }

    /// Renders the scene offscreen at `size` and writes it to `path`.
    /// The camera for images of the scene alone (PNG export, recordings): the view is framed
    /// into the space the panels leave free, which a picture without panels does not need.
    fn export_camera(&self) -> Camera3D {
        let mut cam = self.camera;
        if let (Some(free), Some(layout)) = (self.settled_free, self.layout.as_ref()) {
            let aspect = layout.screen.width() / layout.screen.height().max(1.0);
            cam.reframe_region(free, ([0.5, 0.5], [1.0, 1.0]), aspect);
        }
        cam
    }

    fn render_scene_png(&mut self, path: &Path, size: [u32; 2]) -> Result<()> {
        let vis = self.build_visual_options(None);
        let camera = self.export_camera();
        let rs = self
            .render_state
            .as_ref()
            .context("No render_state")?
            .clone();
        let mut guard = rs.renderer.write();
        let gpu = guard
            .callback_resources
            .get_mut::<StudioGpu>()
            .context("Studio GPU resources missing")?;
        let mut sim = lock_gpu_sim_with_state(&self.gpu_sim, &mut self.state, "render_scene_png")
            .context("GPU simulation mutex is poisoned")?;
        gpu.scene
            .render_to_png(&mut sim, &camera, &vis, size[0], size[1], path)
    }

    fn handle_save_png_dialog(&mut self) {
        let lang = self.state.lang;
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("PNG Image", &["png"])
            .set_file_name("render.png")
            .save_file()
        {
            match self.render_scene_png(&path, [1920, 1080]) {
                Ok(()) => self.state.notify(
                    format!("{}: {}", lang.tr("已保存截图", "Saved PNG"), path.display()),
                    ToastKind::Success,
                ),
                Err(e) => self.state.set_status(
                    format!("{}: {e}", lang.tr("截图保存失败", "PNG save failed")),
                    true,
                ),
            }
        }
    }

    /// Saves the whole window, glass included, once egui has the next frame's pixels.
    fn handle_studio_screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("PNG Image", &["png"])
            .set_file_name("studio.png")
            .save_file()
        else {
            return;
        };
        let slot = Arc::clone(&self.studio_shot);
        let ctx_c = ctx.clone();
        ctx.request_screenshot(move |img: Arc<egui::ColorImage>| {
            let res = save_color_image_png(&path, &img)
                .map(|()| path.clone())
                .map_err(|e| format!("{e:#}"));
            if let Ok(mut s) = slot.lock() {
                *s = Some(res);
            }
            ctx_c.request_repaint();
        });
    }

    fn handle_export_xyz(&mut self) {
        let lang = self.state.lang;
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Extended XYZ", &["xyz"])
            .set_file_name("particles.xyz")
            .save_file()
        {
            let Some(snap) = self.with_gpu_sim("export_xyz", |sim| sim.readback_snapshot()) else {
                return;
            };
            match save_xyz(&path, &snap, &self.state.effective_config, false) {
                Ok(()) => self.state.notify(
                    format!("{}: {}", lang.tr("已导出", "Exported"), path.display()),
                    ToastKind::Success,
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
                Ok(()) => self.state.notify(
                    format!("{}: {}", lang.tr("已导出", "Exported"), path.display()),
                    ToastKind::Success,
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
            let Some(snap) = self.with_gpu_sim("export_json", |sim| sim.readback_snapshot()) else {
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
                msd: Some(self.analytics.msd_tracker.history()),
                rdf: self.analytics.rdf.as_ref(),
                annealing: self.state.annealing_enabled,
                equilibration_discard: self.state.analytics.stats_discard as f64,
                msd_fit_skip: self.state.analytics.msd_fit_skip as f64,
            });
            match save_summary_json(&path, &summary) {
                Ok(()) => self.state.notify(
                    format!("{}: {}", lang.tr("已导出", "Exported"), path.display()),
                    ToastKind::Success,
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
                Ok(()) => self.state.notify(
                    format!("{}: {}", lang.tr("已导出", "Exported"), path.display()),
                    ToastKind::Success,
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

    fn toggle_recording(&mut self) {
        let lang = self.state.lang;
        if let Some(rec) = self.state.recording.take() {
            self.state.notify(
                format!(
                    "{} {} {} → {}",
                    lang.tr("录制完成：", "Recorded"),
                    rec.frames_written,
                    lang.tr("帧", "frames"),
                    rec.dir.display()
                ),
                ToastKind::Success,
            );
            return;
        }
        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
            self.state.recording = Some(RecordingState {
                dir: dir.clone(),
                every: 2,
                frames_written: 0,
                frame_counter: 0,
                max_frames: 0,
            });
            self.state.paused = false;
            self.state.notify(
                format!("{}: {}", lang.tr("开始录制", "Recording to"), dir.display()),
                ToastKind::Info,
            );
        }
    }

    /// Writes the next frame of a recording, if one is due.
    fn record_frame(&mut self, size: [u32; 2]) {
        let Some(rec) = self.state.recording.as_mut() else {
            return;
        };
        if self.state.paused {
            return;
        }
        rec.frame_counter += 1;
        if rec.frame_counter % rec.every.max(1) != 0 {
            return;
        }
        let path = rec.dir.join(format!("frame_{:05}.png", rec.frames_written));
        // The window's own size: the scene and glass textures are not reallocated per frame.
        match self.render_scene_png(&path, size) {
            Ok(()) => {
                if let Some(rec) = self.state.recording.as_mut() {
                    rec.frames_written += 1;
                    if rec.max_frames > 0 && rec.frames_written >= rec.max_frames {
                        self.toggle_recording();
                    }
                }
            }
            Err(e) => {
                self.state.recording = None;
                let lang = self.state.lang;
                self.state.set_status(
                    format!("{}: {e}", lang.tr("录制失败", "Recording failed")),
                    true,
                );
            }
        }
    }

    /// Points the camera at a view preset, framed into the space the glass cards leave free.
    fn frame_camera(&mut self, preset: CameraPreset, glide: bool) {
        let is_3d = self.state.effective_config.simulation.three_dimensions;
        let box_arr = self.state.effective_config.simulation.size.as_array(is_3d);
        let mut target = self.camera;
        target.apply_preset(preset, box_arr, is_3d);
        if let Some(layout) = &self.layout {
            let (center, size) = self.settled_free_region(layout.screen);
            let aspect = layout.screen.width() / layout.screen.height().max(1.0);
            target.frame_in_region(center, size, aspect);
            self.settled_free = Some((center, size));
        }
        if glide && self.state.glass.motion {
            self.camera_glide = Some(CameraGlide {
                from: self.camera,
                to: target,
                start: Instant::now(),
            });
        } else {
            self.camera = target;
            self.camera_glide = None;
        }
    }

    /// The free region once the panels have finished moving (normalised centre and size).
    fn settled_free_region(&self, screen: Rect) -> ([f32; 2], [f32; 2]) {
        let target_shown = PanelId::ALL.map(|id| {
            if self.state.panels.get(id).open {
                1.0
            } else {
                0.0
            }
        });
        StudioLayout::compute(screen, &self.state.panels, target_shown, None)
            .free_region_normalized()
    }

    /// When panels dock, undock, hide or the window resizes, the free part of the scene
    /// moves: carry the view along (gliding) so what was centred stays centred.
    fn follow_free_region(&mut self, screen: Rect) {
        if self.panel_drag.is_some() {
            return;
        }
        let settled = self.settled_free_region(screen);
        let Some(prev) = self.settled_free.replace(settled) else {
            return;
        };
        let moved = (0..2).any(|k| {
            (prev.0[k] - settled.0[k]).abs() > 1e-3 || (prev.1[k] - settled.1[k]).abs() > 1e-3
        });
        if !moved {
            return;
        }
        let aspect = screen.width() / screen.height().max(1.0);
        let from_cam = self.camera;
        // Mid-glide, aim from where the glide was going.
        let mut to = self.camera_glide.as_ref().map_or(self.camera, |g| g.to);
        to.reframe_region(prev, settled, aspect);
        if self.state.glass.motion {
            self.camera_glide = Some(CameraGlide {
                from: from_cam,
                to,
                start: Instant::now(),
            });
        } else {
            self.camera = to;
            self.camera_glide = None;
        }
    }

    fn handle_camera_action(&mut self, action: CameraAction) {
        let preset = match action {
            CameraAction::Iso => CameraPreset::Iso,
            CameraAction::Xy => CameraPreset::TopXY,
            CameraAction::Xz => CameraPreset::FrontXZ,
            CameraAction::Yz => CameraPreset::SideYZ,
            CameraAction::Fit => CameraPreset::AutoFit,
        };
        self.state.follow_selected = false;
        self.frame_camera(preset, true);
    }

    /// Glides, turns (auto-rotate) and follows, once per frame.
    fn animate_camera(&mut self, dt: f32) {
        if let Some(g) = self.camera_glide {
            let t = (g.start.elapsed().as_secs_f32() / CAMERA_GLIDE.as_secs_f32()).clamp(0.0, 1.0);
            let eased = 1.0 - (1.0 - t).powi(3);
            self.camera = Camera3D::lerp(&g.from, &g.to, eased);
            if t >= 1.0 {
                self.camera_glide = None;
            }
        }
        let is_3d = self.state.effective_config.simulation.three_dimensions;
        if self.state.auto_rotate && is_3d && self.camera_glide.is_none() {
            self.camera
                .orbit(-self.state.auto_rotate_speed.to_radians() * dt, 0.0);
        }
        if self.state.follow_selected {
            let target = self.state.selected_orig_id.and_then(|oid| {
                let snap = self.cached_snapshot.as_ref()?;
                let idx = snap.orig_ids.iter().position(|&o| o == oid)?;
                Some(glam::Vec3::from_array(snap.positions[idx]))
            });
            match target {
                Some(p) => {
                    let box_size = self.state.effective_config.simulation.size;
                    let jump = (p - self.camera.target).length();
                    // A particle wrapping through a periodic boundary jumps across the box:
                    // cut to it instead of flying through the whole box.
                    if jump > 0.5 * box_size.width.min(box_size.height) {
                        self.camera.target = p;
                    } else {
                        let k = 1.0 - (-dt * 7.0).exp();
                        self.camera.target += (p - self.camera.target) * k;
                    }
                }
                None => self.state.follow_selected = false,
            }
        }
    }

    fn build_visual_options(&self, brush_preview: Option<BrushPreview>) -> VisualOptions {
        let v = &self.state.visuals;
        let style = self.state.appearance.backdrop_style(self.pixels_per_point);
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
            fog_strength: if self.state.effective_config.simulation.three_dimensions {
                v.fog_strength
            } else {
                v.fog_strength * 0.25
            },
            background_color: [bg[0], bg[1], bg[2], 1.0],
            background: hive_gpu::SceneBackground::Styled(style),
            selected_orig_id: self.state.selected_orig_id,
            brush_preview,
            color_range_min: v.range_lock.then_some(v.range_min),
            color_range_max: v.range_lock.then_some(v.range_max),
        }
    }

    /// The live data range of the current colour mode, from the cached snapshot.
    fn legend_range(&self) -> LegendRange {
        let v = &self.state.visuals;
        if v.range_lock {
            return LegendRange::Locked(v.range_min, v.range_max);
        }
        let Some(snap) = &self.cached_snapshot else {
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
            ColorModeChoice::Order => match &self.analytics.order {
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

    /// Drag-and-drop and keyboard shortcuts.
    fn process_global_inputs(&mut self, ctx: &egui::Context) -> StudioAction {
        let lang = self.state.lang;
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
            match read_yaml_file_bounded(&path) {
                Ok(text) => {
                    self.reload_simulation_from_yaml(&text, None, Some(path.clone()), true);
                    self.state.notify(
                        format!(
                            "{}: {}",
                            lang.tr("已拖入加载", "Loaded dropped"),
                            path.display()
                        ),
                        ToastKind::Success,
                    );
                }
                Err(e) => self.state.set_status(
                    format!("{}: {e}", lang.tr("拖入读取失败", "Drop read failed")),
                    true,
                ),
            }
        }

        // Command shortcuts work even while a text field has focus.
        let cmd = ctx.input_mut(|i| {
            if i.consume_key(Modifiers::COMMAND, Key::K) {
                StudioAction::OpenPalette
            } else if i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::S) {
                StudioAction::SaveStudioScreenshot
            } else if i.consume_key(Modifiers::COMMAND, Key::S) {
                StudioAction::SaveYaml
            } else if i.consume_key(Modifiers::COMMAND, Key::O) {
                StudioAction::OpenYaml
            } else if i.consume_key(Modifiers::NONE, Key::F1) {
                StudioAction::ToggleHelp
            } else {
                StudioAction::None
            }
        });
        if !cmd.is_none() {
            return cmd;
        }
        if ctx.egui_wants_keyboard_input() || self.palette.open {
            return StudioAction::None;
        }
        if self.state.help_open {
            let close_help = ctx.input(|i| {
                i.events
                    .iter()
                    .any(|e| matches!(e, egui::Event::Text(t) if t == "?"))
            });
            return if close_help {
                StudioAction::ToggleHelp
            } else {
                StudioAction::None
            };
        }
        // A focused button takes Space itself (egui clicks it); don't toggle twice.
        let space_taken = ctx.memory(|m| m.focused().is_some());
        ctx.input(|i| {
            let plain = i.modifiers.is_none();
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
            if let Some(tool) = tool_keys
                .into_iter()
                .find_map(|(k, t)| (plain && i.key_pressed(k)).then_some(t))
            {
                return StudioAction::SetTool(tool);
            }
            let help = i
                .events
                .iter()
                .any(|e| matches!(e, egui::Event::Text(t) if t == "?"));
            if help {
                StudioAction::ToggleHelp
            } else if i.key_pressed(Key::Space) && !space_taken {
                StudioAction::TogglePlay
            } else if plain && i.key_pressed(Key::R) {
                StudioAction::ResetSim
            } else if i.key_pressed(Key::Period) {
                StudioAction::StepOnce
            } else if plain && i.key_pressed(Key::F) {
                StudioAction::Camera(CameraAction::Fit)
            } else if plain && i.key_pressed(Key::A) {
                StudioAction::ToggleAutoRotate
            } else if plain && i.key_pressed(Key::G) {
                StudioAction::ToggleFollow
            } else if plain && i.key_pressed(Key::T) {
                StudioAction::ToggleTone
            } else if i.key_pressed(Key::OpenBracket) {
                StudioAction::ToggleLeft
            } else if i.key_pressed(Key::CloseBracket) {
                StudioAction::ToggleRight
            } else {
                StudioAction::None
            }
        })
    }

    fn apply_action(&mut self, ctx: &egui::Context, action: StudioAction) {
        let lang = self.state.lang;
        match action {
            StudioAction::None => {}
            StudioAction::TogglePlay => {
                if self.state.gpu_fault.is_some() {
                    self.state.paused = true;
                } else {
                    self.state.paused = !self.state.paused;
                }
            }
            StudioAction::StepOnce => self.step_once(),
            StudioAction::ResetSim => self.reset_simulation(),
            StudioAction::PassesChanged => self.sync_overrides_to_gpu(),
            StudioAction::SelectPreset(p) => self.load_preset(p),
            StudioAction::OpenYaml => self.handle_yaml_open_dialog(),
            StudioAction::SaveYaml => self.handle_yaml_save_dialog(),
            StudioAction::SavePng => self.handle_save_png_dialog(),
            StudioAction::SaveStudioScreenshot => self.handle_studio_screenshot(ctx),
            StudioAction::ExportXyz => self.handle_export_xyz(),
            StudioAction::ExportCsv => self.handle_export_csv(),
            StudioAction::ExportJson => self.handle_export_json(),
            StudioAction::Camera(cam) => self.handle_camera_action(cam),
            StudioAction::ToggleLanguage => {
                self.state.lang = self.state.lang.toggle();
                ctx.send_viewport_cmd(ViewportCommand::Title(
                    studio_window_title(self.state.lang).to_string(),
                ));
            }
            StudioAction::ToggleLeft => self.state.panels.toggle(PanelId::Workbench),
            StudioAction::ToggleRight => self.state.panels.toggle(PanelId::Inspector),
            StudioAction::SetTool(t) => self.state.active_tool = t,
            StudioAction::ToggleAutoRotate => {
                self.state.auto_rotate = !self.state.auto_rotate;
                if self.state.auto_rotate
                    && !self.state.effective_config.simulation.three_dimensions
                {
                    self.state.notify(
                        lang.tr(
                            "自动旋转仅适用于 3D 场景",
                            "Auto-rotate turns 3D scenes only",
                        ),
                        ToastKind::Info,
                    );
                }
            }
            StudioAction::ToggleFollow => {
                if self.state.selected_orig_id.is_some() {
                    self.state.follow_selected = !self.state.follow_selected;
                } else {
                    self.state.follow_selected = false;
                    self.state.notify(
                        lang.tr("先点击选中一个粒子", "Click a particle first"),
                        ToastKind::Info,
                    );
                }
            }
            StudioAction::ToggleRecording => self.toggle_recording(),
            StudioAction::OpenPalette => {
                if self.palette.open {
                    self.palette.close(ctx);
                } else {
                    if self.state.help_open {
                        self.state.help_open = false;
                        self.help_focus.on_close(ctx);
                    }
                    self.palette.open(ctx);
                }
            }
            StudioAction::ToggleHelp => {
                if self.state.help_open {
                    self.state.help_open = false;
                    self.help_focus.on_close(ctx);
                } else {
                    if self.palette.open {
                        self.palette.close(ctx);
                    }
                    self.state.help_open = true;
                    self.help_focus.on_open(ctx);
                }
            }
            StudioAction::ToggleTransparency => {
                self.state.glass.transparency = !self.state.glass.transparency;
            }
            StudioAction::SetColorMode(mode) => {
                self.state.visuals.color_mode = mode;
                self.on_color_mode_changed();
            }
            StudioAction::OpenAppearance => {
                let p = self.state.panels.get_mut(PanelId::Inspector);
                let was_open = p.open;
                p.open = true;
                self.front_panel = PanelId::Inspector;
                if was_open && self.state.right_tab == RightTab::Appearance {
                    self.state.right_tab = RightTab::Visuals;
                } else {
                    self.state.right_tab = RightTab::Appearance;
                }
            }
            StudioAction::SetTheme(t) => {
                self.state.appearance.theme_id = t.id.to_string();
                self.state.notify(
                    format!(
                        "{}: {}",
                        lang.tr("主题", "Theme"),
                        lang.tr(t.name_zh, t.name_en)
                    ),
                    ToastKind::Info,
                );
            }
            StudioAction::ToggleTone => {
                self.state.appearance.tone = if self.state.appearance.is_dark() {
                    UiTone::Light
                } else {
                    UiTone::Dark
                };
            }
            StudioAction::ApplyLayout(preset) => {
                self.state.panels.apply_preset(preset);
                self.panel_drag = None;
            }
            StudioAction::DockPanel(id, side) => {
                if let Some(layout) = self.layout {
                    self.dock_panel(id, side, &layout);
                } else {
                    self.state.panels.dock(id, side, None);
                }
                self.front_panel = id;
            }
        }
    }

    /// Order and cluster colouring need their data computed before the first frame shows them.
    fn on_color_mode_changed(&mut self) {
        let Some(snap) = self.cached_snapshot.clone() else {
            return;
        };
        match self.state.visuals.color_mode {
            ColorModeChoice::Order => {
                let ord = compute_order_metrics(&snap, None);
                let vals = ord.primary_by_orig_id(&snap);
                self.with_gpu_sim("color_mode_order", |sim| {
                    sim.upload_order_params(&vals);
                });
                self.analytics.set_order(ord, &snap);
            }
            ColorModeChoice::Cluster => self.run_dbscan_on_snapshot(&snap),
            _ => {}
        }
    }

    /// The Workbench's contents: presets, live parameters, annealing and the YAML editor.
    fn workbench_contents(&mut self, ui: &mut egui::Ui, cur_step: u64) {
        let lang = self.state.lang;
        let tabs = [
            (LeftTab::Presets, lang.tr("预设", "Presets")),
            (LeftTab::LiveParams, lang.tr("参数", "Params")),
            (LeftTab::Annealing, lang.tr("退火", "Anneal")),
            (LeftTab::YamlEditor, "YAML"),
        ];
        let mut selected = tabs
            .iter()
            .position(|(t, _)| *t == self.state.left_tab)
            .unwrap_or(0);
        let labels: Vec<&str> = tabs.iter().map(|(_, l)| *l).collect();
        if tab_bar(ui, "workbench_tabs", &labels, &mut selected) {
            self.state.left_tab = tabs[selected].0;
        }
        ui.add_space(6.0);
        match self.state.left_tab {
            LeftTab::Presets => {
                if let Some(p) = show_presets_tab(ui, lang, self.state.active_preset_id.as_deref())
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
                        self.state.notify(
                            lang.tr("YAML 配置已热重载", "Hot-reloaded YAML configuration"),
                            ToastKind::Success,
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
    }

    /// The Inspector's contents: visuals, analytics and appearance.
    fn inspector_contents(&mut self, ui: &mut egui::Ui) -> (AnalyticsAction, bool) {
        let lang = self.state.lang;
        let tabs = [
            (RightTab::Visuals, lang.tr("视觉", "Visuals")),
            (RightTab::Analytics, lang.tr("分析", "Analytics")),
            (RightTab::Appearance, lang.tr("外观", "Appearance")),
        ];
        let mut selected = tabs
            .iter()
            .position(|(t, _)| *t == self.state.right_tab)
            .unwrap_or(0);
        let labels: Vec<&str> = tabs.iter().map(|(_, l)| *l).collect();
        if tab_bar(ui, "inspector_tabs", &labels, &mut selected) {
            self.state.right_tab = tabs[selected].0;
        }
        ui.add_space(6.0);
        let mut analytics_action = AnalyticsAction::None;
        let mut color_mode_changed = false;
        match self.state.right_tab {
            RightTab::Visuals => {
                let legend = self.legend_range();
                let prev_mode = self.state.visuals.color_mode;
                show_visuals_tab(ui, &mut self.state, legend);
                color_mode_changed = self.state.visuals.color_mode != prev_mode;
            }
            RightTab::Analytics => {
                analytics_action = show_analytics_tab(ui, &mut self.state, &self.analytics);
            }
            RightTab::Appearance => show_appearance_tab(ui, &mut self.state),
        }
        (analytics_action, color_mode_changed)
    }

    /// How far a panel is shown (springs to 1 when open, 0 when hidden).
    fn panel_shown(&self, ctx: &egui::Context, id: PanelId) -> f32 {
        let open = self.state.panels.get(id).open || self.panel_drag.is_some_and(|d| d.id == id);
        glass::spring(
            ctx,
            egui::Id::unique(("panel_shown", id.index())),
            if open { 1.0 } else { 0.0 },
            glass::SPRING_PANEL,
        )
        .clamp(0.0, 1.0)
    }

    /// A panel's rect on a spring, so docking, undocking and dropping glide into place.
    /// `snap` jumps instead (while dragging or resizing, and when the window resizes).
    fn animated_rect(ctx: &egui::Context, id: PanelId, target: Rect, snap: bool) -> Rect {
        let key = egui::Id::unique(("panel_rect", id.index()));
        let goal = [target.min.x, target.min.y, target.width(), target.height()];
        let mut v = [0.0_f32; 4];
        for (k, g) in goal.into_iter().enumerate() {
            let kid = key.with(k);
            if snap {
                glass::spring_kick(ctx, kid, g);
            }
            v[k] = glass::spring(ctx, kid, g, SPRING_DOCK);
        }
        Rect::from_min_size(
            Pos2::new(v[0], v[1]),
            egui::vec2(v[2].max(1.0), v[3].max(1.0)),
        )
    }

    /// Draws one panel and handles its chrome: dragging, docking, resizing and its menu.
    fn show_panel(
        &mut self,
        ctx: &egui::Context,
        id: PanelId,
        layout: &StudioLayout,
        cur_step: u64,
        snap: bool,
    ) {
        let frame = *layout.frame(id);
        if frame.shown <= 0.003 {
            return;
        }
        let dragging_me = self.panel_drag.is_some_and(|d| d.id == id);
        let resizing = ctx.data(|d| {
            d.get_temp::<bool>(egui::Id::unique(("panel_resizing", id.index())))
                .unwrap_or(false)
        });
        let home = Self::animated_rect(ctx, id, frame.home, snap || dragging_me || resizing);
        let rect = home.translate(frame.rect.min - frame.home.min);
        let zh = self.state.lang == UiLang::Zh;
        let area_id = egui::Id::unique(("panel_card", id.index()));
        if self.front_panel == id {
            ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, area_id));
        }
        let mut analytics_action = AnalyticsAction::None;
        let mut color_mode_changed = false;
        let events = glass::card(
            ctx,
            area_id,
            egui::Order::Middle,
            rect,
            24.0,
            GlassKind::Panel,
            frame.shown,
            egui::Margin {
                left: 14,
                right: 14,
                top: 26,
                bottom: 12,
            },
            |ui| {
                match id {
                    PanelId::Workbench => self.workbench_contents(ui, cur_step),
                    PanelId::Inspector => {
                        (analytics_action, color_mode_changed) = self.inspector_contents(ui);
                    }
                }
                panels::chrome(ui, id, rect, frame.side, zh)
            },
        )
        .inner;
        // Touching a panel brings it to the front.
        let pressed_here = ctx.input(|i| {
            i.pointer.primary_pressed()
                && i.pointer.interact_pos().is_some_and(|p| rect.contains(p))
        });
        if pressed_here {
            self.front_panel = id;
        }
        ctx.data_mut(|d| {
            d.insert_temp(
                egui::Id::unique(("panel_resizing", id.index())),
                events.resize.is_some(),
            )
        });
        self.handle_chrome(ctx, id, layout, rect, events);
        if color_mode_changed {
            self.on_color_mode_changed();
        }
        self.handle_analytics_action(analytics_action);
    }

    fn handle_chrome(
        &mut self,
        ctx: &egui::Context,
        id: PanelId,
        layout: &StudioLayout,
        rect: Rect,
        ev: panels::ChromeEvents,
    ) {
        let lang = self.state.lang;
        let screen = layout.screen;
        if let Some(p) = ev.drag_started {
            let place = *self.state.panels.get(id);
            let size = panels::float_rect(screen, &place, id).size();
            let grab = egui::vec2(
                ((p.x - rect.left()) / rect.width().max(1.0)).clamp(0.05, 0.95),
                (p.y - rect.top()).clamp(2.0, 20.0),
            );
            let ghost = Rect::from_min_size(p - egui::vec2(grab.x * size.x, grab.y), size);
            self.panel_drag = Some(PanelDrag {
                id,
                grab,
                size,
                start: p,
                ghost: panels::clamp_onto(screen, ghost),
            });
            self.front_panel = id;
        }
        if let (Some(p), Some(drag)) = (ev.dragging, self.panel_drag.as_mut()) {
            if drag.id == id {
                let ghost = Rect::from_min_size(
                    p - egui::vec2(drag.grab.x * drag.size.x, drag.grab.y),
                    drag.size,
                );
                drag.ghost = panels::clamp_onto(screen, ghost);
            }
        }
        if let Some(p) = ev.drag_stopped {
            if let Some(drag) = self.panel_drag.take().filter(|d| d.id == id) {
                let velocity = ctx.input(|i| i.pointer.velocity());
                if let Some(edge) = panels::flick_edge(velocity, p - drag.start) {
                    self.state.panels.dock(id, edge, None);
                    self.state.panels.get_mut(id).open = false;
                    self.state.notify(
                        format!(
                            "{}{}",
                            id.label(lang == UiLang::Zh),
                            lang.tr(
                                "已收起：从窗口边缘的小标签拉回",
                                " put away: pull it back from the edge tab"
                            )
                        ),
                        ToastKind::Info,
                    );
                } else {
                    let side = panels::drop_target(screen, p);
                    self.state.panels.dock(id, side, Some(drag.ghost));
                }
            }
        }
        if ev.double_clicked {
            let place = *self.state.panels.get(id);
            if place.side == DockSide::Float {
                self.state.panels.dock(id, place.last_edge, None);
            } else {
                // Float where it is now, at its floating size.
                let size = panels::float_rect(screen, &place, id).size();
                let r = panels::clamp_onto(
                    screen,
                    Rect::from_min_size(rect.min + egui::vec2(24.0, 24.0), size),
                );
                self.state.panels.dock(id, DockSide::Float, Some(r));
            }
        }
        match ev.menu {
            None => {}
            Some(None) => self.state.panels.get_mut(id).open = false,
            Some(Some(side)) => self.dock_panel(id, side, layout),
        }
        if let Some((edges, d)) = ev.resize {
            let both_here =
                self.state.panels.get(id.other()).side == self.state.panels.get(id).side;
            let place = *self.state.panels.get(id);
            let clampw = |w: f32| w.clamp(panels::MIN_WIDTH, panels::MAX_WIDTH);
            let clamph = |h: f32| h.clamp(panels::MIN_HEIGHT, panels::MAX_HEIGHT);
            match place.side {
                DockSide::Left | DockSide::Right => {
                    let sign = if place.side == DockSide::Left {
                        1.0
                    } else {
                        -1.0
                    };
                    let w = clampw(place.width + sign * d.x);
                    self.state.panels.get_mut(id).width = w;
                    if both_here {
                        self.state.panels.get_mut(id.other()).width = w;
                    }
                }
                DockSide::Top | DockSide::Bottom => {
                    let sign = if place.side == DockSide::Top {
                        1.0
                    } else {
                        -1.0
                    };
                    let h = clamph(place.height + sign * d.y);
                    self.state.panels.get_mut(id).height = h;
                    if both_here {
                        self.state.panels.get_mut(id.other()).height = h;
                    }
                }
                DockSide::Float => {
                    let home = layout.frame(id).home;
                    let r = panels::resize_rect(home, edges, d);
                    let p = self.state.panels.get_mut(id);
                    p.float_pos = [r.left() - screen.left(), r.top() - screen.top()];
                    p.float_size = [r.width(), r.height()];
                }
            }
        }
    }

    /// Docks a panel from a menu or the palette, floating it where it would look natural.
    fn dock_panel(&mut self, id: PanelId, side: DockSide, layout: &StudioLayout) {
        if side == DockSide::Float {
            let place = *self.state.panels.get(id);
            let r = if place.side == DockSide::Float {
                layout.frame(id).home
            } else {
                panels::float_rect(layout.screen, &place, id)
            };
            self.state.panels.dock(id, side, Some(r));
        } else {
            self.state.panels.dock(id, side, None);
        }
    }

    fn handle_analytics_action(&mut self, analytics_action: AnalyticsAction) {
        match analytics_action {
            AnalyticsAction::None => {}
            AnalyticsAction::ClearThermo => {
                self.analytics.thermo_history.clear();
                self.analytics.energy_reference = None;
            }
            AnalyticsAction::RefreshDistributions => {
                let snap_opt = self.cached_snapshot.clone().or_else(|| {
                    let snap = self.with_gpu_sim("refresh_distributions", |sim| {
                        Arc::new(sim.readback_snapshot())
                    })?;
                    self.cached_snapshot = Some(Arc::clone(&snap));
                    Some(snap)
                });
                if let Some(snap) = snap_opt {
                    self.enqueue_distribution_refresh(snap);
                }
            }
            AnalyticsAction::ResetMsd => {
                if let Some(snap) = self.with_gpu_sim("reset_msd", |sim| sim.readback_snapshot()) {
                    self.analytics.msd_tracker.reset(&snap);
                    self.cached_snapshot = Some(Arc::new(snap));
                }
            }
            AnalyticsAction::ComputeOrder => {
                let snap_opt =
                    self.with_gpu_sim("compute_order", |sim| Arc::new(sim.readback_snapshot()));
                if let Some(snap) = snap_opt {
                    self.enqueue_order_job(Arc::clone(&snap));
                    self.cached_snapshot = Some(snap);
                }
            }
            AnalyticsAction::ComputeClusters => {
                let snap_opt =
                    self.with_gpu_sim("compute_clusters", |sim| Arc::new(sim.readback_snapshot()));
                if let Some(snap) = snap_opt {
                    self.enqueue_cluster_job(Arc::clone(&snap));
                    self.cached_snapshot = Some(snap);
                }
            }
            AnalyticsAction::SaveClustersCsv => self.handle_export_clusters_csv(),
        }
    }

    /// Both panels, the divider between them, peek tabs for hidden ones and, while one is
    /// dragged, where it would land.
    fn show_panels(&mut self, ctx: &egui::Context, layout: &StudioLayout, cur_step: u64) {
        let screen = layout.screen;
        let snap = ctx.data_mut(|d| {
            let key = egui::Id::unique("panels_last_screen");
            let last: Option<Rect> = d.get_temp(key);
            d.insert_temp(key, screen);
            last.is_some_and(|l| l.size() != screen.size())
        });
        // The front panel's glass and widgets go last, so they sit on top.
        let front = self.panel_drag.map(|d| d.id).unwrap_or(self.front_panel);
        for id in [front.other(), front] {
            self.show_panel(ctx, id, layout, cur_step, snap);
        }
        let zh = self.state.lang == UiLang::Zh;
        if let Some((side, r)) = layout.divider {
            if let Some(d) = panels::divider(ctx, side, r, zh) {
                let a = layout.frame(PanelId::Workbench).home;
                let b = layout.frame(PanelId::Inspector).home;
                let len = if side.is_vertical_edge() {
                    a.height() + b.height()
                } else {
                    a.width() + b.width()
                };
                // The workbench is first along the edge.
                let first_is_workbench = if side.is_vertical_edge() {
                    a.top() <= b.top()
                } else {
                    a.left() <= b.left()
                };
                let sign = if first_is_workbench { 1.0 } else { -1.0 };
                self.state.panels.split =
                    (self.state.panels.split + sign * d / len.max(1.0)).clamp(0.2, 0.8);
            }
        }
        for (id, r, side) in layout.peek_tabs(&self.state.panels) {
            if panels::peek_tab(ctx, id, r, side, zh) {
                self.state.panels.get_mut(id).open = true;
                self.front_panel = id;
            }
        }
        if let Some(drag) = self.panel_drag {
            // A drag that ended outside the grip (the pointer left the window) still ends.
            if !ctx.input(|i| i.pointer.any_down()) {
                self.panel_drag = None;
                return;
            }
            let pointer = ctx
                .input(|i| i.pointer.latest_pos())
                .unwrap_or(drag.ghost.center());
            let target = panels::drop_target(screen, pointer);
            let preview = (target != DockSide::Float).then(|| {
                let mut hyp = self.state.panels;
                hyp.dock(drag.id, target, None);
                let shown = [
                    if hyp.workbench.open { 1.0 } else { 0.0 },
                    if hyp.inspector.open { 1.0 } else { 0.0 },
                ];
                StudioLayout::compute(screen, &hyp, shown, None)
                    .frame(drag.id)
                    .home
            });
            panels::paint_drop_preview(ctx, screen, layout.area, target, preview);
        }
    }

    /// Viewport interaction (camera, brushes, picking) over the whole window, under the glass.
    fn viewport(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let resp = ui.allocate_rect(rect, egui::Sense::click_and_drag());
        let aspect = (rect.width() / rect.height().max(1.0)).max(1e-3);
        let is_3d = self.state.effective_config.simulation.three_dimensions;

        let mut brush_preview: Option<BrushPreview> = None;
        let mut active_brush = BrushState::default();

        if let Some(hover_pos) = resp.hover_pos() {
            let uv = [
                ((hover_pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0),
                ((hover_pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0),
            ];
            let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll_y.abs() > 0.01 {
                if self.state.active_tool.is_brush() {
                    let factor = (1.0 - scroll_y * 0.002).clamp(0.75, 1.35);
                    self.state.brush_radius = (self.state.brush_radius * factor).clamp(1.0, 200.0);
                } else {
                    self.camera_glide = None;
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
                                let species_idx = self.state.spawn_species_idx;
                                if let Some(Err(err)) = self.with_gpu_sim("spawn_particle", |sim| {
                                    sim.spawn_particle(species_idx, hit, [0.0, 0.0, 0.0])
                                }) {
                                    let lang = self.state.lang;
                                    self.state.set_status(
                                        format!(
                                            "{}: {err}",
                                            lang.tr("粒子生成失败", "Failed to spawn particle")
                                        ),
                                        true,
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

        self.with_gpu_sim("set_brush", |sim| {
            sim.set_brush(active_brush);
        });

        let drag = resp.drag_delta();
        if resp.dragged_by(egui::PointerButton::Secondary)
            || resp.dragged_by(egui::PointerButton::Middle)
        {
            self.camera_glide = None;
            if is_3d
                && resp.dragged_by(egui::PointerButton::Secondary)
                && self.state.active_tool.is_brush()
            {
                self.camera.orbit(-drag.x * 0.008, drag.y * 0.008);
            } else {
                self.state.follow_selected = false;
                self.camera.pan_screen(
                    drag.x / rect.width().max(1.0),
                    drag.y / rect.height().max(1.0),
                    aspect,
                );
            }
        } else if resp.dragged_by(egui::PointerButton::Primary)
            && !self.state.active_tool.is_brush()
        {
            self.camera_glide = None;
            if is_3d && self.state.active_tool == InteractiveTool::Orbit {
                self.camera.orbit(-drag.x * 0.008, drag.y * 0.008);
            } else {
                self.state.follow_selected = false;
                self.camera.pan_screen(
                    drag.x / rect.width().max(1.0),
                    drag.y / rect.height().max(1.0),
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
                let snap = self.with_gpu_sim("pick_particle", |sim| sim.readback_snapshot());
                if let Some(snap) = snap {
                    let picked = self.camera.pick_particle(
                        uv,
                        aspect,
                        &snap,
                        self.state.visuals.sphere_scale,
                        self.state.visuals.show_hidden_sites,
                    );
                    if picked != self.state.selected_orig_id {
                        self.state.follow_selected = false;
                    }
                    self.state.selected_orig_id = picked;
                    self.cached_snapshot = Some(Arc::new(snap));
                }
            }
        }

        let glass_layer = glass::take_layer(ui.ctx());
        let ppp = ui.ctx().pixels_per_point();
        ui.painter().add(egui_wgpu::Callback::new_paint_callback(
            rect,
            ScenePaintCallback {
                sim: Arc::clone(&self.gpu_sim),
                camera: self.camera,
                visual: self.build_visual_options(brush_preview),
                glass: glass_layer.to_shapes(&self.state.glass, ppp),
                pixels_per_point: ppp,
                frost_taps: self.state.glass.frost_taps,
                surface: self.state.appearance.backdrop().stops[1],
            },
        ));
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
                    let path = shot_path.clone();
                    let _ = self.render_scene_png(&path, [1440, 900]);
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

/// A panel's tab bar: the travelling lens, no wider than 520 points on a wide panel.
fn tab_bar(ui: &mut egui::Ui, salt: &str, labels: &[&str], selected: &mut usize) -> bool {
    let w = ui.available_width().min(520.0);
    ui.allocate_ui_with_layout(
        egui::vec2(w, 30.0),
        egui::Layout::top_down(egui::Align::Min),
        |ui| glass::lens_tabs(ui, egui::Id::unique(salt), labels, selected),
    )
    .inner
}

impl eframe::App for StudioApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        let c = self.applied_palette.unwrap_or_default().clear;
        [
            c.r() as f32 / 255.0,
            c.g() as f32 / 255.0,
            c.b() as f32 / 255.0,
            1.0,
        ]
    }

    /// A fresh or automated session leaves egui's saved memory alone, as it does the prefs.
    fn persist_egui_memory(&self) -> bool {
        !self.gui_args.fresh && self.gui_args.exit_after_frames.is_none()
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if self.gui_args.fresh || self.gui_args.exit_after_frames.is_some() {
            return;
        }
        eframe::set_value(
            storage,
            UiPrefs::STORAGE_KEY,
            &UiPrefs::from_state(&self.state),
        );
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // Restyle egui only when the theme's palette changes.
        let palette = self.state.appearance.palette();
        if self.applied_palette != Some(palette) {
            apply_palette(&ctx, &palette);
            self.applied_palette = Some(palette);
        }
        self.pixels_per_point = ctx.pixels_per_point();
        glass::begin_frame(&ctx, self.state.glass);
        let mut action = self.process_global_inputs(&ctx);
        let dt = ctx.input(|i| i.stable_dt).clamp(0.0, 0.1);

        // 1. Advance the simulation and drive the non-blocking stats readback ring.
        let mut passes_executed = 0u32;
        if !self.state.paused && self.state.gpu_fault.is_none() {
            if self.state.annealing_enabled && self.state.annealing_stages_dirty {
                self.sync_overrides_to_gpu();
            }
            let passes = self
                .state
                .effective_config
                .simulation
                .passes_per_frame
                .clamp(1, MAX_PASSES_PER_FRAME);
            if let Some(stats_poll) = self.with_gpu_sim("simulation_step", |sim| {
                sim.step(passes);
                sim.submit_stats_readback();
                sim.poll_stats_readback()
            }) {
                passes_executed = passes;
                match stats_poll {
                    Ok(Some(stats)) => self.last_stats = stats,
                    Ok(None) => {}
                    Err(err) => {
                        log::error!("Non-blocking GPU stats readback failed: {err}");
                        let lang = self.state.lang;
                        self.state.set_status(
                            format!(
                                "{}: {err}",
                                lang.tr("GPU 统计回读失败", "GPU stats readback failed")
                            ),
                            true,
                        );
                    }
                }
            }
            if !self.state.paused {
                ctx.request_repaint();
            }
        }
        if self.state.record_frame_timing(passes_executed) {
            self.sync_overrides_to_gpu();
        }

        let (cur_step, cur_time, cur_count) = if let Some(telem) =
            self.with_gpu_sim("read_telemetry", |sim| {
                (
                    sim.step_count(),
                    sim.sim_time(),
                    sim.particle_count() as usize,
                )
            }) {
            self.last_telemetry = telem;
            telem
        } else {
            self.last_telemetry
        };

        // 2. Non-blocking throttled snapshot readback for the inspector, follow-cam and analytics.
        if let Some(poll_res) =
            self.with_gpu_sim("poll_snapshot", |sim| sim.poll_snapshot_readback())
        {
            match poll_res {
                Ok(Some(snap)) => {
                    let snap = Arc::new(snap);
                    if self.pending_analytics_snapshot {
                        self.sample_time_series(&snap);
                        self.enqueue_periodic_analytics(Arc::clone(&snap));
                        self.last_analytics_poll = Instant::now();
                        self.pending_analytics_snapshot = false;
                    }
                    self.last_inspect_poll = Instant::now();
                    self.cached_snapshot = Some(snap);
                }
                Ok(None) => {}
                Err(err) => {
                    log::error!("Non-blocking GPU snapshot readback failed: {err}");
                    self.pending_analytics_snapshot = false;
                    let lang = self.state.lang;
                    self.state.set_status(
                        format!(
                            "{}: {err}",
                            lang.tr("GPU 快照回读失败", "GPU snapshot readback failed")
                        ),
                        true,
                    );
                }
            }
        }

        let analytics_interval = if cur_count > 20_000 {
            Duration::from_millis(450)
        } else {
            Duration::from_millis(160)
        };
        let need_inspect_live = self.state.selected_orig_id.is_some()
            && !self.state.paused
            && self.last_inspect_poll.elapsed() >= Duration::from_millis(50);
        let need_periodic_analytics = (!self.state.paused || self.state.frame_count == 2)
            && self.last_analytics_poll.elapsed() >= analytics_interval;
        if (need_inspect_live || need_periodic_analytics) && self.state.gpu_fault.is_none() {
            if let Some(req_res) =
                self.with_gpu_sim("request_snapshot", |sim| sim.request_snapshot_readback())
            {
                match req_res {
                    Ok(true) => {
                        if need_periodic_analytics {
                            self.pending_analytics_snapshot = true;
                        }
                        ctx.request_repaint();
                    }
                    Ok(false) => {}
                    Err(err) => {
                        log::error!("Failed to initiate non-blocking snapshot readback: {err}");
                    }
                }
            }
        }
        if self
            .with_gpu_sim("check_pending_snapshot", |sim| sim.has_pending_snapshot())
            .unwrap_or(false)
        {
            ctx.request_repaint();
        }
        self.poll_analytics_worker(&ctx);

        // 3. Layout and the floating glass chrome.
        let screen = ui.max_rect();
        let shown = PanelId::ALL.map(|id| self.panel_shown(&ctx, id));
        let layout = StudioLayout::compute(
            screen,
            &self.state.panels,
            shown,
            self.panel_drag.map(|d| (d.id, d.ghost)),
        );
        self.layout = Some(layout);
        if self.pending_fit {
            self.pending_fit = false;
            self.frame_camera(CameraPreset::AutoFit, false);
        }
        self.follow_free_region(screen);
        self.animate_camera(dt);
        if self.state.auto_rotate || self.state.follow_selected || self.camera_glide.is_some() {
            ctx.request_repaint();
        }

        self.show_panels(&ctx, &layout, cur_step);
        action = action.or(dock::show_top_bar(&ctx, &mut self.state, &layout));
        if let Some(fault_msg) = self.state.gpu_fault.clone() {
            let lang = self.state.lang;
            let banner_pos = Pos2::new(
                layout.screen.center().x,
                layout.screen.top() + dock::MARGIN + dock::BAR_HEIGHT + 10.0,
            );
            let reset_clicked = glass::floating(
                &ctx,
                egui::Id::unique("gpu_fault_banner"),
                egui::Align2::CENTER_TOP,
                banner_pos,
                GlassKind::Dock,
                None,
                egui::Margin::symmetric(14, 8),
                1.0,
                |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        ui.label(
                            egui::RichText::new(fault_msg)
                                .size(12.5)
                                .strong()
                                .color(crate::ui::theme::rose()),
                        );
                        ui.button(lang.tr("重置模拟", "Reset Simulation")).clicked()
                    })
                    .inner
                },
            )
            .inner;
            if reset_clicked {
                action = action.or(StudioAction::ResetSim);
            }
        }
        let (rail_action, rail_rect) = dock::show_tool_rail(&ctx, &mut self.state, &layout);
        action = action.or(rail_action);
        let has_selection = self.state.selected_orig_id.is_some();
        action = action.or(dock::show_camera_pill(
            &ctx,
            &self.state,
            &layout,
            has_selection,
        ));

        let nve = self.state.effective_config.simulation.integrator
            == IntegratorMode::VelocityVerlet
            && self.state.effective_config.simulation.thermostat == ThermostatMode::None
            && !self.state.annealing_enabled;
        let telemetry = Telemetry {
            step: cur_step,
            time: cur_time,
            count: cur_count,
            temperature: self
                .analytics
                .thermo_history
                .latest()
                .map(|p| p.temperature),
            energy_drift: if nve {
                self.analytics.energy_drift()
            } else {
                None
            },
        };
        let status_rect = dock::show_status_bar(&ctx, &self.state, &layout, telemetry);

        let inspector_anchor = if layout.rail == panels::RailSide::Right {
            Pos2::new(layout.free.left(), layout.free.top() + 48.0)
        } else {
            Pos2::new(rail_rect.right() + GAP, layout.free.top())
        };
        match show_inspector(
            &ctx,
            inspector_anchor,
            &self.state,
            self.cached_snapshot.as_deref(),
            self.analytics.order.as_ref(),
            &self.analytics.order_orig_ids,
            self.analytics.clusters.as_ref(),
        ) {
            InspectAction::None => {}
            InspectAction::Close => {
                self.state.selected_orig_id = None;
                self.state.follow_selected = false;
            }
            InspectAction::ToggleFollow => action = action.or(StudioAction::ToggleFollow),
        }

        if let Some(res) = self.studio_shot.lock().ok().and_then(|mut s| s.take()) {
            let lang = self.state.lang;
            match res {
                Ok(path) => self.state.notify(
                    format!(
                        "{}: {}",
                        lang.tr("已保存工作室截图", "Saved studio screenshot"),
                        path.display()
                    ),
                    ToastKind::Success,
                ),
                Err(e) => self.state.set_status(
                    format!("{}: {e}", lang.tr("截图保存失败", "Screenshot failed")),
                    true,
                ),
            }
        }
        show_toasts(
            &ctx,
            &mut self.state.toasts,
            Pos2::new(status_rect.center().x, status_rect.top() - 10.0),
            dt,
            self.state.lang,
            self.state.toast_prefs,
        );

        // Esc closes an open overlay first, then active toasts, then clears the selection.
        let overlay_open = self.palette.open || self.state.help_open;
        let escape = ctx.input(|i| i.key_pressed(Key::Escape));
        let palette_action = show_palette(&ctx, screen, &mut self.palette, &self.state);
        action = action.or(palette_action);
        let lang = self.state.lang;
        show_help(
            &ctx,
            screen,
            &mut self.state.help_open,
            &mut self.help_focus,
            lang,
        );
        if escape && !overlay_open {
            if !self.state.toasts.is_empty() {
                self.state.toasts.clear();
            } else {
                self.state.selected_orig_id = None;
                self.state.follow_selected = false;
            }
        }

        self.apply_action(&ctx, action);

        // 4. The full-window viewport, last: it paints the scene and the glass under everything.
        egui::CentralPanel::no_frame().show(ui, |ui| {
            let rect = ui.max_rect();
            self.viewport(ui, rect);
        });

        if self.state.recording.is_some() {
            let ppp = ctx.pixels_per_point();
            let size = [
                (screen.width() * ppp).round() as u32,
                (screen.height() * ppp).round() as u32,
            ];
            self.record_frame(size);
        }

        self.handle_automated_exit_and_screenshot(&ctx);
    }
}

fn lock_gpu_sim_with_state<'a, T>(
    gpu_sim: &'a Mutex<T>,
    state: &mut StudioState,
    context: &str,
) -> Option<std::sync::MutexGuard<'a, T>> {
    match gpu_sim.lock() {
        Ok(guard) => Some(guard),
        Err(poisoned) => {
            log::error!("GPU simulation mutex poisoned during `{context}`: {poisoned}");
            state.paused = true;
            if state.gpu_fault.is_none() {
                let notice = state.lang.tr(
                    "GPU 模拟发生异常（状态锁已损坏），已自动暂停。请点击重置或重新加载配置。",
                    "GPU simulation fault (mutex poisoned); playback paused. Reset or reload the simulation to recover.",
                );
                state.gpu_fault = Some(notice.to_string());
                state.set_status(notice.to_string(), true);
            }
            None
        }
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
        assert_eq!(icon.rgba[3], 0, "top-left corner alpha must be 0");
        let center_alpha = icon.rgba[(128 * 256 + 128) * 4 + 3];
        assert_eq!(center_alpha, 255, "center alpha must be 255");
    }

    #[test]
    fn poisoned_gpu_sim_mutex_pauses_playback_and_sets_visible_error_state() {
        let preset = &hive_core::builtin_presets()[0];
        let mut state = StudioState::from_yaml(
            preset.yaml,
            Some(preset.id.to_string()),
            None,
            42,
            UiLang::En,
        )
        .expect("valid preset");
        assert!(!state.paused);
        assert!(state.gpu_fault.is_none());

        let mutex = Arc::new(Mutex::new(123u32));
        let mutex_clone = Arc::clone(&mutex);
        let _ = std::thread::spawn(move || {
            let _guard = mutex_clone.lock().unwrap();
            panic!("simulated GPU panic holding mutex");
        })
        .join();
        assert!(mutex.is_poisoned());

        let guard = lock_gpu_sim_with_state(&mutex, &mut state, "simulation_step");
        assert!(guard.is_none(), "poisoned mutex must not return a guard");
        assert!(
            state.paused,
            "poisoned gpu_sim mutex must pause simulation playback"
        );
        let fault = state
            .gpu_fault
            .as_deref()
            .expect("poisoned gpu_sim mutex must set a persistent error state");
        assert!(
            fault.contains("poisoned") || fault.contains("fault"),
            "unexpected fault notice: {fault}"
        );
        assert!(
            !state.toasts.is_empty(),
            "poisoned gpu_sim mutex must also surface an error toast"
        );
    }

    #[test]
    fn analytics_worker_computes_distributions_and_drops_stale_generations() {
        use hive_core::{BoundaryMode, ParticleSnapshot, SimulationConfig};

        let snap = Arc::new(ParticleSnapshot {
            step: 5,
            sim_time: 0.25,
            is_3d: false,
            boundary: BoundaryMode::Periodic,
            box_size: [20.0, 20.0, 0.0],
            positions: vec![[2.0, 2.0, 0.0], [3.0, 2.0, 0.0], [10.0, 10.0, 0.0]],
            unwrapped_positions: vec![[2.0, 2.0, 0.0], [3.0, 2.0, 0.0], [10.0, 10.0, 0.0]],
            velocities: vec![[1.0, 0.0, 0.0], [0.0, 2.0, 0.0], [-1.0, 1.0, 0.0]],
            forces: vec![[0.0; 3]; 3],
            potential_energies: vec![0.0; 3],
            local_counts: vec![1.0; 3],
            types: vec![0, 0, 0],
            orig_ids: vec![0, 1, 2],
            cluster_ids: None,
            species_names: vec!["A".into()],
            species_masses: vec![1.0],
            species_radii: vec![0.5],
        });
        let cfg = SimulationConfig::default();

        let worker = AnalyticsWorker::spawn(None);
        let stale_gen = worker.current_generation();
        let active_gen = worker.bump_generation();

        // Submit a stale job first, followed by a current-generation job.
        worker.submit(AnalyticsJob {
            sim_generation: stale_gen,
            snapshot: Arc::clone(&snap),
            config: cfg.clone(),
            compute_distributions: true,
            compute_rdf: true,
            velocity_bins: 16,
            rdf_r_max: 8.0,
            rdf_bins: 24,
            density_axis: 0,
            density_bins: 10,
            compute_order: false,
            compute_clusters: false,
            cluster_options: ClusterOptions {
                species_filter: None,
                radius: 2.0,
                min_points: 2,
            },
        });
        worker.submit(AnalyticsJob {
            sim_generation: active_gen,
            snapshot: Arc::clone(&snap),
            config: cfg,
            compute_distributions: true,
            compute_rdf: true,
            velocity_bins: 16,
            rdf_r_max: 8.0,
            rdf_bins: 24,
            density_axis: 0,
            density_bins: 10,
            compute_order: true,
            compute_clusters: true,
            cluster_options: ClusterOptions {
                species_filter: None,
                radius: 2.0,
                min_points: 2,
            },
        });

        let res = worker
            .result_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("worker must return active-generation result");
        assert_eq!(res.sim_generation, active_gen);
        assert!(res.velocity_hist.is_some());
        assert!(res.rdf.is_some());
        assert!(res.density.is_some());
        assert!(res.order.is_some());
        assert!(res.clusters.is_some());
        // No stale result should have been produced.
        assert!(worker.try_recv().is_err());
    }
}
