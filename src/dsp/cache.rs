//! Treated recordings, rendered once in the background and shared.
use super::stretch::{Prepared, excerpt, interp, render, untreated};
use crate::{
    files::Sample,
    model::{Clip, Clock, StretchMode},
};
use std::{
    cell::Cell,
    ops::Range,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, Weak,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

const BUDGET: usize = 512 << 20;
/// A clip that has asked for something else for this long no longer needs its
/// earlier render. Two views of one clip may still disagree for a frame.
const STALE: Duration = Duration::from_millis(120);

enum State {
    Idle,
    Running,
    /// None if the treatment cannot be rendered.
    Done(Option<Arc<Sample>>),
}
struct Render {
    state: Mutex<State>,
    changed: Condvar,
    stop: AtomicBool,
    waiting: AtomicU32,
}
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}
impl Render {
    fn cached_bytes(&self, bytes: usize) -> usize {
        // Pending work consumes no result storage. A render held by playback
        // costs no extra memory to share and cannot be reclaimed yet.
        match &*lock(&self.state) {
            State::Done(Some(s)) if Arc::strong_count(s) == 1 => bytes,
            _ => 0,
        }
    }
    fn result(&self) -> Option<Option<Arc<Sample>>> {
        match &*lock(&self.state) {
            State::Done(v) => Some(v.clone()),
            _ => None,
        }
    }
    /// Renders here, or waits for whoever already started. None if it stopped.
    fn run(&self, plan: &Plan) -> Option<Option<Arc<Sample>>> {
        let mut state = lock(&self.state);
        loop {
            match &*state {
                State::Done(v) => return Some(v.clone()),
                State::Idle => break,
                State::Running => {
                    state = self
                        .changed
                        .wait(state)
                        .unwrap_or_else(PoisonError::into_inner)
                }
            }
        }
        *state = State::Running;
        drop(state);
        // Leave a failed or stopped render free for the next request.
        struct Finish<'a>(&'a Render, State);
        impl Drop for Finish<'_> {
            fn drop(&mut self) {
                *lock(&self.0.state) = std::mem::replace(&mut self.1, State::Idle);
                self.0.changed.notify_all();
            }
        }
        let mut finish = Finish(self, State::Idle);
        let stopped = Cell::new(false);
        let done = plan.render(&|| {
            stopped.set(self.stop.load(Relaxed) && self.waiting.load(Relaxed) == 0);
            stopped.get()
        });
        if stopped.get() {
            return None;
        }
        finish.1 = State::Done(done.clone());
        Some(done)
    }
}
struct Entry {
    source: Weak<Sample>,
    key: Arc<Key>,
    result: Arc<Render>,
    bytes: usize,
    /// Clips that want this, and when they last asked.
    owners: Vec<(u64, Instant)>,
}
static CACHE: Mutex<Vec<Entry>> = Mutex::new(Vec::new());

fn trim(cache: &mut Vec<Entry>) {
    let mut bytes = 0;
    // Keep the newest result even when one recording alone spans the budget.
    cache.reverse();
    cache.retain(|e| {
        let cost = e.result.cached_bytes(e.bytes);
        if bytes > 0 && cost > 0 && bytes + cost > BUDGET {
            return false;
        }
        bytes += cost;
        true
    });
    cache.reverse();
}

/// The newest request is what the musician is looking at or listening to.
#[derive(Default)]
struct Queue {
    jobs: Mutex<Vec<(Arc<Render>, Plan)>>,
    added: Condvar,
}
fn enqueue(job: (Arc<Render>, Plan)) {
    static QUEUE: OnceLock<Arc<Queue>> = OnceLock::new();
    let queue = QUEUE.get_or_init(|| {
        let queue = Arc::new(Queue::default());
        let work = queue.clone();
        std::thread::spawn(move || {
            loop {
                let mut jobs = lock(&work.jobs);
                let (render, plan) = loop {
                    match jobs.pop() {
                        Some(job) => break job,
                        None => {
                            jobs = work
                                .added
                                .wait(jobs)
                                .unwrap_or_else(PoisonError::into_inner)
                        }
                    }
                };
                drop(jobs);
                if !render.stop.load(Relaxed) {
                    // One unreadable recording must not end every later render.
                    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        render.run(&plan);
                    }))
                    .is_err()
                    {
                        let mut state = lock(&render.state);
                        if matches!(*state, State::Idle) {
                            *state = State::Done(None);
                            render.changed.notify_all();
                        }
                    }
                    trim(&mut lock(&CACHE));
                }
            }
        });
        queue
    });
    let mut jobs = lock(&queue.jobs);
    jobs.retain(|(render, _)| !render.stop.load(Relaxed));
    jobs.push(job);
    queue.added.notify_one();
}

