use std::path::PathBuf;
use std::time::Instant;

use clap::ValueEnum;
use hive_core::{
    parse_yaml_config, validate_config, RuntimeOverrides, SimulationConfig, ValidationLevel,
    ValidationMessage, MAX_PASSES_PER_FRAME,
};
use serde::{Deserialize, Serialize};

use crate::cli::{ColorModeChoice, ColormapChoice};
use crate::ui::glass::GlassPrefs;
use crate::ui::i18n::UiLang;
use crate::ui::panels::PanelPrefs;
use crate::ui::themes::{AppearanceState, ThemeGroup};
use crate::ui::toasts::{push_toast, Toast, ToastKind, ToastPrefs};

/// Controls how the 18 single-character global shortcuts behave (WCAG 2.2 SC 2.1.4 / G217).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SingleKeyShortcutMode {
    /// Single-character shortcuts work without modifier keys (default).
    #[default]
    Enabled,
    /// Single-character shortcuts require holding `Alt`.
    RequireAlt,
    /// Single-character shortcuts are turned off; modifier/function commands stay active.
    Disabled,
}

impl SingleKeyShortcutMode {
    pub const ALL: [Self; 3] = [Self::Enabled, Self::RequireAlt, Self::Disabled];

    pub fn label(self, lang: UiLang) -> &'static str {
        match self {
            Self::Enabled => lang.tr("启用", "Enabled"),
            Self::RequireAlt => lang.tr("需要 Alt", "Require Alt"),
            Self::Disabled => lang.tr("禁用", "Disabled"),
        }
    }

    pub fn cycle(self) -> Self {
        match self {
            Self::Enabled => Self::RequireAlt,
            Self::RequireAlt => Self::Disabled,
            Self::Disabled => Self::Enabled,
        }
    }

    /// Formats a single-character shortcut hint for badges and shortcut sheets.
    /// Returns an empty string when single-key shortcuts are disabled.
    pub fn format_hint(self, key: &str) -> String {
        match self {
            Self::Enabled => key.to_string(),
            Self::RequireAlt => format!("Alt+{key}"),
            Self::Disabled => String::new(),
        }
    }

    /// Formats a pair/range of single-character shortcuts (e.g. `1` – `8` or `[`   `]`).
    pub fn format_pair_hint(self, first: &str, second: &str, sep: &str) -> String {
        match self {
            Self::Enabled => format!("{first}{sep}{second}"),
            Self::RequireAlt => format!("Alt+{first}{sep}Alt+{second}"),
            Self::Disabled => String::new(),
        }
    }

    /// Appends a formatted single-key hint to a tooltip label, or omits it when disabled.
    pub fn format_tooltip(self, label: &str, key: &str) -> String {
        let hint = self.format_hint(key);
        if hint.is_empty() {
            label.to_string()
        } else {
            format!("{label} ({hint})")
        }
    }
}

/// Active tab in the left studio sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftTab {
    Presets,
    LiveParams,
    Annealing,
    YamlEditor,
}

/// Active tab in the right studio sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RightTab {
    Visuals,
    Analytics,
    Appearance,
}

/// Interactive viewport tool mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InteractiveTool {
    Orbit,
    Inspect,
    Attract,
    Repel,
    Vortex,
    Heat,
    Freeze,
    Spawn,
}

impl InteractiveTool {
    pub const ALL: [Self; 8] = [
        Self::Orbit,
        Self::Inspect,
        Self::Attract,
        Self::Repel,
        Self::Vortex,
        Self::Heat,
        Self::Freeze,
        Self::Spawn,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Orbit => "Orbit",
            Self::Inspect => "Inspect",
            Self::Attract => "Attract",
            Self::Repel => "Repel",
            Self::Vortex => "Vortex",
            Self::Heat => "Heat",
            Self::Freeze => "Freeze",
            Self::Spawn => "Spawn",
        }
    }

    pub fn shortcut(self) -> &'static str {
        match self {
            Self::Orbit => "1",
            Self::Inspect => "2",
            Self::Attract => "3",
            Self::Repel => "4",
            Self::Vortex => "5",
            Self::Heat => "6",
            Self::Freeze => "7",
            Self::Spawn => "8",
        }
    }

    pub fn is_brush(self) -> bool {
        matches!(
            self,
            Self::Attract | Self::Repel | Self::Vortex | Self::Heat | Self::Freeze | Self::Spawn
        )
    }
}

