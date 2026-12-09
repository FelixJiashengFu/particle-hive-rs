//! Deterministic physical state synthesis engine.
//!
//! Evaluates seven audited physical diagnostic criteria from raw observables in `hive-analytics`
//! using explicit, documented threshold constants so GUI and CLI workflows produce identical,
//! reproducible verdicts and versioned research reports.

use hive_core::{IntegratorMode, SimulationConfig, ThermostatMode};
use serde::{Deserialize, Serialize};

use crate::order::OrderMetrics;
use crate::stats::{DensityProfile, DiffusionFit, Ensemble, SeriesStats, ThermoSummary};

/// Semantic version of the [`ResearchSynthesisReport`] JSON schema.
pub const SYNTHESIS_SCHEMA_VERSION: &str = "1.0.0";

/// Drift significance threshold in units of the blocked drift standard error (`|drift| > 3σ`).
pub const DRIFT_SIGNIFICANCE_SIGMA: f64 = 3.0;

/// Hansen–Verlet freezing criterion threshold for the main static structure factor peak `S(q*)` in 3D.
pub const HANSEN_VERLET_3D_THRESHOLD: f64 = 2.8;

/// Default Hansen–Verlet freezing criterion threshold for `S(q*)` in 2D (configurable via [`SynthesisThresholds`]).
pub const HANSEN_VERLET_2D_THRESHOLD: f64 = 2.8;

/// MSD anomalous exponent `α` threshold above which motion is classified as ballistic (`MSD ∝ t^α`).
pub const MSD_BALLISTIC_ALPHA_THRESHOLD: f64 = 1.6;

/// MSD anomalous exponent `α` threshold above which motion is classified as diffusive (`0.8 < α ≤ 1.6`).
pub const MSD_DIFFUSIVE_ALPHA_THRESHOLD: f64 = 0.8;

/// Multi-species slab density segregation threshold above which a system is classified as phase-separated.
pub const SEGREGATION_THRESHOLD: f64 = 0.5;

/// Microcanonical (NVE) relative total energy conservation limit (`|ΔE / E₀| < 1%`).
pub const NVE_ENERGY_DRIFT_THRESHOLD: f64 = 0.01;

/// Global hexatic bond-orientational order (`ψ₆`) threshold indicative of 2D crystalline order.
pub const CRYSTALLINE_ORDER_THRESHOLD_2D: f64 = 0.65;

/// Global Steinhardt bond-orientational order (`q₆`) threshold indicative of 3D crystalline order.
pub const CRYSTALLINE_ORDER_THRESHOLD_3D: f64 = 0.45;

/// Returns the thermodynamic ensemble sampled by `cfg`, and whether its energy fluctuations are
/// canonical enough for a heat capacity estimate (`Berendsen` damps fluctuations and active
/// annealing moves the target temperature).
pub fn ensemble_of(cfg: &SimulationConfig, annealing: bool) -> (Ensemble, bool) {
    let sim = &cfg.simulation;
    let nve = sim.integrator == IntegratorMode::VelocityVerlet
        && sim.thermostat == ThermostatMode::None
        && !annealing;
    if nve {
        return (Ensemble::Nve, true);
    }
    let canonical = !annealing
        && (sim.integrator == IntegratorMode::Langevin
            || matches!(
                sim.thermostat,
                ThermostatMode::Langevin | ThermostatMode::NoseHoover
            ));
    (Ensemble::Nvt, canonical)
}

/// Configurable thresholds for deterministic synthesis evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SynthesisThresholds {
    pub drift_significance_sigma: f64,
    pub hansen_verlet_3d: f64,
    pub hansen_verlet_2d: f64,
    pub msd_ballistic_alpha: f64,
    pub msd_diffusive_alpha: f64,
    pub segregation: f64,
    pub nve_energy_drift: f64,
    pub crystalline_order_2d: f64,
    pub crystalline_order_3d: f64,
}

impl Default for SynthesisThresholds {
    fn default() -> Self {
        Self {
            drift_significance_sigma: DRIFT_SIGNIFICANCE_SIGMA,
            hansen_verlet_3d: HANSEN_VERLET_3D_THRESHOLD,
            hansen_verlet_2d: HANSEN_VERLET_2D_THRESHOLD,
            msd_ballistic_alpha: MSD_BALLISTIC_ALPHA_THRESHOLD,
            msd_diffusive_alpha: MSD_DIFFUSIVE_ALPHA_THRESHOLD,
            segregation: SEGREGATION_THRESHOLD,
            nve_energy_drift: NVE_ENERGY_DRIFT_THRESHOLD,
            crystalline_order_2d: CRYSTALLINE_ORDER_THRESHOLD_2D,
            crystalline_order_3d: CRYSTALLINE_ORDER_THRESHOLD_3D,
        }
    }
}

impl SynthesisThresholds {
    /// Returns the Hansen–Verlet `S(q*)` threshold for the given dimensionality.
    pub fn hansen_verlet(&self, is_3d: bool) -> f64 {
        if is_3d {
            self.hansen_verlet_3d
        } else {
            self.hansen_verlet_2d
        }
    }