/// How one clip's treatment maps its recording to audio at normal speed.
#[derive(Clone)]
pub(crate) struct Plan {
    source: Arc<Sample>,
    raw: Prepared,
    // Live previews poll the same job repeatedly while playback advances.
    pending: OnceLock<Arc<Render>>,
    clip: u64,
    key: Arc<Key>,
    length: f64,
    offset: f64,
    looped: Option<(f64, f64, f64)>,
}

/// Compare exact mapping values. Formatting decimal strings for every
/// waveform repaint both allocated and rounded nearby warp positions together.
#[derive(PartialEq)]
struct Key {
    /// Output seconds to source seconds.
    map: Vec<(f64, f64)>,
    reverse: bool,
    pitch: f32,
    formant: Option<f32>,
    mode: StretchMode,
}
impl PartialEq for Plan {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.source, &other.source) && self.key == other.key
    }
}
impl Plan {
    /// None when the recording plays untouched.
    pub(crate) fn new(s: &Arc<Sample>, c: &Clip, clock: &Clock) -> Option<Self> {
        let tr = &c.time;
        if !tr.active() || s.frames.is_empty() {
            return None;
        }
        let dur = s.frames.len() as f64 / s.rate as f64;
        let start = c.start as f64;
        let offset = c.offset as f64;
        let markers = tr.markers.len() > 1;
        let mut inv: Vec<(f64, f64)> = if markers {
            tr.markers
                .iter()
                .map(|m| (m.source as f64, clock.span(start, start + m.beat as f64)))
                .collect()
        } else if let Some(bpm) = tr.source_bpm {
            let speed = bpm as f64 / 60.;
            let first = start - offset * speed;
            let end = first + dur * speed;
            let mut points = vec![(0., 0.)];
            let mut a = first;
            for e in clock
                .changes()
                .filter(|&v| v > first && v < end)
                .chain([end])
            {
                let steps = if (clock.bpm_at(a) - clock.bpm_at(e - 1e-8)).abs() < 1e-7 {
                    1
                } else {
                    ((e - a) * 16.).ceil().max(1.) as usize
                };
                for j in 1..=steps {
                    let beat = a + (e - a) * j as f64 / steps as f64;
                    points.push(((beat - first) / speed, clock.span(first, beat)));
                }
                a = e;
            }
            points
        } else {
            vec![(0., 0.), (dur, dur * tr.stretch as f64)]
        };
        let origin = interp(&inv, 0.);
        for p in &mut inv {
            p.1 -= origin
        }
        let looped = c.loop_region.map(|l| {
            let end = interp(&inv, l.end as f64);
            (
                interp(&inv, l.start as f64),
                end,
                end - interp(&inv, (l.end - l.crossfade) as f64),
            )
        });
        let (reverse, pitch, formant, mode) = (c.reverse, tr.pitch, tr.formant, tr.mode);
        Some(Self {
            source: s.clone(),
            raw: untreated(s, c),
            pending: OnceLock::new(),
            clip: c.id.0,
            length: interp(&inv, dur),
            offset: if markers {
                -origin
            } else {
                interp(&inv, offset)
            },
            looped,
            key: Arc::new(Key {
                reverse,
                pitch,
                formant,
                mode,
                map: inv.into_iter().map(|(a, b)| (b, a)).collect(),
            }),
        })
    }
    /// Recording seconds to treated seconds, then the treated offset, loop and length.
    #[allow(clippy::type_complexity)]
    pub(super) fn timing(&self) -> (Vec<(f64, f64)>, f64, Option<(f64, f64, f64)>, f64) {
        let map = self.key.map.iter().map(|&(a, b)| (b, a)).collect();
        (map, self.offset, self.looped, self.length)
    }
    /// The clip playing `sample`, or its untouched recording without one.
    pub(crate) fn with(&self, sample: Option<Arc<Sample>>) -> Prepared {
        match sample {
            Some(sample) => Prepared {
                sample,
                offset: self.offset,
                reversed: self.key.reverse,
                looped: self.looped,
            },
            None => self.raw.clone(),
        }
    }
    /// Finds or adds this render, forgets renders its clip has moved on from,
    /// and starts it in the background unless the caller is about to.
    fn entry(&self, cache: &mut Vec<Entry>, here: bool) -> Arc<Render> {
        let now = Instant::now();
        let source = Arc::downgrade(&self.source);
        cache.retain_mut(|e| {
            let mine = e.key == self.key && e.source.ptr_eq(&source);
            if !mine {
                e.owners
                    .retain(|&(clip, asked)| clip != self.clip || now - asked < STALE);
            }
            let wanted = mine
                || !e.owners.is_empty()
                || e.result.waiting.load(Relaxed) > 0
                || e.result.result().is_some();
            if !wanted {
                e.result.stop.store(true, Relaxed);
            }
            wanted && e.source.strong_count() > 0
        });
        let hit = cache
            .iter()
            .position(|e| e.key == self.key && e.source.ptr_eq(&source));
        let fresh = hit.is_none();
        let mut entry = hit.map(|i| cache.remove(i)).unwrap_or_else(|| Entry {
            source,
            key: self.key.clone(),
            result: Arc::new(Render {
                state: Mutex::new(State::Idle),
                changed: Condvar::new(),
                stop: false.into(),
                waiting: 0.into(),
            }),
            bytes: ((self.length * self.source.rate as f64 * 8.1) as usize).min(1 << 30),
            owners: vec![],
        });
        entry.owners.retain(|o| o.0 != self.clip);
        entry.owners.push((self.clip, now));
        let result = entry.result.clone();
        if here {
            result.waiting.fetch_add(1, Relaxed);
        }
        cache.push(entry);
        trim(cache);
        if fresh && !here {
            enqueue((result.clone(), self.clone()));
        }
        result
    }
    /// The first live excerpt gets priority over starting a full render.
    /// An existing job (e.g. from the editor) can still supply the result.
    pub(crate) fn cached(&self) -> Option<Option<Arc<Sample>>> {
        let source = Arc::downgrade(&self.source);
        let cache = CACHE.try_lock().ok()?;
        let entry = cache
            .iter()
            .rev()
            .find(|e| e.source.ptr_eq(&source) && e.key == self.key)?;
        let _ = self.pending.set(entry.result.clone());
        entry.result.result()
    }

