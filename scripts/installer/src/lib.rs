//! Vibe's setup window, loaded by Windows Installer from the MSI's
//! MsiEmbeddedUI table. Windows Installer still does all the work: files,
//! shortcuts, updates, rollback and uninstall. This only asks and reports.
#![cfg(windows)]

mod progress;
mod window;

use progress::Progress;
use std::ptr::null;
use std::sync::Mutex;
use std::sync::mpsc::Receiver;
use std::time::Duration;
use window::{Button, Screen, Window};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_INSTALL_USEREXIT, ERROR_SUCCESS, HANDLE, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::ApplicationInstallationAndServicing::*;
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const PRIMARY: i32 = 1;
const SECONDARY: i32 = 2;
const CLOSED: i32 = 0;

#[derive(Clone, Copy, PartialEq)]
enum Job {
    Install,
    Update,
    Uninstall,
}

struct Setup {
    window: Window,
    job: Job,
    /// Passive installs, such as Vibe's own updates, never wait for an answer.
    quiet: bool,
    cancellable: bool,
    cancel: Receiver<i32>,
    cancelled: bool,
    progress: Progress,
    error: Option<String>,
    succeeded: bool,
    /// Where the app landed, taken from the file copy itself.
    app: Option<String>,
}

static SETUP: Mutex<Option<Setup>> = Mutex::new(None);

pub(crate) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Call a Windows Installer function that fills a string buffer.
fn text(mut fill: impl FnMut(*mut u16, *mut u32) -> u32) -> String {
    let mut buffer = vec![0u16; 2048];
    let mut length = buffer.len() as u32;
    if fill(buffer.as_mut_ptr(), &mut length) != ERROR_SUCCESS {
        return String::new();
    }
    String::from_utf16_lossy(&buffer[..(length as usize).min(buffer.len())])
}

fn property(install: MSIHANDLE, name: &str) -> String {
    let name = wide(name);
    text(|out, len| unsafe { MsiGetPropertyW(install, name.as_ptr(), out, len) })
}

fn set_property(install: MSIHANDLE, name: &str, value: &str) {
    unsafe { MsiSetPropertyW(install, wide(name).as_ptr(), wide(value).as_ptr()) };
}

fn installed_version(upgrade_code: &str) -> Option<String> {
    let mut product = [0u16; 39];
    let code = wide(upgrade_code);
    if unsafe { MsiEnumRelatedProductsW(code.as_ptr(), 0, 0, product.as_mut_ptr()) }
        != ERROR_SUCCESS
    {
        return None;
    }
    let attribute = wide("VersionString");
    Some(text(|out, len| unsafe {
        MsiGetProductInfoW(product.as_ptr(), attribute.as_ptr(), out, len)
    }))
}

fn version(text: &str) -> Vec<u32> {
    text.split('.')
        .map(|part| part.parse().unwrap_or(0))
        .collect()
}

fn working(job: Job, cancellable: bool) -> Screen {
    let (title, body) = match job {
        Job::Install => ("Installing Vibe", "This takes a few seconds."),
        Job::Update => ("Updating Vibe", "This takes a few seconds."),
        Job::Uninstall => ("Uninstalling Vibe", "This takes a few seconds."),
    };
    Screen {
        title: title.into(),
        body: body.into(),
        buttons: if cancellable {
            vec![Button::cancel("Cancel", SECONDARY)]
        } else {
            vec![]
        },
        progress: true,
        close: cancellable.then_some(SECONDARY),
        ..Screen::default()
    }
}

/// # Safety
/// Windows Installer calls this once with valid pointers before the install.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitializeEmbeddedUI(
    install: MSIHANDLE,
    _resources: *const u16,
    level: *mut u32,
) -> u32 {
    let flags = unsafe { *level } as i32;
    if flags & 0xf <= INSTALLUILEVEL_NONE {
        return ERROR_SUCCESS; // A silent install stays silent.
    }
    let full = flags & 0xf == INSTALLUILEVEL_FULL;
    let quiet = !full && flags & INSTALLUILEVEL_PROGRESSONLY != 0;
    let mut cancellable = flags & INSTALLUILEVEL_HIDECANCEL == 0;

    let new = property(install, "ProductVersion");
    let current = installed_version(&property(install, "UpgradeCode"));
    let this_installed = !property(install, "Installed").is_empty();
    let mut job = if property(install, "REMOVE") == "ALL" {
        Job::Uninstall
    } else if current.is_some() {
        Job::Update
    } else {
        Job::Install
    };

    // Without a window the install still works, just silently.
    let Some(window) = Window::open(!quiet) else {
        return ERROR_SUCCESS;
    };
    if full {
        let answer = window.ask(welcome(job, this_installed, &new, current.as_deref()));
        match (answer, job, this_installed) {
            (PRIMARY, Job::Update, true) => {
                set_property(install, "REINSTALL", "ALL");
                set_property(install, "REINSTALLMODE", "amus");
            }
            (PRIMARY, ..) => {}
            (SECONDARY, Job::Update, true) => {
                set_property(install, "REMOVE", "ALL");
                job = Job::Uninstall;
            }
            _ => {
                window.close();
                return ERROR_INSTALL_USEREXIT;
            }
        }
        cancellable = true;
    }
    let cancel = window.show(working(job, cancellable));
    *SETUP.lock().unwrap() = Some(Setup {
        window,
        job,
        quiet,
        cancellable,
        cancel,
        cancelled: false,
        progress: Progress::default(),
        error: None,
        succeeded: false,
        app: None,
    });
    unsafe { *level = (INSTALLUILEVEL_NONE | INSTALLUILEVEL_SOURCERESONLY) as u32 };
    ERROR_SUCCESS
}

