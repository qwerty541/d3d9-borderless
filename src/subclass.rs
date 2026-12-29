//! Our window procedure in front of those of the game, and what is known about its windows.
//!
//! The game hears about its own screen, and nothing about what this DLL does to its windows.

use crate::cursor;
use crate::messages;
use crate::screen;
use crate::screen::Mode;
use crate::steam;
use crate::view::Role;
use crate::view::View;
use crate::view::pack;
use crate::view::whole;
use crate::window;
use crate::window::FRAME;
use crate::window::FRAME_EX;
use crate::window::OUR_STYLE;
use crate::window::client_size;
use std::cell::Cell;
use std::ptr::null;
use std::ptr::null_mut;
use std::sync::Mutex;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::LPARAM;
use windows_sys::Win32::Foundation::LRESULT;
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Foundation::WPARAM;
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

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

/// Where the game wants to have a window that is borderless now
#[derive(Clone, Copy, Default)]
pub struct Place {
    pub corner: Option<(i32, i32)>,
    pub size: Option<(i32, i32)>,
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
    pub place: Place,
    /// The cursor that the game has given to the window class
    cursor: u32,
}

impl Subclassed {
    /// The style as the game has set it. What is not about the frame is `real`.
    pub fn style(&self, real: u32) -> u32 {
        (real & !OUR_STYLE) | (self.wanted.0 & OUR_STYLE)
    }

    pub fn ex_style(&self, real: u32) -> u32 {
        (real & !FRAME_EX) | (self.wanted.1 & FRAME_EX)
    }

    /// How far the frame goes beyond the client area, in the eyes of the game
    fn frame(&self) -> RECT {
        let mut rect = RECT::default();
        let (style, ex_style) = self.wanted;
        unsafe { AdjustWindowRectEx(&mut rect, style, 0, ex_style) };
        rect
    }

    /// Hands the message over to the window procedure of the game
    unsafe fn pass(&self, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        let hwnd = self.hwnd as HWND;
        if self.unicode {
            CallWindowProcW(self.proc, hwnd, msg, wp, lp)
        } else {
            CallWindowProcA(self.proc, hwnd, msg, wp, lp)
        }
    }

    /// Lets Windows do with the message what it does by default. The game does not hear of it.
    unsafe fn pass_to_windows(&self, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        let hwnd = self.hwnd as HWND;
        if self.unicode {
            DefWindowProcW(hwnd, msg, wp, lp)
        } else {
            DefWindowProcA(hwnd, msg, wp, lp)
        }
    }
}

static SUBCLASSED: Mutex<Vec<Subclassed>> = Mutex::new(Vec::new());

pub fn find(hwnd: HWND) -> Option<Subclassed> {
    let list = SUBCLASSED.lock().unwrap();
    list.iter().copied().find(|s| s.hwnd == hwnd as usize)
}

fn update(hwnd: HWND, change: impl Fn(&mut Subclassed)) {
    let mut list = SUBCLASSED.lock().unwrap();
    list.iter_mut()
        .filter(|s| s.hwnd == hwnd as usize)
        .for_each(change);
}

/// From now on the window covers the monitor for a device. Where the game has moved it before does not
/// count any more.
pub fn taken_by_a_device(hwnd: HWND, role: Role, game: (i32, i32)) {
    update(hwnd, |s| {
        s.place = Place::default();
        if role == Role::Fullscreen {
            // Direct3D resizes the window of such a device without a word to the game
            s.told = game;
        }
    });
}

/// The window, if it is a regular one for the game, with a frame that is not there in fact
pub fn with_a_frame(view: View, hwnd: HWND) -> Option<Subclassed> {
    find(hwnd).filter(|_| view.role == Role::Window && hwnd == view.root)
}

/// Where the window is on the screen of the game. Only a regular window has something around its
/// client area.
pub fn window_rect(view: View, hwnd: HWND) -> RECT {
    let mut rect = whole(view.game);
    if let Some(window) = with_a_frame(view, hwnd) {
        let frame = window.frame();
        rect.left += frame.left;
        rect.top += frame.top;
        rect.right += frame.right;
        rect.bottom += frame.bottom;
    }
    rect
}

/// Sends the WM_SIZE that Windows would have sent if the window had really changed its size
unsafe fn tell_size(hwnd: HWND, game: (i32, i32)) {
    if find(hwnd).is_some_and(|s| s.told != game) {
        crate::log!(
            "window {hwnd:p} is {}x{} now, as far as the game knows",
            game.0,
            game.1
        );
        SendMessageW(hwnd, WM_SIZE, SIZE_RESTORED as usize, pack(game.0, game.1));
    }
}

