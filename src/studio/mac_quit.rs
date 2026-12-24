//! Quitting from the menu, the Dock or a log out ends a Mac program at once,
//! before Vibe could save or finish a take. This turns it into closing the
//! window, which asks first when it has to.
use eframe::egui::{Context, ViewportCommand};
use objc2::{
    class, ffi, msg_send,
    runtime::{AnyClass, AnyObject, Imp, Sel},
    sel,
};
use std::sync::OnceLock;

static WINDOW: OnceLock<Context> = OnceLock::new();
/// `NSTerminateCancel`. The window ends the program when it has closed.
const NOT_YET: usize = 0;

extern "C-unwind" fn should_terminate(_: *mut AnyObject, _: Sel, _: *mut AnyObject) -> usize {
    if let Some(ctx) = WINDOW.get() {
        ctx.send_viewport_cmd(ViewportCommand::Close);
        ctx.request_repaint();
    }
    NOT_YET
}

/// Called on the main thread, once the window library has its delegate.
pub(super) fn guard(ctx: &Context) {
    if WINDOW.set(ctx.clone()).is_err() {
        return;
    }
    // SAFETY: Runs on the main thread. The method has the documented signature
    // of `applicationShouldTerminate:` and is only added when it is missing.
    // The window library keeps its delegate for as long as the program runs.
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let delegate: *mut AnyObject = msg_send![app, delegate];
        let Some(owner) = delegate.as_ref() else {
            return;
        };
        let class = std::ptr::from_ref::<AnyClass>(owner.class()).cast_mut();
        let act: extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize =
            should_terminate;
        let act: Imp = std::mem::transmute(act);
        let name = sel!(applicationShouldTerminate:);
        if ffi::class_addMethod(class, name, act, c"Q@:@".as_ptr()).as_bool() {
            // AppKit looks up what a delegate can do when it is set.
            let none: *mut AnyObject = std::ptr::null_mut();
            let _: () = msg_send![app, setDelegate: none];
            let _: () = msg_send![app, setDelegate: delegate];
        }
    }
}