    /// Returns the crystalline global order threshold (`q₆` in 3D, `ψ₆` in 2D).
    pub fn crystalline_order(&self, is_3d: bool) -> f64 {
        if is_3d {
            self.crystalline_order_3d
        } else {
            self.crystalline_order_2d
        }
    }
}

/// Returns true when a time series has a statistically significant linear drift (`|drift| > 3σ`).
pub fn is_drift_significant(stats: &SeriesStats) -> bool {
    stats.drift.is_finite()
        && stats.drift_err.is_finite()
        && stats.drift.abs() > DRIFT_SIGNIFICANCE_SIGMA * stats.drift_err
}

/// Returns true when a slab segregation index indicates multi-species phase separation (`> 0.5`).
pub fn is_phase_separated(segregation: f64) -> bool {
    segregation.is_finite() && segregation > SEGREGATION_THRESHOLD
}

/// Returns true when a microcanonical NVE relative energy drift is within the conservation limit.
pub fn is_nve_energy_conserved(relative_drift: f64) -> bool {
    relative_drift.is_finite() && relative_drift.abs() < NVE_ENERGY_DRIFT_THRESHOLD
}

/// Returns the default Hansen–Verlet `S(q*)` threshold for the given dimensionality.
pub fn hansen_verlet_threshold(is_3d: bool) -> f64 {
    if is_3d {
        HANSEN_VERLET_3D_THRESHOLD
    } else {
        HANSEN_VERLET_2D_THRESHOLD
    }
}

/// Transport regime classified from the MSD power-law exponent `α` (`MSD ∝ t^α`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransportRegime {
    Ballistic,
    Diffusive,
    SubDiffusiveOrCaged,
    Unknown,
}

impl TransportRegime {
    pub fn label_en(self) -> &'static str {
        match self {
            Self::Ballistic => "Ballistic",
            Self::Diffusive => "Diffusive",
            Self::SubDiffusiveOrCaged => "Sub-diffusive / Caged",
            Self::Unknown => "Insufficient Data",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Ballistic => "弹道",
            Self::Diffusive => "扩散",
            Self::SubDiffusiveOrCaged => "亚扩散 / 笼蔽",
            Self::Unknown => "数据不足",
        }
    }
}

/// Classifies the transport regime from an MSD log–log exponent `α` using the default thresholds.
pub fn classify_transport_regime(alpha: Option<f64>) -> TransportRegime {
    classify_transport_regime_with(
        alpha,
        MSD_BALLISTIC_ALPHA_THRESHOLD,
        MSD_DIFFUSIVE_ALPHA_THRESHOLD,
    )
}

fn classify_transport_regime_with(
    alpha: Option<f64>,
    ballistic_threshold: f64,
    diffusive_threshold: f64,
) -> TransportRegime {
    match alpha {
        Some(a) if a.is_finite() && a > ballistic_threshold => TransportRegime::Ballistic,
        Some(a) if a.is_finite() && a > diffusive_threshold => TransportRegime::Diffusive,
        Some(a) if a.is_finite() => TransportRegime::SubDiffusiveOrCaged,
        _ => TransportRegime::Unknown,
    }
}

/// Identifier of one individual physical diagnostic criterion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CriterionId {
    Equilibration,
    Freezing,
    Transport,
    PhaseSeparation,
    HeatCapacity,
    EnergyConservation,
}

/// Outcome of evaluating a single physical criterion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CriterionStatus {
    Pass,
    Warn,
    Fail,
    InsufficientData,
}

impl CriterionStatus {
    pub fn badge_en(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Warn => "WARN",
            Self::Fail => "FAIL",
            Self::InsufficientData => "INSUFFICIENT",
        }
    }
}

/// Verdict for a single audited physical criterion.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CriterionVerdict {
    pub id: CriterionId,
    pub name: String,
    pub status: CriterionStatus,
    pub measured: Option<f64>,
    pub threshold: Option<f64>,
    pub detail: String,
}

/// Overall cross-observable physical state verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhysicalStateVerdict {
    EquilibratedFluid,
    SupercooledOrCaged,
    CrystallineSolid,
    PhaseSeparated,
    Equilibrating,
    InsufficientData,
}

impl PhysicalStateVerdict {
    pub fn label_en(self) -> &'static str {
        match self {
            Self::EquilibratedFluid => "Equilibrated Fluid",
            Self::SupercooledOrCaged => "Supercooled / Caged",
            Self::CrystallineSolid => "Crystalline Solid",
            Self::PhaseSeparated => "Phase-Separated",
            Self::Equilibrating => "Equilibrating",
            Self::InsufficientData => "Insufficient Data",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::EquilibratedFluid => "平衡流体",
            Self::SupercooledOrCaged => "过冷 / 笼蔽态",
            Self::CrystallineSolid => "结晶固体",
            Self::PhaseSeparated => "相分离态",
            Self::Equilibrating => "平衡弛豫中",
            Self::InsufficientData => "数据不足",
        }
    }
}

/// Provenance metadata captured alongside every synthesis report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SynthesisProvenance {
    pub simulation_name: String,
    pub backend: String,
    pub step: u64,
    pub sim_time: f64,
    pub particle_count: usize,
    pub is_3d: bool,
    pub ensemble: Ensemble,
    pub canonical_fluctuations: bool,
    pub equilibration_discard: f64,
    pub source: String,
}

