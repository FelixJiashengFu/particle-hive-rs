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
    read_extended_xyz, read_extended_xyz_from_reader, write_clusters_csv, write_extended_xyz,
    write_extended_xyz_trajectory, write_summary_json, write_thermo_csv,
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
pub use thermo::{compute_thermo, ThermoHistory, ThermoPoint};
pub use velocity::{compute_velocity_histogram, VelocityHistogram};
