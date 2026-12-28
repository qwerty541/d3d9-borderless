//! The functions of Windows as the game sees them: display mode, screen size and mouse position.

use crate::cursor;
use crate::iat;
use crate::iat::Hook;
use crate::steam;
use crate::window;
use std::ffi::c_void;
use std::mem::transmute;
use std::ptr::null;
use std::sync::Mutex;
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::LPARAM;
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Foundation::SetLastError;
use windows_sys::Win32::Graphics::Gdi;
use windows_sys::Win32::Graphics::Gdi::DEVMODEA;
use windows_sys::Win32::Graphics::Gdi::DEVMODEW;
use windows_sys::Win32::Graphics::Gdi::DISP_CHANGE_SUCCESSFUL;
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::Graphics::Gdi::HMONITOR;
use windows_sys::Win32::Graphics::Gdi::MONITORINFO;
use windows_sys::Win32::System::LibraryLoader;
use windows_sys::Win32::UI::WindowsAndMessaging as user32;
use windows_sys::Win32::UI::WindowsAndMessaging::CURSORINFO;
use windows_sys::Win32::UI::WindowsAndMessaging::GWL_EXSTYLE;
use windows_sys::Win32::UI::WindowsAndMessaging::GWL_STYLE;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CXFULLSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CXMAXIMIZED;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CXSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CXVIRTUALSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CYFULLSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CYMAXIMIZED;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CYSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CYVIRTUALSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SYSTEM_METRICS_INDEX;
use windows_sys::Win32::UI::WindowsAndMessaging::WINDOW_LONG_PTR_INDEX;
use windows_sys::core::BOOL;

pub fn hooks() -> Vec<Hook> {
    macro_rules! table {
        ($($dll:literal: $($name:literal => $new:path),+ $(,)?;)+) => {
            vec![$($(Hook { dll: $dll, name: $name, replacement: $new as *const () as usize }),+),+]
        };
    }
    table! {
        c"user32.dll":
            c"ChangeDisplaySettingsA" => change_display_settings_a,
            c"ChangeDisplaySettingsW" => change_display_settings_w,
            c"ChangeDisplaySettingsExA" => change_display_settings_ex_a,
            c"ChangeDisplaySettingsExW" => change_display_settings_ex_w,
            c"EnumDisplaySettingsA" => enum_display_settings_a,
            c"EnumDisplaySettingsW" => enum_display_settings_w,
            c"EnumDisplaySettingsExA" => enum_display_settings_ex_a,
            c"EnumDisplaySettingsExW" => enum_display_settings_ex_w,
            c"GetSystemMetrics" => get_system_metrics,
            c"GetMonitorInfoA" => get_monitor_info_a,
            c"GetMonitorInfoW" => get_monitor_info_w,
            c"GetCursorPos" => get_cursor_pos,
            c"GetCursorInfo" => get_cursor_info,
            c"GetMessagePos" => get_message_pos,
            c"SetCursorPos" => set_cursor_pos,
            c"ClipCursor" => clip_cursor,
            c"ShowCursor" => cursor::show_cursor,
            c"SetCursor" => cursor::set_cursor,
            c"SetClassLongA" => cursor::set_class_long_a,
            c"SetClassLongW" => cursor::set_class_long_w,
            c"ScreenToClient" => screen_to_client,
            c"ClientToScreen" => client_to_screen,
            c"GetClientRect" => get_client_rect,
            c"GetWindowRect" => get_window_rect,
            c"GetWindowLongA" => get_window_long_a,
            c"GetWindowLongW" => get_window_long_w;
        c"gdi32.dll":
            c"GetDeviceCaps" => get_device_caps;
        c"kernel32.dll":
            c"LoadLibraryA" => load_library_a,
            c"LoadLibraryW" => load_library_w,
            c"LoadLibraryExA" => load_library_ex_a,
            c"LoadLibraryExW" => load_library_ex_w,
            c"GetProcAddress" => get_proc_address;
    }
}

// --- Display mode --------------------------------------------------------------------------------

