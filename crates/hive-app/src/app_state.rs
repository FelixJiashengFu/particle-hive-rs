use std::path::PathBuf;
use std::time::Instant;

use hive_core::{
    parse_yaml_config, validate_config, RuntimeOverrides, SimulationConfig, ValidationLevel,
    ValidationMessage,
};

use crate::cli::{ColorModeChoice, ColormapChoice};
use crate::ui::i18n::UiLang;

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
        }
    }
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
        }
    }
}

/// Pure UI/simulation controller state independent of `wgpu` handles.
pub struct StudioState {
    pub lang: UiLang,
    pub left_panel_open: bool,
    pub right_panel_open: bool,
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

    pub status_message: Option<(String, bool, Instant)>,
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

        Ok(Self {
            lang,
            left_panel_open: true,
            right_panel_open: true,
            left_tab: LeftTab::Presets,
            right_tab: RightTab::Visuals,

            paused: false,
            active_preset_id: preset_id,
            active_file_path: file_path,
            effective_config: cfg.clone(),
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

            status_message: None,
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

    /// Records a brief status notification in the UI.
    pub fn set_status(&mut self, msg: impl Into<String>, is_error: bool) {
        self.status_message = Some((msg.into(), is_error, Instant::now()));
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
                } else if self.fps_smoothed > self.target_fps * 1.12 && current < 200 {
                    let next = (current + 1).min(200);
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
}