/// Single input bundle for [`synthesize`].
#[derive(Debug, Clone)]
pub struct SynthesisInput<'a> {
    pub provenance: SynthesisProvenance,
    pub thermo_summary: Option<&'a ThermoSummary>,
    pub diffusion: Option<&'a DiffusionFit>,
    pub structure_factor_peak: Option<(f64, f64)>,
    pub order: Option<&'a OrderMetrics>,
    pub density_profile: Option<&'a DensityProfile>,
    pub energy_drift: Option<f64>,
    pub thresholds: SynthesisThresholds,
}

/// Versioned, typed research synthesis report produced by [`synthesize`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResearchSynthesisReport {
    pub schema_version: String,
    pub provenance: SynthesisProvenance,
    pub overall_verdict: PhysicalStateVerdict,
    pub summary_line: String,
    pub checks_passed: usize,
    pub checks_total: usize,
    pub transport_regime: TransportRegime,
    pub criteria: Vec<CriterionVerdict>,
    pub thermodynamics: Option<ThermoSummary>,
}

impl ResearchSynthesisReport {
    /// Looks up a single criterion verdict by its typed identifier.
    pub fn criterion(&self, id: CriterionId) -> Option<&CriterionVerdict> {
        self.criteria.iter().find(|c| c.id == id)
    }

    /// Formats the report as a reproducible, publication-ready Markdown research summary.
    pub fn to_markdown(&self) -> String {
        let mut md = String::new();
        let p = &self.provenance;
        let dim = if p.is_3d { "3D" } else { "2D" };
        let ensemble_label = match (p.ensemble, p.canonical_fluctuations) {
            (Ensemble::Nve, _) => "NVE Microcanonical",
            (Ensemble::Nvt, true) => "NVT Canonical",
            (Ensemble::Nvt, false) => "NVT Non-canonical",
        };

        md.push_str(&format!(
            "# Research Synthesis Report: {}\n\n",
            p.simulation_name
        ));
        md.push_str(&format!(
            "- **Overall Verdict**: {} ({})\n",
            self.overall_verdict.label_en(),
            ensemble_label
        ));
        md.push_str(&format!(
            "- **Checks Passed**: {}/{}\n",
            self.checks_passed, self.checks_total
        ));
        md.push_str(&format!(
            "- **System**: N = {} · {} · step = {} · t = {:.4} · backend = `{}`\n",
            p.particle_count, dim, p.step, p.sim_time, p.backend
        ));
        md.push_str(&format!(
            "- **Schema Version**: `{}` · **Source**: `{}` · **Discard**: {:.0}%\n\n",
            self.schema_version,
            p.source,
            p.equilibration_discard * 100.0
        ));

        md.push_str("## Diagnostic Criteria\n\n");
        md.push_str("| Criterion | Status | Measured | Threshold | Detail |\n");
        md.push_str("|---|---|---|---|---|\n");
        for c in &self.criteria {
            let measured = c
                .measured
                .map_or_else(|| "—".to_string(), |v| format!("{v:.4}"));
            let threshold = c
                .threshold
                .map_or_else(|| "—".to_string(), |v| format!("{v:.4}"));
            md.push_str(&format!(
                "| {} | {} | {} | {} | {} |\n",
                c.name,
                c.status.badge_en(),
                measured,
                threshold,
                c.detail
            ));
        }

        if let Some(t) = &self.thermodynamics {
            md.push_str("\n## Thermodynamic Summary\n\n");
            md.push_str("| Quantity | Mean | SEM | σ | Drift /t | Drift Err | Samples | g |\n");
            md.push_str("|---|---|---|---|---|---|---|---|\n");
            for (name, st) in [
                ("T", &t.temperature),
                ("KE", &t.kinetic),
                ("PE", &t.potential),
                ("Etot", &t.total),
                ("P", &t.pressure),
            ] {
                md.push_str(&format!(
                    "| {name} | {:.6} | {:.2e} | {:.4e} | {:.3e} | {:.2e} | {} | {:.1} |\n",
                    st.mean, st.sem, st.std, st.drift, st.drift_err, st.n, st.inefficiency
                ));
            }
            if let Some(cv) = t.cv_per_particle {
                md.push_str(&format!(
                    "\n- **Heat Capacity**: `C_V / (N k_B) = {cv:.4}`\n"
                ));
            }
        }

        md
    }
}

