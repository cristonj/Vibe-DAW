//! Ask Linux to run the audio threads ahead of ordinary work. They stay in the
//! ordinary scheduling class, so a heavy song can never freeze the computer.
use zbus::blocking::Connection;

/// The level that the usual sound servers ask for.
const NICE: i32 = -11;
const KIT: &str = "org.freedesktop.RealtimeKit1";

/// For the calling thread, until it ends. A system that declines changes nothing.
pub(super) fn playback() {
    // SAFETY: Only reads the number of this thread.
    let thread = unsafe { libc::gettid() };
    // SAFETY: Changes the priority of this thread alone, or returns an error.
    if unsafe { libc::setpriority(libc::PRIO_PROCESS, thread as libc::id_t, NICE) } == 0 {
        return;
    }
    // Most accounts have to ask the desktop, whose answer the sound cannot wait for.
    let _ = std::thread::Builder::new()
        .name("vibe-priority".into())
        .spawn(move || {
            if let Ok(bus) = Connection::system() {
                let _ = bus.call_method(
                    Some(KIT),
                    "/org/freedesktop/RealtimeKit1",
                    Some(KIT),
                    "MakeThreadHighPriority",
                    &(thread as u64, NICE),
                );
            }
        });
}
