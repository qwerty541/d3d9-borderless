//! The mouse as the game sees it: where the cursor is and where it can go, and which point of a window is
//! which point of the screen.

use crate::screen::get_system_metrics;
use crate::view;
use crate::view::View;
use crate::window;
use std::slice;
use std::sync::Mutex;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::LPARAM;
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi;
use windows_sys::Win32::UI::Input::KeyboardAndMouse;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::INPUT;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::INPUT_MOUSE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_ABSOLUTE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_MOVE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_VIRTUALDESK;
use windows_sys::Win32::UI::WindowsAndMessaging as user32;
use windows_sys::Win32::UI::WindowsAndMessaging::CURSORINFO;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CXSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CXVIRTUALSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CYSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CYVIRTUALSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_XVIRTUALSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_YVIRTUALSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SYSTEM_METRICS_INDEX;
use windows_sys::core::BOOL;

/// The cursor as the game has seen it the last time
#[derive(Clone, Copy)]
struct Look {
    at: POINT,
    /// How large the screen of the game was at this moment
    screen: (i32, i32),
    /// How often the game has used this place on another screen since then
    used_late: u32,
}

static LAST_LOOK: Mutex<Option<Look>> = Mutex::new(None);

/// The game wants to know where the cursor is
fn look(view: View, on_monitor: POINT) -> POINT {
    let at = view.to_game(on_monitor);
    *LAST_LOOK.lock().unwrap() = Some(Look {
        at,
        screen: view.game,
        used_late: 0,
    });
    at
}

/// When the game changes the mode, the cursor stays where it is on the monitor, and so its place on the
/// screen of the game is another one all of a sudden. A game that has not looked again may go on with
/// the old one, for example to put the cursor back into its picture. This leaves at least one of the
/// two coordinates as it was.
///
/// Another game may never look again, and put the cursor in the middle of its screen on every frame. The
/// middle can have a coordinate in common with the old place too, so this ends after a few times.
fn is_from_an_old_screen(p: POINT, view: View) -> Option<Look> {
    let mut last = LAST_LOOK.lock().unwrap();
    let look = last.as_mut()?;
    if look.screen == view.game || (look.at.x != p.x && look.at.y != p.y) {
        return None;
    }
    look.used_late += 1;
    (look.used_late <= 10).then_some(*look)
}

/// Where the cursor has to go on the monitor if the game wants it at `p` on its screen
pub unsafe fn target(view: View, p: POINT) -> POINT {
    static LOGGED: AtomicU32 = AtomicU32::new(0);
    let mut now = POINT::default();
    user32::GetCursorPos(&mut now);
    let Some(look) = is_from_an_old_screen(p, view) else {
        return view.cursor_target_from(now, p);
    };
    if LOGGED.fetch_add(1, Relaxed) < 10 {
        crate::log!(
            "the cursor stays where it is: ({}, {}) comes from ({}, {}) on the old screen of {}x{}",
            p.x,
            p.y,
            look.at.x,
            look.at.y,
            look.screen.0,
            look.screen.1
        );
    }
    now
}

/// The next test has nothing to do with what the last one has seen
#[cfg(test)]
pub fn start_over() {
    *LAST_LOOK.lock().unwrap() = None;
}

pub unsafe extern "system" fn get_cursor_pos(point: *mut POINT) -> BOOL {
    let ok = user32::GetCursorPos(point);
    if let (true, Some(view)) = (ok != 0, window::current()) {
        *point = look(view, *point);
    }
    ok
}

pub unsafe extern "system" fn get_cursor_info(info: *mut CURSORINFO) -> BOOL {
    let ok = user32::GetCursorInfo(info);
    if let (true, Some(view)) = (ok != 0, window::current()) {
        (*info).ptScreenPos = look(view, (*info).ptScreenPos);
    }
    ok
}

/// Where the cursor was at the time of the last message
pub unsafe extern "system" fn get_message_pos() -> u32 {
    let packed = user32::GetMessagePos();
    window::current().map_or(packed, |view| {
        let p = view.to_game(view::unpack(packed as LPARAM));
        view::pack(p.x, p.y) as u32
    })
}

pub unsafe extern "system" fn set_cursor_pos(x: i32, y: i32) -> BOOL {
    let p = POINT { x, y };
    let p = window::current().map_or(p, |view| target(view, p));
    user32::SetCursorPos(p.x, p.y)
}

/// Mouse input that the game makes up by itself
pub unsafe extern "system" fn mouse_event(flags: u32, x: i32, y: i32, data: i32, extra: usize) {
    let (flags, x, y) = on_the_monitor(flags, x, y);
    KeyboardAndMouse::mouse_event(flags, x, y, data, extra);
}

pub unsafe extern "system" fn send_input(count: u32, inputs: *const INPUT, size: i32) -> u32 {
    if inputs.is_null() || size as usize != size_of::<INPUT>() {
        return KeyboardAndMouse::SendInput(count, inputs, size);
    }
    let mut inputs = slice::from_raw_parts(inputs, count as usize).to_vec();
    for input in inputs.iter_mut().filter(|i| i.r#type == INPUT_MOUSE) {
        let mouse = &mut input.Anonymous.mi;
        (mouse.dwFlags, mouse.dx, mouse.dy) = on_the_monitor(mouse.dwFlags, mouse.dx, mouse.dy);
    }
    KeyboardAndMouse::SendInput(count, inputs.as_ptr(), size)
}