/// Evaluates all seven audited physical criteria deterministically from `input`.
pub fn synthesize(input: &SynthesisInput<'_>) -> ResearchSynthesisReport {
    let th = &input.thresholds;
    let p = &input.provenance;

    // 1. Thermodynamic equilibration via drift significance across T, KE, PE, Etot, P.
    let equilibration = evaluate_equilibration(input.thermo_summary, th.drift_significance_sigma);

    // 2. Hansen-Verlet freezing criterion on S(q*).
    let freezing = evaluate_freezing(input.structure_factor_peak, th.hansen_verlet(p.is_3d));

    // 3. Transport regime classification from MSD exponent alpha.
    let (transport, transport_regime) = evaluate_transport(
        input.diffusion,
        th.msd_ballistic_alpha,
        th.msd_diffusive_alpha,
    );

    // 4. Multi-species phase separation from slab density segregation.
    let phase_separation = evaluate_phase_separation(input.density_profile, th.segregation);

    // 5. Canonical heat-capacity validity.
    let heat_capacity = evaluate_heat_capacity(input.thermo_summary, p.canonical_fluctuations);

    // 6. Microcanonical NVE total energy conservation.
    let energy_conservation =
        evaluate_energy_conservation(p.ensemble, input.energy_drift, th.nve_energy_drift);

    // 7. Cross-observable physical state synthesis.
    let overall_verdict = synthesize_overall_state(
        input,
        &equilibration,
        &freezing,
        transport_regime,
        &phase_separation,
        &energy_conservation,
    );

    let criteria = vec![
        equilibration,
        freezing,
        transport,
        phase_separation,
        heat_capacity,
        energy_conservation,
    ];
    let checks_total = criteria.len();
    let checks_passed = criteria
        .iter()
        .filter(|c| c.status == CriterionStatus::Pass)
        .count();

    let ensemble_tag = match (p.ensemble, p.canonical_fluctuations) {
        (Ensemble::Nve, _) => "NVE Microcanonical",
        (Ensemble::Nvt, true) => "NVT Canonical",
        (Ensemble::Nvt, false) => "NVT Non-canonical",
    };
    let summary_line = format!(
        "{} ({ensemble_tag}) · {checks_passed}/{checks_total} checks passed",
        overall_verdict.label_en()
    );

    ResearchSynthesisReport {
        schema_version: SYNTHESIS_SCHEMA_VERSION.to_string(),
        provenance: p.clone(),
        overall_verdict,
        summary_line,
        checks_passed,
        checks_total,
        transport_regime,
        criteria,
        thermodynamics: input.thermo_summary.cloned(),
    }
}

fn evaluate_equilibration(
    thermo: Option<&ThermoSummary>,
    sigma_threshold: f64,
) -> CriterionVerdict {
    let Some(t) = thermo else {
        return CriterionVerdict {
            id: CriterionId::Equilibration,
            name: "Equilibration".to_string(),
            status: CriterionStatus::InsufficientData,
            measured: None,
            threshold: Some(sigma_threshold),
            detail: "Need ≥ 4 thermodynamic samples".to_string(),
        };
    };

    let series = [
        ("T", &t.temperature),
        ("KE", &t.kinetic),
        ("PE", &t.potential),
        ("Etot", &t.total),
        ("P", &t.pressure),
    ];
    let mut max_sigma = 0.0_f64;
    let mut drifting = Vec::new();
    for (name, st) in series {
        if st.drift.is_finite() && st.drift_err.is_finite() && st.drift_err > 0.0 {
            let sig = st.drift.abs() / st.drift_err;
            max_sigma = max_sigma.max(sig);
            if sig > sigma_threshold {
                drifting.push(format!("{name} ({sig:.1}σ)"));
            }
        }
    }

    if drifting.is_empty() {
        CriterionVerdict {
            id: CriterionId::Equilibration,
            name: "Equilibration".to_string(),
            status: CriterionStatus::Pass,
            measured: Some(max_sigma),
            threshold: Some(sigma_threshold),
            detail: format!("Within noise (< {sigma_threshold:.0}σ)"),
        }
    } else {
        CriterionVerdict {
            id: CriterionId::Equilibration,
            name: "Equilibration".to_string(),
            status: CriterionStatus::Warn,
            measured: Some(max_sigma),
            threshold: Some(sigma_threshold),
            detail: format!("Significant drift: {}", drifting.join(", ")),
        }
    }
}

fn evaluate_freezing(peak: Option<(f64, f64)>, threshold: f64) -> CriterionVerdict {
    let Some((_, s_peak)) = peak.filter(|(_, s)| s.is_finite()) else {
        return CriterionVerdict {
            id: CriterionId::Freezing,
            name: "Freezing S(q*)".to_string(),
            status: CriterionStatus::InsufficientData,
            measured: None,
            threshold: Some(threshold),
            detail: "Waiting for g(r) / S(q)".to_string(),
        };
    };

    if s_peak > threshold {
        CriterionVerdict {
            id: CriterionId::Freezing,
            name: "Freezing S(q*)".to_string(),
            status: CriterionStatus::Warn,
            measured: Some(s_peak),
            threshold: Some(threshold),
            detail: format!("{s_peak:.2} (> {threshold:.1} Freezing)"),
        }
    } else {
        CriterionVerdict {
            id: CriterionId::Freezing,
            name: "Freezing S(q*)".to_string(),
            status: CriterionStatus::Pass,
            measured: Some(s_peak),
            threshold: Some(threshold),
            detail: format!("{s_peak:.2} (< {threshold:.1} Fluid)"),
        }
    }
}

