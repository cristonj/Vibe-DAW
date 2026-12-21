//! A small dark window in Vibe's own type and colors.
//!
//! Text, buttons, the license and the bar are real Windows controls, so the
//! keyboard and screen readers work as usual. Only their paint is ours.
use crate::wide;
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::mem::zeroed;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Graphics::GdiPlus::*;
use windows_sys::Win32::System::LibraryLoader::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::SHCreateMemStream;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// The app's palette, from src/skin/theme.rs, and the site's button ink.
const BASE: u32 = 0x06070d;
const TRACK: u32 = 0x232739;
const BORDER: u32 = 0x33394e;
const FG: u32 = 0xf6f8ff;
const DIM: u32 = 0xaeb7d2;
const INK: u32 = 0x0b0611;
const GLAZE: [u32; 3] = [0xa567ff, 0xff3d93, 0xffa119];

static REGULAR: &[u8] = include_bytes!("../../../src/skin/inter/Inter-Regular.ttf");
static SEMIBOLD: &[u8] = include_bytes!("../../../src/skin/inter/Inter-SemiBold.ttf");
static WORDMARK: &[u8] = include_bytes!("../../../src/skin/wordmark.png");
static ICON: &[u8] = include_bytes!("../../../src/skin/vibe.ico");
const LICENSE: &str = include_str!("../../../LICENSE");
/// Rows of the wordmark atlas as top and height, one per display scale.
const MARKS: [(i32, i32); 6] = [
    (180, 53),
    (236, 60),
    (299, 67),
    (445, 80),
    (618, 93),
    (819, 105),
];
const MARK_WIDTH: i32 = 272;

// Static control styles that windows-sys leaves out.
const SS_NOPREFIX: u32 = 0x80;
const SS_EDITCONTROL: u32 = 0x2000;

// Layout at 100% scale.
const WIDTH: i32 = 480;
const HEIGHT: i32 = 316;
const MARGIN: i32 = 40;
const MARK_TOP: i32 = 36;
const TITLE_TOP: i32 = 116;
const BODY_TOP: i32 = 154;
const BAR_TOP: i32 = 196;
const BUTTON_HEIGHT: i32 = 44;
const BUTTON_TOP: i32 = HEIGHT - 32 - BUTTON_HEIGHT;

const SHOW: u32 = WM_APP + 1;
const MOVE_BAR: u32 = WM_APP + 2;
const QUIT: u32 = WM_APP + 3;
const LICENSE_LINK: i32 = 90;
const FIRST_BUTTON: i32 = 100;
const BUTTONS: i32 = 3;
const BAR_RANGE: f32 = 1000.0;

#[derive(Clone)]
pub struct Button {
    label: String,
    pub answer: i32,
    /// Keeps its screen up and shows that the request was heard.
    cancels: bool,
}

impl Button {
    pub fn new(label: &str, answer: i32) -> Self {
        Self {
            label: label.into(),
            answer,
            cancels: false,
        }
    }
    pub fn cancel(label: &str, answer: i32) -> Self {
        Self {
            cancels: true,
            ..Self::new(label, answer)
        }
    }
}

/// One page. The first button is the main action.
#[derive(Clone, Default)]
pub struct Screen {
    pub title: String,
    pub body: String,
    pub buttons: Vec<Button>,
    pub progress: bool,
    pub license: bool,
    /// The answer for Escape and the close box. None disables both.
    pub close: Option<i32>,
}

type Pending = Arc<Mutex<Option<(Screen, Sender<i32>)>>>;

/// Handle to the window, which lives on its own thread so it never freezes.
pub struct Window {
    hwnd: usize,
    pending: Pending,
    thread: JoinHandle<()>,
}

impl Window {
    pub fn open(activate: bool) -> Option<Self> {
        let pending = Pending::default();
        let shared = pending.clone();
        let (ready, opened) = channel();
        let thread = std::thread::spawn(move || run(shared, activate, ready));
        let hwnd = opened.recv().ok()?;
        Some(Self {
            hwnd,
            pending,
            thread,
        })
    }

    pub fn show(&self, screen: Screen) -> Receiver<i32> {
        let (answer, receiver) = channel();
        *self.pending.lock().unwrap() = Some((screen, answer));
        self.post(SHOW, 0, 0);
        receiver
    }

