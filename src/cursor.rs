//! The cursor of Windows, which many games hide to draw their own.
//!
//! There are three ways to hide it, and a game may combine them: to call `ShowCursor` until its
//! count is negative, to call `SetCursor` with nothing, and to have no cursor in the window class,
//! so that Windows does not bring the arrow back when the mouse moves.
//!
//! The overlay of Steam shows the arrow while it is open. It gives the arrow to the window class,
//! too, and leaves it there if there was nothing before: from then on there would be two cursors. If
//! it comes after the game has hidden the cursor, there may be two of them right away. So this module
//! remembers what the game has done, and does it again if necessary.

use crate::steam;
use crate::window;
use std::cell::Cell;
use std::ptr::null_mut;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging as user32;
use windows_sys::Win32::UI::WindowsAndMessaging::CURSOR_SHOWING;
use windows_sys::Win32::UI::WindowsAndMessaging::CURSORINFO;
use windows_sys::Win32::UI::WindowsAndMessaging::GCL_HCURSOR;
use windows_sys::Win32::UI::WindowsAndMessaging::GET_CLASS_LONG_INDEX;
use windows_sys::Win32::UI::WindowsAndMessaging::HCURSOR;
use windows_sys::Win32::UI::WindowsAndMessaging::HTCLIENT;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_MOUSEPRESENT;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_MOUSEMOVE;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_SETCURSOR;
use windows_sys::core::BOOL;

// Windows has a count and a shape for each thread
thread_local! {
    /// The count of `ShowCursor` as the game has left it, if this is known
    // Both are `const` already, but clippy does not see that on this target
    #[allow(clippy::missing_const_for_thread_local)]
    static COUNT: Cell<Option<i32>> = const { Cell::new(None) };
    /// What the game has called `SetCursor` with lately
    #[allow(clippy::missing_const_for_thread_local)]
    static SHAPE: Cell<Option<HCURSOR>> = const { Cell::new(None) };
}

/// Whether the game has hidden the cursor by the count, for other threads
static IS_HIDDEN: AtomicBool = AtomicBool::new(false);

fn set_count(count: Option<i32>) {
    COUNT.set(count);
    IS_HIDDEN.store(count.is_some_and(|count| count < 0), Relaxed);
}

/// The game may have hidden the cursor before this DLL was there. This is the last moment to find out:
/// an overlay that comes now does not know about it.
pub fn look_before_others_come() {
    static DONE: AtomicBool = AtomicBool::new(false);
    if !DONE.swap(true, Relaxed) {
        unsafe { look() };
    }
}

pub unsafe fn look() {
    let (count, shape) = (count(), user32::GetCursor());
    crate::log!("the cursor of Windows: count {count}, shape {shape:p}");
    // Without a mouse the count begins with -1, and this is not the will of the game
    let at_first = if user32::GetSystemMetrics(SM_MOUSEPRESENT) != 0 {
        0
    } else {
        -1
    };
    if count < at_first {
        set_count(Some(count));
    }
}

/// Only the first few calls are of interest, and there are games that make them on every frame
fn log_call(call: std::fmt::Arguments) {
    static LOGGED: AtomicU32 = AtomicU32::new(0);
    if LOGGED.load(Relaxed) < 10 {
        LOGGED.fetch_add(1, Relaxed);
        crate::log!("{call}");
    }
}

pub unsafe extern "system" fn show_cursor(show: BOOL) -> i32 {
    let count = user32::ShowCursor(show);
    let step = if show != 0 { 1 } else { -1 };
    set_count(if steam::overlay_is_open() {
        // The count is that of the overlay now
        COUNT.get().map(|count| count + step)
    } else {
        Some(count)
    });
    log_call(format_args!("ShowCursor({show}): the count is {count}"));
    count
}

pub unsafe extern "system" fn set_cursor(shape: HCURSOR) -> HCURSOR {
    if SHAPE.replace(Some(shape)) != Some(shape) {
        log_call(format_args!("SetCursor({shape:p})"));
    }
    user32::SetCursor(shape)
}

pub unsafe extern "system" fn set_class_long_a(
    hwnd: HWND,
    index: GET_CLASS_LONG_INDEX,
    value: i32,
) -> u32 {
    remember_class_cursor(hwnd, index, value);
    user32::SetClassLongA(hwnd, index, value)
}

