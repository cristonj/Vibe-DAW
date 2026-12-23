//! Windows still owns move, resize, Snap and the system menu. Undecorated
//! winit windows retain WS_CAPTION and WS_THICKFRAME and handle WM_NCCALCSIZE
//! (including the monitor work area on maximize).
use eframe::egui::{Context, Pos2, Rect, ViewportCommand, pos2};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{cell::RefCell, ptr};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
    Graphics::{
        Dwm::DwmExtendFrameIntoClientArea,
        Gdi::{
            GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO,
            MonitorFromPoint, ScreenToClient,
        },
    },
    UI::{
        Controls::MARGINS,
        HiDpi::{GetDpiForMonitor, GetDpiForWindow, GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI},
        Input::KeyboardAndMouse::{
            GetCapture, ReleaseCapture, SetCapture, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT,
            TrackMouseEvent,
        },
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

struct Header {
    scale: f32,
    drag: Vec<Rect>,
    /// Panels that float over the bar. Clicks there are theirs.
    over: Vec<Rect>,
    maximize: Rect,
    hovered: bool,
    pressed: bool,
    anchor: Option<DragAnchor>,
}

// The root viewport and its subclass run on the same thread. Keep only
// geometry here, never a pointer to the Rust application or a borrowed UI.
thread_local! {
    static WINDOW: std::cell::Cell<HWND> = const { std::cell::Cell::new(ptr::null_mut()) };
    static LAUNCH: std::cell::Cell<Option<Launch>> = const { std::cell::Cell::new(None) };
    static MAXIMIZE_ON_SHOW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static HEADER: RefCell<Header> = const { RefCell::new(Header {
        scale: 1., drag: Vec::new(), over: Vec::new(), maximize: Rect::NOTHING, hovered: false, pressed: false, anchor: None,
    }) };
}

#[derive(Clone, Copy)]
struct Launch {
    pointer: Option<POINT>,
    size: eframe::egui::Vec2,
}

/// Sample before graphics initialization. The pointer can move to another
/// display while the driver is starting and eframe restores its saved layout.
pub(crate) fn launch_hook() -> eframe::WindowBuilderHook {
    let mut pt = POINT::default();
    // SAFETY: the API writes a physical desktop position into our local POINT.
    let pointer = (unsafe { GetPhysicalCursorPos(&mut pt) } != 0).then_some(pt);
    Box::new(move |mut viewport| {
        // winit calls ShowWindow(SW_MAXIMIZE) even on a hidden window. Defer
        // this until eframe has actually rendered its first frame.
        let maximized = viewport.maximized.take().unwrap_or(false);
        MAXIMIZE_ON_SHOW.set(maximized);
        let size = if maximized {
            eframe::egui::vec2(1440., 900.)
        } else {
            viewport
                .inner_size
                .unwrap_or(eframe::egui::vec2(1440., 900.))
        };
        LAUNCH.set(Some(Launch { pointer, size }));
        viewport.with_inner_size(size).with_maximized(false)
    })
}

fn centered(work: RECT, size: eframe::egui::Vec2, scale: f32) -> RECT {
    let width = work.right - work.left;
    let height = work.bottom - work.top;
    let w = ((size.x * scale).round() as i32).min(width);
    let h = ((size.y * scale).round() as i32).min(height);
    let left = work.left + (width - w) / 2;
    let top = work.top + (height - h) / 2;
    RECT {
        left,
        top,
        right: left + w,
        bottom: top + h,
    }
}

/// A layout saved while minimized holds the taskbar stub's size, and
/// SetWindowPos on the hidden window does not enforce the minimum. The user's
/// real size is gone in that case, so open at the default.
fn launch_size(saved: eframe::egui::Vec2, zoom: f32) -> eframe::egui::Vec2 {
    let [x, y] = crate::MIN_WINDOW_SIZE;
    // The minimum ignores interface zoom. Allow for pixel rounding.
    if saved.x * zoom < x - 1. || saved.y * zoom < y - 1. {
        eframe::egui::vec2(1440., 900.) / zoom
    } else {
        saved
    }
}

fn place_at_launch(hwnd: HWND, zoom: f32) {
    let Some(Launch {
        pointer: Some(point),
        size,
    }) = LAUNCH.take()
    else {
        return;
    };
    // SAFETY: the root HWND is still hidden and owned by this thread. The
    // monitor and work area use physical coordinates, including negative origins.
    unsafe {
        let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if monitor.is_null() || GetMonitorInfoW(monitor, &mut info) == 0 {
            return;
        }
        let (mut x, mut y) = (0, 0);
        if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) != 0 || x == 0 {
            x = GetDpiForWindow(hwnd).max(USER_DEFAULT_SCREEN_DPI);
        }
        let rect = centered(
            info.rcWork,
            launch_size(size, zoom),
            zoom * x as f32 / USER_DEFAULT_SCREEN_DPI as f32,
        );
        SetWindowPos(
            hwnd,
            ptr::null_mut(),
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
            SWP_NOACTIVATE | SWP_NOZORDER,
        );
    }
}

