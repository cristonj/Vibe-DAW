//! Ask Linux to run the audio threads ahead of ordinary work. They stay in the
//! ordinary scheduling class, so a heavy song can never freeze the computer.
use std::{
    sync::{
        Arc,
        atomic::{AtomicI32, Ordering::*},
    },
    thread::{Builder, Thread},
    time::Duration,
};
use zbus::blocking::Connection;

/// The level that the usual sound servers ask for.
const NICE: i32 = -11;
const KIT: &str = "org.freedesktop.RealtimeKit1";
const WAITING: i32 = 0;
const DONE: i32 = -1;

/// Raises the calling thread if the account may do that by itself. Otherwise
/// returns its number.
fn raise() -> Option<i32> {
    // SAFETY: Only reads the number of this thread.
    let thread = unsafe { libc::gettid() };
    // SAFETY: Changes the priority of this thread alone, or returns an error.
    let done = unsafe { libc::setpriority(libc::PRIO_PROCESS, thread as libc::id_t, NICE) } == 0;
    (!done).then_some(thread)
}
/// Most accounts have to ask the desktop. One that declines changes nothing.
fn ask(thread: i32) {
    if let Ok(bus) = Connection::system() {
        let _ = bus.call_method(
            Some(KIT),
            "/org/freedesktop/RealtimeKit1",
            Some(KIT),
            "MakeThreadHighPriority",
            &(thread as u64, NICE),
        );
    }
}
fn helper(work: impl FnOnce() + Send + 'static) -> Option<Thread> {
    let started = Builder::new().name("vibe-priority".into()).spawn(work);
    started.ok().map(|h| h.thread().clone())
}

/// For the calling thread, until it ends. The sound cannot wait for the answer.
pub(super) fn playback() {
    if let Some(thread) = raise() {
        helper(move || ask(thread));
    }
}

/// The same for the thread of the sound device, which only shows itself in its
/// callback and must not touch the heap there. A helper stands by from before.
pub(super) struct Request {
    thread: Arc<AtomicI32>,
    helper: Option<Thread>,
    sent: bool,
}
impl Request {
    pub fn new() -> Self {
        let thread = Arc::new(AtomicI32::new(WAITING));
        let seen = thread.clone();
        let helper = helper(move || {
            loop {
                match seen.load(Acquire) {
                    WAITING => std::thread::park_timeout(Duration::from_secs(5)),
                    DONE => return,
                    thread => return ask(thread),
                }
            }
        });
        Self {
            thread,
            helper,
            sent: false,
        }
    }
    fn tell(&self, thread: i32) {
        self.thread.store(thread, Release);
        if let Some(helper) = &self.helper {
            helper.unpark();
        }
    }
    /// From the callback. Only the first call does anything.
    pub fn send(&mut self) {
        if !std::mem::replace(&mut self.sent, true) {
            self.tell(raise().unwrap_or(DONE));
        }
    }
}
impl Drop for Request {
    fn drop(&mut self) {
        // A device that never played leaves no thread behind.
        if !self.sent {
            self.tell(DONE);
        }
    }
}
