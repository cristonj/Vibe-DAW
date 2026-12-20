//! Windows still owns move, resize, Snap and the system menu. Undecorated
//! winit windows retain WS_CAPTION and WS_THICKFRAME and handle WM_NCCALCSIZE
//! (including the monitor work area on maximize). Only the hit map is ours.
use eframe::egui::{Context, Pos2, Rect, ViewportCommand, pos2};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{cell::RefCell, ptr};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::{
        Dwm::DwmExtendFrameIntoClientArea,
        Gdi::{InvalidateRect, ScreenToClient},
    },
    UI::{
        Controls::MARGINS,
        HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
        Input::KeyboardAndMouse::{TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

struct Header {
    scale: f32,
    drag: Vec<Rect>,
    maximize: Rect,
    hovered: bool,
}

// The root viewport and its subclass run on the same thread. Keep only
// geometry here, never a pointer to the Rust application or a borrowed UI.
thread_local! {
    static HEADER: RefCell<Header> = const { RefCell::new(Header {
        scale: 1., drag: Vec::new(), maximize: Rect::NOTHING, hovered: false,
    }) };
}

pub(super) fn install(cc: &eframe::CreationContext<'_>) -> bool {
    if let Ok(handle) = cc.window_handle()
        && let RawWindowHandle::Win32(window) = handle.as_raw()
    {
        let hwnd = window.hwnd.get() as HWND;
        // SAFETY: eframe lends the live root HWND on its owning thread. No
        // state is passed through dwRefData. The hook detaches on destruction.
        unsafe {
            if SetWindowSubclass(hwnd, Some(frame_proc), 1, 0) != 0 {
                // A single line of composited frame keeps the native shadow.
                let margins = MARGINS {
                    cyBottomHeight: 1,
                    ..Default::default()
                };
                DwmExtendFrameIntoClientArea(hwnd, &margins);
                return true;
            }
        }
    }
    cc.egui_ctx
        .send_viewport_cmd(ViewportCommand::Decorations(true));
    false
}

pub(super) fn update(ctx: &Context, drag: &[Rect], maximize: Rect) -> bool {
    let scale = ctx.pixels_per_point();
    HEADER.with_borrow_mut(|header| {
        header.scale = scale;
        header.drag.clear();
        header.drag.extend_from_slice(drag);
        header.maximize = maximize;
        header.hovered
    })
}

impl Header {
    fn hit(&self, point: Pos2) -> u32 {
        let p = point / self.scale;
        if self.maximize.contains(p) {
            HTMAXBUTTON
        } else if self.drag.iter().any(|area| area.contains(p)) {
            HTCAPTION
        } else {
            HTCLIENT
        }
    }
}

fn edge(point: POINT, bounds: RECT, frame: i32, padding: i32) -> Option<u32> {
    let border = frame + padding;
    let left = point.x < border;
    let right = point.x >= bounds.right - border;
    // Keep the native corner targets while leaving room to drag by the
    // toolbar's upper padding, even when the transport fills the window.
    let top = point.y < if left || right { border } else { frame };
    let bottom = point.y >= bounds.bottom - border;
    match (left, right, top, bottom) {
        (true, _, true, _) => Some(HTTOPLEFT),
        (_, true, true, _) => Some(HTTOPRIGHT),
        (true, _, _, true) => Some(HTBOTTOMLEFT),
        (_, true, _, true) => Some(HTBOTTOMRIGHT),
        (true, _, _, _) => Some(HTLEFT),
        (_, true, _, _) => Some(HTRIGHT),
        (_, _, true, _) => Some(HTTOP),
        (_, _, _, true) => Some(HTBOTTOM),
        _ => None,
    }
}

fn hit_test(hwnd: HWND, lparam: LPARAM) -> u32 {
    // WM_NCHITTEST contains signed screen coordinates, including monitors
    // positioned to the left of or above the primary monitor.
    let mut pt = POINT {
        x: lparam as i16 as i32,
        y: (lparam >> 16) as i16 as i32,
    };
    let mut bounds = RECT::default();
    // SAFETY: this is the live HWND from the subclass callback. All output
    // buffers are owned by the calling thread and live through these calls.
    unsafe {
        if ScreenToClient(hwnd, &mut pt) == 0 || GetClientRect(hwnd, &mut bounds) == 0 {
            return HTCLIENT;
        }
        if IsZoomed(hwnd) == 0 && GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_THICKFRAME != 0 {
            let dpi = GetDpiForWindow(hwnd);
            let frame = GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi);
            let padding = GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
            if let Some(hit) = edge(pt, bounds, frame, padding) {
                return hit;
            }
        }
    }
    HEADER.with_borrow(|header| header.hit(pos2(pt.x as f32, pt.y as f32)))
}

fn hover(hwnd: HWND, hovered: bool) {
    // No RefCell borrow may cross a Windows call, which can re-enter us.
    let was = HEADER.with_borrow_mut(|h| std::mem::replace(&mut h.hovered, hovered));
    if was == hovered {
        return;
    }
    // SAFETY: the event's window is live. Windows copies the tracking request.
    unsafe {
        if hovered {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_NONCLIENT | TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            TrackMouseEvent(&mut track);
        }
        InvalidateRect(hwnd, ptr::null(), 0);
    }
}

unsafe extern "system" fn frame_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    match msg {
        WM_NCHITTEST => return hit_test(hwnd, lparam) as LRESULT,
        WM_NCMOUSEMOVE => hover(hwnd, wparam as u32 == HTMAXBUTTON),
        WM_NCMOUSELEAVE | WM_SIZE | WM_CANCELMODE => hover(hwnd, false),
        WM_NCDESTROY => {
            // SAFETY: remove exactly the subclass installed on this window.
            unsafe { RemoveWindowSubclass(hwnd, Some(frame_proc), id) };
            HEADER.with_borrow_mut(|header| {
                header.drag.clear();
                header.maximize = Rect::NOTHING;
                header.hovered = false;
            });
        }
        _ => {}
    }
    // SAFETY: forward the original message unmodified. This preserves the
    // OS's caption behavior and winit's CloseRequested/unsaved-work path.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_zones_follow_toolbar_scale_and_leave_controls_in_the_client() {
        for scale in [1., 1.25, 1.5, 2.] {
            let header = Header {
                scale,
                drag: vec![Rect::from_min_max(pos2(0., 0.), pos2(200., 60.))],
                maximize: Rect::from_min_max(pos2(150., 0.), pos2(198., 60.)),
                hovered: false,
            };
            let hit = |x, y| header.hit(pos2(x, y) * scale);
            assert_eq!(hit(88., 52.), HTCAPTION);
            assert_eq!(hit(160., 30.), HTMAXBUTTON);
            assert_eq!(hit(220., 25.), HTCLIENT);
            assert_eq!(hit(100., 61.), HTCLIENT);
        }
    }

    #[test]
    fn resize_band_excludes_the_first_interior_pixel() {
        let bounds = RECT {
            right: 1200,
            bottom: 840,
            ..Default::default()
        };
        let hit = |x, y| edge(POINT { x, y }, bounds, 4, 4);
        assert_eq!(hit(7, 7), Some(HTTOPLEFT));
        assert_eq!(hit(8, 3), Some(HTTOP));
        assert_eq!(hit(8, 4), None);
        assert_eq!(hit(1192, 7), Some(HTTOPRIGHT));
        assert_eq!(hit(1192, 8), Some(HTRIGHT));
        assert_eq!(hit(1192, 832), Some(HTBOTTOMRIGHT));
        assert_eq!(hit(1191, 832), Some(HTBOTTOM));
        assert_eq!(hit(7, 832), Some(HTBOTTOMLEFT));
        assert_eq!(hit(7, 831), Some(HTLEFT));
        assert_eq!(hit(8, 8), None);
        assert_eq!(hit(1191, 831), None);
    }
}
