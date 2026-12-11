//! Unified analytics export pipeline shared between GUI and headless CLI.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use hive_core::{
    IntegratorMode, ParticleSnapshot, RuntimeOverrides, SimulationConfig, ThermostatMode,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::clustering::{dbscan_clusters, ClusterOptions, ClusterResult};
use crate::export::{
    write_clusters_csv_with_header, write_density_profile_csv_with_header,
    write_materials_csv_with_header, write_msd_csv_with_header,
    write_order_history_csv_with_header, write_rdf_csv_with_header,
    write_structure_factor_csv_with_header, write_summary_json, write_thermo_csv_with_header,
    write_velocity_histogram_csv_with_header,
};
use crate::materials::{materials_morphology, MaterialMorphology, MaterialsOptions};
use crate::msd::MsdPoint;
use crate::order::{compute_order_metrics, OrderMetrics};
use crate::rdf::{compute_rdf, RdfResult};
use crate::stats::{
    density_profile, diffusion_fit_with_origin, number_density, rdf_shells, structure_factor,
    thermo_summary, DensityProfile, DiffusionFit, Ensemble, RdfShells, SeriesStats,
    StructureFactor, ThermoSummary,
};
use crate::thermo::{compute_thermo, ThermoHistory};
use crate::velocity::{compute_velocity_histogram, VelocityHistogram};

/// Current schema version for `summary.json` and `manifest.json`.
pub const ANALYTICS_SCHEMA_VERSION: &str = "2.0.0";

/// Default particle-count threshold above which heavy O(N*k) analytics are omitted during export.
pub const DEFAULT_MAX_HEAVY_PARTICLES: usize = 20_000;

/// Exact analysis parameters applied when computing observables and statistics for export.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnalyticsParams {
    pub stats_discard: f64,
    pub msd_fit_skip: f64,
    pub rdf_r_max: f32,
    pub rdf_bins: usize,
    pub sq_q_points: usize,
    pub density_axis: usize,
    pub density_bins: usize,
    pub velocity_bins: usize,
    pub dbscan_radius: f32,
    pub dbscan_min_points: usize,
    pub dbscan_species_filter: Option<Vec<u32>>,
    #[serde(default)]
    pub materials: Option<MaterialsOptions>,
    pub max_heavy_particles: usize,
}

impl AnalyticsParams {
    /// Computes the aligned default analysis parameters for a given simulation configuration.
    /// Both the GUI (`StudioState::from_yaml`) and headless CLI (`cmd_run`) use this constructor.
    pub fn for_config(cfg: &SimulationConfig) -> Self {
        let box_min = if cfg.simulation.three_dimensions {
            cfg.simulation
                .size
                .width
                .min(cfg.simulation.size.height)
                .min(cfg.simulation.size.depth)
        } else {
            cfg.simulation.size.width.min(cfg.simulation.size.height)
        };
        let materials = (!cfg.particles.is_empty()).then(|| MaterialsOptions {
            species_b: usize::from(cfg.particles.len() > 1),
            ..Default::default()
        });
        Self {
            stats_discard: 0.2,
            msd_fit_skip: 0.3,
            rdf_r_max: (box_min * 0.45).clamp(8.0, 28.0),
            rdf_bins: 80,
            sq_q_points: 140,
            density_axis: 0,
            density_bins: 40,
            velocity_bins: 32,
            dbscan_radius: 3.6,
            dbscan_min_points: 3,
            dbscan_species_filter: None,
            materials,
            max_heavy_particles: DEFAULT_MAX_HEAVY_PARTICLES,
        }
    }

    /// Returns a sanitized copy with bounds clamped to valid ranges.
    pub fn sanitized(&self) -> Self {
        let materials = self.materials.map(|mut m| {
            if !m.cutoff.is_finite() || m.cutoff <= 0.0 {
                m.cutoff = MaterialsOptions::default().cutoff;
            }
            m.bins = m.bins.clamp(2, 400);
            m
        });
        Self {
            stats_discard: if self.stats_discard.is_finite() {
                self.stats_discard.clamp(0.0, 0.9)
            } else {
                0.2
            },
            msd_fit_skip: if self.msd_fit_skip.is_finite() {
                self.msd_fit_skip.clamp(0.0, 0.9)
            } else {
                0.3
            },
            rdf_r_max: if self.rdf_r_max.is_finite() && self.rdf_r_max > 0.0 {
                self.rdf_r_max
            } else {
                16.0
            },
            rdf_bins: self.rdf_bins.clamp(8, 2000),
            sq_q_points: self.sq_q_points.clamp(16, 2000),
            density_axis: self.density_axis.min(2),
            density_bins: self.density_bins.clamp(4, 400),
            velocity_bins: self.velocity_bins.clamp(8, 512),
            dbscan_radius: if self.dbscan_radius.is_finite() && self.dbscan_radius > 0.0 {
                self.dbscan_radius
            } else {
                3.6
            },
            dbscan_min_points: self.dbscan_min_points.max(1),
            dbscan_species_filter: self.dbscan_species_filter.clone(),
            materials,
            max_heavy_particles: self.max_heavy_particles,
        }
    }
}

