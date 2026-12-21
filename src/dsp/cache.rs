use super::stretch::{Prepared, interp, render};
use crate::{
    files::Sample,
    model::{Clip, Clock},
};
use std::sync::{Arc, Mutex, OnceLock, Weak, mpsc};
type Cell = Arc<OnceLock<Option<Arc<Sample>>>>;
struct Entry {
    source: Weak<Sample>,
    key: String,
    result: Cell,
    bytes: usize,
}
static CACHE: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
type Job = Box<dyn FnOnce() + Send>;
static QUEUE: OnceLock<mpsc::SyncSender<Job>> = OnceLock::new();
pub(super) fn get(s: &Arc<Sample>, c: &Clip, clock: &Clock, wait: bool) -> Option<Prepared> {
    let fallback = || super::stretch::untreated(s, c);
    let tr = &c.time;
    if !tr.active() || s.frames.is_empty() {
        return Some(fallback());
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
    let length = interp(&inv, dur);
    let offset = if markers {
        -origin
    } else {
        interp(&inv, offset)
    };
    let looped = c.loop_region.map(|l| {
        let end = interp(&inv, l.end as f64);
        (
            interp(&inv, l.start as f64),
            end,
            end - interp(&inv, (l.end - l.crossfade) as f64),
        )
    });
    let reverse = c.reverse;
    let (pitch, formant, mode) = (tr.pitch, tr.formant, tr.mode);
    let key = format!("{reverse}{pitch:?}{formant:?}{mode:?}{inv:0.9?}");
    let source = Arc::downgrade(s);
    let mut cache = if wait {
        CACHE.lock().ok()?
    } else {
        CACHE.try_lock().ok()?
    };
    let hit = cache
        .iter()
        .position(|e| e.source.ptr_eq(&source) && e.key == key);
    let fresh = hit.is_none();
    let entry = hit.map(|i| cache.remove(i)).unwrap_or_else(|| Entry {
        source,
        key,
        result: Arc::default(),
        bytes: ((length * s.rate as f64 * 8.1) as usize).min(1 << 30),
    });
    let result = entry.result.clone();
    cache.push(entry);
    while cache.len() > 1 && cache.iter().map(|e| e.bytes).sum::<usize>() > 512 << 20 {
        if let Some(i) = cache
            .iter()
            .take(cache.len() - 1)
            .position(|e| e.result.get().is_some())
        {
            cache.remove(i);
        } else {
            break;
        }
    }
    let src = s.clone();
    let work = move || {
        let reversed;
        let x = if reverse {
            reversed = src.frames.iter().rev().copied().collect::<Vec<_>>();
            &reversed
        } else {
            &src.frames
        };
        let map = inv.iter().map(|&(a, b)| (b, a)).collect::<Vec<_>>();
        render(x, src.rate, &map, length, pitch, formant, mode, &|| false)
            .filter(|v| !v.is_empty())
            .map(|v| Sample::transient(v, src.rate))
    };
    if !wait && fresh {
        let queue = QUEUE.get_or_init(|| {
            let (tx, rx) = mpsc::sync_channel::<Job>(8);
            std::thread::spawn(move || {
                for job in rx {
                    job()
                }
            });
            tx
        });
        if queue
            .try_send(Box::new(move || {
                result.get_or_init(work);
            }))
            .is_err()
        {
            cache.pop();
        }
        return None;
    }
    drop(cache);
    let sample = if wait {
        result.get_or_init(work)
    } else {
        result.get()?
    };
    Some(match sample {
        Some(sample) => Prepared {
            sample: sample.clone(),
            offset,
            reversed: reverse,
            looped,
        },
        None => fallback(),
    })
}
