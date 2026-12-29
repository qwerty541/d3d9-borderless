//! The borderless window that covers the monitor, and the mapping between it and the game screen.
//!
//! Windows while the game is running:
//! - `root` is the top-level game window, stretched over the whole monitor;
//! - `target` is the window that the game meant to draw into (`root` itself or its child). It is as
//!   large as the monitor too, and Direct3D presents into it;
//! - `canvas` is our own child window, exactly the size of the picture. It is there only if Direct3D
//!   stretches the frames by itself: it always fills the whole window with them, and the bars would
//!   be lost.
//!
//! Meanwhile the game believes that it runs on, say, a 1024x768 screen with the origin at (0, 0).

use crate::cursor;
use crate::messages;
use crate::screen;
use crate::screen::Mode;
use crate::steam;
use std::cell::Cell;
use std::iter::successors;
use std::ptr::null;
use std::ptr::null_mut;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::RwLock;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::LPARAM;
use windows_sys::Win32::Foundation::LRESULT;
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Foundation::WPARAM;
use windows_sys::Win32::Graphics::Gdi::BLACK_BRUSH;
use windows_sys::Win32::Graphics::Gdi::FillRect;
use windows_sys::Win32::Graphics::Gdi::GetDC;
use windows_sys::Win32::Graphics::Gdi::GetMonitorInfoW;
use windows_sys::Win32::Graphics::Gdi::GetStockObject;
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::Graphics::Gdi::HMONITOR;
use windows_sys::Win32::Graphics::Gdi::InvalidateRect;
use windows_sys::Win32::Graphics::Gdi::MONITOR_DEFAULTTOPRIMARY;
use windows_sys::Win32::Graphics::Gdi::MONITORINFO;
use windows_sys::Win32::Graphics::Gdi::MonitorFromWindow;
use windows_sys::Win32::Graphics::Gdi::ReleaseDC;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::BOOL;
use windows_sys::core::w;

/// What the borderless window is in the eyes of the game
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Role {
    /// The window of a fullscreen device: Direct3D makes it as large as the screen
    Fullscreen,
    /// A window that the game itself has made as large as the screen
    Screen,
    /// A regular window with its client area at (0, 0). It is as large as the game wants it to be.
    Window,
}

#[derive(Clone, Copy)]
pub struct View {
    pub root: HWND,
    pub target: HWND,
    /// Null if there is no need for one
    pub canvas: HWND,
    /// Whether Direct3D stretches the frames by itself
    pub stretched: bool,
    /// Whether the windows have been in their places at least once
    pub arranged: bool,
    pub role: Role,
    /// The resolution that the game asked for
    pub game: (i32, i32),
    pub monitor: RECT,
    /// Where the picture is on the monitor
    pub picture: RECT,
    /// The part of the game screen that the cursor cannot leave: the whole of it, or what is
    /// between the black bars if the game draws them by itself
    pub area: RECT,
}

// An HWND is just an identifier, so it can be shared between threads
unsafe impl Send for View {}
unsafe impl Sync for View {}

static VIEW: RwLock<Option<View>> = RwLock::new(None);

/// How many more times `clean_bars` has something to do
static BARS_TO_CLEAN: AtomicU32 = AtomicU32::new(0);

/// Whether there has been a frame since the windows were arranged
static PICTURE_SHOWN: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// Whether it is this DLL that changes a window of the game now
    // It is `const` already, but clippy does not see that on this target
    #[allow(clippy::missing_const_for_thread_local)]
    static OUR_CHANGE: Cell<bool> = const { Cell::new(false) };
}

/// Whether a message is about the place, the size or the look of a window
fn is_about_look(msg: u32) -> bool {
    matches!(
        msg,
        WM_STYLECHANGING
            | WM_STYLECHANGED
            | WM_WINDOWPOSCHANGING
            | WM_WINDOWPOSCHANGED
            | WM_GETMINMAXINFO
            | WM_NCCALCSIZE
            | WM_NCPAINT
            | WM_ERASEBKGND
            | WM_SHOWWINDOW
            | WM_MOVE
            | WM_SIZE
    )
}

/// Changes a window without a message to the game. Direct3D does the same for a fullscreen device:
/// there are games that would answer with one more `Reset`, in the middle of the first one.
pub fn unnoticed<R>(change: impl FnOnce() -> R) -> R {
    let before = OUR_CHANGE.replace(true);
    let result = change();
    OUR_CHANGE.set(before);
    result
}

/// The current state. Returns a copy so that no lock is held during Windows calls: they may
/// synchronously re-enter our own window procedure.
pub fn current() -> Option<View> {
    *VIEW.read().unwrap()
}

