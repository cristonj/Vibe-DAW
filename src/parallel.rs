//! Work spread over a few threads, leaving cores for playback and the interface.
use rayon::prelude::*;
use std::sync::{Mutex, OnceLock, PoisonError};

/// More threads than this stop paying off in short batches.
const TASKS: usize = 8;
fn spare(limit: usize) -> usize {
    let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
    cores.saturating_sub(2).clamp(1, limit)
}
/// Only nonblocking leaf tasks run here. Reuse threads for FFT batches
/// and offline blocks instead of creating them several times per second.
pub fn map<T: Send, R: Send>(items: Vec<T>, work: impl Fn(T) -> R + Sync) -> Vec<R> {
    static DSP: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
    if items.len() > 1
        && let Some(pool) = DSP.get_or_init(|| {
            rayon::ThreadPoolBuilder::new()
                .num_threads(spare(TASKS))
                .thread_name(|i| format!("Vibe DSP {i}"))
                .build()
                .ok()
        })
    {
        return pool.install(|| items.into_par_iter().map(&work).collect());
    }
    items.into_iter().map(work).collect()
}
/// The most tasks `map` runs at once. Work that remembers what came before
/// splits into this many stretches.
pub fn width() -> usize {
    spare(TASKS)
}

/// Runs work that can wait for a shared treatment. These are plain threads because a pool
/// worker takes on another task while its FFTs run on the DSP pool. That task could wait
/// for the treatment its own thread had started, and never end.
pub fn passages<T: Send, R: Send>(items: Vec<T>, work: impl Fn(T) -> R + Sync) -> Vec<R> {
    let threads = spare(4).min(items.len());
    if threads < 2 {
        return items.into_iter().map(work).collect();
    }
    let waiting = Mutex::new(items.into_iter().enumerate());
    let next = || {
        waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .next()
    };
    let mut done: Vec<_> = std::thread::scope(|scope| {
        let worker = || {
            std::iter::from_fn(next)
                .map(|(i, item)| (i, work(item)))
                .collect::<Vec<_>>()
        };
        let threads: Vec<_> = (0..threads).map(|_| scope.spawn(worker)).collect();
        let finish = |t: std::thread::ScopedJoinHandle<_>| {
            t.join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        };
        threads.into_iter().flat_map(finish).collect()
    });
    done.sort_unstable_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, result)| result).collect()
}
