//! Use the system's interactive scheduling classes on the two dedicated
//! workers. Core Audio owns the actual output thread and its priority.
use libc::{pthread_set_qos_class_self_np, qos_class_t};
use mach2::mach_time::{mach_absolute_time, mach_timebase_info, mach_wait_until};
use objc2::{
    rc::{Retained, autoreleasepool},
    runtime::{NSObjectProtocol, ProtocolObject},
};
use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};
use std::{sync::OnceLock, time::Duration};

/// Tell macOS that playback has a deadline even when Vibe isn't frontmost.
/// The renderer owns the activity only from start to stop/end of the track.
pub(super) struct PlaybackActivity(Retained<ProtocolObject<dyn NSObjectProtocol>>);
impl PlaybackActivity {
    pub(super) fn start() -> Self {
        autoreleasepool(|_| {
            Self(
                NSProcessInfo::processInfo().beginActivityWithOptions_reason(
                    NSActivityOptions::UserInitiatedAllowingIdleSystemSleep
                        | NSActivityOptions::LatencyCritical,
                    &NSString::from_str("Playing the Vibe arrangement"),
                ),
            )
        })
    }
}
impl Drop for PlaybackActivity {
    fn drop(&mut self) {
        // SAFETY: The value is the matching token from beginActivity above.
        // The renderer is the sole owner and ends the activity exactly once.
        autoreleasepool(|_| unsafe { NSProcessInfo::processInfo().endActivity(&self.0) });
    }
}

pub(super) fn playback() {
    // SAFETY: The priority is relative to the selected class, for this thread only.
    unsafe { pthread_set_qos_class_self_np(qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0) };
}
pub(super) fn editing() {
    // SAFETY: Same thread-local request as above, one class below the renderer.
    unsafe { pthread_set_qos_class_self_np(qos_class_t::QOS_CLASS_USER_INITIATED, 0) };
}

/// Wait without spinning when the ring is full. A coalesced sleep can last
/// longer than all the audio we have queued. Use a Mach deadline instead.
pub(super) fn wait(duration: Duration) {
    static SCALE: OnceLock<Option<mach_timebase_info>> = OnceLock::new();
    let Some(scale) = SCALE.get_or_init(|| {
        let mut t = mach_timebase_info::default();
        // SAFETY: The output pointer is valid for the synchronous call.
        let valid = unsafe { mach_timebase_info(&mut t) } == 0;
        (valid && t.numer > 0 && t.denom > 0).then_some(t)
    }) else {
        return std::thread::sleep(duration);
    };
    let ticks = (duration.as_nanos() * u128::from(scale.denom)).div_ceil(u128::from(scale.numer));
    // SAFETY: Both calls take timestamps in the system's absolute tick units.
    // If interrupted, the caller checks the ring again on the next iteration.
    unsafe { mach_wait_until(mach_absolute_time().saturating_add(ticks as u64)) };
}