/// Remembers that the window shows a frame now
pub fn picture_shown() {
    PICTURE_SHOWN.store(true, Relaxed);
}

/// The whole game screen in its own coordinates
pub fn whole(game: (i32, i32)) -> RECT {
    RECT {
        left: 0,
        top: 0,
        right: game.0,
        bottom: game.1,
    }
}

/// The game has drawn into this part of its screen lately. The mode is there to be sure that it has
/// not changed since.
pub fn set_area(game: (i32, i32), area: RECT) {
    let mut view = VIEW.write().unwrap();
    let Some(view) = view.as_mut().filter(|view| view.game == game) else {
        return;
    };
    if edges(&view.area) != edges(&area) {
        view.area = area;
        crate::log!(
            "the cursor stays in {}x{} at ({}, {}) of the game screen",
            area.right - area.left,
            area.bottom - area.top,
            area.left,
            area.top
        );
    }
}

/// `v * a / b`, rounded down. Games may ask for points that are far away from any screen.
pub fn scale(v: i32, a: i32, b: i32) -> i32 {
    let exact = (i64::from(v) * i64::from(a)).div_euclid(i64::from(b.max(1)));
    exact.clamp(i32::MIN.into(), i32::MAX.into()) as i32
}

/// The first pixel of the monitor that belongs to pixel `v` of the game, along one axis. The
/// picture goes from `from` to `to` on the monitor and is `size` pixels large for the game.
fn first_pixel(v: i32, from: i32, to: i32, size: i32) -> i32 {
    // The division is rounded up
    from.saturating_sub(scale(v.saturating_neg(), to - from, size))
}

impl View {
    pub fn manages(&self, hwnd: HWND) -> bool {
        hwnd == self.root || hwnd == self.target
    }

    /// The window that the frames go to
    pub fn window(&self) -> HWND {
        if self.canvas.is_null() {
            self.target
        } else {
            self.canvas
        }
    }

    pub fn monitor_size(&self) -> (i32, i32) {
        let m = self.monitor;
        (m.right - m.left, m.bottom - m.top)
    }

    /// Where the picture is in `target`
    pub fn picture_in_window(&self) -> RECT {
        let (m, p) = (self.monitor, self.picture);
        RECT {
            left: p.left - m.left,
            top: p.top - m.top,
            right: p.right - m.left,
            bottom: p.bottom - m.top,
        }
    }

    pub fn has_bars(&self) -> bool {
        edges(&self.picture) != edges(&self.monitor)
    }

    /// A point on the monitor -> a point on the game screen
    pub fn to_game(self, p: POINT) -> POINT {
        let (picture, area) = (self.picture, self.area);
        let axis =
            |v: i32, from: i32, to: i32, size| scale(v.saturating_sub(from), size, to - from);
        let x = axis(p.x, picture.left, picture.right, self.game.0);
        let y = axis(p.y, picture.top, picture.bottom, self.game.1);
        POINT {
            x: x.clamp(area.left, area.right - 1),
            y: y.clamp(area.top, area.bottom - 1),
        }
    }

    /// Where the cursor can move on the monitor
    pub fn cursor_rect(&self) -> RECT {
        let (picture, area) = (self.picture, self.area);
        let x = |v| first_pixel(v, picture.left, picture.right, self.game.0);
        let y = |v| first_pixel(v, picture.top, picture.bottom, self.game.1);
        RECT {
            left: x(area.left),
            top: y(area.top),
            right: x(area.right),
            bottom: y(area.bottom),
        }
    }

    /// A point on the game screen -> the middle of the matching area on the monitor. `to_game`
    /// leads back to exactly the same point, unless the monitor is smaller than the game screen.
    pub fn to_screen(self, p: POINT) -> POINT {
        let axis = |v: i32, from: i32, to: i32, size: i32| {
            let first = first_pixel(v, from, to, size);
            let next = first_pixel(v.saturating_add(1), from, to, size);
            first + (next.saturating_sub(first) - 1).max(0) / 2
        };
        POINT {
            x: axis(p.x, self.picture.left, self.picture.right, self.game.0),
            y: axis(p.y, self.picture.top, self.picture.bottom, self.game.1),
        }
    }

    /// Where to put the cursor when the game asks for point `p` on its screen. A cursor that is
    /// already there stays where it is: a game pixel is larger than a monitor pixel, and slow
    /// mouse movements would get lost.
    pub fn cursor_target(self, p: POINT) -> POINT {
        let mut now = POINT::default();
        unsafe { GetCursorPos(&mut now) };
        self.cursor_target_from(now, p)
    }

