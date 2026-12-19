//! Taskbar requests run only on an explicit launch command or File menu action.
//! The installer never calls this. Windows owns the confirmation and the pin.
use eframe::egui::Context;
use std::time::{Duration, Instant};
use windows::{
    Foundation::{AsyncStatus, IAsyncOperation},
    UI::Shell::{ITaskbarManagerDesktopAppSupportStatics, TaskbarManager},
    core::{Result, factory},
};

const MANUAL: &str = "To pin Vibe, right-click its taskbar icon and choose Pin to taskbar.";
const PINNED: &str = "Vibe is pinned to the taskbar.";

pub(super) enum Pin {
    Idle,
    Foreground(Instant),
    Checking(TaskbarManager, IAsyncOperation<bool>),
    Asking(IAsyncOperation<bool>),
    Pinned,
}
impl Pin {
    pub fn new(request: bool) -> Self {
        if request {
            Self::Foreground(Instant::now())
        } else {
            Self::Idle
        }
    }
    pub fn poll(&mut self, ctx: &Context, status: &mut String) {
        if matches!(self, Self::Idle | Self::Pinned) {
            return;
        }
        let focused = ctx.input(|i| i.focused);
        match self.advance(focused) {
            Ok(Some(true)) => {
                *self = Self::Pinned;
                *status = PINNED.into();
                eprintln!("{PINNED}");
            }
            Ok(Some(false)) => {
                *self = Self::Idle;
                *status = MANUAL.into();
                eprintln!("{MANUAL}");
            }
            Err(err) => {
                *self = Self::Idle;
                *status = MANUAL.into();
                eprintln!("Taskbar unavailable ({err}). {MANUAL}");
            }
            Ok(None) => ctx.request_repaint_after(Duration::from_millis(80)),
        }
    }
    fn advance(&mut self, focused: bool) -> Result<Option<bool>> {
        match self {
            Self::Idle | Self::Pinned => return Ok(None),
            Self::Foreground(start) => {
                // The request is valid only in the foreground. Never bring a
                // background window forward or keep a prompt pending indefinitely.
                if start.elapsed() > Duration::from_secs(8) {
                    return Ok(Some(false));
                }
                if !focused || start.elapsed() < Duration::from_millis(250) {
                    return Ok(None);
                }
                factory::<TaskbarManager, ITaskbarManagerDesktopAppSupportStatics>()?;
                let manager = TaskbarManager::GetDefault()?;
                if !manager.IsSupported()? {
                    return Ok(Some(false));
                }
                let check = manager.IsCurrentAppPinnedAsync()?;
                *self = Self::Checking(manager, check);
            }
            Self::Checking(manager, check) => {
                if check.Status()? == AsyncStatus::Started {
                    return Ok(None);
                }
                if check.GetResults()? {
                    return Ok(Some(true));
                }
                if !focused || !manager.IsPinningAllowed()? {
                    return Ok(Some(false));
                }
                *self = Self::Asking(manager.RequestPinCurrentAppAsync()?);
                eprintln!("Windows taskbar confirmation requested.");
            }
            Self::Asking(result) => {
                if result.Status()? != AsyncStatus::Started {
                    return Ok(Some(result.GetResults()?));
                }
            }
        }
        Ok(None)
    }
}
