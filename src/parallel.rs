//! Work spread over a few threads, leaving cores for playback and the interface.
use std::{
    sync::{Mutex, PoisonError},
    thread,
};

/// Runs `work` on every item and returns the results in order.
pub fn map<T: Send, R: Send>(items: Vec<T>, work: impl Fn(T) -> R + Sync) -> Vec<R> {
    let cores = thread::available_parallelism().map_or(2, |n| n.get());
    let workers = cores.saturating_sub(2).clamp(1, 8).min(items.len());
    if workers <= 1 {
        return items.into_iter().map(work).collect();
    }
    let queue = Mutex::new(items.into_iter().enumerate());
    let next = || queue.lock().unwrap_or_else(PoisonError::into_inner).next();
    let run = || -> Vec<(usize, R)> {
        let mine = std::iter::from_fn(next);
        mine.map(|(i, item)| (i, work(item))).collect()
    };
    let mut done: Vec<_> = thread::scope(|s| {
        let threads: Vec<_> = (0..workers).map(|_| s.spawn(run)).collect();
        threads
            .into_iter()
            .flat_map(|t| t.join().expect("A worker thread stopped"))
            .collect()
    });
    done.sort_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, r)| r).collect()
}