    pub fn cursor_target_from(self, now: POINT, p: POINT) -> POINT {
        let game = self.to_game(now);
        if (game.x, game.y) == (p.x, p.y) {
            now
        } else {
            self.to_screen(p)
        }
    }

    /// Keeps the cursor where the game expects it while the game is active
    pub fn confine_cursor(&self) {
        unsafe {
            if GetForegroundWindow() != self.root {
                return;
            }
            let (mut now, wanted) = (RECT::default(), self.cursor_rect());
            GetClipCursor(&mut now);
            let confined = edges(&now) == edges(&wanted);
            // The overlay of Steam covers the bars, too
            match steam::overlay_is_open() {
                true if confined => _ = ClipCursor(null()),
                false if !confined => _ = ClipCursor(&wanted),
                _ => {}
            }
        }
    }

    /// Paints the bars black again. Frames that were on their way to the window while it was
    /// rearranged land on them, and nothing else would ever remove that.
    pub fn clean_bars(&self) {
        let left = BARS_TO_CLEAN.load(Relaxed);
        if left == 0 {
            return;
        }
        BARS_TO_CLEAN.store(left - 1, Relaxed);
        unsafe {
            let dc = GetDC(self.target);
            paint_black(self.target, dc);
            ReleaseDC(self.target, dc);
        }
    }
}

/// Everything but the child windows, because of WS_CLIPCHILDREN
unsafe fn paint_black(hwnd: HWND, dc: HDC) {
    let mut rect = RECT::default();
    GetClientRect(hwnd, &mut rect);
    FillRect(dc, &rect, GetStockObject(BLACK_BRUSH));
}

/// The largest rectangle with the aspect ratio of the game that fits the monitor
pub fn fit(monitor: RECT, game: (i32, i32)) -> RECT {
    let (mw, mh) = (monitor.right - monitor.left, monitor.bottom - monitor.top);
    let (w, h) = if mw * game.1 > mh * game.0 {
        (mh * game.0 / game.1, mh)
    } else {
        (mw, mw * game.1 / game.0)
    };
    let left = monitor.left + (mw - w) / 2;
    let top = monitor.top + (mh - h) / 2;
    RECT {
        left,
        top,
        right: left + w,
        bottom: top + h,
    }
}

/// The window that a device draws into: its own, or the focus window if it has none
pub fn target(focus: HWND, device_window: HWND) -> HWND {
    if device_window.is_null() {
        focus
    } else {
        device_window
    }
}

/// Whether the window belongs to this process. That of the desktop does not, and a library may use it for
/// a device that has nothing to do with the picture.
fn is_ours(hwnd: HWND) -> bool {
    let mut process = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut process);
        process == GetCurrentProcessId()
    }
}

/// Whether the window is not hidden, nor any window around it
pub fn is_visible(hwnd: HWND) -> bool {
    unsafe { IsWindowVisible(hwnd) != 0 }
}

/// Whether the first window lies over the second one, so that nobody can see the picture in there
pub fn is_in_front(first: HWND, second: HWND) -> bool {
    let above = |hwnd: &HWND| {
        let next = unsafe { GetWindow(*hwnd, GW_HWNDPREV) };
        (!next.is_null()).then_some(next)
    };
    let [first_root, second_root] =
        [first, second].map(|hwnd| unsafe { GetAncestor(hwnd, GA_ROOT) });
    let is_above = if first_root == second_root {
        unsafe { IsChild(second, first) != 0 }
    } else {
        // The order may change at any time, and there would be no end if it became a circle
        let windows = successors(above(&second_root), above).take(1000);
        windows.into_iter().any(|hwnd| hwnd == first_root)
    };
    is_above && is_visible(first)
}

/// The real size of the client area
pub fn client_size(hwnd: HWND) -> (i32, i32) {
    let mut rect = RECT::default();
    unsafe { GetClientRect(hwnd, &mut rect) };
    (rect.right, rect.bottom)
}

/// The monitor of a device, or that of its window if the first one is gone. Windows gives out new
/// handles when a monitor is plugged in again, for example.
pub fn monitor_of_device(known: HMONITOR, hwnd: HWND) -> HMONITOR {
    if monitor_rect(known).is_some() {
        known
    } else {
        unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY) }
    }
}

/// Where the monitor is
pub fn monitor_rect(monitor: HMONITOR) -> Option<RECT> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let ok = unsafe { GetMonitorInfoW(monitor, &mut info) } != 0;
    ok.then_some(info.rcMonitor)
}

