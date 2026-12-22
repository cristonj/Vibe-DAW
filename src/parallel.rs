//! Work spread over a few threads, leaving cores for playback and the interface.
use rayon::prelude::*;
use std::sync::OnceLock;

type Pool = OnceLock<Option<rayon::ThreadPool>>;

fn run<T: Send, R: Send>(
    pool: &Pool,
    name: &'static str,
    limit: usize,
    items: Vec<T>,
    work: impl Fn(T) -> R + Sync,
) -> Vec<R> {
    if items.len() > 1
        && let Some(pool) = pool.get_or_init(|| {
            let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
            rayon::ThreadPoolBuilder::new()
                .num_threads(cores.saturating_sub(2).clamp(1, limit))
                .thread_name(move |i| format!("Vibe {name} {i}"))
                .build()
                .ok()
        })
    {
        return pool.install(|| items.into_par_iter().map(&work).collect());
    }
    items.into_iter().map(work).collect()
}

/// Only nonblocking leaf tasks run here. Reuse threads for FFT batches
/// and offline blocks instead of creating them several times per second.
pub fn map<T: Send, R: Send>(items: Vec<T>, work: impl Fn(T) -> R + Sync) -> Vec<R> {
    static DSP: Pool = OnceLock::new();
    run(&DSP, "DSP", 8, items, work)
}

/// A passage can wait for a shared treatment whose FFTs use the DSP pool.
/// Keep these callers off that pool so they cannot exhaust all its workers.
pub fn passages<T: Send, R: Send>(items: Vec<T>, work: impl Fn(T) -> R + Sync) -> Vec<R> {
    static PASSAGES: Pool = OnceLock::new();
    run(&PASSAGES, "passage", 4, items, work)
}