/// Visual rendering preferences mirrored to `hive_gpu::VisualOptions`.
#[derive(Debug, Clone)]
pub struct VisualSettingsState {
    pub color_mode: ColorModeChoice,
    pub colormap: ColormapChoice,
    pub sphere_scale: f32,
    pub ambient: f32,
    pub fog_strength: f32,
    pub show_bonds: bool,
    pub bond_radius_scale: f32,
    pub show_hidden_sites: bool,
    pub show_trails: bool,
    pub trail_length: u32,
    pub show_box: bool,
    pub show_grid: bool,
    /// Lock the colormap to `[range_min, range_max]` instead of the live data range.
    pub range_lock: bool,
    pub range_min: f32,
    pub range_max: f32,
}

impl Default for VisualSettingsState {
    fn default() -> Self {
        Self {
            color_mode: ColorModeChoice::Type,
            colormap: ColormapChoice::Inferno,
            sphere_scale: 1.0,
            ambient: 0.25,
            fog_strength: 0.14,
            show_bonds: true,
            bond_radius_scale: 1.0,
            show_hidden_sites: false,
            show_trails: false,
            trail_length: 24,
            show_box: true,
            show_grid: false,
            range_lock: false,
            range_min: 0.0,
            range_max: 1.0,
        }
    }
}

/// A PNG frame sequence being written while the simulation runs.
#[derive(Debug, Clone)]
pub struct RecordingState {
    pub dir: PathBuf,
    /// Write one frame every `every` rendered frames.
    pub every: u32,
    pub frames_written: u32,
    pub frame_counter: u32,
    /// Stop after this many frames (0 = until stopped).
    pub max_frames: u32,
}

/// Analytics panel controls and cached visualization flags.
#[derive(Debug, Clone)]
pub struct AnalyticsUiState {
    pub show_ke: bool,
    pub show_pe: bool,
    pub show_tot: bool,
    pub show_temp: bool,
    pub show_msqv: bool,
    pub show_pressure: bool,
    pub velocity_bins: usize,
    pub rdf_r_max: f32,
    pub rdf_bins: usize,
    pub rdf_show_pairs: bool,
    pub dbscan_species: Option<usize>,
    pub dbscan_radius: f32,
    pub dbscan_min_points: usize,
    pub dbscan_auto: bool,
    pub auto_order: bool,
    /// Thermo plot y-axis ignores start-up spikes.
    pub robust_y: bool,
    /// Share of the history treated as equilibration and left out of the statistics.
    pub stats_discard: f32,
    /// Share of the MSD's time span skipped (ballistic regime) before fitting D.
    pub msd_fit_skip: f32,
    /// Density profile: axis (0 = x, 1 = y, 2 = z) and slabs.
    pub density_axis: usize,
    pub density_bins: usize,
    /// A section to scroll to (the quick-jump chips); consumed when reached.
    pub jump_to: Option<u8>,
}

impl Default for AnalyticsUiState {
    fn default() -> Self {
        Self {
            show_ke: true,
            show_pe: true,
            show_tot: true,
            show_temp: true,
            show_msqv: false,
            show_pressure: false,
            velocity_bins: 32,
            rdf_r_max: 16.0,
            rdf_bins: 80,
            rdf_show_pairs: true,
            dbscan_species: None,
            dbscan_radius: 3.6,
            dbscan_min_points: 3,
            dbscan_auto: false,
            auto_order: true,
            robust_y: true,
            stats_discard: 0.2,
            msd_fit_skip: 0.3,
            density_axis: 0,
            density_bins: 40,
            jump_to: None,
        }
    }
}

/// Pure UI/simulation controller state independent of `wgpu` handles.
pub struct StudioState {
    pub lang: UiLang,
    /// Where the two panels and the tool rail are, and whether they are open.
    pub panels: PanelPrefs,
    pub left_tab: LeftTab,
    pub right_tab: RightTab,

    pub paused: bool,
    pub active_preset_id: Option<String>,
    pub active_file_path: Option<PathBuf>,
    pub base_config: SimulationConfig,
    pub effective_config: SimulationConfig,
    pub overrides: RuntimeOverrides,
    pub seed: u64,
    pub annealing_enabled: bool,
    pub annealing_stages_dirty: bool,

    pub active_tool: InteractiveTool,
    pub brush_radius: f32,
    pub brush_strength: f32,
    pub spawn_species_idx: usize,
    pub selected_orig_id: Option<u32>,

    pub yaml_text: String,
    pub yaml_dirty: bool,
    pub yaml_parse_error: Option<String>,
    pub yaml_validation: Vec<ValidationMessage>,

