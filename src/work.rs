//! Long audio work beside the interface: how far it is, and a way to stop it.

use anyhow::{Result, anyhow, ensure};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    mpsc::{self, Receiver, TryRecvError},
};

/// Shared between a worker and the interface.
#[derive(Default)]
pub(crate) struct Progress {
    /// Thousandths. It only grows within a stage.
    done: AtomicU32,
    stop: AtomicBool,
    /// What the current stage does, when it is not the work itself.
    note: Mutex<String>,
}
impl Progress {
    pub fn set(&self, part: f64) {
        self.done
            .fetch_max((part.clamp(0., 1.) * 1000.) as u32, Relaxed);
    }
    pub fn get(&self) -> f32 {
        self.done.load(Relaxed) as f32 / 1000.
    }
    pub fn percent(&self) -> u32 {
        self.done.load(Relaxed) / 10
    }
    /// Start counting again under a note. Without one, the work itself goes on.
    pub fn stage(&self, note: &str) {
        let mut now = self.note.lock().unwrap();
        if *now != note {
            *now = note.into();
            self.done.store(0, Relaxed);
        }
    }
    pub fn note(&self) -> String {
        self.note.lock().unwrap().clone()
    }
    pub fn cancel(&self) {
        self.stop.store(true, Relaxed);
    }
    pub fn stopped(&self) -> bool {
        self.stop.load(Relaxed)
    }
    pub fn check(&self) -> Result<()> {
        ensure!(!self.stopped(), "Cancelled");
        Ok(())
    }
    /// The stretch of the bar one step of the work fills.
    pub fn part(&self, from: f64, to: f64) -> Part<'_> {
        Part {
            all: self,
            from,
            to,
        }
    }
    pub fn whole(&self) -> Part<'_> {
        self.part(0., 1.)
    }
}
#[derive(Clone, Copy)]
pub(crate) struct Part<'a> {
    all: &'a Progress,
    from: f64,
    to: f64,
}
impl Part<'_> {
    pub fn set(&self, part: f64) {
        self.all
            .set(self.from + (self.to - self.from) * part.clamp(0., 1.));
    }
    pub fn step(&self, part: f64) -> Result<()> {
        self.set(part);
        self.all.check()
    }
    /// For renders that ask whether to stop every 4,096 of `total` frames.
    pub fn frames(self, total: f64) -> impl Fn() -> bool {
        let seen = AtomicU32::new(0);
        move || {
            let n = seen.fetch_add(1, Relaxed);
            self.set(f64::from(n) * 4096. / total.max(1.));
            self.all.stopped()
        }
    }
}

pub(crate) struct Work<T> {
    pub label: String,
    pub progress: Arc<Progress>,
    rx: Receiver<Result<T>>,
}
impl<T: Send + 'static> Work<T> {
    pub fn spawn(
        label: impl Into<String>,
        work: impl FnOnce(&Progress) -> Result<T> + Send + 'static,
    ) -> Self {
        let progress = Arc::new(Progress::default());
        let (tx, rx) = mpsc::channel();
        let shared = progress.clone();
        std::thread::spawn(move || {
            let result = work(&shared);
            shared.set(1.);
            let _ = tx.send(result);
        });
        Self {
            label: label.into(),
            progress,
            rx,
        }
    }
    /// The result, once.
    pub fn poll(&self) -> Option<Result<T>> {
        match self.rx.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                Some(Err(anyhow!("{} stopped unexpectedly", self.label)))
            }
        }
    }
}

#[test]
fn progress_only_grows_and_cancel_reaches_the_work() {
    let p = Progress::default();
    let part = p.part(0.5, 1.);
    part.set(0.5);
    assert_eq!(p.percent(), 75);
    p.set(0.2);
    assert_eq!(p.percent(), 75);
    let ask = part.frames(8192.);
    assert!(!ask() && !ask());
    ask();
    assert_eq!(p.percent(), 100);
    let work = Work::spawn("Test", |p: &Progress| {
        while !p.stopped() {
            std::thread::yield_now();
        }
        p.check()
    });
    assert!(work.poll().is_none());
    work.progress.cancel();
    let result = loop {
        if let Some(result) = work.poll() {
            break result;
        }
    };
    assert_eq!(result.unwrap_err().to_string(), "Cancelled");
    let work = Work::<()>::spawn("Render", |_| panic!("expected by this test"));
    let result = loop {
        if let Some(result) = work.poll() {
            break result;
        }
    };
    assert!(result.unwrap_err().to_string().contains("unexpectedly"));
}