/// The mode that the game believes to be current, if it is not the one of the desktop
static GAME_MODE: Mutex<Option<(i32, i32)>> = Mutex::new(None);

/// The mode that a fullscreen device has brought along, as long as there is one
static DEVICE_MODE: Mutex<Option<(i32, i32)>> = Mutex::new(None);

/// The mode that a windowed device has to be as large as to cover the whole screen, if it is not the
/// one of the desktop. Either the game asked for this mode, or the monitor was switched to it before
/// this DLL was loaded.
pub fn game_mode() -> Option<(i32, i32)> {
    let known = *GAME_MODE.lock().unwrap();
    known.or_else(switched_mode)
}

/// The display mode in the eyes of the game, if it is not the one of the desktop
pub fn visible_mode() -> Option<(i32, i32)> {
    let of_device = *DEVICE_MODE.lock().unwrap();
    of_device.or_else(|| *GAME_MODE.lock().unwrap())
}

/// A fullscreen device changes the display mode for as long as it is there
pub unsafe fn set_device_mode(mode: Option<(i32, i32)>) {
    believe(|| *DEVICE_MODE.lock().unwrap() = mode);
}

/// Changes what the game believes about the display mode. Its windows get to know that.
unsafe fn believe(change: impl FnOnce()) {
    let size = || {
        (
            get_system_metrics(SM_CXSCREEN),
            get_system_metrics(SM_CYSCREEN),
        )
    };
    let before = size();
    change();
    let now = size();
    if now != before {
        window::tell_mode(now);
    }
}

/// The current mode of the monitor, if it differs from the one saved in the system
fn switched_mode() -> Option<(i32, i32)> {
    let read = |which| {
        let mut mode = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        let ok = unsafe { Gdi::EnumDisplaySettingsW(null(), which, &mut mode) } != 0;
        ok.then_some((mode.dmPelsWidth as i32, mode.dmPelsHeight as i32))
    };
    let now = read(Gdi::ENUM_CURRENT_SETTINGS)?;
    let saved = read(Gdi::ENUM_REGISTRY_SETTINGS)?;
    (now != saved).then_some(now)
}

/// Undoes a mode change made before this DLL was loaded, by a launcher for example. The game goes
/// on believing in that mode, as if it had asked for it: later calls of `Reset` rely on that.
pub unsafe fn restore_desktop_mode() {
    if let Some((w, h)) = switched_mode() {
        crate::log!("the monitor is already in {w}x{h}, restoring the desktop mode");
        GAME_MODE.lock().unwrap().get_or_insert((w, h));
        Gdi::ChangeDisplaySettingsW(null(), 0);
    }
}

/// Reports success without touching the monitor
unsafe fn pretend(function: &str, mode: Option<(u32, u32)>, flags: u32) -> i32 {
    match mode {
        Some((w, h)) => crate::log!("{function}: {w}x{h} requested (flags {flags:#x}), ignored"),
        None => crate::log!("{function}: original mode requested, nothing to restore"),
    }
    let mode = match mode {
        // Only the refresh rate or the colour depth changes
        Some((0, _) | (_, 0)) => return DISP_CHANGE_SUCCESSFUL,
        mode => mode.map(|(w, h)| (w as i32, h as i32)),
    };
    if flags & Gdi::CDS_TEST == 0 {
        believe(|| {
            *DEVICE_MODE.lock().unwrap() = None;
            *GAME_MODE.lock().unwrap() = mode;
            if let Some(size) = mode {
                window::change_mode(size);
            }
        });
    }
    DISP_CHANGE_SUCCESSFUL
}

/// The size that a mode asks for. Windows does not look at a value that is not mentioned in the fields.
macro_rules! size {
    ($mode:expr) => {
        $mode.as_ref().map(|mode| {
            let has = |field| mode.dmFields & field != 0;
            if has(Gdi::DM_PELSWIDTH) && has(Gdi::DM_PELSHEIGHT) {
                (mode.dmPelsWidth, mode.dmPelsHeight)
            } else {
                (0, 0)
            }
        })
    };
}

