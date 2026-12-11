//! Dedicated background analytics worker thread with single-slot latest-wins coalescing
//! and a debouncer for interactive analytics slider drags.

use std::any::Any;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

use hive_analytics::{
    compute_order_metrics, compute_rdf, compute_thermo, compute_velocity_histogram,
    dbscan_clusters, density_profile, number_density, rdf_shells, structure_factor, ClusterOptions,
    ClusterResult, DensityProfile, MsdPoint, MsdTracker, OrderMetrics, RdfResult, RdfShells,
    StructureFactor, ThermoPoint, VelocityHistogram,
};
use hive_core::{AuxParticleGpu, GpuStatsOut, ParticleGpu, ParticleSnapshot, SimulationConfig};
use hive_gpu::build_particle_snapshot;

use crate::ui::analytics_tab::DistributionTarget;

/// Particle count threshold above which heavy automatic analytics (RDF, order metrics)
/// are skipped during periodic polls unless explicitly requested.
pub const HEAVY_ANALYTICS_PARTICLE_GUARD: usize = 12_000;

/// Debounce window for continuous slider drags on analytics controls.
pub const SLIDER_DEBOUNCE_WINDOW: Duration = Duration::from_millis(80);

/// Parameters controlling what the worker computes for a snapshot or targeted job.
#[derive(Debug, Clone)]
pub struct AnalyticsJobOptions {
    pub analytics_visible: bool,
    pub velocity_bins: usize,
    pub rdf_r_max: f32,
    pub rdf_bins: usize,
    pub density_axis: usize,
    pub density_bins: usize,
    pub need_order: bool,
    pub dbscan_auto: bool,
    pub dbscan_species: Option<usize>,
    pub dbscan_radius: f32,
    pub dbscan_min_points: usize,
    /// RDF first-shell minimum used as the order-parameter neighbour cutoff (#39).
    pub order_cutoff: Option<f32>,
}

/// Bitmask of targeted computations requested on an already-cached `ParticleSnapshot`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TargetedFlags {
    pub velocity: bool,
    pub rdf: bool,
    pub density: bool,
    pub order: bool,
    pub clusters: bool,
    pub materials: Option<hive_analytics::MaterialsOptions>,
}

impl TargetedFlags {
    pub fn from_distribution(
        target: DistributionTarget,
        materials: Option<hive_analytics::MaterialsOptions>,
    ) -> Self {
        match target {
            DistributionTarget::Velocity => Self {
                velocity: true,
                ..Default::default()
            },
            DistributionTarget::Rdf => Self {
                rdf: true,
                ..Default::default()
            },
            DistributionTarget::Density => Self {
                density: true,
                ..Default::default()
            },
            DistributionTarget::Materials => Self {
                materials,
                ..Default::default()
            },
            DistributionTarget::All => Self {
                velocity: true,
                rdf: true,
                density: true,
                materials,
                ..Default::default()
            },
        }
    }

    pub fn is_empty(self) -> bool {
        !(self.velocity
            || self.rdf
            || self.density
            || self.order
            || self.clusters
            || self.materials.is_some())
    }

    pub fn merge(self, other: Self) -> Self {
        Self {
            velocity: self.velocity || other.velocity,
            rdf: self.rdf || other.rdf,
            density: self.density || other.density,
            order: self.order || other.order,
            clusters: self.clusters || other.clusters,
            materials: other.materials.or(self.materials),
        }
    }
}

/// Work unit submitted to the background analytics worker.
pub enum AnalyticsJob {
    /// Raw unsorted GPU readback buffers from a periodic poll.
    FullSnapshot {
        buffer_generation: u64,
        step: u64,
        sim_time: f64,
        stats: GpuStatsOut,
        particles: Vec<ParticleGpu>,
        aux: Vec<AuxParticleGpu>,
        config: SimulationConfig,
        options: AnalyticsJobOptions,
        /// Extra targeted work coalesced onto this snapshot (e.g., slider change).
        extra_targets: TargetedFlags,
    },
    /// Targeted recomputation on the latest cached `ParticleSnapshot` (e.g. slider drag,
    /// Compute Order button, Compute Clusters button, or color mode switch).
    Targeted {
        buffer_generation: u64,
        snapshot: Arc<ParticleSnapshot>,
        config: SimulationConfig,
        options: AnalyticsJobOptions,
        targets: TargetedFlags,
    },
}

impl AnalyticsJob {
    fn generation(&self) -> u64 {
        match self {
            Self::FullSnapshot {
                buffer_generation, ..
            }
            | Self::Targeted {
                buffer_generation, ..
            } => *buffer_generation,
        }
    }

    fn materials_requested(&self) -> bool {
        match self {
            Self::FullSnapshot { extra_targets, .. } => extra_targets.materials.is_some(),
            Self::Targeted { targets, .. } => targets.materials.is_some(),
        }
    }
}