/// Shared export configuration used by both GUI and headless CLI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnalyticsExportConfig {
    pub params: AnalyticsParams,
    /// When true, embed raw curve arrays directly inside `summary.json` under `"curves"`.
    pub include_curves: bool,
    /// When true, prepend `#` provenance comments to exported CSV files (off by default for pandas/R/figwright).
    pub csv_comment_headers: bool,
}

impl AnalyticsExportConfig {
    pub fn for_config(cfg: &SimulationConfig) -> Self {
        Self {
            params: AnalyticsParams::for_config(cfg),
            include_curves: false,
            csv_comment_headers: false,
        }
    }
}

/// Full run provenance recorded in `summary.json`, `manifest.json`, and copied Markdown tables.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunProvenance {
    pub schema_version: String,
    pub app_version: String,
    pub seed: u64,
    pub preset_id: Option<String>,
    pub config_path: Option<String>,
    pub dt: f32,
    pub backend: String,
    pub annealing: bool,
    pub overrides: RuntimeOverrides,
    pub analytics_params: AnalyticsParams,
}

impl RunProvenance {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        app_version: impl Into<String>,
        seed: u64,
        preset_id: Option<String>,
        config_path: Option<String>,
        dt: f32,
        backend: impl Into<String>,
        annealing: bool,
        overrides: RuntimeOverrides,
        analytics_params: AnalyticsParams,
    ) -> Self {
        Self {
            schema_version: ANALYTICS_SCHEMA_VERSION.to_string(),
            app_version: app_version.into(),
            seed,
            preset_id,
            config_path,
            dt,
            backend: backend.into(),
            annealing,
            overrides,
            analytics_params,
        }
    }

    /// Compact single-line provenance string for optional CSV comments or Markdown notes.
    pub fn compact_summary(&self) -> String {
        let source = self
            .preset_id
            .as_deref()
            .map(|id| format!("preset={id}"))
            .or_else(|| self.config_path.as_deref().map(|p| format!("config={p}")))
            .unwrap_or_else(|| "config=custom".to_string());
        let mut s = format!(
            "schema={} app={} {} seed={} dt={:.6} backend={} annealing={} discard={:.2} msd_skip={:.2}",
            self.schema_version,
            self.app_version,
            source,
            self.seed,
            self.dt,
            self.backend,
            self.annealing,
            self.analytics_params.stats_discard,
            self.analytics_params.msd_fit_skip,
        );
        if !self.overrides.is_empty() {
            s.push_str(&format!(
                " overrides_params={}",
                self.overrides.params.len()
            ));
        }
        s
    }
}

/// Per-observable drift significance flags (`|drift| > 3 * drift_err`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriftSignificance {
    pub temperature: bool,
    pub kinetic: bool,
    pub potential: bool,
    pub total: bool,
    pub pressure: bool,
}

impl DriftSignificance {
    pub fn from_thermo_summary(sum: &ThermoSummary) -> Self {
        Self {
            temperature: is_drift_significant(&sum.temperature),
            kinetic: is_drift_significant(&sum.kinetic),
            potential: is_drift_significant(&sum.potential),
            total: is_drift_significant(&sum.total),
            pressure: is_drift_significant(&sum.pressure),
        }
    }
}

/// Returns true when the linear drift exceeds three standard errors (`|drift| > 3 * drift_err`).
pub fn is_drift_significant(st: &SeriesStats) -> bool {
    st.drift.is_finite()
        && st
            .drift_err
            .is_some_and(|err| err.is_finite() && st.drift.abs() > 3.0 * err)
}