    /// Show a page and wait. A window that went away counts as closed.
    pub fn ask(&self, screen: Screen) -> i32 {
        let close = screen.close.unwrap_or_default();
        self.show(screen).recv().unwrap_or(close)
    }

    pub fn progress(&self, from: f32, to: f32) {
        self.post(
            MOVE_BAR,
            (from * BAR_RANGE) as usize,
            (to * BAR_RANGE) as isize,
        );
    }

    pub fn close(self) {
        self.post(QUIT, 0, 0);
        let _ = self.thread.join();
    }

    fn post(&self, message: u32, w: usize, l: isize) {
        unsafe { PostMessageW(self.hwnd as HWND, message, w, l) };
    }
}

struct View {
    pending: Pending,
    activate: bool,
    screen: RefCell<Screen>,
    answer: RefCell<Option<Sender<i32>>>,
    reading: Cell<bool>,
    dpi: Cell<i32>,
    fonts: Cell<[HFONT; 4]>,
    background: HBRUSH,
    mark: *mut GpBitmap,
    title: Cell<HWND>,
    body: Cell<HWND>,
    text: Cell<HWND>,
    link: Cell<HWND>,
    bar: Cell<HWND>,
    buttons: Cell<[HWND; BUTTONS as usize]>,
    hovered: Cell<HWND>,
    /// Shown position, then the span of the running action.
    at: Cell<f32>,
    from: Cell<f32>,
    to: Cell<f32>,
    button_proc: Cell<WNDPROC>,
}

const TITLE_FONT: usize = 0;
const BODY_FONT: usize = 1;
const BUTTON_FONT: usize = 2;
const SMALL_FONT: usize = 3;

thread_local! {
    static VIEW: Cell<*const View> = const { Cell::new(null()) };
}

/// The view outlives every window on this thread. See `run`.
fn view() -> Option<&'static View> {
    unsafe { VIEW.get().as_ref() }
}

fn colorref(rgb: u32) -> u32 {
    (rgb & 0xff) << 16 | rgb & 0xff00 | rgb >> 16
}
fn argb(rgb: u32) -> u32 {
    0xff00_0000 | rgb
}
/// Mix toward white, or toward black below zero.
fn shade(rgb: u32, amount: f32) -> u32 {
    let goal = if amount > 0.0 { 255.0 } else { 0.0 };
    [16, 8, 0].iter().fold(0, |out, shift| {
        let c = (rgb >> shift & 0xff) as f32;
        out | ((c + (goal - c) * amount.abs()).round() as u32) << shift
    })
}

fn module() -> HINSTANCE {
    let mut module = null_mut();
    unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            window_proc as *const () as *const u16,
            &mut module,
        )
    };
    module
}

fn run(pending: Pending, activate: bool, ready: Sender<usize>) {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let mut token = 0;
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            ..zeroed()
        };
        if GdiplusStartup(&mut token, &input, null_mut()) != 0 {
            return;
        }
        let fonts = [REGULAR, SEMIBOLD].map(|data| {
            let count = 0;
            AddFontMemResourceEx(data.as_ptr().cast(), data.len() as u32, null(), &count)
        });
        let stream = SHCreateMemStream(WORDMARK.as_ptr(), WORDMARK.len() as u32);
        let mut mark = null_mut();
        GdipCreateBitmapFromStream(stream, &mut mark);

        let view = Box::new(View {
            pending,
            activate,
            screen: RefCell::default(),
            answer: RefCell::default(),
            reading: Cell::new(false),
            dpi: Cell::new(96),
            fonts: Cell::new([null_mut(); 4]),
            background: CreateSolidBrush(colorref(BASE)),
            mark,
            title: Cell::new(null_mut()),
            body: Cell::new(null_mut()),
            text: Cell::new(null_mut()),
            link: Cell::new(null_mut()),
            bar: Cell::new(null_mut()),
            buttons: Cell::new([null_mut(); BUTTONS as usize]),
            hovered: Cell::new(null_mut()),
            at: Cell::new(0.0),
            from: Cell::new(0.0),
            to: Cell::new(0.0),
            button_proc: Cell::new(None),
        });
        VIEW.set(&*view);

        let class = wide("VibeSetup");
        let hwnd = create(&view, &class);
        if !hwnd.is_null() {
            let _ = ready.send(hwnd as usize);
            let mut message = zeroed();
            while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                if IsDialogMessageW(hwnd, &message) == 0 {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }

        // Windows Installer unloads this library, so leave nothing behind.
        VIEW.set(null());
        UnregisterClassW(class.as_ptr(), module());
        for font in view.fonts.get() {
            DeleteObject(font);
        }
        DeleteObject(view.background);
        if !mark.is_null() {
            GdipDisposeImage(mark.cast());
        }
        release(stream);
        GdiplusShutdown(token);
        for font in fonts.into_iter().filter(|font| !font.is_null()) {
            RemoveFontMemResourceEx(font);
        }
    }
}