    pub visuals: VisualSettingsState,
    pub analytics: AnalyticsUiState,

    pub fps_calibration: bool,
    pub target_fps: f32,
    pub fps_smoothed: f32,
    pub sims_per_sec: f32,
    pub frame_count: u64,
    pub last_frame_time: Option<Instant>,

    /// Theme, accent and backdrop.
    pub appearance: AppearanceState,
    /// The group the theme picker shows (`None` = all).
    pub theme_filter: Option<ThemeGroup>,
    /// Turntable: the camera turns about the box at `auto_rotate_speed` degrees per second.
    pub auto_rotate: bool,
    pub auto_rotate_speed: f32,
    /// Keep the camera centred on the selected particle.
    pub follow_selected: bool,
    pub help_open: bool,
    pub single_key_shortcuts: SingleKeyShortcutMode,
    pub glass: GlassPrefs,
    pub recording: Option<RecordingState>,

    pub toasts: Vec<Toast>,
    pub next_toast_id: u64,
    pub toast_prefs: ToastPrefs,
}

impl StudioState {
    pub fn from_yaml(
        yaml: &str,
        preset_id: Option<String>,
        file_path: Option<PathBuf>,
        seed: u64,
        lang: UiLang,
    ) -> anyhow::Result<Self> {
        let cfg = parse_yaml_config(yaml)?;
        let validation = validate_config(&cfg);
        let has_bonds = !cfg.bond_rules.is_empty();
        let annealing_enabled = !cfg.annealing.is_empty();
        let box_min = if cfg.simulation.three_dimensions {
            cfg.simulation
                .size
                .width
                .min(cfg.simulation.size.height)
                .min(cfg.simulation.size.depth)
        } else {
            cfg.simulation.size.width.min(cfg.simulation.size.height)
        };

        let visuals = VisualSettingsState {
            show_bonds: has_bonds,
            ..Default::default()
        };

        let analytics = AnalyticsUiState {
            rdf_r_max: (box_min * 0.45).clamp(8.0, 28.0),
            ..Default::default()
        };

        let mut effective_config = cfg.clone();
        effective_config.simulation.passes_per_frame = effective_config
            .simulation
            .passes_per_frame
            .clamp(1, MAX_PASSES_PER_FRAME);

        Ok(Self {
            lang,
            panels: PanelPrefs::default(),
            left_tab: LeftTab::Presets,
            right_tab: RightTab::Visuals,

            paused: false,
            active_preset_id: preset_id,
            active_file_path: file_path,
            effective_config,
            base_config: cfg,
            overrides: RuntimeOverrides::default(),
            seed,
            annealing_enabled,
            annealing_stages_dirty: false,

            active_tool: InteractiveTool::Orbit,
            brush_radius: (box_min * 0.14).clamp(4.0, 40.0),
            brush_strength: 25.0,
            spawn_species_idx: 0,
            selected_orig_id: None,

            yaml_text: yaml.to_string(),
            yaml_dirty: false,
            yaml_parse_error: None,
            yaml_validation: validation,

            visuals,
            analytics,

            fps_calibration: false,
            target_fps: 60.0,
            fps_smoothed: 60.0,
            sims_per_sec: 0.0,
            frame_count: 0,
            last_frame_time: None,

            appearance: AppearanceState::default(),
            theme_filter: None,
            auto_rotate: false,
            auto_rotate_speed: 12.0,
            follow_selected: false,
            help_open: false,
            single_key_shortcuts: SingleKeyShortcutMode::default(),
            glass: GlassPrefs::default(),
            recording: None,

            toasts: Vec::new(),
            next_toast_id: 0,
            toast_prefs: ToastPrefs::default(),
        })
    }

    /// Recomputes `effective_config` from `base_config` + `overrides`.
    pub fn recompute_effective(&mut self) {
        self.effective_config = self.base_config.apply_overrides(&self.overrides);
    }

    /// Resets all runtime parameter overrides back to YAML defaults.
    pub fn reset_all_overrides(&mut self) {
        self.overrides.clear();
        self.recompute_effective();
    }

    /// Checks whether a given `!param` or force path currently has an override.
    pub fn has_param_override(&self, path: &str) -> bool {
        self.overrides.params.contains_key(path)
    }

