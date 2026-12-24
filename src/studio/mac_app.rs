//! What macOS asks of the program as a whole. Quitting from the menu, the Dock
//! or a log out would end it at once, before Vibe could save or finish a take,
//! so it becomes closing the window. Files opened from Finder or the Dock wait
//! here for the studio. The window library answers neither, so both answers
//! are added to its delegate.
use eframe::egui::{Context, ViewportCommand, ViewportId};
use objc2::{
    class, ffi, msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Imp, Sel},
    sel,
};
use objc2_foundation::NSString;
use std::{
    path::PathBuf,
    sync::{Mutex, OnceLock},
};

static WINDOW: OnceLock<Context> = OnceLock::new();
static FILES: Mutex<Vec<PathBuf>> = Mutex::new(vec![]);
/// `NSTerminateCancel`. The window ends the program when it has closed.
const NOT_YET: usize = 0;
/// `NSTerminateNow`
const NOW: usize = 1;
const NONE: *mut AnyObject = std::ptr::null_mut();

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {
    static NSApplicationWillFinishLaunchingNotification: *mut AnyObject;
}

extern "C-unwind" fn should_terminate(_: *mut AnyObject, _: Sel, app: *mut AnyObject) -> usize {
    // Without a window there is nothing to save, and nothing that could quit later.
    let Some(ctx) = WINDOW.get() else { return NOW };
    // Vibe may have a question first, which has to be seen.
    // SAFETY: AppKit calls this on the main thread with the application.
    unsafe {
        let hidden: bool = msg_send![app, isHidden];
        if hidden {
            let _: () = msg_send![app, unhide: NONE];
        }
    }
    ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
    NOT_YET
}

extern "C-unwind" fn open_urls(_: *mut AnyObject, _: Sel, _: *mut AnyObject, urls: *mut AnyObject) {
    let mut files = vec![];
    // SAFETY: AppKit passes an array of `NSURL`.
    unsafe {
        let count: usize = msg_send![urls, count];
        for i in 0..count {
            let url: *mut AnyObject = msg_send![urls, objectAtIndex: i];
            let local: bool = msg_send![url, isFileURL];
            let path: Option<Retained<NSString>> = msg_send![url, path];
            files.extend(path.filter(|_| local).map(|p| PathBuf::from(p.to_string())));
        }
    }
    FILES.lock().unwrap().extend(files);
    if let Some(ctx) = WINDOW.get() {
        ctx.request_repaint_of(ViewportId::ROOT);
    }
}

/// Call before the window library starts. A file that launches Vibe arrives
/// before there is a window, but after this notification.
pub(crate) fn install() {
    extern "C-unwind" fn starting(_: &AnyClass, _: Sel, _: *mut AnyObject) {
        extend_delegate();
    }
    let Some(mut class) = ClassBuilder::new(c"VibeLaunch", class!(NSObject)) else {
        return;
    };
    // SAFETY: The method takes one object, as an observer's does. A class lives
    // as long as the program, so the center never holds a dead observer.
    unsafe {
        class.add_class_method(sel!(starting:), starting as extern "C-unwind" fn(_, _, _));
        let observer = std::ptr::from_ref(class.register()).cast::<AnyObject>();
        let center: *mut AnyObject = msg_send![class!(NSNotificationCenter), defaultCenter];
        let _: () = msg_send![
            center,
            addObserver: observer,
            selector: sel!(starting:),
            name: NSApplicationWillFinishLaunchingNotification,
            object: NONE
        ];
    }
}

/// From here on quitting closes this window, and files wake it.
pub(super) fn attach(ctx: &Context) {
    let _ = WINDOW.set(ctx.clone());
    // Does nothing when the notification came, as it should have.
    extend_delegate();
}

/// Files opened from outside since the last call.
pub(super) fn files() -> Vec<PathBuf> {
    std::mem::take(&mut *FILES.lock().unwrap())
}

fn extend_delegate() {
    // SAFETY: Runs on the main thread. The methods have the signatures AppKit
    // documents and are only added where they are missing. The window library
    // keeps its delegate for as long as the program runs.
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let delegate: *mut AnyObject = msg_send![app, delegate];
        let Some(owner) = delegate.as_ref() else {
            return;
        };
        let class = std::ptr::from_ref::<AnyClass>(owner.class()).cast_mut();
        let quit: extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize =
            should_terminate;
        let open: extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject) =
            open_urls;
        let quit: Imp = std::mem::transmute(quit);
        let open: Imp = std::mem::transmute(open);
        let added = [
            ffi::class_addMethod(
                class,
                sel!(applicationShouldTerminate:),
                quit,
                c"Q@:@".as_ptr(),
            ),
            ffi::class_addMethod(class, sel!(application:openURLs:), open, c"v@:@@".as_ptr()),
        ];
        if added.into_iter().any(Bool::as_bool) {
            // AppKit looks up what a delegate can do when it is set.
            let _: () = msg_send![app, setDelegate: NONE];
            let _: () = msg_send![app, setDelegate: delegate];
        }
    }
}