/// IUnknown::Release is the third entry of every COM object's table.
unsafe fn release(object: *mut c_void) {
    if !object.is_null() {
        unsafe {
            let table = *(object as *const *const unsafe extern "system" fn(*mut c_void) -> u32);
            (*table.add(2))(object);
        }
    }
}

unsafe fn create(view: &View, class: &[u16]) -> HWND {
    unsafe {
        let common = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_PROGRESS_CLASS | ICC_STANDARD_CLASSES,
        };
        InitCommonControlsEx(&common);
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: module(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: view.background,
            lpszClassName: class.as_ptr(),
            ..zeroed()
        });
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let title = wide("Vibe Setup");
        let hwnd = CreateWindowExW(
            WS_EX_CONTROLPARENT,
            class.as_ptr(),
            title.as_ptr(),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            WIDTH,
            HEIGHT,
            null_mut(),
            null_mut(),
            module(),
            null(),
        );
        if hwnd.is_null() {
            return hwnd;
        }
        // Dark caption on Windows 10, and the page's own color on Windows 11.
        for (attribute, value) in [(20, 1), (35, colorref(BASE)), (36, colorref(DIM))] {
            DwmSetWindowAttribute(hwnd, attribute, (&raw const value).cast(), 4);
        }

        for (kind, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
            let size = GetSystemMetricsForDpi(metric, GetDpiForWindow(hwnd));
            SendMessageW(hwnd, WM_SETICON, kind as usize, icon(size) as isize);
        }

        let child = |class: &str, text: &str, style: u32, id: i32| {
            CreateWindowExW(
                0,
                wide(class).as_ptr(),
                wide(text).as_ptr(),
                WS_CHILD | style,
                0,
                0,
                0,
                0,
                hwnd,
                id as usize as HMENU,
                module(),
                null(),
            )
        };
        view.title
            .set(child("STATIC", "", SS_NOPREFIX | WS_VISIBLE, 0));
        view.body.set(child(
            "STATIC",
            "",
            SS_NOPREFIX | SS_EDITCONTROL | WS_VISIBLE,
            0,
        ));
        view.text.set(child(
            "EDIT",
            &license(),
            WS_VSCROLL | WS_TABSTOP | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32,
            0,
        ));
        SetWindowTheme(view.text.get(), wide("DarkMode_Explorer").as_ptr(), null());
        view.bar.set(child("msctls_progress32", "Progress", 0, 0));
        SetWindowLongPtrW(view.bar.get(), GWLP_WNDPROC, bar_proc as *const () as isize);
        SendMessageW(view.bar.get(), PBM_SETRANGE32, 0, BAR_RANGE as isize);
        let button = |text: &str, id| {
            let button = child("BUTTON", text, WS_TABSTOP | BS_OWNERDRAW as u32, id);
            let old = SetWindowLongPtrW(button, GWLP_WNDPROC, button_proc as *const () as isize);
            view.button_proc
                .set(std::mem::transmute::<isize, WNDPROC>(old));
            button
        };
        // Tab order follows creation, with the main action first.
        view.buttons
            .set(std::array::from_fn(|i| button("", FIRST_BUTTON + i as i32)));
        view.link.set(button("MIT License", LICENSE_LINK));
        // Hide the focus mark until the keyboard is used.
        SendMessageW(
            hwnd,
            WM_CHANGEUISTATE,
            (UIS_SET | UISF_HIDEFOCUS << 16) as usize,
            0,
        );

        let dpi = GetDpiForWindow(hwnd).max(96) as i32;
        let (width, height) = outer(hwnd, dpi);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..zeroed()
        };
        GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY), &mut info);
        let area = info.rcWork;
        SetWindowPos(
            hwnd,
            null_mut(),
            (area.left + area.right - width) / 2,
            (area.top + area.bottom - height) / 2,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        view.rescale(hwnd, dpi);
        hwnd
    }
}