pub unsafe extern "system" fn set_class_long_w(
    hwnd: HWND,
    index: GET_CLASS_LONG_INDEX,
    value: i32,
) -> u32 {
    remember_class_cursor(hwnd, index, value);
    user32::SetClassLongW(hwnd, index, value)
}

unsafe fn remember_class_cursor(hwnd: HWND, index: GET_CLASS_LONG_INDEX, value: i32) {
    if index == GCL_HCURSOR {
        log_call(format_args!(
            "SetClassLong: the class of window {hwnd:p} gets cursor {value:#x}"
        ));
        window::set_class_cursor(hwnd, value as u32);
    }
}

/// Does again what the game has done to the cursor over window `hwnd`, if the overlay is closed. Runs
/// on the thread of this window whenever Windows wants to know what the cursor should look like.
/// Returns whether this is the final answer.
pub unsafe fn put_back(hwnd: HWND) -> bool {
    if steam::overlay_has_been_closed() {
        let arrow = user32::GetClassLongW(hwnd, GCL_HCURSOR) as HCURSOR;
        if window::put_class_cursors_back() {
            crate::log!(
                "the overlay has left cursor {arrow:p} in the window class, taking it away"
            );
            if let Some(shape) = SHAPE.get().filter(|_| user32::GetCursor() == arrow) {
                user32::SetCursor(shape);
            }
        }
    }
    let is_hidden = || on_monitor().flags == 0;
    let Some(wanted) = COUNT.get().filter(|&wanted| wanted < 0 && !is_hidden()) else {
        return false;
    };
    let mut count = count();
    if count >= 0 {
        static LOGGED: AtomicU32 = AtomicU32::new(0);
        if LOGGED.fetch_add(1, Relaxed) < 5 {
            crate::log!(
                "somebody shows the cursor that the game has hidden, hiding it: count {count}, not {wanted}"
            );
        }
        // Overlays replace this function, and it may return whatever they like
        while count > wanted {
            let next = user32::ShowCursor(0);
            if next >= count {
                break;
            }
            count = next;
        }
    }
    let still_there = !is_hidden();
    if still_there {
        user32::SetCursor(null_mut());
    }
    still_there
}

/// Windows asks for the cursor only when the mouse moves. If somebody has shown it meanwhile, window
/// `hwnd` should not wait for that.
pub unsafe fn check(hwnd: HWND) {
    if user32::GetForegroundWindow() != hwnd {
        return;
    }
    log_visibility();
    let is_shown = on_monitor().flags == CURSOR_SHOWING;
    if IS_HIDDEN.load(Relaxed) && is_shown && !steam::overlay_is_open() {
        let what = window::pack(HTCLIENT as i32, WM_MOUSEMOVE as i32);
        user32::PostMessageW(hwnd, WM_SETCURSOR, hwnd as usize, what);
    }
}

/// Tells when the cursor appears and disappears, unless this happens all the time
fn log_visibility() {
    static WAS_VISIBLE: AtomicBool = AtomicBool::new(false);
    static LOGGED: AtomicU32 = AtomicU32::new(0);
    let shape = visible_shape();
    if WAS_VISIBLE.swap(shape.is_some(), Relaxed) == shape.is_some()
        || LOGGED.fetch_add(1, Relaxed) >= 10
    {
        return;
    }
    match shape {
        Some(shape) => crate::log!("the cursor of Windows is visible now, shape {shape:p}"),
        None => crate::log!("the cursor of Windows is hidden now"),
    }
}

/// The real count for this thread. Windows tells it only when it changes.
unsafe fn count() -> i32 {
    user32::ShowCursor(0);
    user32::ShowCursor(1)
}

/// The cursor as Windows shows it. The flags are zero if the count keeps it hidden. If they are neither
/// that nor `CURSOR_SHOWING`, Windows waits for somebody to use the mouse.
fn on_monitor() -> CURSORINFO {
    let mut info = CURSORINFO {
        cbSize: size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    unsafe { user32::GetCursorInfo(&mut info) };
    info
}

/// What the player sees of the cursor of Windows
pub fn visible_shape() -> Option<HCURSOR> {
    let info = on_monitor();
    (info.flags == CURSOR_SHOWING && !info.hCursor.is_null()).then_some(info.hCursor)
}