/// Makes the game window borderless, whether it has been so before or not. With `stretched`, Direct3D
/// is going to stretch the frames by itself.
pub unsafe fn enter(
    target: HWND,
    monitor: HMONITOR,
    game: (i32, i32),
    role: Role,
    stretched: bool,
) -> Option<View> {
    if !is_ours(target) {
        return None;
    }
    let root = GetAncestor(target, GA_ROOT);
    for hwnd in [root, target] {
        subclass(hwnd);
    }
    screen::restore_desktop_mode();

    let monitor = monitor_rect(monitor)?;
    let before = current().filter(|view| view.target == target);
    let mut view = View {
        root,
        target,
        canvas: before.map_or(null_mut(), |view| view.canvas),
        stretched,
        arranged: before.is_some_and(|view| view.arranged),
        role,
        game,
        monitor,
        picture: fit(monitor, game),
        area: whole(game),
    };
    // Such a game does not need another back buffer than its own, at least for now
    view.stretched |= view.monitor_size() == game;
    *VIEW.write().unwrap() = Some(view);

    for hwnd in [root, target] {
        update(hwnd, |s| {
            s.place = Place::default();
            if role == Role::Fullscreen {
                // Direct3D resizes the window of such a device without a word to the game
                s.told = game;
            }
        });
    }
    if !ask(root, Request::Arrange) {
        crate::log!("window {root:p} does not respond");
        forget_view();
        return None;
    }
    let view = current()?;
    let p = view.picture;
    crate::log!(
        "windows: root={root:p} target={target:p}{}, picture {}x{} at ({}, {})",
        if root == target {
            " (same window)"
        } else {
            " (child)"
        },
        p.right - p.left,
        p.bottom - p.top,
        p.left,
        p.top
    );
    Some(view)
}

/// What the window procedure can be asked for
#[derive(Clone, Copy)]
enum Request {
    /// To put the windows into their places for the current view
    Arrange,
    /// To make a regular window out of the borderless one
    GiveBack,
}

/// Windows should be rearranged by the thread that created them, so ask the window procedure to do
/// it. A thread that is busy for too long does not do it.
unsafe fn ask(root: HWND, request: Request) -> bool {
    send(root, our_message(), request as usize, 0)
}