pub unsafe extern "system" fn change_display_settings_a(mode: *const DEVMODEA, flags: u32) -> i32 {
    pretend("ChangeDisplaySettingsA", size!(mode), flags)
}

pub unsafe extern "system" fn change_display_settings_w(mode: *const DEVMODEW, flags: u32) -> i32 {
    pretend("ChangeDisplaySettingsW", size!(mode), flags)
}

pub unsafe extern "system" fn change_display_settings_ex_a(
    _: *const u8,
    mode: *const DEVMODEA,
    _: HWND,
    flags: u32,
    _: *const c_void,
) -> i32 {
    pretend("ChangeDisplaySettingsExA", size!(mode), flags)
}

pub unsafe extern "system" fn change_display_settings_ex_w(
    _: *const u16,
    mode: *const DEVMODEW,
    _: HWND,
    flags: u32,
    _: *const c_void,
) -> i32 {
    pretend("ChangeDisplaySettingsExW", size!(mode), flags)
}

/// The size of a monitor in the eyes of the game, if it is not the real one. There can be more than
/// one monitor, and this one has its upper left corner here.
fn visible_size((left, top): (i32, i32)) -> Option<(i32, i32)> {
    let switched = window::current().map_or((0, 0), |view| (view.monitor.left, view.monitor.top));
    visible_mode().filter(|_| switched == (left, top))
}

/// The same for a monitor that is known by its handle
pub fn visible_size_of(monitor: HMONITOR) -> Option<(i32, i32)> {
    let rect = window::monitor_rect(monitor)?;
    visible_size((rect.left, rect.top))
}

/// Makes the rectangle of a monitor as large as the game believes the monitor to be
fn shrink(monitor: &mut RECT) {
    if let Some((w, h)) = visible_size((monitor.left, monitor.top)) {
        (monitor.right, monitor.bottom) = (monitor.left + w, monitor.top + h);
    }
}

/// The same for the current mode of a monitor
macro_rules! patch_current_mode {
    ($ok:expr, $which:ident, $mode:ident) => {{
        let ok = $ok;
        if ok != 0 && $which == Gdi::ENUM_CURRENT_SETTINGS {
            let mode = &mut *$mode;
            let corner = mode.Anonymous1.Anonymous2.dmPosition;
            if let Some((w, h)) = visible_size((corner.x, corner.y)) {
                (mode.dmPelsWidth, mode.dmPelsHeight) = (w as u32, h as u32);
            }
        }
        ok
    }};
}

pub unsafe extern "system" fn enum_display_settings_a(
    device: *const u8,
    which: u32,
    mode: *mut DEVMODEA,
) -> BOOL {
    patch_current_mode!(Gdi::EnumDisplaySettingsA(device, which, mode), which, mode)
}

pub unsafe extern "system" fn enum_display_settings_w(
    device: *const u16,
    which: u32,
    mode: *mut DEVMODEW,
) -> BOOL {
    patch_current_mode!(Gdi::EnumDisplaySettingsW(device, which, mode), which, mode)
}

pub unsafe extern "system" fn enum_display_settings_ex_a(
    device: *const u8,
    which: u32,
    mode: *mut DEVMODEA,
    flags: u32,
) -> BOOL {
    let ok = Gdi::EnumDisplaySettingsExA(device, which, mode, flags);
    patch_current_mode!(ok, which, mode)
}

pub unsafe extern "system" fn enum_display_settings_ex_w(
    device: *const u16,
    which: u32,
    mode: *mut DEVMODEW,
    flags: u32,
) -> BOOL {
    let ok = Gdi::EnumDisplaySettingsExW(device, which, mode, flags);
    patch_current_mode!(ok, which, mode)
}