fn evaluate_transport(
    diffusion: Option<&DiffusionFit>,
    ballistic_threshold: f64,
    diffusive_threshold: f64,
) -> (CriterionVerdict, TransportRegime) {
    let alpha = diffusion.and_then(|d| d.alpha).filter(|a| a.is_finite());
    let regime = classify_transport_regime_with(alpha, ballistic_threshold, diffusive_threshold);
    let verdict = match (alpha, regime) {
        (Some(a), TransportRegime::Diffusive) => CriterionVerdict {
            id: CriterionId::Transport,
            name: "Transport α".to_string(),
            status: CriterionStatus::Pass,
            measured: Some(a),
            threshold: Some(diffusive_threshold),
            detail: format!("{a:.2} Diffusive"),
        },
        (Some(a), TransportRegime::Ballistic) => CriterionVerdict {
            id: CriterionId::Transport,
            name: "Transport α".to_string(),
            status: CriterionStatus::Warn,
            measured: Some(a),
            threshold: Some(ballistic_threshold),
            detail: format!("{a:.2} Ballistic"),
        },
        (Some(a), TransportRegime::SubDiffusiveOrCaged) => CriterionVerdict {
            id: CriterionId::Transport,
            name: "Transport α".to_string(),
            status: CriterionStatus::Warn,
            measured: Some(a),
            threshold: Some(diffusive_threshold),
            detail: format!("{a:.2} Caged / Sub-diffusive"),
        },
        _ => CriterionVerdict {
            id: CriterionId::Transport,
            name: "Transport α".to_string(),
            status: CriterionStatus::InsufficientData,
            measured: None,
            threshold: Some(diffusive_threshold),
            detail: "Waiting for MSD fit".to_string(),
        },
    };
    (verdict, regime)
}

fn evaluate_phase_separation(density: Option<&DensityProfile>, threshold: f64) -> CriterionVerdict {
    let Some(d) = density else {
        return CriterionVerdict {
            id: CriterionId::PhaseSeparation,
            name: "Segregation".to_string(),
            status: CriterionStatus::InsufficientData,
            measured: None,
            threshold: Some(threshold),
            detail: "Waiting for density profile".to_string(),
        };
    };

    if d.per_species.len() <= 1 {
        return CriterionVerdict {
            id: CriterionId::PhaseSeparation,
            name: "Segregation".to_string(),
            status: CriterionStatus::Pass,
            measured: Some(0.0),
            threshold: Some(threshold),
            detail: "Single species".to_string(),
        };
    }

    let seg = d.segregation;
    if seg > threshold {
        CriterionVerdict {
            id: CriterionId::PhaseSeparation,
            name: "Segregation".to_string(),
            status: CriterionStatus::Warn,
            measured: Some(seg),
            threshold: Some(threshold),
            detail: format!("{seg:.2} Phase-separated"),
        }
    } else {
        CriterionVerdict {
            id: CriterionId::PhaseSeparation,
            name: "Segregation".to_string(),
            status: CriterionStatus::Pass,
            measured: Some(seg),
            threshold: Some(threshold),
            detail: format!("{seg:.2} Mixed"),
        }
    }
}

fn evaluate_heat_capacity(
    thermo: Option<&ThermoSummary>,
    canonical_fluctuations: bool,
) -> CriterionVerdict {
    let Some(cv) = thermo.and_then(|t| t.cv_per_particle) else {
        return CriterionVerdict {
            id: CriterionId::HeatCapacity,
            name: "Heat Capacity".to_string(),
            status: CriterionStatus::InsufficientData,
            measured: None,
            threshold: None,
            detail: "Insufficient fluctuation data".to_string(),
        };
    };

    if canonical_fluctuations {
        CriterionVerdict {
            id: CriterionId::HeatCapacity,
            name: "Heat Capacity".to_string(),
            status: CriterionStatus::Pass,
            measured: Some(cv),
            threshold: None,
            detail: format!("C_V {cv:.2} Canonical"),
        }
    } else {
        CriterionVerdict {
            id: CriterionId::HeatCapacity,
            name: "Heat Capacity".to_string(),
            status: CriterionStatus::Warn,
            measured: Some(cv),
            threshold: None,
            detail: format!("C_V {cv:.2} Non-canonical"),
        }
    }
}

fn evaluate_energy_conservation(
    ensemble: Ensemble,
    energy_drift: Option<f64>,
    threshold: f64,
) -> CriterionVerdict {
    if ensemble != Ensemble::Nve {
        return CriterionVerdict {
            id: CriterionId::EnergyConservation,
            name: "Energy Drift".to_string(),
            status: CriterionStatus::Pass,
            measured: None,
            threshold: Some(threshold),
            detail: "N/A (NVT)".to_string(),
        };
    }

    let Some(drift) = energy_drift.filter(|d| d.is_finite()) else {
        return CriterionVerdict {
            id: CriterionId::EnergyConservation,
            name: "Energy Drift".to_string(),
            status: CriterionStatus::InsufficientData,
            measured: None,
            threshold: Some(threshold),
            detail: "Waiting for NVE reference".to_string(),
        };
    };

    let abs_drift = drift.abs();
    if abs_drift < threshold {
        CriterionVerdict {
            id: CriterionId::EnergyConservation,
            name: "Energy Drift".to_string(),
            status: CriterionStatus::Pass,
            measured: Some(drift),
            threshold: Some(threshold),
            detail: format!("{:+.3}% (< {:.0}%)", drift * 100.0, threshold * 100.0),
        }
    } else {
        CriterionVerdict {
            id: CriterionId::EnergyConservation,
            name: "Energy Drift".to_string(),
            status: CriterionStatus::Fail,
            measured: Some(drift),
            threshold: Some(threshold),
            detail: format!("{:+.3}% (≥ {:.0}%)", drift * 100.0, threshold * 100.0),
        }
    }
}