unsafe fn send(root: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> bool {
    let (flags, timeout) = (SMTO_NORMAL, 3000);
    SendMessageTimeoutW(root, message, wp, lp, flags, timeout, null_mut()) != 0
}

/// Gives the picture another size
unsafe fn resize(mut view: View, game: (i32, i32), role: Role) {
    view.role = role;
    view.game = game;
    view.picture = fit(view.monitor, game);
    view.area = whole(game);
    *VIEW.write().unwrap() = Some(view);
    ask(view.root, Request::Arrange);
}

/// The game has changed the display mode. Its window fills the screen, so it has a new size too.
pub unsafe fn change_mode(game: (i32, i32)) {
    let Some(view) = current().filter(|view| view.game != game) else {
        return;
    };
    resize(view, game, Role::Screen);
}

/// Windows tells every window about a new mode before the function that has changed it returns. These
/// are the windows of one thread, because others may belong to an overlay.
pub unsafe fn tell_mode(mode: (i32, i32)) {
    unsafe extern "system" fn tell(hwnd: HWND, size: LPARAM) -> BOOL {
        let colors = 32;
        send(hwnd, WM_DISPLAYCHANGE, colors, size);
        1
    }
    let thread = match current() {
        Some(view) => GetWindowThreadProcessId(view.root, null_mut()),
        None => GetCurrentThreadId(),
    };
    EnumThreadWindows(thread, Some(tell), pack(mode.0, mode.1));
}

/// The game goes on in a regular window
pub unsafe fn leave() {
    if let Some(view) = current() {
        ask(view.root, Request::GiveBack);
        forget_view();
    }
}

unsafe fn forget_view() {
    *VIEW.write().unwrap() = None;
    ClipCursor(null());
}

const FRAME: u32 = WS_CAPTION | WS_THICKFRAME | WS_SYSMENU;
const FRAME_EX: u32 = WS_EX_DLGMODALFRAME | WS_EX_CLIENTEDGE | WS_EX_STATICEDGE | WS_EX_WINDOWEDGE;
/// Everything that is different in the style of a borderless window
const OUR_STYLE: u32 = FRAME | WS_POPUP | WS_CLIPCHILDREN;

/// Runs on the thread that owns the windows, see `ask`
unsafe fn arrange(view: View) {
    let canvas = unnoticed(|| {
        arrange_windows(&view);
        arrange_canvas(&view)
    });
    if let Some(view) = VIEW.write().unwrap().as_mut() {
        view.canvas = canvas;
        view.arranged = true;
    }
    PICTURE_SHOWN.store(false, Relaxed);
    if !view.arranged && IsWindowVisible(view.root) != 0 {
        SetForegroundWindow(view.root);
    }
    if cursor::is_unwanted() {
        // Windows would ask for it only when the mouse moves
        SetCursor(null_mut());
    }
    InvalidateRect(view.root, null(), 1);
    // By the second time every frame from before is through
    BARS_TO_CLEAN.store(if canvas.is_null() { 0 } else { 2 }, Relaxed);
    view.confine_cursor();
}

unsafe fn arrange_windows(view: &View) {
    let (m, (w, h)) = (view.monitor, view.monitor_size());
    // A window that is in place already does not have to be moved, and must not look as if the game
    // were moving it
    let flags = |hwnd| {
        let place = if covers(hwnd, m) {
            SWP_NOMOVE | SWP_NOSIZE
        } else {
            0
        };
        // A hidden window is up to the game, unless the device is a fullscreen one: then Direct3D
        // shows it
        let show = if view.role == Role::Fullscreen {
            SWP_SHOWWINDOW
        } else {
            0
        };
        // The game has to know when its window gets active, so this is not the time for that
        SWP_FRAMECHANGED | SWP_NOACTIVATE | show | place
    };

    let style = GetWindowLongW(view.root, GWL_STYLE) as u32;
    let style = (style & !FRAME) | WS_POPUP | WS_CLIPCHILDREN;
    SetWindowLongW(view.root, GWL_STYLE, style as i32);
    let ex = GetWindowLongW(view.root, GWL_EXSTYLE) as u32;
    SetWindowLongW(view.root, GWL_EXSTYLE, (ex & !FRAME_EX) as i32);
    SetWindowPos(
        view.root,
        HWND_NOTOPMOST,
        m.left,
        m.top,
        w,
        h,
        flags(view.root),
    );

    let mut child = view.target;
    while child != view.root && !child.is_null() {
        let style = GetWindowLongW(child, GWL_STYLE) as u32;
        SetWindowLongW(child, GWL_STYLE, (style | WS_CLIPCHILDREN) as i32);
        SetWindowPos(child, HWND_TOP, 0, 0, w, h, flags(child));
        child = GetAncestor(child, GA_PARENT);
    }
}

/// Makes a regular window again, as Direct3D does it when a device leaves fullscreen: with the frame
/// that the game has given to it, and as large as the screen of the game has been. Runs on the
/// thread that owns the windows, see `ask`.
unsafe fn give_back(view: View) {
    let Some(window) = subclassed(view.root) else {
        return;
    };
    let now = |index| GetWindowLongW(view.root, index) as u32;
    let style = (now(GWL_STYLE) & !OUR_STYLE) | (window.wanted.0 & OUR_STYLE);
    let ex = (now(GWL_EXSTYLE) & !FRAME_EX) | (window.wanted.1 & FRAME_EX);
    let whole = window_rect(view, view.root);
    let size = (whole.right - whole.left, whole.bottom - whole.top);
    let (x, y) = window
        .place
        .corner
        .unwrap_or((view.monitor.left, view.monitor.top));
    let (w, h) = window.place.size.unwrap_or(size);
    let flags = SWP_NOZORDER | SWP_NOACTIVATE;
    unnoticed(|| {
        ShowWindow(view.canvas, SW_HIDE);
        let mut child = view.target;
        while child != view.root && !child.is_null() {
            let (w, h) = view.game;
            SetWindowPos(child, null_mut(), 0, 0, w, h, flags);
            child = GetAncestor(child, GA_PARENT);
        }
        SetWindowLongW(view.root, GWL_STYLE, style as i32);
        SetWindowLongW(view.root, GWL_EXSTYLE, ex as i32);
        SetWindowPos(view.root, null_mut(), x, y, w, h, flags | SWP_FRAMECHANGED);
    });
}

/// Puts the canvas where the picture should be. Returns null if there is no need for one.
unsafe fn arrange_canvas(view: &View) -> HWND {
    let class = w!("D3D9BorderlessCanvas");
    let old = FindWindowExW(view.target, null_mut(), class, null());
    if !view.stretched || !view.has_bars() {
        ShowWindow(old, SW_HIDE);
        return null_mut();
    }
    let place = view.picture_in_window();
    let (x, y) = (place.left, place.top);
    let (w, h) = (place.right - x, place.bottom - y);
    if old.is_null() {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(DefWindowProcW),
            lpszClassName: class,
            hbrBackground: GetStockObject(BLACK_BRUSH),
            ..Default::default()
        };
        RegisterClassW(&wc);
        CreateWindowExW(
            WS_EX_NOPARENTNOTIFY,
            class,
            null(),
            // WS_DISABLED lets mouse input through to the game window
            WS_CHILD | WS_VISIBLE | WS_DISABLED,
            x,
            y,
            w,
            h,
            view.target,
            null_mut(),
            null_mut(),
            null(),
        )
    } else {
        SetWindowPos(old, HWND_TOP, x, y, w, h, SWP_SHOWWINDOW);
        old
    }
}