pub unsafe extern "system" fn get_system_metrics(index: SYSTEM_METRICS_INDEX) -> i32 {
    let real = user32::GetSystemMetrics(index);
    let Some((w, h)) = visible_size((0, 0)) else {
        return real;
    };
    match index {
        // All of them end at the edge of the screen, or as far from it as they do on the desktop
        SM_CXSCREEN | SM_CXFULLSCREEN | SM_CXMAXIMIZED | SM_CXVIRTUALSCREEN => {
            real + w - user32::GetSystemMetrics(SM_CXSCREEN)
        }
        SM_CYSCREEN | SM_CYFULLSCREEN | SM_CYMAXIMIZED | SM_CYVIRTUALSCREEN => {
            real + h - user32::GetSystemMetrics(SM_CYSCREEN)
        }
        _ => real,
    }
}

pub unsafe extern "system" fn get_monitor_info_a(
    monitor: HMONITOR,
    info: *mut MONITORINFO,
) -> BOOL {
    show_monitor(Gdi::GetMonitorInfoA(monitor, info), info)
}

pub unsafe extern "system" fn get_monitor_info_w(
    monitor: HMONITOR,
    info: *mut MONITORINFO,
) -> BOOL {
    show_monitor(Gdi::GetMonitorInfoW(monitor, info), info)
}

unsafe fn show_monitor(ok: BOOL, info: *mut MONITORINFO) -> BOOL {
    if ok != 0 {
        let (whole, work) = (&mut (*info).rcMonitor, &mut (*info).rcWork);
        let (right, bottom) = (whole.right, whole.bottom);
        shrink(whole);
        // The task bar remains where it is, at the edge
        work.right += whole.right - right;
        work.bottom += whole.bottom - bottom;
    }
    ok
}

pub unsafe extern "system" fn get_device_caps(dc: HDC, index: i32) -> i32 {
    let real = Gdi::GetDeviceCaps(dc, index);
    let size = match index as u32 {
        Gdi::HORZRES | Gdi::DESKTOPHORZRES => SM_CXSCREEN,
        Gdi::VERTRES | Gdi::DESKTOPVERTRES => SM_CYSCREEN,
        _ => return real,
    };
    // A printer has a size as well, but another one
    if real == user32::GetSystemMetrics(size) {
        get_system_metrics(size)
    } else {
        real
    }
}

// --- Mouse and window size -----------------------------------------------------------------------

pub unsafe extern "system" fn get_cursor_pos(point: *mut POINT) -> BOOL {
    let ok = user32::GetCursorPos(point);
    if let (true, Some(view)) = (ok != 0, window::current()) {
        *point = view.to_game(*point);
    }
    ok
}

pub unsafe extern "system" fn get_cursor_info(info: *mut CURSORINFO) -> BOOL {
    let ok = user32::GetCursorInfo(info);
    if let (true, Some(view)) = (ok != 0, window::current()) {
        (*info).ptScreenPos = view.to_game((*info).ptScreenPos);
    }
    ok
}

/// Where the cursor was at the time of the last message
pub unsafe extern "system" fn get_message_pos() -> u32 {
    let packed = user32::GetMessagePos();
    window::current().map_or(packed, |view| {
        let p = view.to_game(window::unpack(packed as LPARAM));
        window::pack(p.x, p.y) as u32
    })
}

pub unsafe extern "system" fn set_cursor_pos(x: i32, y: i32) -> BOOL {
    let p = POINT { x, y };
    let p = window::current().map_or(p, |view| view.cursor_target(p));
    user32::SetCursorPos(p.x, p.y)
}

/// While the window is borderless, the cursor is confined by `View::confine_cursor`
pub unsafe extern "system" fn clip_cursor(rect: *const RECT) -> BOOL {
    if window::current().is_some() {
        1
    } else {
        user32::ClipCursor(rect)
    }
}

// The game window fills the game screen, so screen coordinates equal client coordinates

pub unsafe extern "system" fn screen_to_client(hwnd: HWND, point: *mut POINT) -> BOOL {
    match window::current() {
        Some(view) if view.manages(hwnd) => 1,
        Some(view) => {
            *point = view.to_screen(*point);
            Gdi::ScreenToClient(hwnd, point)
        }
        None => Gdi::ScreenToClient(hwnd, point),
    }
}