    /// Reads the current live value of a parameter path (from `effective_config`).
    pub fn current_param_value(&self, path: &str, fallback: f32) -> f32 {
        self.overrides
            .params
            .get(path)
            .copied()
            .or_else(|| self.effective_config.get_param_by_path(path))
            .unwrap_or(fallback)
    }

    /// Sets or updates a live parameter override, returning true if changed.
    pub fn set_param_override(&mut self, path: &str, value: f32) -> bool {
        let prev = self.current_param_value(path, value);
        if (prev - value).abs() <= f32::EPSILON {
            return false;
        }
        self.overrides.params.insert(path.to_string(), value);
        self.recompute_effective();
        true
    }

    /// Clears a single parameter override back to its base YAML value.
    pub fn clear_param_override(&mut self, path: &str) -> bool {
        if self.overrides.params.remove(path).is_some() {
            self.recompute_effective();
            true
        } else {
            false
        }
    }

    /// Re-runs live YAML parsing + `validate_config` as the user edits the YAML buffer.
    pub fn revalidate_yaml_buffer(&mut self) {
        self.yaml_dirty = true;
        match parse_yaml_config(&self.yaml_text) {
            Ok(cfg) => {
                self.yaml_validation = validate_config(&cfg);
                self.yaml_parse_error = None;
            }
            Err(err) => {
                self.yaml_parse_error = Some(err.to_string());
                self.yaml_validation.clear();
            }
        }
    }

    /// Returns true if the YAML editor buffer has zero parse errors and zero `ValidationLevel::Error`.
    pub fn yaml_can_apply(&self) -> bool {
        self.yaml_parse_error.is_none()
            && !self
                .yaml_validation
                .iter()
                .any(|m| m.level == ValidationLevel::Error)
    }

    /// Shows a brief notice (a glass toast); errors stay on screen longer.
    pub fn set_status(&mut self, msg: impl Into<String>, is_error: bool) {
        let kind = if is_error {
            ToastKind::Error
        } else {
            ToastKind::Info
        };
        self.notify(msg, kind);
    }

    pub fn notify(&mut self, msg: impl Into<String>, kind: ToastKind) {
        push_toast(&mut self.toasts, &mut self.next_toast_id, msg.into(), kind);
    }

    /// Carries the interface (not the simulation) over to a state built from new YAML.
    pub fn carry_interface_to(&self, next: &mut StudioState) {
        next.panels = self.panels;
        next.appearance = self.appearance.clone();
        next.theme_filter = self.theme_filter;
        next.left_tab = self.left_tab;
        next.right_tab = self.right_tab;
        next.fps_calibration = self.fps_calibration;
        next.target_fps = self.target_fps;
        next.auto_rotate = self.auto_rotate;
        next.auto_rotate_speed = self.auto_rotate_speed;
        next.single_key_shortcuts = self.single_key_shortcuts;
        next.glass = self.glass;
        next.recording = self.recording.clone();
        next.toasts = self.toasts.clone();
        next.next_toast_id = self.next_toast_id;
        next.toast_prefs = self.toast_prefs;
        next.frame_count = self.frame_count;
        next.last_frame_time = self.last_frame_time;
        next.fps_smoothed = self.fps_smoothed;
        let show_bonds = next.visuals.show_bonds;
        next.visuals = self.visuals.clone();
        // Bonds follow the new configuration: on when it defines bond rules.
        next.visuals.show_bonds = show_bonds;
        next.visuals.range_lock = false;
        next.analytics.velocity_bins = self.analytics.velocity_bins;
        next.analytics.rdf_bins = self.analytics.rdf_bins;
        next.analytics.auto_order = self.analytics.auto_order;
        next.analytics.show_ke = self.analytics.show_ke;
        next.analytics.show_pe = self.analytics.show_pe;
        next.analytics.show_tot = self.analytics.show_tot;
        next.analytics.show_temp = self.analytics.show_temp;
        next.analytics.show_msqv = self.analytics.show_msqv;
        next.analytics.show_pressure = self.analytics.show_pressure;
        next.analytics.robust_y = self.analytics.robust_y;
        next.analytics.stats_discard = self.analytics.stats_discard;
        next.analytics.msd_fit_skip = self.analytics.msd_fit_skip;
        next.analytics.density_bins = self.analytics.density_bins;
    }