pub(super) fn install(cc: &eframe::CreationContext<'_>) -> bool {
    if let Ok(handle) = cc.window_handle()
        && let RawWindowHandle::Win32(window) = handle.as_raw()
    {
        let hwnd = window.hwnd.get() as HWND;
        WINDOW.set(hwnd);
        place_at_launch(hwnd, cc.egui_ctx.zoom_factor());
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

pub(super) fn update(ctx: &Context, drag: &[Rect], maximize: Rect) -> (bool, bool) {
    let scale = ctx.pixels_per_point();
    let screen = ctx.screen_rect();
    let over: Vec<_> = ctx.memory(|m| {
        (m.areas().visible_layer_ids().into_iter())
            .filter(|layer| {
                matches!(
                    layer.order,
                    eframe::egui::Order::Middle | eframe::egui::Order::Foreground
                )
            })
            .filter_map(|layer| m.area_rect(layer.id))
            // A backdrop covers everything, and the window can still be moved.
            .filter(|r| !r.contains_rect(screen))
            .collect()
    });
    HEADER.with_borrow_mut(|header| {
        header.scale = scale;
        header.over = over;
        header.drag.clear();
        header.drag.extend_from_slice(drag);
        header.maximize = maximize;
        (header.hovered, header.pressed)
    })
}

/// Where the pointer is now, in points. A file dragged in from another program
/// reports no position of its own.
pub(super) fn pointer(ctx: &Context) -> Option<Pos2> {
    let hwnd = WINDOW.get();
    let mut at = POINT { x: 0, y: 0 };
    // SAFETY: the handle was lent on this thread and both calls check it.
    // The point is an owned output.
    let found = !hwnd.is_null()
        && unsafe { GetCursorPos(&mut at) != 0 && ScreenToClient(hwnd, &mut at) != 0 };
    found.then(|| pos2(at.x as f32, at.y as f32) / ctx.pixels_per_point())
}

/// Whether Windows, rather than the app, would take a click here.
#[cfg(test)]
pub(super) fn owns(at: Pos2) -> bool {
    HEADER.with_borrow(|h| h.hit(at * h.scale) != HTCLIENT)
}

impl Header {
    fn hit(&self, point: Pos2) -> u32 {
        let p = point / self.scale;
        if self.over.iter().any(|area| area.contains(p)) {
            HTCLIENT
        } else if self.maximize.contains(p) {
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

fn mouse_point(lparam: LPARAM) -> POINT {
    // Both screen and captured client coordinates can be negative.
    POINT {
        x: lparam as i16 as i32,
        y: (lparam >> 16) as i16 as i32,
    }
}

fn hit_test(hwnd: HWND, lparam: LPARAM) -> u32 {
    let mut pt = mouse_point(lparam);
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

fn over_maximize(lparam: LPARAM) -> bool {
    let pt = mouse_point(lparam);
    HEADER.with_borrow(|h| h.hit(pos2(pt.x as f32, pt.y as f32)) == HTMAXBUTTON)
}

// HTMAXBUTTON enables Snap Layouts, but sends the press to the non-client
// area instead of egui. Capture it until release, including drag-off and
// cancellation. Never hand half of this gesture to winit's client buttons.
fn press_maximize(hwnd: HWND) {
    // SAFETY: this window belongs to the current message thread.
    unsafe {
        SetCapture(hwnd);
        if GetCapture() == hwnd {
            HEADER.with_borrow_mut(|h| {
                h.pressed = true;
                h.hovered = true;
            });
            InvalidateRect(hwnd, ptr::null(), 0);
        }
    }
}

fn finish_maximize(hwnd: HWND, activate: bool) {
    // ReleaseCapture can synchronously send WM_CAPTURECHANGED.
    let pressed = HEADER.with_borrow_mut(|h| std::mem::take(&mut h.pressed));
    if !pressed {
        return;
    }
    HEADER.with_borrow_mut(|h| h.hovered = false);
    // SAFETY: no state borrow spans a native call. Only release our own
    // capture. Let Windows run the system command after this event returns.
    unsafe {
        if GetCapture() == hwnd {
            ReleaseCapture();
            if activate {
                let command = if IsZoomed(hwnd) != 0 {
                    SC_RESTORE
                } else {
                    SC_MAXIMIZE
                };
                PostMessageW(hwnd, WM_SYSCOMMAND, command as WPARAM, 0);
            }
        }
        InvalidateRect(hwnd, ptr::null(), 0);
    }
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

fn minimum_at(dpi: u32) -> POINT {
    let scale = f64::from(dpi) / f64::from(USER_DEFAULT_SCREEN_DPI);
    let [x, y] = crate::MIN_WINDOW_SIZE.map(|v| (f64::from(v) * scale).ceil() as i32);
    POINT { x, y }
}

fn projected_size(client: RECT, from: u32, to: u32) -> SIZE {
    let scale = f64::from(to) / f64::from(from);
    let min = minimum_at(to);
    SIZE {
        cx: ((f64::from(client.right) * scale).round() as i32).max(min.x),
        cy: ((f64::from(client.bottom) * scale).round() as i32).max(min.y),
    }
}

// Capture the grab point once in logical pixels. Windows may propose a
// different offset on each DPI transition, particularly above a lower monitor.
#[derive(Clone, Copy)]
struct DragAnchor {
    offset: POINT,
    dpi: u32,
}
impl DragAnchor {
    fn place(self, cursor: POINT, target: u32, size: SIZE) -> RECT {
        let scale = f64::from(target) / f64::from(self.dpi);
        let left = cursor.x - (f64::from(self.offset.x) * scale).round() as i32;
        let top = cursor.y - (f64::from(self.offset.y) * scale).round() as i32;
        RECT {
            left,
            top,
            right: left + size.cx,
            bottom: top + size.cy,
        }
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
        WM_SHOWWINDOW if wparam != 0 && MAXIMIZE_ON_SHOW.take() => {
            // SAFETY: post to the same live window after this show completes.
            unsafe {
                PostMessageW(hwnd, WM_SYSCOMMAND, SC_MAXIMIZE as usize, 0);
            }
        }
        WM_NCHITTEST => return hit_test(hwnd, lparam) as LRESULT,
        WM_GETMINMAXINFO if lparam != 0 => {
            // egui-winit sets a physical minimum at startup. After a monitor
            // change that can clamp the new DPI-scaled size back to the old
            // monitor's minimum. Preserve all other system tracking bounds.
            // SAFETY: Windows lends a writable MINMAXINFO for this message.
            unsafe {
                let result = DefSubclassProc(hwnd, msg, wparam, lparam);
                let dpi = GetDpiForWindow(hwnd);
                if dpi != 0 && GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_THICKFRAME != 0 {
                    (*(lparam as *mut MINMAXINFO)).ptMinTrackSize = minimum_at(dpi);
                }
                return result;
            }
        }
        WM_MOVING if lparam != 0 && HEADER.with_borrow(|h| h.anchor.is_none()) => {
            // SAFETY: WM_MOVING supplies a proposed screen rectangle for this message.
            unsafe {
                let bounds = *(lparam as *const RECT);
                let cursor = mouse_point(GetMessagePos() as LPARAM);
                let dpi = GetDpiForWindow(hwnd);
                let offset = POINT {
                    x: cursor.x - bounds.left,
                    y: cursor.y - bounds.top,
                };
                if dpi > 0
                    && IsZoomed(hwnd) == 0
                    && (0..bounds.right - bounds.left).contains(&offset.x)
                    && (0..bounds.bottom - bounds.top).contains(&offset.y)
                {
                    HEADER.with_borrow_mut(|h| h.anchor = Some(DragAnchor { offset, dpi }));
                }
            }
        }
        WM_EXITSIZEMOVE | WM_SIZING | WM_ENTERSIZEMOVE => {
            HEADER.with_borrow_mut(|h| h.anchor = None)
        }
        WM_DPICHANGED if lparam != 0 => {
            let anchor = HEADER.with_borrow(|h| h.anchor);
            let target = wparam as u16 as u32;
            // SAFETY: forward a local suggested rect synchronously. winit still
            // updates the scale and performs the only resize. Never warp the pointer.
            unsafe {
                let mut cursor = POINT::default();
                let suggested = *(lparam as *const RECT);
                let size = SIZE {
                    cx: suggested.right - suggested.left,
                    cy: suggested.bottom - suggested.top,
                };
                if let Some(anchor) = anchor
                    && target > 0
                    && size.cx > 0
                    && size.cy > 0
                    && IsZoomed(hwnd) == 0
                    && GetCursorPos(&mut cursor) != 0
                {
                    let mut anchored = anchor.place(cursor, target, size);
                    return DefSubclassProc(
                        hwnd,
                        msg,
                        wparam,
                        (&mut anchored as *mut RECT) as LPARAM,
                    );
                }
            }
        }
        WM_GETDPISCALEDSIZE if lparam != 0 && HEADER.with_borrow(|h| h.anchor.is_some()) => {
            // Give Windows the same client size winit will use for WM_DPICHANGED
            // before it anchors the proposed rectangle to the drag point. Leave
            // positioning, scale notifications and the actual resize to winit.
            let mut client = RECT::default();
            let target = wparam as u32;
            // SAFETY: Windows supplies an in/out SIZE for WM_GETDPISCALEDSIZE.
            // Our borderless window's client and outer sizes are identical.
            unsafe {
                let dpi = GetDpiForWindow(hwnd);
                let pending = *(lparam as *const SIZE);
                if dpi != 0 && target != 0 && target != dpi && IsZoomed(hwnd) == 0
                    && GetClientRect(hwnd, &mut client) != 0
                    && client.right > 0 && client.bottom > 0
                    // A pending size change may be Snap or restore, not just a move.
                    && pending.cx == client.right && pending.cy == client.bottom
                {
                    *(lparam as *mut SIZE) = projected_size(client, dpi, target);
                    return 1;
                }
            }
        }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if wparam as u32 == HTMAXBUTTON => {
            press_maximize(hwnd);
            return 0;
        }
        WM_MOUSEMOVE if HEADER.with_borrow(|h| h.pressed) => {
            hover(hwnd, over_maximize(lparam));
            return 0;
        }
        WM_LBUTTONUP | WM_NCLBUTTONUP if HEADER.with_borrow(|h| h.pressed) => {
            let inside = if msg == WM_LBUTTONUP {
                over_maximize(lparam)
            } else {
                hit_test(hwnd, lparam) == HTMAXBUTTON
            };
            finish_maximize(hwnd, inside);
            return 0;
        }
        WM_CAPTURECHANGED => finish_maximize(hwnd, false),
        WM_NCMOUSEMOVE => hover(hwnd, wparam as u32 == HTMAXBUTTON),
        WM_NCMOUSELEAVE if !HEADER.with_borrow(|h| h.pressed) => hover(hwnd, false),
        WM_SIZE => hover(hwnd, false),
        WM_CANCELMODE => {
            finish_maximize(hwnd, false);
            HEADER.with_borrow_mut(|h| h.anchor = None);
            hover(hwnd, false);
        }
        WM_NCDESTROY => {
            // SAFETY: remove exactly the subclass installed on this window.
            unsafe { RemoveWindowSubclass(hwnd, Some(frame_proc), id) };
            HEADER.with_borrow_mut(|header| {
                header.drag.clear();
                header.over.clear();
                header.maximize = Rect::NOTHING;
                header.hovered = false;
                header.pressed = false;
                header.anchor = None;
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
    fn maximize_requires_a_complete_click_and_releases_capture() {
        // Use a hidden window and inspect its queued commands without
        // dispatching them. No visible window or hardware input is required.
        // SAFETY: this test owns the window and message queue on this thread.
        unsafe {
            let hwnd = CreateWindowExW(
                0,
                windows_sys::w!("STATIC"),
                ptr::null(),
                WS_POPUP,
                0,
                0,
                400,
                160,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null(),
            );
            assert!(!hwnd.is_null());
            assert_ne!(SetWindowSubclass(hwnd, Some(frame_proc), 1, 0), 0);
            HEADER.with_borrow_mut(|h| {
                h.maximize = Rect::from_min_max(pos2(300., 0.), pos2(350., 60.));
            });
            let inside = (30 << 16) | 325;
            let press = || {
                SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTMAXBUTTON as WPARAM, inside);
                assert_eq!(GetCapture(), hwnd);
            };
            let command = || {
                let mut msg = MSG::default();
                (PeekMessageW(&mut msg, hwnd, WM_SYSCOMMAND, WM_SYSCOMMAND, PM_REMOVE) != 0)
                    .then_some(msg.wParam as u32)
            };
            press();
            assert_eq!(command(), None);
            SendMessageW(hwnd, WM_LBUTTONUP, 0, inside);
            assert_ne!(GetCapture(), hwnd);
            assert_eq!(command(), Some(SC_MAXIMIZE));
            assert_eq!(command(), None);
            press();
            SendMessageW(hwnd, WM_LBUTTONUP, 0, (30 << 16) | 0xffff);
            assert_ne!(GetCapture(), hwnd);
            assert_eq!(command(), None);
            press();
            SendMessageW(hwnd, WM_CANCELMODE, 0, 0);
            SendMessageW(hwnd, WM_LBUTTONUP, 0, inside);
            assert_ne!(GetCapture(), hwnd);
            assert_eq!(command(), None);
            press();
            ReleaseCapture();
            SendMessageW(hwnd, WM_LBUTTONUP, 0, inside);
            assert_eq!(command(), None);
            DestroyWindow(hwnd);
        }
    }

    #[test]
    fn drag_keeps_the_grab_point_across_offset_screens() {
        let anchor = DragAnchor {
            offset: POINT { x: 1255, y: 35 },
            dpi: 120,
        };
        for (x, y, dpi, dx, dy) in [
            (-210, 411, 96, 1004, 28),
            (3580, 441, 96, 1004, 28),
            (1010, 99, 120, 1255, 35),
        ] {
            let rect = anchor.place(POINT { x, y }, dpi, SIZE { cx: 1440, cy: 900 });
            assert_eq!((rect.left, rect.top), (x - dx, y - dy));
            assert_eq!(
                (rect.right - rect.left, rect.bottom - rect.top),
                (1440, 900)
            );
        }
    }

    #[test]
    fn launch_respects_work_area_and_display_scale() {
        let work = RECT {
            left: -1920,
            top: -120,
            right: 0,
            bottom: 920,
        };
        let r = centered(work, eframe::egui::vec2(1200., 720.), 1.25);
        assert_eq!((r.left, r.top, r.right, r.bottom), (-1710, -50, -210, 850));
        let r = centered(work, eframe::egui::vec2(2000., 1300.), 1.5);
        assert_eq!((r.left, r.top, r.right, r.bottom), (-1920, -120, 0, 920));
    }

    #[test]
    fn launch_replaces_a_minimized_stub_but_keeps_real_sizes() {
        use eframe::egui::vec2;
        assert_eq!(launch_size(vec2(159.2, 64.), 1.), vec2(1440., 900.));
        assert_eq!(launch_size(vec2(159.2, 64.), 1.5), vec2(960., 600.));
        assert_eq!(launch_size(vec2(1000., 64.), 1.), vec2(1440., 900.));
        for (size, zoom) in [
            (vec2(800., 620.), 1.),
            (vec2(799.6, 619.6), 1.),
            (vec2(533.3, 413.3), 1.5),
            (vec2(1200., 720.), 1.),
        ] {
            assert_eq!(launch_size(size, zoom), size);
        }
    }

    #[test]
    fn a_monitor_change_preserves_logical_size_in_both_directions() {
        let scaled = |right, bottom, from, to| {
            let client = RECT {
                right,
                bottom,
                ..Default::default()
            };
            let size = projected_size(client, from, to);
            (size.cx, size.cy)
        };
        assert_eq!(scaled(1440, 900, 96, 120), (1800, 1125));
        assert_eq!(scaled(1800, 1125, 120, 96), (1440, 900));
        let low = minimum_at(96);
        let high = minimum_at(120);
        assert_eq!(scaled(high.x, high.y, 120, 96), (low.x, low.y));
        assert_eq!(scaled(low.x, low.y, 96, 120), (high.x, high.y));
        assert_eq!(scaled(500, 400, 96, 120), (high.x, high.y));
    }

    #[test]
    fn native_zones_follow_toolbar_scale_and_leave_controls_in_the_client() {
        for scale in [1., 1.25, 1.5, 2.] {
            let mut header = Header {
                over: vec![],
                scale,
                drag: vec![Rect::from_min_max(pos2(0., 0.), pos2(200., 60.))],
                maximize: Rect::from_min_max(pos2(150., 0.), pos2(198., 60.)),
                hovered: false,
                pressed: false,
                anchor: None,
            };
            let hit = |x, y| header.hit(pos2(x, y) * scale);
            assert_eq!(hit(88., 52.), HTCAPTION);
            assert_eq!(hit(160., 30.), HTMAXBUTTON);
            assert_eq!(hit(220., 25.), HTCLIENT);
            assert_eq!(hit(100., 61.), HTCLIENT);
            header.over = vec![Rect::from_min_max(pos2(80., 0.), pos2(170., 400.))];
            let hit = |x, y| header.hit(pos2(x, y) * scale);
            assert_eq!(hit(88., 52.), HTCLIENT, "a floating panel lost its click");
            assert_eq!(hit(160., 30.), HTCLIENT);
            assert_eq!(hit(20., 30.), HTCAPTION);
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