/// The app icon's drawing for this size, or the next larger one.
unsafe fn icon(size: i32) -> HICON {
    let number = |at, len| {
        ICON[at..at + len]
            .iter()
            .rev()
            .fold(0usize, |n, &b| n << 8 | b as usize)
    };
    let entries = (0..number(4, 2)).map(|i| 6 + i * 16);
    let width = |at: usize| if ICON[at] == 0 { 256 } else { ICON[at] as i32 };
    let Some(best) = entries.min_by_key(|&at| (width(at) < size, (width(at) - size).abs())) else {
        return null_mut();
    };
    let (len, at) = (number(best + 8, 4), number(best + 12, 4));
    unsafe {
        CreateIconFromResourceEx(
            ICON[at..].as_ptr(),
            len as u32,
            1,
            0x30000,
            size,
            size,
            LR_DEFAULTCOLOR,
        )
    }
}

/// The license with its hard line breaks removed, so it wraps to the window.
fn license() -> String {
    LICENSE
        .replace('\r', "")
        .trim()
        .split("\n\n")
        .skip(1) // The page title already says which license this is.
        .map(|paragraph| paragraph.replace('\n', " "))
        .collect::<Vec<_>>()
        .join("\r\n\r\n")
}

unsafe fn outer(hwnd: HWND, dpi: i32) -> (i32, i32) {
    unsafe {
        let mut r = RECT {
            left: 0,
            top: 0,
            right: WIDTH * dpi / 96,
            bottom: HEIGHT * dpi / 96,
        };
        AdjustWindowRectExForDpi(
            &mut r,
            GetWindowLongW(hwnd, GWL_STYLE) as u32,
            0,
            GetWindowLongW(hwnd, GWL_EXSTYLE) as u32,
            dpi as u32,
        );
        (r.right - r.left, r.bottom - r.top)
    }
}

impl View {
    fn px(&self, value: i32) -> i32 {
        (value * self.dpi.get() + 48) / 96
    }

    unsafe fn rescale(&self, hwnd: HWND, dpi: i32) {
        self.dpi.set(dpi);
        let font = |size, face: &str, weight| unsafe {
            CreateFontW(
                -self.px(size),
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                CLEARTYPE_QUALITY as u32,
                0,
                wide(face).as_ptr(),
            )
        };
        let old = self.fonts.replace([
            font(24, "Inter SemiBold", 600),
            font(15, "Inter", 400),
            font(15, "Inter SemiBold", 600),
            font(13, "Inter", 400),
        ]);
        unsafe {
            self.layout(hwnd);
            for font in old {
                DeleteObject(font);
            }
        }
    }