    /// Updates smoothed FPS, sims/sec, and optional FPS calibration on `passes_per_frame`.
    pub fn record_frame_timing(&mut self, passes_executed: u32) -> bool {
        let now = Instant::now();
        let mut passes_changed = false;
        if let Some(prev) = self.last_frame_time {
            let dt = (now - prev).as_secs_f32().clamp(1e-4, 1.0);
            let inst_fps = 1.0 / dt;
            self.fps_smoothed = if self.frame_count <= 2 {
                inst_fps
            } else {
                self.fps_smoothed * 0.90 + inst_fps * 0.10
            };
            self.sims_per_sec = passes_executed as f32 * self.fps_smoothed;

            if self.fps_calibration && !self.paused && self.frame_count > 10 {
                let current = self.effective_config.simulation.passes_per_frame;
                if self.fps_smoothed < self.target_fps * 0.85 && current > 1 {
                    let next = (current.saturating_sub(1))
                        .max((current as f32 * 0.92) as u32)
                        .max(1);
                    if next != current {
                        self.overrides.sim.passes_per_frame = Some(next);
                        self.recompute_effective();
                        passes_changed = true;
                    }
                } else if self.fps_smoothed > self.target_fps * 1.12
                    && current < MAX_PASSES_PER_FRAME
                {
                    let next = (current + 1).min(MAX_PASSES_PER_FRAME);
                    if next != current {
                        self.overrides.sim.passes_per_frame = Some(next);
                        self.recompute_effective();
                        passes_changed = true;
                    }
                }
            }
        }
        self.last_frame_time = Some(now);
        self.frame_count = self.frame_count.saturating_add(1);
        passes_changed
    }
}

/// Interface preferences kept between sessions (eframe storage). Never the simulation itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiPrefs {
    pub lang: Option<String>,
    pub panels: PanelPrefs,
    pub appearance: AppearanceState,
    pub left_tab: u8,
    pub right_tab: u8,
    pub glass: GlassPrefs,
    pub toast_prefs: ToastPrefs,
    pub color_mode: String,
    pub colormap: String,
    pub sphere_scale: f32,
    pub ambient: f32,
    pub fog_strength: f32,
    pub auto_rotate_speed: f32,
    pub fps_calibration: bool,
    pub target_fps: f32,
    pub single_key_shortcuts: SingleKeyShortcutMode,
}

impl Default for UiPrefs {
    fn default() -> Self {
        let v = VisualSettingsState::default();
        Self {
            lang: None,
            panels: PanelPrefs::default(),
            appearance: AppearanceState::default(),
            left_tab: 0,
            right_tab: 0,
            glass: GlassPrefs::default(),
            toast_prefs: ToastPrefs::default(),
            color_mode: "type".into(),
            colormap: "inferno".into(),
            sphere_scale: v.sphere_scale,
            ambient: v.ambient,
            fog_strength: v.fog_strength,
            auto_rotate_speed: 12.0,
            fps_calibration: false,
            target_fps: 60.0,
            single_key_shortcuts: SingleKeyShortcutMode::default(),
        }
    }
}

fn value_name<T: ValueEnum>(v: &T) -> String {
    v.to_possible_value()
        .map(|p| p.get_name().to_string())
        .unwrap_or_default()
}

impl UiPrefs {
    pub const STORAGE_KEY: &'static str = "hive_ui_prefs";

    pub fn from_state(state: &StudioState) -> Self {
        Self {
            lang: Some(match state.lang {
                UiLang::Zh => "zh".into(),
                UiLang::En => "en".into(),
            }),
            panels: state.panels,
            appearance: state.appearance.clone(),
            left_tab: match state.left_tab {
                LeftTab::Presets => 0,
                LeftTab::LiveParams => 1,
                LeftTab::Annealing => 2,
                LeftTab::YamlEditor => 3,
            },
            right_tab: match state.right_tab {
                RightTab::Visuals => 0,
                RightTab::Analytics => 1,
                RightTab::Appearance => 2,
            },
            glass: state.glass,
            toast_prefs: state.toast_prefs,
            color_mode: value_name(&state.visuals.color_mode),
            colormap: value_name(&state.visuals.colormap),
            sphere_scale: state.visuals.sphere_scale,
            ambient: state.visuals.ambient,
            fog_strength: state.visuals.fog_strength,
            auto_rotate_speed: state.auto_rotate_speed,
            fps_calibration: state.fps_calibration,
            target_fps: state.target_fps,
            single_key_shortcuts: state.single_key_shortcuts,
        }
    }

    /// The saved language, if any.
    pub fn saved_lang(&self) -> Option<UiLang> {
        match self.lang.as_deref() {
            Some("zh") => Some(UiLang::Zh),
            Some("en") => Some(UiLang::En),
            _ => None,
        }
    }