/// Structured statistical and computational caveats included in exports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportCaveats {
    pub canonical_fluctuations: bool,
    pub non_canonical_reason: Option<String>,
    pub drift_significant: Option<DriftSignificance>,
    pub omitted_reason: Option<String>,
    pub omitted_observables: Vec<String>,
}

/// The ensemble a configuration samples, and whether its energy fluctuations are canonical
/// enough for a heat capacity: Berendsen damps them, annealing moves the target.
pub fn ensemble_of(cfg: &SimulationConfig, annealing: bool) -> (Ensemble, bool) {
    let sim = &cfg.simulation;
    let nve = sim.integrator == IntegratorMode::VelocityVerlet
        && sim.thermostat == ThermostatMode::None
        && !annealing;
    if nve {
        return (Ensemble::Nve, true);
    }
    let canonical = !annealing
        && match sim.integrator {
            IntegratorMode::Langevin => sim.langevin_gamma > 0.0,
            IntegratorMode::VelocityVerlet => match sim.thermostat {
                ThermostatMode::Langevin => sim.langevin_gamma > 0.0,
                ThermostatMode::NoseHoover => true,
                ThermostatMode::None | ThermostatMode::Berendsen => false,
            },
            IntegratorMode::Minimize => false,
        };
    (Ensemble::Nvt, canonical)
}

/// Explains why energy fluctuations are non-canonical, or `None` when canonical.
pub fn non_canonical_reason(cfg: &SimulationConfig, annealing: bool) -> Option<String> {
    let (_, canonical) = ensemble_of(cfg, annealing);
    if canonical {
        return None;
    }
    let sim = &cfg.simulation;
    if sim.integrator == IntegratorMode::Minimize {
        return Some("energy minimization does not sample thermal fluctuations".to_string());
    }
    let berendsen = sim.integrator == IntegratorMode::VelocityVerlet
        && sim.thermostat == ThermostatMode::Berendsen;
    match (annealing, berendsen) {
        (true, true) => Some(
            "annealing schedule moves target temperature and Berendsen thermostat suppresses canonical energy fluctuations"
                .to_string(),
        ),
        (true, false) => Some("annealing schedule moves target temperature".to_string()),
        (false, true) => {
            Some("Berendsen thermostat suppresses canonical energy fluctuations".to_string())
        }
        (false, false) => Some(format!(
            "integrator {:?} with thermostat {:?} does not sample canonical fluctuations",
            sim.integrator, sim.thermostat
        )),
    }
}

/// Optional cached observables from an interactive session.
/// If `step` does not match `snapshot.step`, cached snapshot observables are treated as stale
/// and recomputed by [`AnalyticsExportPipeline::build`] under the configured parameter set.
#[derive(Default)]
pub struct CachedObservables<'a> {
    pub step: Option<u64>,
    pub velocity_hist: Option<&'a VelocityHistogram>,
    pub rdf: Option<&'a RdfResult>,
    pub structure_factor: Option<&'a StructureFactor>,
    pub density_profile: Option<&'a DensityProfile>,
    pub order: Option<&'a OrderMetrics>,
    pub clusters: Option<&'a ClusterResult>,
    pub materials: Option<&'a MaterialMorphology>,
}

/// Inputs to [`AnalyticsExportPipeline::build`].
pub struct AnalyticsExportInput<'a> {
    pub config: &'a SimulationConfig,
    pub snapshot: &'a ParticleSnapshot,
    pub thermo_history: &'a ThermoHistory,
    pub virial: f32,
    pub msd_history: Option<&'a [MsdPoint]>,
    /// Simulation time of the MSD origin (keeps the anomalous exponent correct once the MSD ring buffer wrapped).
    pub msd_origin_time: Option<f64>,
    pub order_history: Option<&'a [[f64; 2]]>,
    pub wall_secs: Option<f64>,
    pub export_config: AnalyticsExportConfig,
    pub provenance: RunProvenance,
    pub cached: CachedObservables<'a>,
    /// If true, always recompute snapshot observables regardless of `cached` (still guarded by `max_heavy_particles`).
    pub force_recompute: bool,
}

/// Entry describing a single file written by [`AnalyticsExportBundle::write_bundle_dir`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestFileEntry {
    pub dataset: String,
    pub path: String,
    pub format: String,
    pub rows: Option<usize>,
}

/// Versioned manifest written as `manifest.json` in bundle export mode.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BundleManifest {
    pub schema_version: String,
    pub provenance: RunProvenance,
    pub caveats: ExportCaveats,
    pub files: Vec<ManifestFileEntry>,
}

