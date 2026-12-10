pub mod bonds;
pub mod clustering;
pub mod export;
pub mod msd;
pub mod order;
pub mod rdf;
mod spatial;
pub mod stats;
pub mod thermo;
pub mod velocity;

pub use bonds::{detect_bonds, BondSegment};
pub use clustering::{dbscan_clusters, ClusterOptions, ClusterResult};
pub use export::{
    write_clusters_csv, write_density_profile_csv, write_extended_xyz, write_msd_csv,
    write_order_history_csv, write_rdf_csv, write_structure_factor_csv, write_summary_json,
    write_thermo_csv, write_velocity_csv,
};
pub use msd::{MsdPoint, MsdTracker};
pub use order::{
    compute_order_metrics, compute_order_metrics_with_options, OrderKind, OrderMetrics,
    OrderOptions, DEFAULT_MIN_NEIGHBORS,
};
pub use rdf::{compute_rdf, RdfResult};
pub use stats::{
    blocked_sem, density_profile, diffusion_fit, diffusion_fit_with_origin, ensemble_stats,
    linear_fit, number_density, rdf_shells, series_stats, structure_factor, thermo_summary,
    DensityProfile, DiffusionFit, Ensemble, EnsembleStats, RdfShells, SeriesStats, StructureFactor,
    ThermoSummary,
};
pub use thermo::{compute_thermo, ThermoHistory, ThermoPoint};
pub use velocity::{compute_velocity_histogram, VelocityHistogram};