pub unsafe extern "system" fn client_to_screen(hwnd: HWND, point: *mut POINT) -> BOOL {
    match window::current() {
        Some(view) if view.manages(hwnd) => 1,
        Some(view) => {
            let ok = Gdi::ClientToScreen(hwnd, point);
            *point = view.to_game(*point);
            ok
        }
        None => Gdi::ClientToScreen(hwnd, point),
    }
}

pub unsafe extern "system" fn get_client_rect(hwnd: HWND, rect: *mut RECT) -> BOOL {
    match window::current() {
        Some(view) if view.manages(hwnd) => {
            *rect = window::whole(view.game);
            1
        }
        _ => show_desktop(hwnd, user32::GetClientRect(hwnd, rect), rect),
    }
}

pub unsafe extern "system" fn get_window_rect(hwnd: HWND, rect: *mut RECT) -> BOOL {
    match window::current() {
        Some(view) if view.manages(hwnd) => {
            *rect = window::window_rect(view, hwnd);
            1
        }
        _ => show_desktop(hwnd, user32::GetWindowRect(hwnd, rect), rect),
    }
}

/// The desktop is a window as well, and many games ask it for the size of the screen
unsafe fn show_desktop(hwnd: HWND, ok: BOOL, rect: *mut RECT) -> BOOL {
    if ok != 0 && hwnd == user32::GetDesktopWindow() {
        shrink(&mut *rect);
    }
    ok
}

pub unsafe extern "system" fn get_window_long_a(hwnd: HWND, index: WINDOW_LONG_PTR_INDEX) -> i32 {
    window_long(hwnd, index, user32::GetWindowLongA(hwnd, index))
}

pub unsafe extern "system" fn get_window_long_w(hwnd: HWND, index: WINDOW_LONG_PTR_INDEX) -> i32 {
    window_long(hwnd, index, user32::GetWindowLongW(hwnd, index))
}

/// A game that is about to resize its window asks for the style, to know how large the frame is
fn window_long(hwnd: HWND, index: WINDOW_LONG_PTR_INDEX, real: i32) -> i32 {
    match (window::current(), index) {
        (Some(view), GWL_STYLE) => window::style(view, hwnd, real as u32) as i32,
        (Some(view), GWL_EXSTYLE) => window::ex_style(view, hwnd, real as u32) as i32,
        _ => real,
    }
}

// --- Modules loaded on the fly, whose imports need patching too ----------------------------------

pub unsafe extern "system" fn load_library_a(name: *const u8) -> HMODULE {
    loaded(LibraryLoader::LoadLibraryA(name))
}

pub unsafe extern "system" fn load_library_w(name: *const u16) -> HMODULE {
    loaded(LibraryLoader::LoadLibraryW(name))
}

pub unsafe extern "system" fn load_library_ex_a(
    name: *const u8,
    file: *mut c_void,
    flags: u32,
) -> HMODULE {
    loaded(LibraryLoader::LoadLibraryExA(name, file, flags))
}

pub unsafe extern "system" fn load_library_ex_w(
    name: *const u16,
    file: *mut c_void,
    flags: u32,
) -> HMODULE {
    loaded(LibraryLoader::LoadLibraryExW(name, file, flags))
}

type AnyFunction = Option<unsafe extern "system" fn() -> isize>;

pub unsafe extern "system" fn get_proc_address(module: HMODULE, name: *const u8) -> AnyFunction {
    let real = LibraryLoader::GetProcAddress(module, name);
    match real.and_then(|f| iat::replacement_for(f as usize)) {
        Some(ours) => transmute::<usize, AnyFunction>(ours),
        None => real,
    }
}

unsafe fn loaded(module: HMODULE) -> HMODULE {
    // If this one has not been found, the game may want to know why
    let error = GetLastError();
    steam::load_overlay();
    iat::patch_game_modules();
    SetLastError(error);
    module
}