/// Precomputed order metrics ready for GPU upload and UI display.
#[derive(Debug, Clone)]
pub struct OrderUploadResult {
    pub order: OrderMetrics,
    pub orig_ids: Vec<u32>,
    pub primary_by_orig_id: Vec<f32>,
    pub sim_time: f64,
    pub is_3d: bool,
}

/// Precomputed RDF + derived coordination shells and structure factor `S(q)`.
#[derive(Debug, Clone)]
pub struct RdfBundle {
    pub rdf: RdfResult,
    pub shells: Option<RdfShells>,
    pub structure: Option<StructureFactor>,
}

/// Result emitted by the background analytics worker back to the GUI thread.
#[derive(Debug, Clone)]
pub struct AnalyticsWorkerResult {
    pub buffer_generation: u64,
    pub snapshot: Option<Arc<ParticleSnapshot>>,
    pub thermo: Option<(ThermoPoint, u64, usize)>,
    pub msd_point: Option<MsdPoint>,
    pub velocity_hist: Option<VelocityHistogram>,
    pub rdf: Option<RdfBundle>,
    pub density: Option<Option<DensityProfile>>,
    pub order: Option<OrderUploadResult>,
    pub clusters: Option<ClusterResult>,
    pub materials: Option<Result<hive_analytics::MaterialMorphology, String>>,
}

/// Typed fault emitted when a single analytics job panics inside `worker_loop`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalyticsJobFault {
    pub buffer_generation: u64,
    pub panic_summary: String,
    pub materials_requested: bool,
}

/// Non-blocking poll outcome returned by [`AnalyticsWorker::try_recv`].
#[derive(Debug, Clone)]
pub enum AnalyticsWorkerPoll {
    /// A job completed normally.
    Result(Box<AnalyticsWorkerResult>),
    /// A job panicked and was isolated; the worker thread remains alive for future jobs.
    JobPanicked(AnalyticsJobFault),
    /// No completed event is currently queued.
    Empty,
    /// The worker channel disconnected because the background thread exited.
    Disconnected,
}

enum WorkerMessage {
    Result(Box<AnalyticsWorkerResult>),
    JobPanicked(AnalyticsJobFault),
}

struct MailboxState {
    pending_job: Option<AnalyticsJob>,
    pending_msd_reset: Option<(u64, Arc<ParticleSnapshot>)>,
    min_generation: u64,
    pending_events: usize,
    shutdown: bool,
}

/// Dedicated background analytics worker with single-slot latest-wins job coalescing.
pub struct AnalyticsWorker {
    shared: Arc<(Mutex<MailboxState>, Condvar)>,
    busy: Arc<AtomicBool>,
    alive: Arc<AtomicBool>,
    result_rx: Receiver<WorkerMessage>,
    handle: Option<JoinHandle<()>>,
}

impl AnalyticsWorker {
    /// Spawns the background analytics worker thread, returning an error if OS thread
    /// creation fails.
    pub fn try_new() -> Result<Self> {
        Self::try_new_with_executor(execute_job)
    }