    /// Fill the controls from the current screen and place them.
    unsafe fn layout(&self, hwnd: HWND) {
        let screen = self.screen.borrow().clone();
        let reading = self.reading.get();
        let fonts = self.fonts.get();
        let wide_text = WIDTH - 2 * MARGIN;
        let place = |child: HWND, font: usize, x: i32, y: i32, w: i32, h: i32, visible: bool| unsafe {
            SendMessageW(child, WM_SETFONT, fonts[font] as usize, 0);
            SetWindowPos(
                child,
                null_mut(),
                x,
                self.px(y),
                w,
                self.px(h),
                SWP_NOZORDER
                    | SWP_NOACTIVATE
                    | if visible {
                        SWP_SHOWWINDOW
                    } else {
                        SWP_HIDEWINDOW
                    },
            );
            InvalidateRect(child, null(), 1);
        };
        let say = |child: HWND, text: &str| unsafe { SetWindowTextW(child, wide(text).as_ptr()) };
        let (left, text) = (self.px(MARGIN), self.px(wide_text));

        say(
            self.title.get(),
            if reading {
                "MIT License"
            } else {
                &screen.title
            },
        );
        say(self.body.get(), &screen.body);
        let title_top = if reading { MARK_TOP - 4 } else { TITLE_TOP };
        place(
            self.title.get(),
            TITLE_FONT,
            left,
            title_top,
            text,
            32,
            true,
        );
        let body_height = if screen.progress {
            22
        } else {
            BUTTON_TOP - BODY_TOP - 8
        };
        place(
            self.body.get(),
            BODY_FONT,
            left,
            BODY_TOP,
            text,
            body_height,
            !reading,
        );
        place(
            self.bar.get(),
            BODY_FONT,
            left,
            BAR_TOP,
            text,
            8,
            screen.progress,
        );
        place(
            self.text.get(),
            SMALL_FONT,
            left,
            80,
            text,
            BUTTON_TOP - 80 - 16,
            reading,
        );

        // A new font brings its own side margins. Line the text up with the title.
        unsafe {
            SendMessageW(
                self.text.get(),
                EM_SETMARGINS,
                (EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize,
                0,
            )
        };

        let labels: Vec<String> = if reading {
            vec!["Back".into()]
        } else {
            screen
                .buttons
                .iter()
                .map(|button| button.label.clone())
                .collect()
        };
        let mut right = self.px(WIDTH - MARGIN);
        for (i, &button) in self.buttons.get().iter().enumerate() {
            let label = labels.get(i).map_or("", String::as_str);
            say(button, label);
            unsafe { EnableWindow(button, 1) };
            let width = (unsafe { measure(hwnd, fonts[BUTTON_FONT], label) } + self.px(44))
                .max(self.px(104));
            place(
                button,
                BUTTON_FONT,
                right - width,
                BUTTON_TOP,
                width,
                BUTTON_HEIGHT,
                i < labels.len(),
            );
            right -= width + self.px(10);
        }
        // The link's face is wider than its words, so its words meet the margin.
        let width = unsafe { measure(hwnd, fonts[SMALL_FONT], "MIT License") } + self.px(16);
        let x = left - self.px(8);
        place(
            self.link.get(),
            SMALL_FONT,
            x,
            BUTTON_TOP,
            width,
            BUTTON_HEIGHT,
            screen.license && !reading,
        );
        unsafe {
            let close = if screen.close.is_some() {
                MF_ENABLED
            } else {
                MF_GRAYED
            };
            EnableMenuItem(GetSystemMenu(hwnd, 0), SC_CLOSE, MF_BYCOMMAND | close);
            InvalidateRect(hwnd, null(), 1);
        }
    }

    unsafe fn show(&self, hwnd: HWND) {
        let Some((screen, answer)) = self.pending.lock().unwrap().take() else {
            return;
        };
        let progress = screen.progress;
        *self.screen.borrow_mut() = screen;
        *self.answer.borrow_mut() = Some(answer);
        self.reading.set(false);
        unsafe {
            self.layout(hwnd);
            if IsWindowVisible(hwnd) == 0 {
                // Unlike ShowWindow, this ignores a launcher's hidden startup state.
                let quiet = if self.activate { 0 } else { SWP_NOACTIVATE };
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW | quiet,
                );
                if self.activate {
                    SetForegroundWindow(hwnd);
                }
            }
            if GetActiveWindow() == hwnd {
                SetFocus(self.buttons.get()[0]);
            }
            if progress {
                SetTimer(hwnd, 1, 16, None);
            } else {
                KillTimer(hwnd, 1);
            }
        }
    }

    fn reply(&self, answer: i32) {
        if let Some(sender) = self.answer.borrow_mut().take() {
            let _ = sender.send(answer);
        }
    }

    unsafe fn read_license(&self, hwnd: HWND, open: bool) {
        self.reading.set(open);
        unsafe {
            self.layout(hwnd);
            SetFocus(if open {
                self.buttons.get()[0]
            } else {
                self.link.get()
            });
        }
    }

    unsafe fn press(&self, hwnd: HWND, id: i32) {
        if self.reading.get() {
            if id == FIRST_BUTTON || id == IDCANCEL {
                unsafe { self.read_license(hwnd, false) };
            }
            return;
        }
        if id == LICENSE_LINK {
            unsafe { self.read_license(hwnd, true) };
            return;
        }
        let screen = self.screen.borrow().clone();
        let answer = match id {
            IDCANCEL => screen.close,
            _ => screen
                .buttons
                .get((id - FIRST_BUTTON) as usize)
                .map(|button| button.answer),
        };
        let Some(answer) = answer else {
            return;
        };
        if let Some(i) = screen
            .buttons
            .iter()
            .position(|button| button.cancels && button.answer == answer)
        {
            unsafe {
                SetWindowTextW(self.title.get(), wide("Canceling…").as_ptr());
                SetWindowTextW(self.body.get(), wide("Putting everything back.").as_ptr());
                EnableWindow(self.buttons.get()[i], 0);
            }
        }
        self.reply(answer);
    }