/// Complete, self-consistent analytics export payload produced by [`AnalyticsExportPipeline`].
pub struct AnalyticsExportBundle {
    pub thermo_history: ThermoHistory,
    pub velocity_hist: VelocityHistogram,
    pub rdf: Option<RdfResult>,
    pub rdf_shells: Option<RdfShells>,
    pub structure_factor: Option<StructureFactor>,
    pub msd_history: Vec<MsdPoint>,
    pub diffusion: Option<DiffusionFit>,
    pub order: Option<OrderMetrics>,
    pub order_history: Vec<[f64; 2]>,
    pub density_profile: Option<DensityProfile>,
    pub clusters: Option<ClusterResult>,
    pub materials: Option<MaterialMorphology>,
    pub thermo_stats: Option<ThermoSummary>,
    pub provenance: RunProvenance,
    pub caveats: ExportCaveats,
    pub export_config: AnalyticsExportConfig,
    pub summary_json: Value,
    /// Configured species names, used for per-species CSV column headers.
    pub species_names: Vec<String>,
    /// Whether the exported system is three-dimensional (selects `q6` vs `psi6` columns).
    pub is_3d: bool,
}

impl AnalyticsExportBundle {
    /// Writes `summary.json` to `path`.
    pub fn write_summary_json(&self, path: &Path) -> Result<()> {
        write_summary_json(path, &self.summary_json)
    }

    /// Writes a self-contained export directory containing `manifest.json`, `summary.json`,
    /// and tabular CSV files for all available observables.
    pub fn write_bundle_dir(&self, dir: &Path) -> Result<BundleManifest> {
        fs::create_dir_all(dir)
            .with_context(|| format!("failed to create export directory {}", dir.display()))?;

        let comment = self
            .export_config
            .csv_comment_headers
            .then(|| self.provenance.compact_summary());
        let comment_ref = comment.as_deref();

        let mut files = Vec::new();

        let summary_path = dir.join("summary.json");
        write_summary_json(&summary_path, &self.summary_json)?;
        files.push(ManifestFileEntry {
            dataset: "summary".to_string(),
            path: "summary.json".to_string(),
            format: "json".to_string(),
            rows: None,
        });

        let thermo_path = dir.join("thermodynamics.csv");
        write_thermo_csv_with_header(
            &thermo_path,
            &self.thermo_history,
            &self.species_names,
            comment_ref,
        )?;
        files.push(ManifestFileEntry {
            dataset: "thermodynamics".to_string(),
            path: "thermodynamics.csv".to_string(),
            format: "csv".to_string(),
            rows: Some(self.thermo_history.len()),
        });

        let vel_path = dir.join("velocity_histogram.csv");
        write_velocity_histogram_csv_with_header(&vel_path, &self.velocity_hist, comment_ref)?;
        files.push(ManifestFileEntry {
            dataset: "velocity_histogram".to_string(),
            path: "velocity_histogram.csv".to_string(),
            format: "csv".to_string(),
            rows: Some(self.velocity_hist.bin_centers.len()),
        });

        if let Some(ref rdf) = self.rdf {
            let rdf_path = dir.join("rdf.csv");
            write_rdf_csv_with_header(&rdf_path, rdf, comment_ref)?;
            files.push(ManifestFileEntry {
                dataset: "rdf".to_string(),
                path: "rdf.csv".to_string(),
                format: "csv".to_string(),
                rows: Some(rdf.r_bins.len()),
            });
        }

        if let Some(ref sq) = self.structure_factor {
            let sq_path = dir.join("structure_factor.csv");
            write_structure_factor_csv_with_header(&sq_path, sq, comment_ref)?;
            files.push(ManifestFileEntry {
                dataset: "structure_factor".to_string(),
                path: "structure_factor.csv".to_string(),
                format: "csv".to_string(),
                rows: Some(sq.q.len()),
            });
        }

        let msd_path = dir.join("msd.csv");
        write_msd_csv_with_header(&msd_path, &self.msd_history, comment_ref)?;
        files.push(ManifestFileEntry {
            dataset: "msd".to_string(),
            path: "msd.csv".to_string(),
            format: "csv".to_string(),
            rows: Some(self.msd_history.len()),
        });

        let order_path = dir.join("order_history.csv");
        write_order_history_csv_with_header(
            &order_path,
            &self.order_history,
            self.is_3d,
            comment_ref,
        )?;
        files.push(ManifestFileEntry {
            dataset: "order_history".to_string(),
            path: "order_history.csv".to_string(),
            format: "csv".to_string(),
            rows: Some(self.order_history.len()),
        });

        if let Some(ref density) = self.density_profile {
            let density_path = dir.join("density_profile.csv");
            write_density_profile_csv_with_header(&density_path, density, comment_ref)?;
            files.push(ManifestFileEntry {
                dataset: "density_profile".to_string(),
                path: "density_profile.csv".to_string(),
                format: "csv".to_string(),
                rows: Some(density.centers.len()),
            });
        }

        if let Some(ref clusters) = self.clusters {
            let clusters_path = dir.join("clusters.csv");
            write_clusters_csv_with_header(&clusters_path, clusters, comment_ref)?;
            files.push(ManifestFileEntry {
                dataset: "clusters".to_string(),
                path: "clusters.csv".to_string(),
                format: "csv".to_string(),
                rows: Some(clusters.assignments_by_orig_id.len()),
            });
        }

        if let Some(ref materials) = self.materials {
            let materials_path = dir.join("materials.csv");
            write_materials_csv_with_header(&materials_path, materials, comment_ref)?;
            files.push(ManifestFileEntry {
                dataset: "materials".to_string(),
                path: "materials.csv".to_string(),
                format: "csv".to_string(),
                rows: Some(materials.bins_a.len()),
            });
        }

        let manifest = BundleManifest {
            schema_version: ANALYTICS_SCHEMA_VERSION.to_string(),
            provenance: self.provenance.clone(),
            caveats: self.caveats.clone(),
            files,
        };
        let manifest_val = serde_json::to_value(&manifest)?;
        write_summary_json(&dir.join("manifest.json"), &manifest_val)?;

        Ok(manifest)
    }
}