    fn try_new_with_executor<F>(exec: F) -> Result<Self>
    where
        F: FnMut(AnalyticsJob, &mut MsdTracker, &mut Option<u64>) -> AnalyticsWorkerResult
            + Send
            + 'static,
    {
        let shared = Arc::new((
            Mutex::new(MailboxState {
                pending_job: None,
                pending_msd_reset: None,
                min_generation: 0,
                pending_events: 0,
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let busy = Arc::new(AtomicBool::new(false));
        let alive = Arc::new(AtomicBool::new(true));
        let (tx, rx) = mpsc::channel();

        let shared_bg = Arc::clone(&shared);
        let busy_bg = Arc::clone(&busy);
        let alive_bg = Arc::clone(&alive);
        let handle = thread::Builder::new()
            .name("hive-analytics-worker".to_string())
            .spawn(move || worker_loop(shared_bg, busy_bg, alive_bg, tx, exec))
            .context("Failed to spawn hive-analytics-worker thread")?;

        Ok(Self {
            shared,
            busy,
            alive,
            result_rx: rx,
            handle: Some(handle),
        })
    }

    #[cfg(test)]
    fn new() -> Self {
        Self::try_new().expect("failed to spawn hive-analytics-worker thread")
    }

    #[cfg(test)]
    pub(crate) fn with_executor_for_test<F>(exec: F) -> Self
    where
        F: FnMut(AnalyticsJob, &mut MsdTracker, &mut Option<u64>) -> AnalyticsWorkerResult
            + Send
            + 'static,
    {
        Self::try_new_with_executor(exec).expect("spawn test analytics worker")
    }

    #[cfg(test)]
    pub(crate) fn disconnected_for_test() -> Self {
        let shared = Arc::new((
            Mutex::new(MailboxState {
                pending_job: None,
                pending_msd_reset: None,
                min_generation: 0,
                pending_events: 0,
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let busy = Arc::new(AtomicBool::new(true));
        let alive = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        drop(tx);
        Self {
            shared,
            busy,
            alive,
            result_rx: rx,
            handle: None,
        }
    }

    /// Returns true if the background worker thread has exited or disconnected.
    pub fn is_disconnected(&self) -> bool {
        !self.alive.load(Ordering::Acquire)
            || self.handle.as_ref().is_some_and(JoinHandle::is_finished)
    }

    /// Submits a job using single-slot latest-wins coalescing so at most one queued job
    /// and one in-flight job exist in memory at any time.
    pub fn submit(&self, job: AnalyticsJob) {
        if self.is_disconnected() {
            return;
        }
        let (lock, cvar) = &*self.shared;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if guard.shutdown {
            return;
        }
        guard.pending_job = match guard.pending_job.take() {
            None => Some(job),
            Some(existing) => Some(coalesce_jobs(existing, job)),
        };
        cvar.notify_one();
    }

    /// Discards any queued jobs from older generations and schedules an MSD reference reset
    /// on the worker thread for `generation`.
    pub fn reset_for_generation(&self, generation: u64, initial_snapshot: Arc<ParticleSnapshot>) {
        let (lock, cvar) = &*self.shared;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.min_generation = generation;
        if guard
            .pending_job
            .as_ref()
            .is_some_and(|j| j.generation() != generation)
        {
            guard.pending_job = None;
        }
        guard.pending_msd_reset = Some((generation, initial_snapshot));
        cvar.notify_one();
    }

    /// Resets the worker's MSD origin without changing the simulation generation.
    pub fn reset_msd(&self, generation: u64, snapshot: Arc<ParticleSnapshot>) {
        let (lock, cvar) = &*self.shared;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.pending_msd_reset = Some((generation, snapshot));
        cvar.notify_one();
    }

    /// Non-blocking poll for the next completed analytics result, job fault, or disconnect.
    pub fn try_recv(&self) -> AnalyticsWorkerPoll {
        let (lock, _) = &*self.shared;
        let mut mailbox = lock.lock().unwrap_or_else(|e| e.into_inner());
        match self.result_rx.try_recv() {
            Ok(event) => {
                mailbox.pending_events -= 1;
                match event {
                    WorkerMessage::Result(result) => AnalyticsWorkerPoll::Result(result),
                    WorkerMessage::JobPanicked(fault) => AnalyticsWorkerPoll::JobPanicked(fault),
                }
            }
            Err(TryRecvError::Empty) => AnalyticsWorkerPoll::Empty,
            Err(TryRecvError::Disconnected) => AnalyticsWorkerPoll::Disconnected,
        }
    }

    /// Covers queued work, an in-flight job, and results published since the UI last drained them.
    pub fn needs_poll(&self) -> bool {
        let (lock, _) = &*self.shared;
        let mailbox = lock.lock().unwrap_or_else(|e| e.into_inner());
        self.is_disconnected() || mailbox.pending_events != 0 || self.has_work(&mailbox)
    }

    fn has_work(&self, mailbox: &MailboxState) -> bool {
        !mailbox.shutdown
            && (self.busy.load(Ordering::Acquire)
                || mailbox.pending_job.is_some()
                || mailbox.pending_msd_reset.is_some())
    }

    #[cfg(test)]
    pub(crate) fn is_busy(&self) -> bool {
        let (lock, _) = &*self.shared;
        let mailbox = lock.lock().unwrap_or_else(|e| e.into_inner());
        !self.is_disconnected() && self.has_work(&mailbox)
    }
}

impl Drop for AnalyticsWorker {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.shared;
        {
            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            guard.shutdown = true;
            guard.pending_job = None;
            cvar.notify_all();
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn coalesce_jobs(existing: AnalyticsJob, incoming: AnalyticsJob) -> AnalyticsJob {
    // Newer generation always replaces older generation completely.
    if existing.generation() != incoming.generation() {
        return incoming;
    }

    match (existing, incoming) {
        // Newer full snapshot replaces older full snapshot, preserving any coalesced targeted flags.
        (
            AnalyticsJob::FullSnapshot {
                extra_targets: old_extra,
                ..
            },
            AnalyticsJob::FullSnapshot {
                buffer_generation,
                step,
                sim_time,
                stats,
                particles,
                aux,
                config,
                options,
                extra_targets,
            },
        ) => AnalyticsJob::FullSnapshot {
            buffer_generation,
            step,
            sim_time,
            stats,
            particles,
            aux,
            config,
            options,
            extra_targets: old_extra.merge(extra_targets),
        },
        // Newer full snapshot supersedes older targeted job, preserving its target flags.
        (
            AnalyticsJob::Targeted {
                targets: old_targets,
                ..
            },
            AnalyticsJob::FullSnapshot {
                buffer_generation,
                step,
                sim_time,
                stats,
                particles,
                aux,
                config,
                options,
                extra_targets,
            },
        ) => AnalyticsJob::FullSnapshot {
            buffer_generation,
            step,
            sim_time,
            stats,
            particles,
            aux,
            config,
            options,
            extra_targets: old_targets.merge(extra_targets),
        },
        // Targeted job arriving while a full snapshot is queued: keep the full snapshot and
        // fold the targeted request + updated slider options into it.
        (
            AnalyticsJob::FullSnapshot {
                buffer_generation,
                step,
                sim_time,
                stats,
                particles,
                aux,
                extra_targets,
                ..
            },
            AnalyticsJob::Targeted {
                config,
                options,
                targets,
                ..
            },
        ) => AnalyticsJob::FullSnapshot {
            buffer_generation,
            step,
            sim_time,
            stats,
            particles,
            aux,
            config,
            options,
            extra_targets: extra_targets.merge(targets),
        },
        // Two targeted jobs for the same generation: merge their target flags and keep latest options/snapshot.
        (
            AnalyticsJob::Targeted {
                targets: old_targets,
                ..
            },
            AnalyticsJob::Targeted {
                buffer_generation,
                snapshot,
                config,
                options,
                targets,
            },
        ) => AnalyticsJob::Targeted {
            buffer_generation,
            snapshot,
            config,
            options,
            targets: old_targets.merge(targets),
        },
    }
}

struct BusyGuard<'a> {
    busy: &'a AtomicBool,
}

impl<'a> BusyGuard<'a> {
    fn acquire(busy: &'a AtomicBool) -> Self {
        busy.store(true, Ordering::Release);
        Self { busy }
    }
}

impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        self.busy.store(false, Ordering::Release);
    }
}

struct ThreadAliveGuard {
    alive: Arc<AtomicBool>,
}

impl Drop for ThreadAliveGuard {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
    }
}

fn panic_payload_summary(payload: &(dyn Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "unexpected panic".to_string()
    }
}

fn worker_loop<F>(
    shared: Arc<(Mutex<MailboxState>, Condvar)>,
    busy: Arc<AtomicBool>,
    alive: Arc<AtomicBool>,
    tx: Sender<WorkerMessage>,
    mut exec: F,
) where
    F: FnMut(AnalyticsJob, &mut MsdTracker, &mut Option<u64>) -> AnalyticsWorkerResult,
{
    let _alive_guard = ThreadAliveGuard { alive };
    let mut msd_tracker = MsdTracker::new();
    let mut msd_generation: Option<u64> = None;

    loop {
        let (job, busy_guard, msd_reset, min_gen) = {
            let (lock, cvar) = &*shared;
            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            while !guard.shutdown
                && guard.pending_job.is_none()
                && guard.pending_msd_reset.is_none()
            {
                guard = cvar.wait(guard).unwrap_or_else(|e| e.into_inner());
            }
            if guard.shutdown {
                break;
            }
            let reset = guard.pending_msd_reset.take();
            let job = guard.pending_job.take();
            let min_gen = guard.min_generation;
            let busy_guard = BusyGuard::acquire(&busy);
            (job, busy_guard, reset, min_gen)
        };

        if let Some((gen_id, snap)) = msd_reset {
            msd_tracker.reset(&snap);
            msd_generation = Some(gen_id);
        }

        let Some(job) = job else {
            continue;
        };

        let job_generation = job.generation();
        if job_generation < min_gen {
            // `busy_guard` drops here and clears `busy`.
            continue;
        }
        let materials_requested = job.materials_requested();

        let outcome = panic::catch_unwind(AssertUnwindSafe(|| {
            exec(job, &mut msd_tracker, &mut msd_generation)
        }));

        if outcome.is_err() {
            msd_tracker = MsdTracker::new();
            msd_generation = None;
        }

        // Check validity under the same lock used to observe activity and queued messages.
        let (lock, _) = &*shared;
        let mut mailbox = lock.lock().unwrap_or_else(|e| e.into_inner());
        if mailbox.shutdown || job_generation < mailbox.min_generation {
            continue;
        }
        let msg = match outcome {
            Ok(res) => WorkerMessage::Result(Box::new(res)),
            Err(ref payload) => WorkerMessage::JobPanicked(AnalyticsJobFault {
                buffer_generation: job_generation,
                panic_summary: panic_payload_summary(payload.as_ref()),
                materials_requested,
            }),
        };
        let sent = tx.send(msg).is_ok();
        if sent {
            mailbox.pending_events += 1;
        }
        drop(busy_guard);
        if !sent {
            break;
        }
    }
}

pub(crate) fn execute_job(
    job: AnalyticsJob,
    msd_tracker: &mut MsdTracker,
    msd_generation: &mut Option<u64>,
) -> AnalyticsWorkerResult {
    match job {
        AnalyticsJob::FullSnapshot {
            buffer_generation,
            step,
            sim_time,
            stats,
            particles,
            aux,
            config,
            options,
            extra_targets,
        } => {
            let snap = Arc::new(build_particle_snapshot(
                particles, aux, &config, step, sim_time,
            ));
            let point = compute_thermo(&snap, &config, stats.sum_virial);
            if *msd_generation != Some(buffer_generation) {
                msd_tracker.reset(&snap);
                *msd_generation = Some(buffer_generation);
            }
            let msd_point = msd_tracker.sample(&snap);

            let mut velocity_hist = None;
            let mut rdf = None;
            let mut density = None;
            let mut order = None;
            let mut clusters = None;

            if options.analytics_visible || extra_targets.velocity {
                velocity_hist = Some(compute_velocity_histogram(
                    &snap,
                    options.velocity_bins.max(8),
                ));
            }
            if (options.analytics_visible && snap.len() <= HEAVY_ANALYTICS_PARTICLE_GUARD)
                || extra_targets.rdf
            {
                rdf = Some(compute_rdf_bundle(
                    &snap,
                    &config,
                    options.rdf_r_max,
                    options.rdf_bins,
                ));
            }
            if options.analytics_visible || extra_targets.density {
                density = Some(density_profile(
                    &snap,
                    options.density_axis,
                    options.density_bins,
                ));
            }
            if (options.need_order && snap.len() <= HEAVY_ANALYTICS_PARTICLE_GUARD)
                || extra_targets.order
            {
                let cutoff = rdf
                    .as_ref()
                    .and_then(RdfBundle::order_cutoff)
                    .or(options.order_cutoff);
                order = Some(compute_order_bundle(&snap, cutoff));
            }
            if (options.dbscan_auto
                && options.analytics_visible
                && snap.len() <= HEAVY_ANALYTICS_PARTICLE_GUARD)
                || extra_targets.clusters
            {
                clusters = Some(compute_clusters_bundle(&snap, &options));
            }

            AnalyticsWorkerResult {
                buffer_generation,
                materials: extra_targets.materials.map(|options| {
                    hive_analytics::materials_morphology(&snap, options).map_err(|e| e.to_string())
                }),
                snapshot: Some(Arc::clone(&snap)),
                thermo: Some((point, snap.step, snap.len())),
                msd_point: Some(msd_point),
                velocity_hist,
                rdf,
                density,
                order,
                clusters,
            }
        }
        AnalyticsJob::Targeted {
            buffer_generation,
            snapshot,
            config,
            options,
            targets,
        } => {
            let velocity_hist = if targets.velocity {
                Some(compute_velocity_histogram(
                    &snapshot,
                    options.velocity_bins.max(8),
                ))
            } else {
                None
            };
            let rdf = if targets.rdf {
                Some(compute_rdf_bundle(
                    &snapshot,
                    &config,
                    options.rdf_r_max,
                    options.rdf_bins,
                ))
            } else {
                None
            };
            let density = if targets.density {
                Some(density_profile(
                    &snapshot,
                    options.density_axis,
                    options.density_bins,
                ))
            } else {
                None
            };
            let order = if targets.order {
                let cutoff = rdf
                    .as_ref()
                    .and_then(RdfBundle::order_cutoff)
                    .or(options.order_cutoff);
                Some(compute_order_bundle(&snapshot, cutoff))
            } else {
                None
            };
            let clusters = if targets.clusters {
                Some(compute_clusters_bundle(&snapshot, &options))
            } else {
                None
            };

            AnalyticsWorkerResult {
                buffer_generation,
                materials: targets.materials.map(|options| {
                    hive_analytics::materials_morphology(&snapshot, options)
                        .map_err(|e| e.to_string())
                }),
                snapshot: None,
                thermo: None,
                msd_point: None,
                velocity_hist,
                rdf,
                density,
                order,
                clusters,
            }
        }
    }
}

impl RdfBundle {
    /// First-shell minimum radius, if this RDF has a clean first shell.
    fn order_cutoff(&self) -> Option<f32> {
        self.shells
            .and_then(|sh| sh.first_min_r)
            .map(|r| r as f32)
            .filter(|r| r.is_finite() && *r > 0.0)
    }
}

fn compute_rdf_bundle(
    snap: &ParticleSnapshot,
    cfg: &SimulationConfig,
    r_max: f32,
    bins: usize,
) -> RdfBundle {
    let rdf = compute_rdf(snap, cfg, r_max, bins);
    let rho = number_density(snap);
    let shells = rdf_shells(&rdf.r_bins, &rdf.total_gr, rho, snap.is_3d);
    let structure = structure_factor(&rdf.r_bins, &rdf.total_gr, rho, snap.is_3d, 140);
    RdfBundle {
        rdf,
        shells,
        structure,
    }
}

fn compute_order_bundle(snap: &ParticleSnapshot, cutoff: Option<f32>) -> OrderUploadResult {
    let order = compute_order_metrics(snap, cutoff);
    let primary_by_orig_id = order.primary_by_orig_id(snap);
    OrderUploadResult {
        order,
        orig_ids: snap.orig_ids.clone(),
        primary_by_orig_id,
        sim_time: snap.sim_time,
        is_3d: snap.is_3d,
    }
}

fn compute_clusters_bundle(
    snap: &ParticleSnapshot,
    options: &AnalyticsJobOptions,
) -> ClusterResult {
    let filter = options.dbscan_species.map(|idx| vec![idx as u32]);
    dbscan_clusters(
        snap,
        &ClusterOptions {
            species_filter: filter,
            radius: options.dbscan_radius,
            min_points: options.dbscan_min_points,
        },
    )
}

/// Coalesces rapid analytics slider drags and flushes them after `SLIDER_DEBOUNCE_WINDOW`
/// or immediately on drag release.
#[derive(Debug, Default)]
pub struct DistributionDebouncer {
    pending: TargetedFlags,
    last_edit: Option<Instant>,
    window: Duration,
}

impl DistributionDebouncer {
    pub fn new(window: Duration) -> Self {
        Self {
            pending: TargetedFlags::default(),
            last_edit: None,
            window,
        }
    }

    /// Records a debounced slider edit at `now`.
    pub fn schedule(
        &mut self,
        target: DistributionTarget,
        materials: Option<hive_analytics::MaterialsOptions>,
        now: Instant,
    ) {
        self.pending = self
            .pending
            .merge(TargetedFlags::from_distribution(target, materials));
        self.last_edit = Some(now);
    }

    /// Immediately merges `target` with any pending debounced targets and clears the debouncer.
    pub fn flush_now(
        &mut self,
        target: DistributionTarget,
        materials: Option<hive_analytics::MaterialsOptions>,
    ) -> TargetedFlags {
        let out = self
            .pending
            .merge(TargetedFlags::from_distribution(target, materials));
        self.clear();
        out
    }

    /// Returns pending targets if `window` has elapsed since the last edit, clearing them.
    pub fn poll_ready(&mut self, now: Instant) -> Option<TargetedFlags> {
        let last = self.last_edit?;
        if self.pending.is_empty() {
            self.last_edit = None;
            return None;
        }
        if now.saturating_duration_since(last) >= self.window {
            let out = self.pending;
            self.clear();
            Some(out)
        } else {
            None
        }
    }

    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty() && self.last_edit.is_some()
    }

    pub fn clear(&mut self) {
        self.pending = TargetedFlags::default();
        self.last_edit = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hive_core::{init_particles, parse_yaml_config};

    fn test_config(count: u32) -> SimulationConfig {
        let yaml = format!(
            r#"
simulation:
  count: {count}
  minGridSize: 8.0
  dT: 0.002
  threeDimensions: false
  boundary: periodic
  integrator: velocityVerlet
  thermostat: none
  size: {{ width: 40, height: 40, depth: 40 }}
particles:
  A: {{ color: "38bdf8", radius: 1.0, distribution: 1 }}
interactions:
  lennardJones:
    A-A: {{ sigma: 2.0, epsilon: 1.0 }}
"#
        );
        parse_yaml_config(&yaml).expect("valid yaml")
    }

    fn default_options() -> AnalyticsJobOptions {
        AnalyticsJobOptions {
            analytics_visible: true,
            velocity_bins: 24,
            rdf_r_max: 12.0,
            rdf_bins: 48,
            density_axis: 0,
            density_bins: 20,
            need_order: true,
            dbscan_auto: true,
            dbscan_species: None,
            dbscan_radius: 3.6,
            dbscan_min_points: 3,
            order_cutoff: None,
        }
    }

    #[test]
    fn debouncer_coalesces_drags_and_flushes_on_expiry_or_release() {
        let mut deb = DistributionDebouncer::new(Duration::from_millis(80));
        let t0 = Instant::now();
        deb.schedule(DistributionTarget::Velocity, None, t0);
        assert!(deb.has_pending());
        assert!(deb.poll_ready(t0 + Duration::from_millis(40)).is_none());

        // Another drag extends the window and merges targets.
        let t1 = t0 + Duration::from_millis(50);
        deb.schedule(DistributionTarget::Rdf, None, t1);
        assert!(deb.poll_ready(t0 + Duration::from_millis(100)).is_none());

        let ready = deb
            .poll_ready(t1 + Duration::from_millis(85))
            .expect("should flush after debounce window");
        assert!(ready.velocity && ready.rdf);
        assert!(!ready.density && !ready.order && !ready.clusters);
        assert!(!deb.has_pending());

        // Drag release flushes immediately.
        deb.schedule(DistributionTarget::Density, None, t1);
        let flushed = deb.flush_now(DistributionTarget::Density, None);
        assert!(flushed.density && !flushed.velocity && !flushed.rdf);
        assert!(!deb.has_pending());
    }

    #[test]
    fn targeted_slider_job_only_computes_requested_distribution() {
        let cfg = test_config(64);
        let init = init_particles(&cfg, 42);
        let snap = Arc::new(build_particle_snapshot(
            init.particles,
            init.aux,
            &cfg,
            10,
            0.02,
        ));

        let worker = AnalyticsWorker::new();
        worker.reset_for_generation(1, Arc::clone(&snap));
        worker.submit(AnalyticsJob::Targeted {
            buffer_generation: 1,
            snapshot: Arc::clone(&snap),
            config: cfg.clone(),
            options: default_options(),
            targets: TargetedFlags::from_distribution(DistributionTarget::Velocity, None),
        });

        let deadline = Instant::now() + Duration::from_secs(5);
        let res = loop {
            if let AnalyticsWorkerPoll::Result(r) = worker.try_recv() {
                break *r;
            }
            assert!(Instant::now() < deadline, "timed out waiting for worker");
            thread::sleep(Duration::from_millis(2));
        };

        assert_eq!(res.buffer_generation, 1);
        assert!(res.velocity_hist.is_some());
        assert!(res.rdf.is_none(), "RDF must not run for velocity_bins drag");
        assert!(res.density.is_none());
        assert!(
            res.order.is_none(),
            "Order metrics must not run for slider drag"
        );
        assert!(
            res.clusters.is_none(),
            "DBSCAN must not run for slider drag"
        );
    }

    #[test]
    fn worker_discards_stale_generation_and_coalesces_pending_jobs() {
        let cfg = test_config(32);
        let init = init_particles(&cfg, 7);
        let snap = Arc::new(build_particle_snapshot(
            init.particles.clone(),
            init.aux.clone(),
            &cfg,
            0,
            0.0,
        ));

        let worker = AnalyticsWorker::new();
        // Submit stale generation 1, then immediately bump to generation 2.
        worker.submit(AnalyticsJob::FullSnapshot {
            buffer_generation: 1,
            step: 1,
            sim_time: 0.002,
            stats: GpuStatsOut::default(),
            particles: init.particles.clone(),
            aux: init.aux.clone(),
            config: cfg.clone(),
            options: default_options(),
            extra_targets: TargetedFlags::default(),
        });
        worker.reset_for_generation(2, Arc::clone(&snap));

        // Burst 20 jobs for generation 2; single-slot coalescing keeps memory bounded.
        for step in 1..=20u64 {
            worker.submit(AnalyticsJob::FullSnapshot {
                buffer_generation: 2,
                step,
                sim_time: step as f64 * 0.002,
                stats: GpuStatsOut::default(),
                particles: init.particles.clone(),
                aux: init.aux.clone(),
                config: cfg.clone(),
                options: default_options(),
                extra_targets: TargetedFlags::default(),
            });
        }

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut results = Vec::new();
        while Instant::now() < deadline {
            while let AnalyticsWorkerPoll::Result(r) = worker.try_recv() {
                results.push(*r);
            }
            if !worker.is_busy() && !results.is_empty() {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }

        assert!(!results.is_empty());
        assert!(
            results.iter().all(|r| r.buffer_generation == 2),
            "stale generation 1 results must be discarded"
        );
        let last = results.last().unwrap();
        assert_eq!(last.thermo.as_ref().map(|t| t.1), Some(20));
    }

    #[test]
    fn large_snapshot_respects_12k_guard_for_periodic_and_slider_jobs() {
        let cfg = test_config(HEAVY_ANALYTICS_PARTICLE_GUARD as u32 + 100);
        let init = init_particles(&cfg, 11);

        let worker = AnalyticsWorker::new();
        let mut opts = default_options();
        opts.dbscan_auto = true;
        worker.submit(AnalyticsJob::FullSnapshot {
            buffer_generation: 1,
            step: 5,
            sim_time: 0.01,
            stats: GpuStatsOut::default(),
            particles: init.particles,
            aux: init.aux,
            config: cfg.clone(),
            options: opts.clone(),
            extra_targets: TargetedFlags::default(),
        });

        let deadline = Instant::now() + Duration::from_secs(10);
        let res = loop {
            if let AnalyticsWorkerPoll::Result(r) = worker.try_recv() {
                break *r;
            }
            assert!(Instant::now() < deadline, "timed out waiting for 12k+ job");
            thread::sleep(Duration::from_millis(2));
        };

        assert!(res.thermo.is_some());
        assert!(res.msd_point.is_some());
        assert!(res.velocity_hist.is_some());
        assert!(res.density.is_some());
        assert!(
            res.rdf.is_none(),
            "periodic poll above 12,000 particles must skip heavy RDF"
        );
        assert!(
            res.order.is_none(),
            "periodic poll above 12,000 particles must skip heavy order metrics"
        );
        assert!(
            res.clusters.is_none(),
            "periodic poll above 12,000 particles must skip automatic DBSCAN clusters"
        );

        // Now drag density_bins on that 12k+ cached snapshot: must only compute density,
        // never bypassing the 12,000-particle guard for order or DBSCAN.
        let snap = res.snapshot.expect("cached snapshot");
        worker.submit(AnalyticsJob::Targeted {
            buffer_generation: 1,
            snapshot: Arc::clone(&snap),
            config: cfg.clone(),
            options: opts.clone(),
            targets: TargetedFlags::from_distribution(DistributionTarget::Density, None),
        });
        let res2 = loop {
            if let AnalyticsWorkerPoll::Result(r) = worker.try_recv() {
                break *r;
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(2));
        };
        assert!(res2.density.is_some());
        assert!(res2.velocity_hist.is_none());
        assert!(res2.rdf.is_none());
        assert!(res2.order.is_none());
        assert!(res2.clusters.is_none());

        // Explicit manual Calculate (Targeted with clusters: true) must still run above 12k.
        worker.submit(AnalyticsJob::Targeted {
            buffer_generation: 1,
            snapshot: snap,
            config: cfg,
            options: opts,
            targets: TargetedFlags {
                clusters: true,
                ..Default::default()
            },
        });
        let res3 = loop {
            if let AnalyticsWorkerPoll::Result(r) = worker.try_recv() {
                break *r;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for targeted 12k+ DBSCAN job"
            );
            thread::sleep(Duration::from_millis(2));
        };
        assert!(
            res3.clusters.is_some(),
            "explicit targeted clusters request must still run above 12,000 particles"
        );
    }

    #[test]
    fn worker_isolates_job_panic_clears_busy_and_processes_subsequent_jobs() {
        let cfg = test_config(32);
        let init = init_particles(&cfg, 99);
        let snap = Arc::new(build_particle_snapshot(
            init.particles.clone(),
            init.aux.clone(),
            &cfg,
            10,
            0.02,
        ));

        let mut panicked_once = false;
        let worker = AnalyticsWorker::with_executor_for_test(move |job, msd_tracker, msd_gen| {
            if !panicked_once {
                panicked_once = true;
                panic!("synthetic analytics panic");
            }
            execute_job(job, msd_tracker, msd_gen)
        });

        worker.reset_for_generation(1, Arc::clone(&snap));
        worker.submit(AnalyticsJob::Targeted {
            buffer_generation: 1,
            snapshot: Arc::clone(&snap),
            config: cfg.clone(),
            options: default_options(),
            targets: TargetedFlags {
                materials: Some(hive_analytics::MaterialsOptions::default()),
                ..Default::default()
            },
        });

        let deadline = Instant::now() + Duration::from_secs(5);
        let fault = loop {
            match worker.try_recv() {
                AnalyticsWorkerPoll::JobPanicked(fault) => break fault,
                AnalyticsWorkerPoll::Empty => {
                    assert!(Instant::now() < deadline, "timed out waiting for fault");
                    thread::sleep(Duration::from_millis(2));
                }
                other => panic!("expected JobPanicked, got {other:?}"),
            }
        };
        assert_eq!(fault.buffer_generation, 1);
        assert_eq!(fault.panic_summary, "synthetic analytics panic");
        assert!(fault.materials_requested);
        assert!(
            !worker.is_busy(),
            "RAII busy guard must clear busy flag immediately after a caught panic"
        );
        assert!(!worker.is_disconnected());

        // Subsequent valid job on the same worker thread must succeed (and re-seed MSD cleanly).
        worker.submit(AnalyticsJob::FullSnapshot {
            buffer_generation: 1,
            step: 12,
            sim_time: 0.024,
            stats: GpuStatsOut::default(),
            particles: init.particles,
            aux: init.aux,
            config: cfg,
            options: default_options(),
            extra_targets: TargetedFlags::default(),
        });

        let res = loop {
            match worker.try_recv() {
                AnalyticsWorkerPoll::Result(res) => break *res,
                AnalyticsWorkerPoll::Empty => {
                    assert!(
                        Instant::now() < deadline,
                        "timed out waiting for recovery job"
                    );
                    thread::sleep(Duration::from_millis(2));
                }
                other => panic!("expected Result after recovery, got {other:?}"),
            }
        };
        assert_eq!(res.buffer_generation, 1);
        assert!(res.thermo.is_some());
        assert!(res.msd_point.is_some());
        assert!(!worker.is_busy());
    }

    #[test]
    fn disconnected_worker_reports_not_busy_and_disconnected_poll() {
        let worker = AnalyticsWorker::disconnected_for_test();
        assert!(worker.is_disconnected());
        assert!(
            !worker.is_busy(),
            "disconnected worker must never report busy"
        );
        assert!(matches!(
            worker.try_recv(),
            AnalyticsWorkerPoll::Disconnected
        ));
    }
}