fn welcome(job: Job, this_installed: bool, new: &str, current: Option<&str>) -> Screen {
    let newer = current.is_some_and(|current| version(current) > version(new));
    let (title, body, buttons, license) = match job {
        Job::Uninstall => (
            "Uninstall Vibe?".into(),
            "Your songs and settings stay on this PC.".into(),
            vec![Button::new("Uninstall", PRIMARY), Button::new("Cancel", CLOSED)],
            false,
        ),
        _ if newer => (
            "You have a newer Vibe".into(),
            format!("Version {} is installed. This installer has {new}.", current.unwrap_or_default()),
            vec![Button::new("Close", CLOSED)],
            false,
        ),
        Job::Update if this_installed => (
            "Vibe is installed".into(),
            format!("Version {new} is on this PC. Reinstall it if something isn’t working."),
            vec![Button::new("Reinstall", PRIMARY), Button::new("Uninstall", SECONDARY)],
            false,
        ),
        Job::Update if current == Some(new) => (
            "Reinstall Vibe".into(),
            format!("Version {new} is already on this PC. Your songs and settings stay in place."),
            vec![Button::new("Reinstall", PRIMARY)],
            true,
        ),
        Job::Update => (
            format!("Update to Vibe {new}"),
            format!("You have {}. Your songs and settings stay in place.", current.unwrap_or_default()),
            vec![Button::new("Update", PRIMARY)],
            true,
        ),
        Job::Install => (
            format!("Install Vibe {new}"),
            "Installs just for you, with Start menu and desktop shortcuts. By installing, you accept the MIT License."
                .into(),
            vec![Button::new("Install", PRIMARY)],
            true,
        ),
    };
    Screen {
        title,
        body,
        buttons,
        license,
        close: Some(CLOSED),
        ..Screen::default()
    }
}

/// # Safety
/// Windows Installer calls this with a valid record handle, or none. Unlike an
/// external UI handler, it gets no context argument before the message.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EmbeddedUIHandler(message: u32, record: MSIHANDLE) -> i32 {
    let mut guard = SETUP.lock().unwrap();
    let Some(setup) = guard.as_mut() else {
        return 0;
    };
    let field = |index| unsafe { MsiRecordGetInteger(record, index) };
    let kind = message as i32 & INSTALLMESSAGE_TYPEMASK;
    match kind {
        INSTALLMESSAGE_INSTALLSTART => setup.progress.product_started(),
        INSTALLMESSAGE_INSTALLEND => {
            if setup.progress.product_ended() {
                setup.succeeded = field(3) == 1;
            }
        }
        INSTALLMESSAGE_ACTIONSTART => {
            let name = text(|out, len| unsafe { MsiRecordGetStringW(record, 1, out, len) });
            if let Some(span) = setup.progress.action(&name) {
                setup.window.progress(span.from, span.to);
            }
        }
        // Copying a file reports its name and, in field 9, its folder.
        INSTALLMESSAGE_ACTIONDATA => {
            let part =
                |index| text(|out, len| unsafe { MsiRecordGetStringW(record, index, out, len) });
            if part(1) == "Vibe.exe" && part(9).ends_with('\\') {
                setup.app = Some(part(9) + "Vibe.exe");
            }
        }
        // Field 1 is 0 for a new range. Field 4 is 1 while planning.
        INSTALLMESSAGE_PROGRESS => {
            if field(1) == 0 && field(2) > 0 {
                setup.progress.range_started(field(4) == 1);
            }
        }
        INSTALLMESSAGE_RMFILESINUSE | INSTALLMESSAGE_FILESINUSE => {
            return files_in_use(setup, record);
        }
        INSTALLMESSAGE_FATALEXIT
        | INSTALLMESSAGE_ERROR
        | INSTALLMESSAGE_WARNING
        | INSTALLMESSAGE_USER
        | INSTALLMESSAGE_OUTOFDISKSPACE => {
            let words = text(|out, len| unsafe { MsiFormatRecordW(0, record, out, len) });
            return report(setup, words.trim(), message);
        }
        _ => return 0,
    }
    if setup.cancellable && setup.cancel.try_recv().is_ok() {
        setup.cancelled = true;
    }
    if setup.cancelled { IDCANCEL } else { IDOK }
}