    /// Applies the preferences, clamping anything out of range a hand-edited file might hold.
    pub fn apply_to(&self, state: &mut StudioState) {
        let finite =
            |v: f32, lo: f32, hi: f32, d: f32| if v.is_finite() { v.clamp(lo, hi) } else { d };
        state.panels = self.panels.sanitized();
        state.appearance = self.appearance.clone().sanitized();
        state.left_tab = match self.left_tab {
            1 => LeftTab::LiveParams,
            2 => LeftTab::Annealing,
            3 => LeftTab::YamlEditor,
            _ => LeftTab::Presets,
        };
        state.right_tab = match self.right_tab {
            1 => RightTab::Analytics,
            2 => RightTab::Appearance,
            _ => RightTab::Visuals,
        };
        state.glass = self.glass.sanitized();
        state.toast_prefs = self.toast_prefs.sanitized();
        if let Ok(mode) = ColorModeChoice::from_str(&self.color_mode, true) {
            state.visuals.color_mode = mode;
        }
        if let Ok(map) = ColormapChoice::from_str(&self.colormap, true) {
            state.visuals.colormap = map;
        }
        state.visuals.sphere_scale = finite(self.sphere_scale, 0.2, 3.0, 1.0);
        state.visuals.ambient = finite(self.ambient, 0.0, 1.0, 0.25);
        state.visuals.fog_strength = finite(self.fog_strength, 0.0, 1.0, 0.14);
        state.auto_rotate_speed = finite(self.auto_rotate_speed, -120.0, 120.0, 12.0);
        state.fps_calibration = self.fps_calibration;
        state.target_fps = finite(self.target_fps, 24.0, 144.0, 60.0);
        state.single_key_shortcuts = self.single_key_shortcuts;
    }
}