    /// Glide toward the work already done, then creep through the running step.
    unsafe fn tick(&self) {
        let (at, from, to) = (self.at.get(), self.from.get(), self.to.get());
        let next = if at < from {
            at + ((from - at) * 0.18).max(0.0015)
        } else {
            at + (to - at).max(0.0) * 0.006
        };
        self.at.set(next.min(1.0));
        let position = (next * BAR_RANGE) as usize;
        unsafe {
            if position != SendMessageW(self.bar.get(), PBM_GETPOS, 0, 0) as usize {
                SendMessageW(self.bar.get(), PBM_SETPOS, position, 0);
            }
            InvalidateRect(self.bar.get(), null(), 0);
        }
    }
}

unsafe fn measure(hwnd: HWND, font: HFONT, text: &str) -> i32 {
    unsafe {
        let dc = GetDC(hwnd);
        let old = SelectObject(dc, font);
        let text = wide(text);
        let mut size = zeroed();
        GetTextExtentPoint32W(dc, text.as_ptr(), text.len() as i32 - 1, &mut size);
        SelectObject(dc, old);
        ReleaseDC(hwnd, dc);
        size.cx
    }
}

fn scaled(dpi: i32) -> (i32, i32) {
    let goal = 53 * dpi / 96;
    *MARKS
        .iter()
        .min_by_key(|(_, height)| (height - goal).abs())
        .unwrap()
}

/// Paint off screen first so nothing flickers.
unsafe fn buffered(dc: HDC, area: &RECT, paint: impl FnOnce(HDC)) {
    unsafe {
        let (w, h) = (area.right - area.left, area.bottom - area.top);
        let memory = CreateCompatibleDC(dc);
        let bitmap = CreateCompatibleBitmap(dc, w, h);
        let old = SelectObject(memory, bitmap);
        let brush = CreateSolidBrush(colorref(BASE));
        FillRect(memory, area, brush);
        paint(memory);
        BitBlt(dc, area.left, area.top, w, h, memory, 0, 0, SRCCOPY);
        DeleteObject(brush);
        SelectObject(memory, old);
        DeleteObject(bitmap);
        DeleteDC(memory);
    }
}

enum Fill {
    Flat(u32),
    /// The brand gradient across this many pixels, shifted toward white.
    Glaze(i32, f32),
}

unsafe fn rounded(
    dc: HDC,
    (x, y, w, h): (f32, f32, f32, f32),
    radius: f32,
    fill: Fill,
    edge: Option<(u32, f32)>,
) {
    unsafe {
        let (mut graphics, mut path, mut brush) = (null_mut(), null_mut(), null_mut::<GpBrush>());
        GdipCreateFromHDC(dc, &mut graphics);
        GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
        GdipSetPixelOffsetMode(graphics, PixelOffsetModeHalf);
        GdipCreatePath(FillModeAlternate, &mut path);
        let d = (radius * 2.0).min(w).min(h);
        for (cx, cy, start) in [
            (x, y, 180.0),
            (x + w - d, y, 270.0),
            (x + w - d, y + h - d, 0.0),
            (x, y + h - d, 90.0),
        ] {
            GdipAddPathArc(path, cx, cy, d, d, start, 90.0);
        }
        GdipClosePathFigure(path);
        match fill {
            Fill::Flat(color) => {
                GdipCreateSolidFill(argb(color), (&raw mut brush).cast());
            }
            Fill::Glaze(span, light) => {
                let colors = GLAZE.map(|color| argb(shade(color, light)));
                let mut line = null_mut();
                let (start, end) = (
                    Point { X: 0, Y: 0 },
                    Point {
                        X: span.max(1),
                        Y: 0,
                    },
                );
                GdipCreateLineBrushI(
                    &start,
                    &end,
                    colors[0],
                    colors[2],
                    WrapModeTileFlipX,
                    &mut line,
                );
                GdipSetLinePresetBlend(line, colors.as_ptr(), [0.0, 0.5, 1.0].as_ptr(), 3);
                brush = line.cast();
            }
        }
        GdipFillPath(graphics, brush, path);
        if let Some((color, width)) = edge {
            let mut pen = null_mut();
            GdipCreatePen1(argb(color), width, UnitPixel, &mut pen);
            GdipDrawPath(graphics, pen, path);
            GdipDeletePen(pen);
        }
        GdipDeleteBrush(brush);
        GdipDeletePath(path);
        GdipDeleteGraphics(graphics);
    }
}