unsafe fn covers(hwnd: HWND, monitor: RECT) -> bool {
    let mut rect = RECT::default();
    GetWindowRect(hwnd, &mut rect);
    edges(&rect) == edges(&monitor)
}

fn edges(r: &RECT) -> (i32, i32, i32, i32) {
    (r.left, r.top, r.right, r.bottom)
}

/// Where the game wants to have a window that is borderless now
#[derive(Clone, Copy, Default)]
struct Place {
    corner: Option<(i32, i32)>,
    size: Option<(i32, i32)>,
}

/// A window of the game with our window procedure in front of its own
#[derive(Clone, Copy)]
pub struct Subclassed {
    hwnd: usize,
    /// The original procedure, and whether it belongs to a Unicode window
    proc: WNDPROC,
    unicode: bool,
    /// The size from the last WM_SIZE
    told: (i32, i32),
    /// The style and the extended style that the game has given to the window
    wanted: (u32, u32),
    /// Where the game has moved the window meanwhile
    place: Place,
    /// The cursor that the game has given to the window class
    cursor: u32,
}

static SUBCLASSED: Mutex<Vec<Subclassed>> = Mutex::new(Vec::new());

pub fn subclassed(hwnd: HWND) -> Option<Subclassed> {
    let list = SUBCLASSED.lock().unwrap();
    list.iter().copied().find(|s| s.hwnd == hwnd as usize)
}

fn update(hwnd: HWND, change: impl Fn(&mut Subclassed)) {
    let mut list = SUBCLASSED.lock().unwrap();
    list.iter_mut()
        .filter(|s| s.hwnd == hwnd as usize)
        .for_each(change);
}

/// How far the frame of the window goes beyond its client area, in the eyes of the game
fn frame(hwnd: HWND) -> RECT {
    let mut rect = RECT::default();
    if let Some((style, ex)) = subclassed(hwnd).map(|s| s.wanted) {
        unsafe { AdjustWindowRectEx(&mut rect, style, 0, ex) };
    }
    rect
}

/// Where the window is on the screen of the game. Only a regular window has something around its
/// client area.
pub fn window_rect(view: View, hwnd: HWND) -> RECT {
    let mut rect = whole(view.game);
    if view.role == Role::Window && hwnd == view.root {
        let frame = frame(hwnd);
        rect.left += frame.left;
        rect.top += frame.top;
        rect.right += frame.right;
        rect.bottom += frame.bottom;
    }
    rect
}

/// The style of a regular window as the game has set it. What is not about the frame is `real`.
pub fn style(view: View, hwnd: HWND, real: u32) -> u32 {
    match subclassed(hwnd).filter(|_| view.role == Role::Window && hwnd == view.root) {
        Some(s) => (real & !OUR_STYLE) | (s.wanted.0 & OUR_STYLE),
        None => real,
    }
}

pub fn ex_style(view: View, hwnd: HWND, real: u32) -> u32 {
    match subclassed(hwnd).filter(|_| view.role == Role::Window && hwnd == view.root) {
        Some(s) => (real & !FRAME_EX) | (s.wanted.1 & FRAME_EX),
        None => real,
    }
}

/// The game wants its regular window to be this large, together with the frame
unsafe fn resize_window(view: View, (w, h): (i32, i32)) {
    let frame = frame(view.root);
    let game = (
        w - (frame.right - frame.left),
        h - (frame.bottom - frame.top),
    );
    if game != view.game && game.0 > 0 && game.1 > 0 {
        resize(view, game, view.role);
    }
}

/// Sends the WM_SIZE that Windows would have sent if the window had really changed its size
unsafe fn tell_size(hwnd: HWND, game: (i32, i32)) {
    if subclassed(hwnd).is_some_and(|s| s.told != game) {
        crate::log!(
            "window {hwnd:p} is {}x{} now, as far as the game knows",
            game.0,
            game.1
        );
        SendMessageW(hwnd, WM_SIZE, SIZE_RESTORED as usize, pack(game.0, game.1));
    }
}