/// Evaluates a scientific colormap at `t in [0, 1]` returning sRGB `[r, g, b]` in `[0, 1]`.
pub fn sample_colormap_rgb(map: ColormapChoice, t: f32) -> [f32; 3] {
    map.to_gpu().sample_rgb(t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hive_core::builtin_presets;

    #[test]
    fn studio_state_initializes_from_all_presets() {
        for preset in builtin_presets() {
            let state = StudioState::from_yaml(
                preset.yaml,
                Some(preset.id.to_string()),
                None,
                42,
                UiLang::En,
            )
            .unwrap_or_else(|e| panic!("failed to init StudioState for {}: {e}", preset.id));
            assert_eq!(state.active_preset_id.as_deref(), Some(preset.id));
            assert!(state.yaml_can_apply());
        }
    }

    #[test]
    fn override_and_reset_roundtrip() {
        let preset = &builtin_presets()[0];
        let mut state = StudioState::from_yaml(
            preset.yaml,
            Some(preset.id.to_string()),
            None,
            42,
            UiLang::Zh,
        )
        .expect("preset load");
        assert!(!state.base_config.live_params.is_empty());
        let first_path = state.base_config.live_params[0].path.clone();
        let default_val = state.base_config.live_params[0].default;

        assert!(!state.has_param_override(&first_path));
        let changed = state.set_param_override(&first_path, default_val + 1.25);
        assert!(changed);
        assert!(state.has_param_override(&first_path));
        assert!((state.current_param_value(&first_path, 0.0) - (default_val + 1.25)).abs() < 1e-4);

        assert!(state.clear_param_override(&first_path));
        assert!(!state.has_param_override(&first_path));
        assert!((state.current_param_value(&first_path, 0.0) - default_val).abs() < 1e-4);

        state.overrides.sim.dt = Some(0.009);
        state.recompute_effective();
        assert!((state.effective_config.simulation.dt - 0.009).abs() < 1e-6);
        state.reset_all_overrides();
        assert!(state.overrides.is_empty());
        assert!(
            (state.effective_config.simulation.dt - state.base_config.simulation.dt).abs() < 1e-6
        );
    }

    #[test]
    fn ui_prefs_roundtrip_through_json_and_clamp_garbage() {
        let preset = &builtin_presets()[0];
        let mut state =
            StudioState::from_yaml(preset.yaml, None, None, 1, UiLang::Zh).expect("preset");
        state.panels.workbench.width = 420.0;
        state.panels.inspector.side = crate::ui::panels::DockSide::Bottom;
        state.appearance.theme_id = "rice_paper".into();
        state.right_tab = RightTab::Appearance;
        state.visuals.colormap = ColormapChoice::Turbo;
        state.glass.frost = 0.5;
        state.single_key_shortcuts = SingleKeyShortcutMode::RequireAlt;
        state.toast_prefs = ToastPrefs {
            auto_dismiss: false,
            persist_errors: false,
            timeout_scale: 4.5,
        };
        let prefs = UiPrefs::from_state(&state);
        let json = serde_json::to_string(&prefs).unwrap();
        let back: UiPrefs = serde_json::from_str(&json).unwrap();
        assert_eq!(back, prefs);
        assert_eq!(back.saved_lang(), Some(UiLang::Zh));
        assert_eq!(back.single_key_shortcuts, SingleKeyShortcutMode::RequireAlt);

        let mut fresh = StudioState::from_yaml(preset.yaml, None, None, 1, UiLang::En).unwrap();
        back.apply_to(&mut fresh);
        assert_eq!(fresh.panels.workbench.width, 420.0);
        assert_eq!(
            fresh.panels.inspector.side,
            crate::ui::panels::DockSide::Bottom
        );
        assert_eq!(fresh.appearance.theme_id, "rice_paper");
        assert!(!fresh.appearance.is_dark());
        assert_eq!(fresh.right_tab, RightTab::Appearance);
        assert_eq!(fresh.visuals.colormap, ColormapChoice::Turbo);
        assert_eq!(
            fresh.single_key_shortcuts,
            SingleKeyShortcutMode::RequireAlt
        );
        assert_eq!(fresh.toast_prefs, state.toast_prefs);

        // Disabled mode also round-trips cleanly.
        state.single_key_shortcuts = SingleKeyShortcutMode::Disabled;
        let disabled_json = serde_json::to_string(&UiPrefs::from_state(&state)).unwrap();
        let disabled_back: UiPrefs = serde_json::from_str(&disabled_json).unwrap();
        assert_eq!(
            disabled_back.single_key_shortcuts,
            SingleKeyShortcutMode::Disabled
        );

        // Missing fields fall back to defaults; nonsense is clamped.
        let partial: UiPrefs =
            serde_json::from_str(r#"{"panels": {"workbench": {"width": 1e9}}, "appearance": {"theme_id": "no-such-theme"}, "sphere_scale": -4}"#).unwrap();
        partial.apply_to(&mut fresh);
        assert_eq!(fresh.panels.workbench.width, crate::ui::panels::MAX_WIDTH);
        assert_eq!(
            fresh.panels.inspector.side,
            crate::ui::panels::DockSide::Right,
            "missing = default"
        );
        assert_eq!(fresh.appearance.theme_id, "studio_navy");
        assert_eq!(fresh.visuals.sphere_scale, 0.2);
        assert_eq!(
            fresh.single_key_shortcuts,
            SingleKeyShortcutMode::Enabled,
            "legacy JSON without single_key_shortcuts defaults to Enabled"
        );
        assert_eq!(fresh.toast_prefs, ToastPrefs::default());
        assert_eq!(UiPrefs::default().saved_lang(), None);

        // Out-of-range and NaN toast_prefs values are sanitized.
        let mut garbage = UiPrefs::default();
        garbage.toast_prefs.timeout_scale = f32::NAN;
        garbage.apply_to(&mut fresh);
        assert_eq!(fresh.toast_prefs.timeout_scale, 1.0);
        garbage.toast_prefs.timeout_scale = 999.0;
        garbage.apply_to(&mut fresh);
        assert_eq!(fresh.toast_prefs.timeout_scale, 10.0);
        garbage.toast_prefs.timeout_scale = 0.1;
        garbage.apply_to(&mut fresh);
        assert_eq!(fresh.toast_prefs.timeout_scale, 1.0);
    }

    #[test]
    fn carrying_the_interface_keeps_widths_and_toasts_but_not_bonds() {
        let a = &builtin_presets()[2]; // water: has bond rules
        let b = &builtin_presets()[9]; // benchmark: none
        let mut old = StudioState::from_yaml(a.yaml, None, None, 1, UiLang::En).unwrap();
        old.panels.workbench.width = 300.0;
        old.appearance.theme_id = "linen".into();
        old.single_key_shortcuts = SingleKeyShortcutMode::Disabled;
        old.set_status("hello", false);
        old.toast_prefs.timeout_scale = 5.0;
        let mut next = StudioState::from_yaml(b.yaml, None, None, 1, UiLang::En).unwrap();
        old.carry_interface_to(&mut next);
        assert_eq!(next.panels.workbench.width, 300.0);
        assert_eq!(next.appearance.theme_id, "linen");
        assert_eq!(next.single_key_shortcuts, SingleKeyShortcutMode::Disabled);
        assert_eq!(next.toasts.len(), 1);
        assert_eq!(next.toast_prefs.timeout_scale, 5.0);
        assert!(!next.visuals.show_bonds, "no bond rules in the new YAML");
    }

    #[test]
    fn single_key_shortcut_mode_formatting_and_cycle() {
        assert_eq!(
            SingleKeyShortcutMode::Enabled.cycle(),
            SingleKeyShortcutMode::RequireAlt
        );
        assert_eq!(
            SingleKeyShortcutMode::RequireAlt.cycle(),
            SingleKeyShortcutMode::Disabled
        );
        assert_eq!(
            SingleKeyShortcutMode::Disabled.cycle(),
            SingleKeyShortcutMode::Enabled
        );

        assert_eq!(SingleKeyShortcutMode::Enabled.format_hint("R"), "R");
        assert_eq!(SingleKeyShortcutMode::RequireAlt.format_hint("R"), "Alt+R");
        assert_eq!(SingleKeyShortcutMode::Disabled.format_hint("R"), "");

        assert_eq!(
            SingleKeyShortcutMode::Enabled.format_pair_hint("1", "8", " – "),
            "1 – 8"
        );
        assert_eq!(
            SingleKeyShortcutMode::RequireAlt.format_pair_hint("1", "8", " – "),
            "Alt+1 – Alt+8"
        );
        assert_eq!(
            SingleKeyShortcutMode::Disabled.format_pair_hint("1", "8", " – "),
            ""
        );

        assert_eq!(
            SingleKeyShortcutMode::Enabled.format_tooltip("Reset simulation", "R"),
            "Reset simulation (R)"
        );
        assert_eq!(
            SingleKeyShortcutMode::RequireAlt.format_tooltip("Reset simulation", "R"),
            "Reset simulation (Alt+R)"
        );
        assert_eq!(
            SingleKeyShortcutMode::Disabled.format_tooltip("Reset simulation", "R"),
            "Reset simulation"
        );
    }

    #[test]
    fn colormap_sampling_bounded_and_distinct() {
        for map in ColormapChoice::ALL {
            let c0 = sample_colormap_rgb(map, 0.0);
            let c1 = sample_colormap_rgb(map, 1.0);
            for c in c0.iter().chain(c1.iter()) {
                assert!((0.0..=1.0).contains(c));
            }
            let diff = (c0[0] - c1[0]).abs() + (c0[1] - c1[1]).abs() + (c0[2] - c1[2]).abs();
            assert!(diff > 0.1, "colormap {map:?} endpoints too similar");
        }
    }

    #[test]
    fn from_yaml_and_overrides_clamp_out_of_range_passes_per_frame() {
        let huge_yaml = r#"
simulation:
  count: 10
  passesPerFrame: 4294967295
particles:
  A:
    mass: 1.0
"#;
        let mut huge_state =
            StudioState::from_yaml(huge_yaml, None, None, 1, UiLang::En).expect("parse huge yaml");
        assert!(!huge_state.yaml_can_apply());
        assert_eq!(
            huge_state.effective_config.simulation.passes_per_frame,
            MAX_PASSES_PER_FRAME
        );
        huge_state.recompute_effective();
        assert_eq!(
            huge_state.effective_config.simulation.passes_per_frame,
            MAX_PASSES_PER_FRAME
        );
        huge_state.reset_all_overrides();
        assert_eq!(
            huge_state.effective_config.simulation.passes_per_frame,
            MAX_PASSES_PER_FRAME
        );

        let zero_yaml = r#"
simulation:
  count: 10
  passesPerFrame: 0
particles:
  A:
    mass: 1.0
"#;
        let mut zero_state =
            StudioState::from_yaml(zero_yaml, None, None, 1, UiLang::En).expect("parse zero yaml");
        assert!(!zero_state.yaml_can_apply());
        assert_eq!(zero_state.effective_config.simulation.passes_per_frame, 1);

        zero_state.set_param_override("simulation.passesPerFrame", 1e9);
        assert_eq!(
            zero_state.effective_config.simulation.passes_per_frame,
            MAX_PASSES_PER_FRAME
        );
        zero_state.set_param_override("simulation.passesPerFrame", 0.0);
        assert_eq!(zero_state.effective_config.simulation.passes_per_frame, 1);
    }
}