unsafe fn paint_mark(view: &View, dc: HDC) {
    if view.reading.get() || view.mark.is_null() {
        return;
    }
    unsafe {
        let (top, height) = scaled(view.dpi.get());
        let goal = 53 * view.dpi.get() / 96;
        // Every listed scale has its own drawing. Only larger ones stretch it.
        let (w, h) = if goal > 106 {
            (MARK_WIDTH * goal / height, goal)
        } else {
            (MARK_WIDTH, height)
        };
        let mut graphics = null_mut();
        GdipCreateFromHDC(dc, &mut graphics);
        GdipSetInterpolationMode(graphics, InterpolationModeHighQualityBicubic);
        GdipSetPixelOffsetMode(graphics, PixelOffsetModeHalf);
        let (x, y) = (view.px(MARGIN), view.px(MARK_TOP));
        GdipDrawImageRectRectI(
            graphics,
            view.mark.cast(),
            x,
            y,
            w,
            h,
            0,
            top,
            MARK_WIDTH,
            height,
            UnitPixel,
            null(),
            0,
            null_mut(),
        );
        GdipDeleteGraphics(graphics);
    }
}

unsafe fn paint_button(view: &View, item: &DRAWITEMSTRUCT) {
    let state = item.itemState;
    let on = |flag| state & flag != 0;
    let link = item.CtlID as i32 == LICENSE_LINK;
    let primary =
        item.CtlID as i32 == FIRST_BUTTON && !view.reading.get() && !view.screen.borrow().progress;
    let hovered = view.hovered.get() == item.hwndItem;
    let focused = on(ODS_FOCUS) && !on(ODS_NOFOCUSRECT);
    let light = if on(ODS_SELECTED) {
        -0.12
    } else if hovered {
        0.14
    } else {
        0.0
    };
    let area = item.rcItem;
    let (w, h) = (area.right as f32, area.bottom as f32);
    let font = view.fonts.get()[if link { SMALL_FONT } else { BUTTON_FONT }];
    unsafe {
        buffered(item.hDC, &area, |dc| {
            let line = view.px(2) as f32;
            let radius = view.px(12) as f32;
            if !link {
                // The keyboard's focus mark sits inside the face, clear of its edge.
                let (fill, edge) = if primary {
                    (Fill::Glaze(area.right, light), None)
                } else {
                    (
                        Fill::Flat(shade(TRACK, light * 0.6)),
                        Some((shade(BORDER, light * 0.6), 1.0)),
                    )
                };
                rounded(dc, (0.5, 0.5, w - 1.0, h - 1.0), radius, fill, edge);
            }
            let ink = match (link, primary) {
                _ if on(ODS_DISABLED) => DIM,
                (true, _) if hovered || focused => FG,
                (true, _) => DIM,
                (_, true) => INK,
                _ => FG,
            };
            let mut text = [0u16; 128];
            let length = GetWindowTextW(item.hwndItem, text.as_mut_ptr(), text.len() as i32);
            let old = SelectObject(dc, font);
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, colorref(ink));
            let mut r = area;
            DrawTextW(
                dc,
                text.as_ptr(),
                length,
                &mut r,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            if focused || link {
                let mut size = zeroed();
                GetTextExtentPoint32W(dc, text.as_ptr(), length, &mut size);
                let thick = if focused { line } else { view.px(1) as f32 };
                let x = (area.right - size.cx) / 2;
                let y = (area.bottom + size.cy) / 2 + view.px(1);
                let brush = CreateSolidBrush(colorref(if focused { ink } else { BORDER }));
                FillRect(
                    dc,
                    &RECT {
                        left: x,
                        top: y,
                        right: x + size.cx,
                        bottom: y + thick as i32,
                    },
                    brush,
                );
                DeleteObject(brush);
            }
            SelectObject(dc, old);
        });
    }
}