/// Shared pipeline that computes missing or stale observables under a single parameter set
/// and assembles versioned JSON/CSV export bundles.
pub struct AnalyticsExportPipeline;

impl AnalyticsExportPipeline {
    pub fn build(input: &AnalyticsExportInput<'_>) -> AnalyticsExportBundle {
        let params = input.export_config.params.sanitized();
        let mut export_config = input.export_config.clone();
        export_config.params = params.clone();

        let mut provenance = input.provenance.clone();
        provenance.schema_version = ANALYTICS_SCHEMA_VERSION.to_string();
        provenance.analytics_params = params.clone();

        let snap = input.snapshot;
        let cfg = input.config;
        let is_3d = snap.is_3d;
        let cache_is_fresh = !input.force_recompute && input.cached.step == Some(snap.step);

        // Ensure thermo history has at least the latest snapshot point for export.
        let mut thermo_history = input.thermo_history.clone();
        if thermo_history.is_empty() {
            thermo_history.push(compute_thermo(snap, cfg, input.virial));
        }
        let latest_thermo = thermo_history
            .latest()
            .cloned()
            .unwrap_or_else(|| compute_thermo(snap, cfg, input.virial));

        // O(N) observables are always fast and safe to compute.
        let velocity_hist = if cache_is_fresh {
            input
                .cached
                .velocity_hist
                .filter(|vh| vh.bin_centers.len() == params.velocity_bins)
                .cloned()
                .unwrap_or_else(|| compute_velocity_histogram(snap, params.velocity_bins))
        } else {
            compute_velocity_histogram(snap, params.velocity_bins)
        };

        let density_prof = if cache_is_fresh {
            input
                .cached
                .density_profile
                .filter(|dp| {
                    dp.axis == params.density_axis.min(if is_3d { 2 } else { 1 })
                        && dp.centers.len() == params.density_bins
                })
                .cloned()
                .or_else(|| density_profile(snap, params.density_axis, params.density_bins))
        } else {
            density_profile(snap, params.density_axis, params.density_bins)
        };

        // Heavy O(N*k) observables respect the configurable particle-count guard.
        let heavy_allowed = snap.len() <= params.max_heavy_particles;
        let mut omitted_observables = Vec::new();
        let mut omitted_reason: Option<String> = None;
        let guard_reason = || {
            format!(
                "particle count {} exceeds max_heavy_particles guard ({})",
                snap.len(),
                params.max_heavy_particles
            )
        };

        let rdf = if cache_is_fresh {
            if let Some(r) = input.cached.rdf {
                Some(r.clone())
            } else if heavy_allowed {
                Some(compute_rdf(snap, cfg, params.rdf_r_max, params.rdf_bins))
            } else {
                omitted_observables.push("rdf".to_string());
                omitted_reason.get_or_insert_with(guard_reason);
                None
            }
        } else if heavy_allowed {
            Some(compute_rdf(snap, cfg, params.rdf_r_max, params.rdf_bins))
        } else {
            omitted_observables.push("rdf".to_string());
            omitted_reason.get_or_insert_with(guard_reason);
            None
        };

        let rho = number_density(snap);
        let shells = rdf
            .as_ref()
            .and_then(|r| rdf_shells(&r.r_bins, &r.total_gr, rho, is_3d));

        let sq = if let Some(ref r) = rdf {
            if cache_is_fresh {
                input
                    .cached
                    .structure_factor
                    .filter(|s| s.q.len() == params.sq_q_points)
                    .cloned()
                    .or_else(|| {
                        structure_factor(&r.r_bins, &r.total_gr, rho, is_3d, params.sq_q_points)
                    })
            } else {
                structure_factor(&r.r_bins, &r.total_gr, rho, is_3d, params.sq_q_points)
            }
        } else {
            if !heavy_allowed {
                omitted_observables.push("structure_factor".to_string());
                omitted_reason.get_or_insert_with(guard_reason);
            }
            None
        };

        let order_cutoff = shells
            .as_ref()
            .and_then(|sh| sh.first_min_r)
            .map(|r| r as f32)
            .filter(|r| r.is_finite() && *r > 0.0);
        let order = if cache_is_fresh {
            if let Some(o) = input.cached.order {
                Some(o.clone())
            } else if heavy_allowed {
                Some(compute_order_metrics(snap, order_cutoff))
            } else {
                omitted_observables.push("order_metrics".to_string());
                omitted_reason.get_or_insert_with(guard_reason);
                None
            }
        } else if heavy_allowed {
            Some(compute_order_metrics(snap, order_cutoff))
        } else {
            omitted_observables.push("order_metrics".to_string());
            omitted_reason.get_or_insert_with(guard_reason);
            None
        };

        let mut order_history: Vec<[f64; 2]> =
            input.order_history.map(|h| h.to_vec()).unwrap_or_default();
        if let Some(ref ord) = order {
            let primary = if is_3d {
                ord.q6_global as f64
            } else {
                ord.psi6_global as f64
            };
            if primary.is_finite()
                && order_history
                    .last()
                    .is_none_or(|p| snap.sim_time > p[0] + 1e-12)
            {
                order_history.push([snap.sim_time, primary]);
            }
        }

        let clusters = if cache_is_fresh {
            if let Some(c) = input.cached.clusters {
                Some(c.clone())
            } else if heavy_allowed {
                Some(dbscan_clusters(
                    snap,
                    &ClusterOptions {
                        species_filter: params.dbscan_species_filter.clone(),
                        radius: params.dbscan_radius,
                        min_points: params.dbscan_min_points,
                    },
                ))
            } else {
                omitted_observables.push("clusters".to_string());
                omitted_reason.get_or_insert_with(guard_reason);
                None
            }
        } else if heavy_allowed {
            Some(dbscan_clusters(
                snap,
                &ClusterOptions {
                    species_filter: params.dbscan_species_filter.clone(),
                    radius: params.dbscan_radius,
                    min_points: params.dbscan_min_points,
                },
            ))
        } else {
            omitted_observables.push("clusters".to_string());
            omitted_reason.get_or_insert_with(guard_reason);
            None
        };

        let materials = if let Some(mat_opts) = params.materials {
            let cached_fresh = (!input.force_recompute)
                .then_some(input.cached.materials)
                .flatten()
                .filter(|m| m.step == snap.step && m.options == mat_opts);
            if let Some(m) = cached_fresh {
                Some(m.clone())
            } else if heavy_allowed {
                match materials_morphology(snap, mat_opts) {
                    Ok(m) => Some(m),
                    Err(err) => {
                        omitted_observables.push("materials".to_string());
                        omitted_reason
                            .get_or_insert_with(|| format!("materials morphology omitted: {err}"));
                        None
                    }
                }
            } else {
                omitted_observables.push("materials".to_string());
                omitted_reason.get_or_insert_with(guard_reason);
                None
            }
        } else {
            None
        };

        let msd_history: Vec<MsdPoint> = input.msd_history.map(|m| m.to_vec()).unwrap_or_default();
        let diffusion = (!msd_history.is_empty())
            .then(|| {
                diffusion_fit_with_origin(
                    &msd_history,
                    is_3d,
                    params.msd_fit_skip,
                    input.msd_origin_time,
                )
            })
            .flatten();

        let (ensemble, canonical) = ensemble_of(cfg, provenance.annealing);
        let nc_reason = non_canonical_reason(cfg, provenance.annealing);
        let thermo_stats = thermo_summary(
            thermo_history.points(),
            snap.len(),
            is_3d,
            ensemble,
            params.stats_discard,
        );
        let drift_significant = thermo_stats
            .as_ref()
            .map(DriftSignificance::from_thermo_summary);

        let caveats = ExportCaveats {
            canonical_fluctuations: canonical,
            non_canonical_reason: nc_reason,
            drift_significant,
            omitted_reason,
            omitted_observables,
        };

        let sq_peak = sq.as_ref().and_then(|s| s.peak);
        let order_metric_name = if is_3d { "q6" } else { "psi6" };

        let mut summary_json = json!({
            "schema_version": ANALYTICS_SCHEMA_VERSION,
            "name": cfg.name,
            "backend": provenance.backend,
            "step": snap.step,
            "sim_time": snap.sim_time,
            "particle_count": snap.len(),
            "is_3d": snap.is_3d,
            "box_size": snap.box_size,
            "boundary": format!("{:?}", snap.boundary),
            "integrator": format!("{:?}", cfg.simulation.integrator),
            "thermostat": format!("{:?}", cfg.simulation.thermostat),
            "wall_seconds": input.wall_secs,
            "provenance": provenance,
            "caveats": caveats,
            "thermodynamics": {
                "kinetic_energy": latest_thermo.kinetic_energy,
                "potential_energy": latest_thermo.potential_energy,
                "total_energy": latest_thermo.total_energy,
                "temperature": latest_thermo.temperature,
                "msqv": latest_thermo.msqv,
                "pressure": latest_thermo.pressure,
                "per_species_msqv": latest_thermo.per_species_msqv,
                "samples_recorded": thermo_history.len(),
            },
            "velocity_histogram": {
                "mean_speed": velocity_hist.mean_speed,
                "rms_speed": velocity_hist.rms_speed,
                "bins": velocity_hist.bin_centers.len(),
            },
            "rdf": rdf.as_ref().map(|r| json!({
                "r_max": params.rdf_r_max,
                "bins": r.r_bins.len(),
                "pair_count": r.pair_gr.len(),
                "shells": shells,
            })),
            "structure_factor": sq.as_ref().map(|s| json!({
                "q_points": s.q.len(),
                "peak": s.peak.map(|(q, sv)| json!({"q": q, "s": sv})),
            })),
            "msd": {
                "samples_recorded": msd_history.len(),
                "latest": msd_history.last(),
                "diffusion": diffusion,
            },
            "order_parameters": order.as_ref().map(|o| json!({
                "psi4_global": o.psi4_global,
                "psi6_global": o.psi6_global,
                "q4_global": o.q4_global,
                "q6_global": o.q6_global,
                "psi4_local_mean": o.psi4_local_mean,
                "psi6_local_mean": o.psi6_local_mean,
                "q4_local_mean": o.q4_local_mean,
                "q6_local_mean": o.q6_local_mean,
                "cutoff_used": o.cutoff_used,
                "qualified_fraction": o.qualified_fraction,
                "mean_neighbors": o.mean_neighbors,
            })),
            "order_history": {
                "metric": order_metric_name,
                "samples_recorded": order_history.len(),
                "latest": order_history.last().map(|p| json!({"time": p[0], "value": p[1]})),
            },
            "density_profile": density_prof.as_ref().map(|d| json!({
                "axis": d.axis,
                "bins": d.centers.len(),
                "segregation": d.segregation,
                "species_count": d.per_species.len(),
            })),
            "statistics": {
                "equilibration_discard": params.stats_discard,
                "msd_fit_skip": params.msd_fit_skip,
                "number_density": rho,
                "ensemble": ensemble,
                "canonical_fluctuations": canonical,
                "thermo": thermo_stats,
                "diffusion": diffusion,
                "rdf_shells": shells,
                "structure_factor_peak": sq_peak.map(|(q, s)| json!({"q": q, "s": s})),
            },
            "clusters": clusters.as_ref().map(|c| json!({
                "num_clusters": c.num_clusters,
                "noise_count": c.noise_count,
                "mean_size": c.mean_size,
                "largest_cluster": c.largest_cluster,
                "size_histogram": c.size_histogram,
            })),
            "materials": materials.as_ref().map(|m| {
                let axis = ["x", "y", "z"][m.options.axis];
                json!({
                    "species_a": m.species_a_name,
                    "species_b": m.species_b_name,
                    "species_a_id": m.options.species_a,
                    "species_b_id": m.options.species_b,
                    "cutoff": m.options.cutoff,
                    "axis": axis,
                    "bins": m.options.bins,
                    "count_a": m.count_a,
                    "count_b": m.count_b,
                    "pair_count": m.pair_count,
                    "coordination_a": m.coordination_a,
                    "coordination_b": m.coordination_b,
                    "aggregate_count": m.aggregate_count,
                    "largest_aggregate": m.largest_aggregate,
                    "overlap": m.overlap,
                })
            }),
        });

        if export_config.include_curves {
            if let Some(obj) = summary_json.as_object_mut() {
                obj.insert(
                    "curves".to_string(),
                    json!({
                        "thermodynamics": thermo_history.points(),
                        "velocity_histogram": velocity_hist,
                        "rdf": rdf,
                        "structure_factor": sq,
                        "msd": msd_history,
                        "order_history": order_history,
                        "density_profile": density_prof,
                        "clusters": clusters.as_ref().map(|c| json!({
                            "sizes": c.sizes,
                            "size_histogram": c.size_histogram,
                        })),
                        "materials": materials,
                    }),
                );
            }
        }

        AnalyticsExportBundle {
            thermo_history,
            velocity_hist,
            rdf,
            rdf_shells: shells,
            structure_factor: sq,
            msd_history,
            diffusion,
            order,
            order_history,
            density_profile: density_prof,
            clusters,
            materials,
            thermo_stats,
            provenance,
            caveats,
            export_config,
            summary_json,
            species_names: cfg.species_names(),
            is_3d,
        }
    }
}