unsafe fn subclass(hwnd: HWND) {
    if subclassed(hwnd).is_some() {
        return;
    }
    let ours = window_proc as *const () as i32;
    let unicode = IsWindowUnicode(hwnd) != 0;
    let old = if unicode {
        GetWindowLongW(hwnd, GWLP_WNDPROC)
    } else {
        GetWindowLongA(hwnd, GWLP_WNDPROC)
    };
    SUBCLASSED.lock().unwrap().push(Subclassed {
        hwnd: hwnd as usize,
        proc: std::mem::transmute::<usize, WNDPROC>(old as usize),
        unicode,
        told: client_size(hwnd),
        wanted: (
            GetWindowLongW(hwnd, GWL_STYLE) as u32,
            GetWindowLongW(hwnd, GWL_EXSTYLE) as u32,
        ),
        place: Place::default(),
        cursor: GetClassLongW(hwnd, GCL_HCURSOR),
    });
    if unicode {
        SetWindowLongW(hwnd, GWLP_WNDPROC, ours);
    } else {
        SetWindowLongA(hwnd, GWLP_WNDPROC, ours);
    }
}

/// The window procedure of the game, if ours is in front of it. ANSI and Unicode do not mix: Windows has
/// to convert the messages then.
pub fn procedure(hwnd: HWND, unicode: bool) -> Option<i32> {
    let window = subclassed(hwnd).filter(|window| window.unicode == unicode)?;
    window.proc.map(|procedure| procedure as *const () as i32)
}

/// The game puts another procedure into the place of its own. If it got in front of ours, it would find
/// the real monitor there, and if it brought back an old one, ours would be gone. Returns whether that
/// has been taken care of.
pub fn change_procedure(hwnd: HWND, unicode: bool, procedure: i32) -> bool {
    if self::procedure(hwnd, unicode).is_none() || procedure == 0 {
        return false;
    }
    let procedure = unsafe { std::mem::transmute::<i32, WNDPROC>(procedure) };
    update(hwnd, |window| window.proc = procedure);
    true
}

/// The game gives another cursor to a window class
pub unsafe fn set_class_cursor(hwnd: HWND, cursor: u32) {
    let class = |hwnd| GetClassLongW(hwnd, GCW_ATOM);
    let mut list = SUBCLASSED.lock().unwrap();
    list.iter_mut()
        .filter(|s| class(s.hwnd as HWND) == class(hwnd))
        .for_each(|s| s.cursor = cursor);
}

/// Gives the cursors of the game back to its window classes. Returns whether somebody else had
/// changed them.
pub unsafe fn put_class_cursors_back() -> bool {
    let mut changed = false;
    for s in SUBCLASSED.lock().unwrap().iter() {
        changed |= SetClassLongW(s.hwnd as HWND, GCL_HCURSOR, s.cursor as i32) != s.cursor;
    }
    changed
}

/// The message with a `Request`
fn our_message() -> u32 {
    static ID: OnceLock<u32> = OnceLock::new();
    *ID.get_or_init(|| unsafe { RegisterWindowMessageW(w!("D3D9BorderlessRequest")) })
}

/// The first few clicks are logged to show whether the coordinates are mapped correctly
static CLICKS_LOGGED: AtomicU32 = AtomicU32::new(0);