/// `GetSystemMetrics`, that of Windows or ours
type Metric = unsafe extern "system" fn(SYSTEM_METRICS_INDEX) -> i32;

/// The rectangle around all monitors
unsafe fn all_monitors(metric: Metric) -> RECT {
    let (left, top) = (metric(SM_XVIRTUALSCREEN), metric(SM_YVIRTUALSCREEN));
    RECT {
        left,
        top,
        right: left + metric(SM_CXVIRTUALSCREEN),
        bottom: top + metric(SM_CYVIRTUALSCREEN),
    }
}

/// Where a screen begins and how large it is, along one axis
type Span = (i32, i32);

/// The two axes of a rectangle
pub fn spans(rect: RECT) -> [Span; 2] {
    [
        (rect.left, rect.right - rect.left),
        (rect.top, rect.bottom - rect.top),
    ]
}

/// The coordinates of made-up input go from 0 to 65535, whatever the size of the screen is. This is
/// the pixel that such a coordinate stands for, as Windows calculates it.
pub fn pixel_at(place: i32, (from, size): Span) -> i32 {
    from + view::scale(place, size, 65536)
}

/// The way back, to the middle of the pixel
pub fn place_of(pixel: i32, (from, size): Span) -> i32 {
    view::scale(pixel - from, 65536, size) + 32768 / size.max(1)
}

/// The game has calculated with the size that it knows, and Windows does so with the real one
unsafe fn on_the_monitor(flags: u32, x: i32, y: i32) -> (u32, i32, i32) {
    let has = |wanted| flags & wanted == wanted;
    // Other movements are relative ones, as those of a real mouse
    let is_place = has(MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_MOVE);
    let Some(view) = window::current().filter(|_| is_place) else {
        return (flags, x, y);
    };
    let [across, down] = if has(MOUSEEVENTF_VIRTUALDESK) {
        spans(all_monitors(get_system_metrics))
    } else {
        [SM_CXSCREEN, SM_CYSCREEN].map(|size| (0, get_system_metrics(size)))
    };
    let p = POINT {
        x: pixel_at(x, across),
        y: pixel_at(y, down),
    };
    let p = target(view, p);
    // The window may be on any of the monitors
    let [across, down] = spans(all_monitors(user32::GetSystemMetrics));
    let flags = flags | MOUSEEVENTF_VIRTUALDESK;
    (flags, place_of(p.x, across), place_of(p.y, down))
}

/// An engine may want to know whether the mouse is over its window at all
pub unsafe extern "system" fn window_from_point(point: POINT) -> HWND {
    let point = window::current().map_or(point, |view| view.to_screen(point));
    user32::WindowFromPoint(point)
}

/// While the window is borderless, the cursor is confined by `View::confine_cursor`
pub unsafe extern "system" fn clip_cursor(rect: *const RECT) -> BOOL {
    if window::current().is_some() {
        1
    } else {
        user32::ClipCursor(rect)
    }
}

/// The game does not know that the DLL confines the cursor. If the game has not done so either, the cursor
/// can go to the edge of the screen.
pub unsafe extern "system" fn get_clip_cursor(rect: *mut RECT) -> BOOL {
    let ok = user32::GetClipCursor(rect);
    if ok != 0 {
        let real = all_monitors(user32::GetSystemMetrics);
        if window::current().is_some() || Gdi::EqualRect(rect, &real) != 0 {
            *rect = all_monitors(get_system_metrics);
        }
    }
    ok
}

/// The window of the game fills its screen, and so does the desktop. So the coordinates in there are those
/// of the screen.
unsafe fn fills_the_screen(view: &View, hwnd: HWND) -> bool {
    view.manages(hwnd) || hwnd == user32::GetDesktopWindow()
}

pub unsafe extern "system" fn screen_to_client(hwnd: HWND, point: *mut POINT) -> BOOL {
    match window::current() {
        Some(view) if fills_the_screen(&view, hwnd) => 1,
        Some(view) => {
            *point = view.to_screen(*point);
            Gdi::ScreenToClient(hwnd, point)
        }
        None => Gdi::ScreenToClient(hwnd, point),
    }
}

pub unsafe extern "system" fn client_to_screen(hwnd: HWND, point: *mut POINT) -> BOOL {
    match window::current() {
        Some(view) if fills_the_screen(&view, hwnd) => 1,
        Some(view) => {
            let ok = Gdi::ClientToScreen(hwnd, point);
            *point = view.to_game(*point);
            ok
        }
        None => Gdi::ClientToScreen(hwnd, point),
    }
}

/// From one window to another. No window stands for the screen. Returns how far the last point has moved.
pub unsafe extern "system" fn map_window_points(
    from: HWND,
    to: HWND,
    points: *mut POINT,
    count: u32,
) -> i32 {
    if window::current().is_none() || points.is_null() {
        return Gdi::MapWindowPoints(from, to, points, count);
    }
    let mut moved = 0;
    for point in slice::from_raw_parts_mut(points, count as usize) {
        let before = *point;
        if !from.is_null() {
            client_to_screen(from, point);
        }
        if !to.is_null() {
            screen_to_client(to, point);
        }
        moved = view::pack(point.x - before.x, point.y - before.y) as i32;
    }
    moved
}