unsafe extern "system" fn bar_proc(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match (message, view()) {
            (WM_ERASEBKGND, _) => 1,
            (WM_PAINT, Some(view)) => {
                let mut paint = zeroed();
                let dc = BeginPaint(hwnd, &mut paint);
                let mut area = zeroed();
                GetClientRect(hwnd, &mut area);
                let (width, height) = (area.right as f32, area.bottom as f32);
                buffered(dc, &area, |dc| {
                    rounded(
                        dc,
                        (0.0, 0.0, width, height),
                        height / 2.0,
                        Fill::Flat(TRACK),
                        None,
                    );
                    let done = (width * view.at.get()).max(height);
                    if view.at.get() > 0.0 {
                        rounded(
                            dc,
                            (0.0, 0.0, done, height),
                            height / 2.0,
                            Fill::Glaze(area.right, 0.0),
                            None,
                        );
                    }
                });
                EndPaint(hwnd, &paint);
                0
            }
            _ => CallWindowProcW(progress_proc(), hwnd, message, w, l),
        }
    }
}

/// The standard bar's own procedure keeps its value readable to screen readers.
fn progress_proc() -> WNDPROC {
    unsafe {
        let mut class: WNDCLASSW = zeroed();
        GetClassInfoW(null_mut(), wide("msctls_progress32").as_ptr(), &mut class);
        class.lpfnWndProc
    }
}

unsafe extern "system" fn button_proc(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let Some(view) = view() else {
            return DefWindowProcW(hwnd, message, w, l);
        };
        match message {
            WM_MOUSEMOVE if view.hovered.get() != hwnd => {
                let old = view.hovered.replace(hwnd);
                InvalidateRect(old, null(), 0);
                InvalidateRect(hwnd, null(), 0);
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut track);
            }
            WM_MOUSELEAVE if view.hovered.get() == hwnd => {
                view.hovered.set(null_mut());
                InvalidateRect(hwnd, null(), 0);
            }
            WM_SETCURSOR => {
                SetCursor(LoadCursorW(null_mut(), IDC_HAND));
                return 1;
            }
            WM_ERASEBKGND => return 1,
            _ => {}
        }
        CallWindowProcW(view.button_proc.get(), hwnd, message, w, l)
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let Some(view) = view() else {
            return DefWindowProcW(hwnd, message, w, l);
        };
        match message {
            SHOW => view.show(hwnd),
            MOVE_BAR => {
                view.from.set(view.from.get().max(w as f32 / BAR_RANGE));
                view.to.set(view.to.get().max(l as f32 / BAR_RANGE));
            }
            QUIT => {
                DestroyWindow(hwnd);
            }
            WM_TIMER => view.tick(),
            WM_COMMAND if w >> 16 == BN_CLICKED as usize => match (w & 0xffff) as i32 {
                // Enter with the license text focused lands here.
                IDOK => view.press(hwnd, FIRST_BUTTON),
                id => view.press(hwnd, id),
            },
            WM_CLOSE => view.press(hwnd, IDCANCEL),
            WM_DESTROY => {
                for kind in [ICON_SMALL, ICON_BIG] {
                    DestroyIcon(SendMessageW(hwnd, WM_SETICON, kind as usize, 0) as HICON);
                }
                PostQuitMessage(0);
            }
            // Let Enter press whichever button has the focus.
            DM_GETDEFID => {
                let id = GetDlgCtrlID(GetFocus());
                let id = if id >= LICENSE_LINK { id } else { FIRST_BUTTON };
                return (id as u32 | DC_HASDEFID << 16) as LRESULT;
            }
            WM_ACTIVATE if w & 0xffff != 0 => {
                let focus = GetFocus();
                if focus.is_null() || focus == hwnd {
                    SetFocus(view.buttons.get()[0]);
                }
            }
            WM_SETFOCUS => {
                SetFocus(view.buttons.get()[0]);
            }
            WM_CTLCOLORSTATIC => {
                let bright = l as HWND == view.title.get();
                SetTextColor(w as HDC, colorref(if bright { FG } else { DIM }));
                SetBkColor(w as HDC, colorref(BASE));
                return view.background as LRESULT;
            }
            WM_DRAWITEM => {
                paint_button(view, &*(l as *const DRAWITEMSTRUCT));
                return 1;
            }
            WM_PAINT => {
                let mut paint = zeroed();
                let dc = BeginPaint(hwnd, &mut paint);
                paint_mark(view, dc);
                EndPaint(hwnd, &paint);
            }
            WM_DPICHANGED => {
                let r = &*(l as *const RECT);
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                view.rescale(hwnd, (w & 0xffff) as i32);
            }
            _ => return DefWindowProcW(hwnd, message, w, l),
        }
        0
    }
}