/// Puts our window procedure in front of that of the game, if it is not there yet
pub unsafe fn install(hwnd: HWND) {
    if find(hwnd).is_some() {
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
    let window = find(hwnd).filter(|window| window.unicode == unicode)?;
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

/// The first few clicks are logged to show whether the coordinates are mapped correctly
fn log_click(on_monitor: POINT, in_game: POINT) {
    static LOGGED: AtomicU32 = AtomicU32::new(0);
    if LOGGED.fetch_add(1, Relaxed) < 10 {
        crate::log!(
            "click: monitor ({}, {}) -> game ({}, {}), the cursor of Windows is {}",
            on_monitor.x,
            on_monitor.y,
            in_game.x,
            in_game.y,
            if cursor::is_visible() {
                "visible"
            } else {
                "hidden"
            }
        );
    }
}

/// Undocumented: the window is being minimised or restored
const SWP_STATECHANGED: u32 = 0x8000;

/// The game wants to move or to resize a window that covers the monitor. It stays where it is, but the
/// game gets the size that it expects, and a regular window will need its place later.
unsafe fn keep_in_place(view: View, hwnd: HWND, pos: &mut WINDOWPOS) {
    if pos.flags & SWP_STATECHANGED != 0 {
        return;
    }
    let m = view.monitor;
    let (moves, resizes) = (pos.flags & SWP_NOMOVE == 0, pos.flags & SWP_NOSIZE == 0);
    if resizes && window::covers(hwnd, m) {
        if let Some(window) = with_a_frame(view, hwnd) {
            let frame = window.frame();
            let (w, h) = (frame.right - frame.left, frame.bottom - frame.top);
            window::resize_window(view, (pos.cx - w, pos.cy - h));
        }
        // Nothing is going to change, but the game expects a new size
        tell_size(hwnd, window::current().unwrap_or(view).game);
    }
    update(hwnd, |s| {
        if moves {
            s.place.corner = Some((pos.x, pos.y));
        }
        if resizes {
            s.place.size = Some((pos.cx, pos.cy));
        }
    });
    (pos.x, pos.y) = if hwnd == view.root {
        (m.left, m.top)
    } else {
        (0, 0)
    };
    (pos.cx, pos.cy) = view.monitor_size();
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let Some(window) = find(hwnd) else {
        return DefWindowProcW(hwnd, msg, wp, lp);
    };
    if msg == WM_NCDESTROY {
        // The handle may be reused by another window, so forget it
        let result = window.pass(msg, wp, lp);
        SUBCLASSED
            .lock()
            .unwrap()
            .retain(|s| s.hwnd != hwnd as usize);
        if window::current().is_some_and(|view| view.manages(hwnd)) {
            window::forget_view();
        }
        return result;
    }
    if OUR_CHANGE.get() && is_about_look(msg) {
        if msg == WM_ERASEBKGND {
            window::paint_black(hwnd, wp as HDC);
            return 1;
        }
        return window.pass_to_windows(msg, wp, lp);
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
    match window::current() {
        Some(view) if msg == window::our_message() => {
            window::answer(view, wp);
            1
        }
        Some(view) => borderless_proc(view, &window, msg, wp, lp),
        None => window.pass(msg, wp, lp),
    }
}

/// What the game gets to hear while its window is borderless
unsafe fn borderless_proc(
    view: View,
    window: &Subclassed,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    let hwnd = window.hwnd as HWND;
    let lp = match msg {
        // Mouse coordinates in messages. If the overlay of Steam is behind this procedure, it needs
        // the real ones.
        WM_MOUSEFIRST..=WM_MOUSELAST if !steam::overlay_is_open() => {
            let p = messages::place_on_monitor(hwnd, msg, lp);
            let g = view.to_game(p);
            if msg == WM_LBUTTONDOWN {
                log_click(p, g);
            }
            pack(g.x, g.y)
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
            lp
        }
        // The game must see its own resolution, not the size of the monitor
        WM_SIZE if wp != SIZE_MINIMIZED as usize => {
            update(hwnd, |s| s.told = view.game);
            pack(view.game.0, view.game.1)
        }
        WM_MOVE => 0,
        // Attempts to move or resize the window
        WM_WINDOWPOSCHANGING => {
            let result = window.pass(msg, wp, lp);
            keep_in_place(view, hwnd, &mut *(lp as *mut WINDOWPOS));
            return result;
        }
        // Attempts to make the window topmost, which would keep it over every other program.
        // Windows does not let the message above prevent that, so it is undone here. A game that
        // noticed it could insist, and the two of us would never come to an end.
        WM_WINDOWPOSCHANGED if hwnd == view.root => {
            let result = window.pass(msg, wp, lp);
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
            lp
        }
        // The picture may be right in this window, and would be gone until the next frame
        WM_ERASEBKGND => {
            if !window::has_picture(&view, hwnd) {
                window::paint_black(hwnd, wp as HDC);
            }
            return 1;
        }
        WM_ACTIVATEAPP if wp == 0 => {
            ClipCursor(null());
            lp
        }
        _ => lp,
    };
    window.pass(msg, wp, lp)
}