/// Undocumented: the window is being minimised or restored
const SWP_STATECHANGED: u32 = 0x8000;

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, mut lp: LPARAM) -> LRESULT {
    let Some(window) = subclassed(hwnd) else {
        return DefWindowProcW(hwnd, msg, wp, lp);
    };
    let pass = |lp| {
        if window.unicode {
            CallWindowProcW(window.proc, hwnd, msg, wp, lp)
        } else {
            CallWindowProcA(window.proc, hwnd, msg, wp, lp)
        }
    };
    if msg == WM_NCDESTROY {
        // The handle may be reused by another window, so forget it
        let result = pass(lp);
        SUBCLASSED
            .lock()
            .unwrap()
            .retain(|s| s.hwnd != hwnd as usize);
        if current().is_some_and(|view| view.manages(hwnd)) {
            forget_view();
        }
        return result;
    }
    if OUR_CHANGE.get() && is_about_look(msg) {
        return match msg {
            WM_ERASEBKGND => {
                paint_black(hwnd, wp as HDC);
                1
            }
            _ if window.unicode => DefWindowProcW(hwnd, msg, wp, lp),
            _ => DefWindowProcA(hwnd, msg, wp, lp),
        };
    }
    // The desktop gets its mode back while the game goes on believing in another one
    let is_truth = |mode: Mode| lp != pack(mode.size.0, mode.size.1);
    if msg == WM_DISPLAYCHANGE && screen::visible_mode().is_some_and(is_truth) {
        return 0;
    }
    if msg == WM_STYLECHANGING {
        let new = (*(lp as *const STYLESTRUCT)).styleNew;
        update(hwnd, |s| match wp as i32 {
            GWL_STYLE => s.wanted.0 = new,
            _ => s.wanted.1 = new,
        });
    }
    let Some(view) = current() else {
        return pass(lp);
    };
    if msg == our_message() {
        if wp == Request::Arrange as usize {
            arrange(view);
        } else {
            give_back(view);
        }
        return 1;
    }

    match msg {
        // Mouse coordinates in messages. If the overlay of Steam is behind this procedure, it needs
        // the real ones.
        WM_MOUSEFIRST..=WM_MOUSELAST if !steam::overlay_is_open() => {
            let p = messages::place_on_monitor(hwnd, msg, lp);
            let g = view.to_game(p);
            if msg == WM_LBUTTONDOWN && CLICKS_LOGGED.fetch_add(1, Relaxed) < 10 {
                crate::log!(
                    "click: monitor ({}, {}) -> game ({}, {}), the cursor of Windows is {}",
                    p.x,
                    p.y,
                    g.x,
                    g.y,
                    if cursor::is_visible() {
                        "visible"
                    } else {
                        "hidden"
                    }
                );
            }
            lp = pack(g.x, g.y);
        }
        // The cursor has moved, and Windows wants to know what it should look like here
        WM_SETCURSOR => {
            if steam::overlay_has_been_closed() {
                cursor::put_back(hwnd);
            }
            if lp as i16 as u32 == HTCLIENT && cursor::is_unwanted() {
                SetCursor(null_mut());
                return 1;
            }
        }
        // The game must see its own resolution, not the size of the monitor
        WM_SIZE if wp != SIZE_MINIMIZED as usize => {
            update(hwnd, |s| s.told = view.game);
            lp = pack(view.game.0, view.game.1);
        }
        WM_MOVE => lp = 0,
        // Attempts to move or resize the window
        WM_WINDOWPOSCHANGING => {
            let result = pass(lp);
            let pos = &mut *(lp as *mut WINDOWPOS);
            if pos.flags & SWP_STATECHANGED == 0 {
                let m = view.monitor;
                if pos.flags & SWP_NOSIZE == 0 && covers(hwnd, m) {
                    if view.role == Role::Window && hwnd == view.root {
                        resize_window(view, (pos.cx, pos.cy));
                    }
                    // Nothing is going to change, but the game expects a new size
                    tell_size(hwnd, current().unwrap_or(view).game);
                }
                update(hwnd, |s| {
                    if pos.flags & SWP_NOMOVE == 0 {
                        s.place.corner = Some((pos.x, pos.y));
                    }
                    if pos.flags & SWP_NOSIZE == 0 {
                        s.place.size = Some((pos.cx, pos.cy));
                    }
                });
                (pos.x, pos.y) = if hwnd == view.root {
                    (m.left, m.top)
                } else {
                    (0, 0)
                };
                (pos.cx, pos.cy) = (m.right - m.left, m.bottom - m.top);
            }
            return result;
        }
        // Attempts to make the window topmost, which would keep it over every other program.
        // Windows does not let the message above prevent that, so it is undone here. A game that
        // noticed it could insist, and the two of us would never come to an end.
        WM_WINDOWPOSCHANGED if hwnd == view.root => {
            let result = pass(lp);
            if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0 {
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
                unnoticed(|| SetWindowPos(hwnd, HWND_NOTOPMOST, 0, 0, 0, 0, flags));
            }
            return result;
        }
        // Attempts to bring the frame back. WS_CLIPCHILDREN keeps the black background from
        // painting over the canvas
        WM_STYLECHANGING => {
            let new = &mut (*(lp as *mut STYLESTRUCT)).styleNew;
            let is_style = wp as i32 == GWL_STYLE;
            if is_style {
                *new |= WS_CLIPCHILDREN;
            }
            if hwnd == view.root {
                *new &= if is_style { !FRAME } else { !FRAME_EX };
            }
        }
        WM_ERASEBKGND => {
            // The picture may be right in this window, and would be gone until the next frame
            let has_picture = hwnd == view.window() && PICTURE_SHOWN.load(Relaxed);
            if !has_picture {
                paint_black(hwnd, wp as HDC);
            }
            return 1;
        }
        WM_ACTIVATEAPP if wp == 0 => {
            ClipCursor(null());
        }
        _ => {}
    }
    pass(lp)
}

/// Two coordinates in one message parameter
pub fn pack(x: i32, y: i32) -> LPARAM {
    (((y as u16 as u32) << 16) | x as u16 as u32) as LPARAM
}

pub fn unpack(packed: LPARAM) -> POINT {
    POINT {
        x: packed as i16 as i32,
        y: (packed >> 16) as i16 as i32,
    }
}