fn synthesize_overall_state(
    input: &SynthesisInput<'_>,
    equilibration: &CriterionVerdict,
    freezing: &CriterionVerdict,
    transport_regime: TransportRegime,
    phase_separation: &CriterionVerdict,
    energy_conservation: &CriterionVerdict,
) -> PhysicalStateVerdict {
    let has_any_observable = input.thermo_summary.is_some()
        || input.structure_factor_peak.is_some()
        || input.diffusion.is_some()
        || input.order.is_some()
        || input.density_profile.is_some()
        || input.energy_drift.is_some();
    if !has_any_observable {
        return PhysicalStateVerdict::InsufficientData;
    }

    // Active thermodynamic drift or NVE conservation failure indicates non-equilibrium dynamics.
    if equilibration.status == CriterionStatus::Warn
        || energy_conservation.status == CriterionStatus::Fail
    {
        return PhysicalStateVerdict::Equilibrating;
    }

    // Multi-species spatial demixing takes precedence over homogeneous fluid/solid labels.
    if phase_separation.status == CriterionStatus::Warn {
        return PhysicalStateVerdict::PhaseSeparated;
    }

    let order_val = input.order.map(|o| {
        if input.provenance.is_3d {
            o.q6_global as f64
        } else {
            o.psi6_global as f64
        }
    });
    let high_order = order_val.is_some_and(|v| {
        v.is_finite() && v >= input.thresholds.crystalline_order(input.provenance.is_3d)
    });
    let freezing_peak = freezing.status == CriterionStatus::Warn;

    if (freezing_peak && (high_order || transport_regime == TransportRegime::SubDiffusiveOrCaged))
        || (high_order && freezing.status == CriterionStatus::InsufficientData)
    {
        return PhysicalStateVerdict::CrystallineSolid;
    }

    if transport_regime == TransportRegime::SubDiffusiveOrCaged || freezing_peak {
        return PhysicalStateVerdict::SupercooledOrCaged;
    }

    PhysicalStateVerdict::EquilibratedFluid
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn base_provenance(ensemble: Ensemble, canonical: bool, is_3d: bool) -> SynthesisProvenance {
        SynthesisProvenance {
            simulation_name: "Test Fixture".to_string(),
            backend: "cpu".to_string(),
            step: 1000,
            sim_time: 10.0,
            particle_count: 512,
            is_3d,
            ensemble,
            canonical_fluctuations: canonical,
            equilibration_discard: 0.2,
            source: "unit_test".to_string(),
        }
    }

    fn stable_series(mean: f64) -> SeriesStats {
        SeriesStats {
            n: 100,
            mean,
            std: 0.05,
            sem: 0.005,
            inefficiency: 1.5,
            drift: 0.0001,
            drift_err: 0.002,
            span: 10.0,
            min: mean - 0.1,
            max: mean + 0.1,
        }
    }

    fn drifting_series(mean: f64) -> SeriesStats {
        SeriesStats {
            n: 100,
            mean,
            std: 0.5,
            sem: 0.05,
            inefficiency: 2.0,
            drift: 0.15,
            drift_err: 0.01,
            span: 10.0,
            min: mean - 1.0,
            max: mean + 1.0,
        }
    }

    fn stable_thermo(ensemble: Ensemble) -> ThermoSummary {
        ThermoSummary {
            temperature: stable_series(1.4),
            kinetic: stable_series(700.0),
            potential: stable_series(-1400.0),
            total: stable_series(-700.0),
            pressure: stable_series(2.0),
            ensemble,
            cv_per_particle: Some(1.82),
        }
    }

    fn make_diffusion(alpha: f64) -> DiffusionFit {
        DiffusionFit {
            d: 0.12,
            slope: 0.48,
            intercept: 0.0,
            r2: 0.99,
            alpha: Some(alpha),
            t_from: 3.0,
            t_to: 10.0,
            n: 40,
        }
    }

    fn make_order(psi6: f32, q6: f32) -> OrderMetrics {
        OrderMetrics {
            psi4_global: 0.1,
            psi6_global: psi6,
            q4_global: 0.1,
            q6_global: q6,
            per_particle_psi4: Vec::new(),
            per_particle_psi6: Vec::new(),
            per_particle_q4: Vec::new(),
            per_particle_q6: Vec::new(),
        }
    }

    fn make_density(species_count: usize, segregation: f64) -> DensityProfile {
        let per_species = (0..species_count)
            .map(|i| (format!("S{i}"), vec![0.5; 8]))
            .collect();
        DensityProfile {
            axis: 0,
            centers: (0..8).map(|i| i as f64 + 0.5).collect(),
            total: vec![1.0; 8],
            per_species,
            segregation,
        }
    }

    #[test]
    fn equilibrated_fluid_fixture_passes_all_checks() {
        let thermo = stable_thermo(Ensemble::Nvt);
        let diff = make_diffusion(0.98);
        let ord = make_order(0.18, 0.12);
        let dens = make_density(2, 0.14);
        let input = SynthesisInput {
            provenance: base_provenance(Ensemble::Nvt, true, false),
            thermo_summary: Some(&thermo),
            diffusion: Some(&diff),
            structure_factor_peak: Some((6.2, 2.14)),
            order: Some(&ord),
            density_profile: Some(&dens),
            energy_drift: None,
            thresholds: SynthesisThresholds::default(),
        };

        let report = synthesize(&input);
        assert_eq!(report.schema_version, SYNTHESIS_SCHEMA_VERSION);
        assert_eq!(
            report.overall_verdict,
            PhysicalStateVerdict::EquilibratedFluid
        );
        assert_eq!(report.transport_regime, TransportRegime::Diffusive);
        assert_eq!(report.checks_passed, 6);
        assert_eq!(report.checks_total, 6);
        for c in &report.criteria {
            assert_eq!(c.status, CriterionStatus::Pass, "criterion {:?}", c.id);
        }

        let md = report.to_markdown();
        assert!(md.contains("Equilibrated Fluid"));
        assert!(md.contains("NVT Canonical"));
        assert!(md.contains("## Diagnostic Criteria"));
        assert!(md.contains("## Thermodynamic Summary"));
    }

    #[test]
    fn crystalline_solid_fixture_detects_freezing_and_order() {
        let thermo = stable_thermo(Ensemble::Nvt);
        let diff = make_diffusion(0.12);
        let ord = make_order(0.88, 0.55);
        let dens = make_density(1, 0.0);
        let input = SynthesisInput {
            provenance: base_provenance(Ensemble::Nvt, true, true),
            thermo_summary: Some(&thermo),
            diffusion: Some(&diff),
            structure_factor_peak: Some((6.8, 3.45)),
            order: Some(&ord),
            density_profile: Some(&dens),
            energy_drift: None,
            thresholds: SynthesisThresholds::default(),
        };

        let report = synthesize(&input);
        assert_eq!(
            report.overall_verdict,
            PhysicalStateVerdict::CrystallineSolid
        );
        assert_eq!(
            report.transport_regime,
            TransportRegime::SubDiffusiveOrCaged
        );
        assert_eq!(
            report.criterion(CriterionId::Freezing).unwrap().status,
            CriterionStatus::Warn
        );
        assert_eq!(
            report.criterion(CriterionId::Transport).unwrap().status,
            CriterionStatus::Warn
        );
    }

    #[test]
    fn supercooled_or_caged_fixture_classifies_caged_without_crystal_order() {
        let thermo = stable_thermo(Ensemble::Nvt);
        let diff = make_diffusion(0.35);
        let ord = make_order(0.25, 0.15);
        let dens = make_density(2, 0.12);
        let input = SynthesisInput {
            provenance: base_provenance(Ensemble::Nvt, true, false),
            thermo_summary: Some(&thermo),
            diffusion: Some(&diff),
            structure_factor_peak: Some((6.5, 2.55)),
            order: Some(&ord),
            density_profile: Some(&dens),
            energy_drift: None,
            thresholds: SynthesisThresholds::default(),
        };

        let report = synthesize(&input);
        assert_eq!(
            report.overall_verdict,
            PhysicalStateVerdict::SupercooledOrCaged
        );
        assert_eq!(
            report.transport_regime,
            TransportRegime::SubDiffusiveOrCaged
        );
    }

    #[test]
    fn phase_separated_fixture_flags_segregation_above_half() {
        let thermo = stable_thermo(Ensemble::Nvt);
        let diff = make_diffusion(0.95);
        let dens = make_density(2, 0.78);
        let input = SynthesisInput {
            provenance: base_provenance(Ensemble::Nvt, true, false),
            thermo_summary: Some(&thermo),
            diffusion: Some(&diff),
            structure_factor_peak: Some((5.9, 2.0)),
            order: None,
            density_profile: Some(&dens),
            energy_drift: None,
            thresholds: SynthesisThresholds::default(),
        };

        let report = synthesize(&input);
        assert_eq!(report.overall_verdict, PhysicalStateVerdict::PhaseSeparated);
        assert_eq!(
            report
                .criterion(CriterionId::PhaseSeparation)
                .unwrap()
                .status,
            CriterionStatus::Warn
        );
    }

    #[test]
    fn drifting_nve_fixture_fails_energy_conservation_and_marks_equilibrating() {
        let mut thermo = stable_thermo(Ensemble::Nve);
        thermo.temperature = drifting_series(1.4);
        let diff = make_diffusion(1.75);
        let input = SynthesisInput {
            provenance: base_provenance(Ensemble::Nve, true, true),
            thermo_summary: Some(&thermo),
            diffusion: Some(&diff),
            structure_factor_peak: Some((6.0, 2.2)),
            order: None,
            density_profile: None,
            energy_drift: Some(0.024),
            thresholds: SynthesisThresholds::default(),
        };

        let report = synthesize(&input);
        assert_eq!(report.overall_verdict, PhysicalStateVerdict::Equilibrating);
        assert_eq!(report.transport_regime, TransportRegime::Ballistic);
        assert_eq!(
            report.criterion(CriterionId::Equilibration).unwrap().status,
            CriterionStatus::Warn
        );
        assert_eq!(
            report
                .criterion(CriterionId::EnergyConservation)
                .unwrap()
                .status,
            CriterionStatus::Fail
        );
    }

    #[test]
    fn non_canonical_heat_capacity_and_configurable_2d_threshold() {
        let thermo = stable_thermo(Ensemble::Nvt);
        let thresholds = SynthesisThresholds {
            hansen_verlet_2d: 4.4,
            ..SynthesisThresholds::default()
        };
        let input = SynthesisInput {
            provenance: base_provenance(Ensemble::Nvt, false, false),
            thermo_summary: Some(&thermo),
            diffusion: None,
            structure_factor_peak: Some((6.1, 3.2)),
            order: None,
            density_profile: None,
            energy_drift: None,
            thresholds,
        };

        let report = synthesize(&input);
        assert_eq!(
            report.criterion(CriterionId::HeatCapacity).unwrap().status,
            CriterionStatus::Warn
        );
        assert_eq!(
            report.criterion(CriterionId::Freezing).unwrap().status,
            CriterionStatus::Pass
        );
    }

    #[test]
    fn empty_observables_return_insufficient_data() {
        let input = SynthesisInput {
            provenance: base_provenance(Ensemble::Nve, true, false),
            thermo_summary: None,
            diffusion: None,
            structure_factor_peak: None,
            order: None,
            density_profile: None,
            energy_drift: None,
            thresholds: SynthesisThresholds::default(),
        };

        let report = synthesize(&input);
        assert_eq!(
            report.overall_verdict,
            PhysicalStateVerdict::InsufficientData
        );
        assert_eq!(report.checks_passed, 0);
        for c in &report.criteria {
            assert_eq!(c.status, CriterionStatus::InsufficientData);
        }
    }

    #[test]
    fn ensemble_of_detects_nve_canonical_and_non_canonical_modes() {
        let mut cfg = hive_core::parse_yaml_config(hive_core::builtin_presets()[0].yaml).unwrap();
        cfg.simulation.integrator = IntegratorMode::VelocityVerlet;
        cfg.simulation.thermostat = ThermostatMode::None;
        assert_eq!(ensemble_of(&cfg, false), (Ensemble::Nve, true));
        assert_eq!(ensemble_of(&cfg, true), (Ensemble::Nvt, false));

        cfg.simulation.thermostat = ThermostatMode::Berendsen;
        assert_eq!(ensemble_of(&cfg, false), (Ensemble::Nvt, false));

        cfg.simulation.thermostat = ThermostatMode::Langevin;
        assert_eq!(ensemble_of(&cfg, false), (Ensemble::Nvt, true));
    }

    #[test]
    fn synthesis_runs_well_under_2ms() {
        let thermo = stable_thermo(Ensemble::Nvt);
        let diff = make_diffusion(1.0);
        let ord = make_order(0.2, 0.1);
        let dens = make_density(2, 0.1);
        let input = SynthesisInput {
            provenance: base_provenance(Ensemble::Nvt, true, false),
            thermo_summary: Some(&thermo),
            diffusion: Some(&diff),
            structure_factor_peak: Some((6.0, 2.1)),
            order: Some(&ord),
            density_profile: Some(&dens),
            energy_drift: None,
            thresholds: SynthesisThresholds::default(),
        };
        let t0 = Instant::now();
        for _ in 0..100 {
            let _ = synthesize(&input);
        }
        let per_call = t0.elapsed().as_secs_f64() * 1000.0 / 100.0;
        assert!(per_call < 2.0, "synthesis took {per_call:.3} ms per call");
    }

    #[test]
    fn synthesis_json_and_markdown_export_roundtrip() {
        let thermo = stable_thermo(Ensemble::Nvt);
        let diff = make_diffusion(0.97);
        let dens = make_density(2, 0.12);
        let report = synthesize(&SynthesisInput {
            provenance: base_provenance(Ensemble::Nvt, true, false),
            thermo_summary: Some(&thermo),
            diffusion: Some(&diff),
            structure_factor_peak: Some((6.0, 2.05)),
            order: None,
            density_profile: Some(&dens),
            energy_drift: None,
            thresholds: SynthesisThresholds::default(),
        });

        let dir = std::env::temp_dir().join(format!("hive_synth_test_{}", std::process::id()));
        let json_path = dir.join("report.json");
        let md_path = dir.join("report.md");

        crate::export::write_synthesis_json(&json_path, &report).expect("write json");
        crate::export::write_synthesis_markdown(&md_path, &report).expect("write md");

        let parsed: ResearchSynthesisReport =
            serde_json::from_str(&std::fs::read_to_string(&json_path).unwrap())
                .expect("deserialize report");
        assert_eq!(parsed, report);

        let md = std::fs::read_to_string(&md_path).unwrap();
        assert!(md.contains("# Research Synthesis Report: Test Fixture"));
        assert!(md.contains("| Equilibration | PASS |"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