/// Ask something in the middle of the job, then return to the bar.
fn interrupt(setup: &mut Setup, screen: Screen) -> i32 {
    let answer = setup.window.ask(screen);
    if answer == IDCANCEL || answer == IDABORT {
        setup.cancelled = true;
    }
    setup.cancel = setup.window.show(working(setup.job, setup.cancellable));
    answer
}

/// Hold the page until the apps Windows named have exited, then carry on.
/// Windows Installer's own retry asks twice and takes half a minute.
fn files_in_use(setup: &mut Setup, record: MSIHANDLE) -> i32 {
    if setup.quiet {
        // Never close Vibe for them. Windows finishes the swap at the next restart.
        return IDIGNORE;
    }
    // The record lists names and process IDs. An open handle keeps an ID from being reused.
    let apps: Vec<HANDLE> = (1..=unsafe { MsiRecordGetFieldCount(record) })
        .filter_map(|index| {
            text(|out, len| unsafe { MsiRecordGetStringW(record, index, out, len) })
                .parse::<u32>()
                .ok()
        })
        .map(|id| unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, id) })
        .filter(|app| !app.is_null())
        .collect();
    let mut answer = IDIGNORE;
    while apps
        .iter()
        .any(|&app| unsafe { WaitForSingleObject(app, 0) } == WAIT_TIMEOUT)
    {
        let screen = Screen {
            title: "Close Vibe to continue".into(),
            body: "Save your song, close Vibe, then try again.".into(),
            buttons: vec![
                Button::new("Try again", IDRETRY),
                Button::new("Cancel", IDCANCEL),
            ],
            close: Some(IDCANCEL),
            ..Screen::default()
        };
        if interrupt(setup, screen) == IDCANCEL {
            answer = IDCANCEL;
            break;
        }
        // Give an app that is still closing a moment.
        for &app in &apps {
            unsafe { WaitForSingleObject(app, 1500) };
        }
    }
    for app in apps {
        unsafe { CloseHandle(app) };
    }
    answer
}

fn report(setup: &mut Setup, words: &str, message: u32) -> i32 {
    let buttons = match message & 0xf {
        MB_OKCANCEL => vec![
            Button::new("Continue", IDOK),
            Button::new("Cancel", IDCANCEL),
        ],
        MB_ABORTRETRYIGNORE => vec![
            Button::new("Try again", IDRETRY),
            Button::new("Skip", IDIGNORE),
            Button::new("Cancel", IDABORT),
        ],
        MB_YESNOCANCEL | MB_YESNO => vec![Button::new("Yes", IDYES), Button::new("No", IDNO)],
        MB_RETRYCANCEL => vec![
            Button::new("Try again", IDRETRY),
            Button::new("Cancel", IDCANCEL),
        ],
        _ => {
            if !words.is_empty() {
                setup.error = Some(words.into());
            }
            return IDOK;
        }
    };
    if setup.quiet {
        setup.error = Some(words.into());
        return 0;
    }
    let close = buttons.last().map(|button| button.answer);
    interrupt(
        setup,
        Screen {
            title: "Setup needs an answer".into(),
            body: words.into(),
            buttons,
            close,
            ..Screen::default()
        },
    )
}

/// # Safety
/// Windows Installer calls this once, after the install has finished.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ShutdownEmbeddedUI() -> u32 {
    let Some(setup) = SETUP.lock().unwrap().take() else {
        return 0;
    };
    if setup.succeeded {
        setup.window.progress(1.0, 1.0);
        std::thread::sleep(Duration::from_millis(300));
    }
    if !setup.quiet {
        let screen = finished(&setup);
        let opens = setup.succeeded && setup.job != Job::Uninstall;
        if setup.window.ask(screen) == PRIMARY
            && opens
            && let Some(app) = &setup.app
        {
            unsafe {
                ShellExecuteW(
                    std::ptr::null_mut(),
                    null(),
                    wide(app).as_ptr(),
                    null(),
                    null(),
                    SW_SHOWNORMAL,
                );
            }
        }
    }
    setup.window.close();
    0
}

fn finished(setup: &Setup) -> Screen {
    let close = vec![Button::new("Close", CLOSED)];
    let open = vec![
        Button::new("Open Vibe", PRIMARY),
        Button::new("Close", CLOSED),
    ];
    let (title, body, buttons) = match (setup.succeeded, setup.job) {
        (true, Job::Uninstall) => (
            "Vibe is uninstalled",
            "Your songs and settings are still on this PC.",
            close,
        ),
        (true, Job::Update) => ("Vibe is up to date", "Pick up where you left off.", open),
        (true, Job::Install) => ("Vibe is ready", "Open it and start your first song.", open),
        (false, _) if setup.cancelled => ("Setup canceled", "Nothing on this PC changed.", close),
        (false, _) => (
            "Setup didn’t finish",
            setup
                .error
                .as_deref()
                .unwrap_or("Nothing on this PC changed. Restart Windows and try again."),
            close,
        ),
    };
    Screen {
        title: title.into(),
        body: body.into(),
        buttons,
        close: Some(CLOSED),
        ..Screen::default()
    }
}