    /// The finished render, or None while it is still on its way.
    pub(crate) fn poll(&self) -> Option<Option<Arc<Sample>>> {
        if let Some(render) = self.pending.get()
            && !render.stop.load(Relaxed)
        {
            return render.result();
        }
        let mut cache = CACHE.try_lock().ok()?;
        let render = self.entry(&mut cache, false);
        let _ = self.pending.set(render.clone());
        render.result()
    }
    pub(super) fn wait(&self) -> Option<Arc<Sample>> {
        let render = self.entry(&mut lock(&CACHE), true);
        struct Waiting<'a>(&'a Render);
        impl Drop for Waiting<'_> {
            fn drop(&mut self) {
                self.0.waiting.fetch_sub(1, Relaxed);
            }
        }
        let _waiting = Waiting(&render);
        loop {
            // A render that stopped just before this request starts again.
            if let Some(done) = render.run(self) {
                return done;
            }
        }
    }
    fn render(&self, cancel: super::Cancel) -> Option<Arc<Sample>> {
        let src = &self.source;
        let reversed;
        let x = if self.key.reverse {
            reversed = src.frames.iter().rev().copied().collect::<Vec<_>>();
            &reversed
        } else {
            &src.frames
        };
        render(
            x,
            src.rate,
            &self.key.map,
            self.length,
            self.key.pitch,
            self.key.formant,
            self.key.mode,
            cancel,
        )
        .filter(|v| !v.is_empty())
        .map(|v| Sample::transient(v, src.rate))
    }
    /// The length of the finished render in frames.
    pub(crate) fn frames(&self) -> usize {
        (self.length * self.source.rate as f64).round() as usize
    }
    /// A compact stand-in containing only the requested windows.
    /// None if it would be unreasonably large.
    pub(crate) fn draft(&self, ranges: &[Range<usize>]) -> Option<Arc<Sample>> {
        let len = self.frames();
        if len == 0 || len > 64 * 1024 * 1024 {
            return None;
        }
        let mut frames = Vec::with_capacity(ranges.iter().map(Range::len).sum());
        for range in ranges {
            let part = excerpt(
                &self.source.frames,
                self.key.reverse,
                self.source.rate,
                &self.key.map,
                range.clone(),
                self.key.pitch,
                self.key.formant,
                self.key.mode,
            )?;
            frames.extend_from_slice(&part);
        }
        Some(Sample::sparse(frames, self.source.rate))
    }
}
