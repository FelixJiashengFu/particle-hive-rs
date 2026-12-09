pub mod bonds;
pub mod clustering;
pub mod export;
pub mod msd;
pub mod order;
pub mod rdf;
mod spatial;
pub mod stats;
pub mod synthesis;
pub mod thermo;
pub mod velocity;

pub use bonds::{detect_bonds, BondSegment};
pub use clustering::{dbscan_clusters, ClusterOptions, ClusterResult};
pub use export::{
    write_clusters_csv, write_extended_xyz, write_summary_json, write_synthesis_json,
    write_synthesis_markdown, write_thermo_csv,
};
pub use msd::{MsdPoint, MsdTracker};
pub use order::{
    compute_order_metrics, compute_order_metrics_with_options, OrderKind, OrderMetrics,
    OrderOptions,
};
pub use rdf::{compute_rdf, RdfResult};
pub use stats::{
    blocked_sem, density_profile, diffusion_fit, linear_fit, number_density, rdf_shells,
    series_stats, structure_factor, thermo_summary, DensityProfile, DiffusionFit, Ensemble,
    RdfShells, SeriesStats, StructureFactor, ThermoSummary,
};
pub use synthesis::{
    classify_transport_regime, ensemble_of, hansen_verlet_threshold, is_drift_significant,
    is_nve_energy_conserved, is_phase_separated, synthesize, CriterionId, CriterionStatus,
    CriterionVerdict, PhysicalStateVerdict, ResearchSynthesisReport, SynthesisInput,
    SynthesisProvenance, SynthesisThresholds, TransportRegime, CRYSTALLINE_ORDER_THRESHOLD_2D,
    CRYSTALLINE_ORDER_THRESHOLD_3D, DRIFT_SIGNIFICANCE_SIGMA, HANSEN_VERLET_2D_THRESHOLD,
    HANSEN_VERLET_3D_THRESHOLD, MSD_BALLISTIC_ALPHA_THRESHOLD, MSD_DIFFUSIVE_ALPHA_THRESHOLD,
    NVE_ENERGY_DRIFT_THRESHOLD, SEGREGATION_THRESHOLD, SYNTHESIS_SCHEMA_VERSION,
};
pub use thermo::{compute_thermo, ThermoHistory, ThermoPoint};
pub use velocity::{compute_velocity_histogram, VelocityHistogram};