/// Formats a thermodynamic summary into a Markdown table preserving `drift_err`,
/// drift significance flags (`|drift| > 3 * drift_err`), non-canonical `C_V` warnings,
/// equilibration discard fraction, and compact run provenance.
pub fn format_thermo_markdown_table(
    sum: &ThermoSummary,
    provenance: &RunProvenance,
    caveats: &ExportCaveats,
) -> String {
    let mut md = String::from(
        "| quantity | mean | SEM | σ | drift/t | drift_err | drift_sig | n | g |\n|---|---|---|---|---|---|---|---|---|\n",
    );
    for (name, st) in [
        ("T", &sum.temperature),
        ("KE", &sum.kinetic),
        ("PE", &sum.potential),
        ("Etot", &sum.total),
        ("P", &sum.pressure),
    ] {
        let sig = is_drift_significant(st);
        let drift_err_str = match st.drift_err {
            Some(err) if err.is_finite() => format!("{err:.2e}"),
            _ => "—".to_string(),
        };
        let sig_str = if sig { "⚠ yes" } else { "no" };
        md.push_str(&format!(
            "| {name} | {:.6} | {:.2e} | {:.4e} | {:.3e} | {drift_err_str} | {sig_str} | {} | {:.1} |\n",
            st.mean, st.sem, st.std, st.drift, st.n, st.inefficiency
        ));
    }

    let ens = match sum.ensemble {
        Ensemble::Nve => "NVE · kinetic fluctuations (Lebowitz)",
        Ensemble::Nvt => "NVT · total-energy fluctuations",
    };
    let cv = sum
        .cv_per_particle
        .map_or("—".to_string(), |v| format!("{v:.3}"));

    if caveats.canonical_fluctuations {
        md.push_str(&format!("\nC_V/(N k_B) = {cv} ({ens})\n"));
    } else {
        let reason = caveats
            .non_canonical_reason
            .as_deref()
            .unwrap_or("non-canonical ensemble");
        md.push_str(&format!(
            "\nC_V/(N k_B) = {cv} ({ens}) — ⚠ WARNING: not canonical, indicative only ({reason})\n"
        ));
    }

    md.push_str(&format!(
        "Equilibration discard: {:.0}% (stats_discard={:.2})\n",
        provenance.analytics_params.stats_discard * 100.0,
        provenance.analytics_params.stats_discard
    ));
    md.push_str(&format!("Provenance: {}\n", provenance.compact_summary()));
    md
}
