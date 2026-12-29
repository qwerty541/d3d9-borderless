//! The cursor of Windows, which many games hide to draw their own.
//!
//! There are three ways to hide it, and a game may combine them: to call `ShowCursor` until its
//! count is negative, to call `SetCursor` with nothing, and to have no cursor in the window class,
//! so that Windows does not bring the arrow back when the mouse moves.
//!
//! The overlay of Steam shows the arrow while it is open, and puts everything back afterwards, as far
//! as we have seen. If something remained, there would be two cursors from then on. So this module
//! remembers what the game has done, and does it again after the overlay is closed.

use crate::steam;
use crate::subclass;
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
use windows_sys::core::BOOL;

/// The player adds this to the command line of a game that draws its own cursor and leaves that of
/// Windows there, too. Some do that in a window, where the player may want to get out of it.
pub const OPTION: &str = "-d3d9-hide-cursor";

/// Whether the option is there
pub static HIDE: AtomicBool = AtomicBool::new(false);

/// Whether the cursor of Windows has to stay away from the picture now. The overlay of Steam needs it.
pub fn is_unwanted() -> bool {
    HIDE.load(Relaxed) && window::current().is_some() && !steam::overlay_is_open()
}

// Windows has a count and a shape for each thread
thread_local! {
    /// The count of `ShowCursor`, if the game has ever called it
    // Both are `const` already, but clippy does not see that on this target
    #[allow(clippy::missing_const_for_thread_local)]
    static COUNT: Cell<Option<i32>> = const { Cell::new(None) };
    /// What the game has called `SetCursor` with lately
    #[allow(clippy::missing_const_for_thread_local)]
    static SHAPE: Cell<Option<HCURSOR>> = const { Cell::new(None) };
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
    COUNT.set(if steam::overlay_is_open() {
        // The count is that of the overlay now
        COUNT.get().map(|count| count + step)
    } else {
        Some(count)
    });
    log_call(format_args!("ShowCursor({show}): the count is {count}"));
    count
}

pub unsafe extern "system" fn set_cursor(shape: HCURSOR) -> HCURSOR {
    let before = SHAPE.replace(Some(shape));
    if before != Some(shape) {
        log_call(format_args!("SetCursor({shape:p})"));
    }
    if is_unwanted() {
        let real = user32::SetCursor(null_mut());
        // The game gets back what it has set
        return before.unwrap_or(real);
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
        subclass::set_class_cursor(hwnd, value as u32);
    }
}

/// Does again what the game has done to the cursor over window `hwnd`. Runs on the thread of this
/// window, after the overlay has been closed.
pub unsafe fn put_back(hwnd: HWND) {
    let arrow = user32::GetClassLongW(hwnd, GCL_HCURSOR) as HCURSOR;
    if subclass::put_class_cursors_back() {
        crate::log!("the overlay has left cursor {arrow:p} in the window class, taking it away");
        if let Some(shape) = SHAPE.get().filter(|_| user32::GetCursor() == arrow) {
            user32::SetCursor(shape);
        }
    }
    if let Some(wanted) = COUNT.get().filter(|&wanted| wanted < 0 && count() >= 0) {
        crate::log!("the overlay has left the cursor visible, hiding it");
        // Overlays replace this function, and it may return whatever they like
        for _ in 0..100 {
            if user32::ShowCursor(0) <= wanted {
                break;
            }
        }
    }
}

/// The real count for this thread. Windows tells it only when it changes.
unsafe fn count() -> i32 {
    user32::ShowCursor(0);
    user32::ShowCursor(1)
}

/// Whether the player can see the cursor of Windows
pub fn is_visible() -> bool {
    let mut info = CURSORINFO {
        cbSize: size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    unsafe { user32::GetCursorInfo(&mut info) };
    info.flags == CURSOR_SHOWING && !info.hCursor.is_null()
}
