//! The functions of Windows as the game sees them: display mode, screen size and mouse position.

use crate::cursor;
use crate::iat;
use crate::iat::Hook;
use crate::messages;
use crate::steam;
use crate::window;
use crate::window::View;
use std::ffi::c_void;
use std::mem::transmute;
use std::ptr::null;
use std::slice;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;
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
use windows_sys::Win32::Graphics::Gdi::MONITORENUMPROC;
use windows_sys::Win32::Graphics::Gdi::MONITORINFO;
use windows_sys::Win32::System::LibraryLoader;
use windows_sys::Win32::UI::Input::KeyboardAndMouse;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::INPUT;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::INPUT_MOUSE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_ABSOLUTE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_MOVE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_VIRTUALDESK;
use windows_sys::Win32::UI::WindowsAndMessaging as user32;
use windows_sys::Win32::UI::WindowsAndMessaging::CURSORINFO;
use windows_sys::Win32::UI::WindowsAndMessaging::GWL_EXSTYLE;
use windows_sys::Win32::UI::WindowsAndMessaging::GWL_STYLE;
use windows_sys::Win32::UI::WindowsAndMessaging::GWL_WNDPROC;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CXFULLSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CXMAXIMIZED;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CXSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CXVIRTUALSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CYFULLSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CYMAXIMIZED;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CYSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CYVIRTUALSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_XVIRTUALSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_YVIRTUALSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SPI_GETWORKAREA;
use windows_sys::Win32::UI::WindowsAndMessaging::SYSTEM_METRICS_INDEX;
use windows_sys::Win32::UI::WindowsAndMessaging::WINDOW_LONG_PTR_INDEX;
use windows_sys::Win32::UI::WindowsAndMessaging::WINDOWPLACEMENT;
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
            c"EnumDisplayMonitors" => enum_display_monitors,
            c"SystemParametersInfoA" => system_parameters_info_a,
            c"SystemParametersInfoW" => system_parameters_info_w,
            c"GetCursorPos" => get_cursor_pos,
            c"GetCursorInfo" => get_cursor_info,
            c"GetMessagePos" => get_message_pos,
            c"SetCursorPos" => set_cursor_pos,
            c"mouse_event" => mouse_event,
            c"SendInput" => send_input,
            c"WindowFromPoint" => window_from_point,
            c"ClipCursor" => clip_cursor,
            c"GetClipCursor" => get_clip_cursor,
            c"ShowCursor" => cursor::show_cursor,
            c"SetCursor" => cursor::set_cursor,
            c"SetClassLongA" => cursor::set_class_long_a,
            c"SetClassLongW" => cursor::set_class_long_w,
            c"ScreenToClient" => screen_to_client,
            c"ClientToScreen" => client_to_screen,
            c"MapWindowPoints" => map_window_points,
            c"GetClientRect" => get_client_rect,
            c"GetWindowRect" => get_window_rect,
            c"GetWindowPlacement" => get_window_placement,
            c"GetWindowLongA" => get_window_long_a,
            c"GetWindowLongW" => get_window_long_w,
            c"SetWindowLongA" => set_window_long_a,
            c"SetWindowLongW" => set_window_long_w,
            c"PeekMessageA" => messages::peek_message_a,
            c"PeekMessageW" => messages::peek_message_w,
            c"GetMessageA" => messages::get_message_a,
            c"GetMessageW" => messages::get_message_w,
            c"DispatchMessageA" => messages::dispatch_message_a,
            c"DispatchMessageW" => messages::dispatch_message_w,
            c"IsDialogMessageA" => messages::is_dialog_message_a,
            c"IsDialogMessageW" => messages::is_dialog_message_w,
            c"SendMessageA" => messages::send_message_a,
            c"SendMessageW" => messages::send_message_w,
            c"PostMessageA" => messages::post_message_a,
            c"PostMessageW" => messages::post_message_w;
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

/// A display mode that the game has asked for
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mode {
    pub size: (i32, i32),
    /// The refresh rate, unless the game leaves it to Windows
    pub rate: Option<u32>,
}

impl Mode {
    /// Windows takes a rate of 0 or 1 for whatever the monitor likes best. Those below 50 are for films. A
    /// game may ask for one if it takes the first mode from the list that has the right size, but
    /// nobody wants to play like that.
    pub fn new(size: (i32, i32), rate: u32) -> Self {
        let rate = Some(rate).filter(|&rate| rate >= 50);
        Self { size, rate }
    }

    /// The refresh rate that the game finds if this is the real one. A monitor cannot be faster than it
    /// is, but the game waits if it is too fast, see `clock`.
    pub fn rate_on(self, real: u32) -> u32 {
        self.rate.map_or(real, |rate| rate.min(real))
    }
}

/// The mode that the game believes to be current, if it is not the one of the desktop
static GAME_MODE: Mutex<Option<Mode>> = Mutex::new(None);

/// The mode that a fullscreen device has brought along, as long as there is one
static DEVICE_MODE: Mutex<Option<Mode>> = Mutex::new(None);

/// The size that a windowed device needs to cover the whole screen, if it is not that of the desktop.
/// Either the game has asked for this mode, or the monitor was switched to it before this DLL was
/// loaded.
pub fn game_mode() -> Option<(i32, i32)> {
    let known = *GAME_MODE.lock().unwrap();
    known.or_else(mode_from_before).map(|mode| mode.size)
}

/// The display mode in the eyes of the game, if it is not the one of the desktop
pub fn visible_mode() -> Option<Mode> {
    let of_device = *DEVICE_MODE.lock().unwrap();
    of_device.or_else(|| *GAME_MODE.lock().unwrap())
}

/// The refresh rate that the game has asked for together with its mode
pub fn refresh_rate() -> Option<u32> {
    visible_mode()?.rate
}

/// A fullscreen device changes the display mode for as long as it is there
pub unsafe fn set_device_mode(mode: Option<Mode>) {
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

/// The current mode of the monitor, if it is not as large as the one saved in the system
fn switched_mode() -> Option<Mode> {
    let read = |which| {
        let mut mode = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        let ok = unsafe { Gdi::EnumDisplaySettingsW(null(), which, &mut mode) } != 0;
        let size = (mode.dmPelsWidth as i32, mode.dmPelsHeight as i32);
        ok.then_some(Mode::new(size, mode.dmDisplayFrequency))
    };
    let now = read(Gdi::ENUM_CURRENT_SETTINGS)?;
    let saved = read(Gdi::ENUM_REGISTRY_SETTINGS)?;
    (now.size != saved.size).then_some(now)
}

/// Whether a window has been made borderless yet
static HAS_BEGUN: AtomicBool = AtomicBool::new(false);

/// The mode that the monitor was switched to before the game came to its first device. Whoever does that
/// later is another program, or the player.
fn mode_from_before() -> Option<Mode> {
    if HAS_BEGUN.load(Relaxed) {
        None
    } else {
        switched_mode()
    }
}

/// Undoes a mode change made before this DLL was loaded, by a launcher for example. The game goes
/// on believing in that mode, as if it had asked for it: later calls of `Reset` rely on that.
pub unsafe fn restore_desktop_mode() {
    let mode = mode_from_before();
    HAS_BEGUN.store(true, Relaxed);
    if let Some(mode) = mode {
        let (w, h) = mode.size;
        crate::log!("the monitor is already in {w}x{h}, restoring the desktop mode");
        GAME_MODE.lock().unwrap().get_or_insert(mode);
        Gdi::ChangeDisplaySettingsW(null(), 0);
    }
}

/// Reports success without touching the monitor
unsafe fn pretend(function: &str, mode: Option<Mode>, flags: u32) -> i32 {
    match mode {
        Some(Mode { size: (w, h), rate }) => {
            let rate = rate.map_or(String::new(), |rate| format!(", {rate} Hz"));
            crate::log!("{function}: {w}x{h} requested (flags {flags:#x}{rate}), ignored");
        }
        None => crate::log!("{function}: original mode requested, nothing to restore"),
    }
    // Without a size only the refresh rate or the colour depth changes
    let has_size = mode.is_none_or(|mode| mode.size.0 != 0 && mode.size.1 != 0);
    if has_size && flags & Gdi::CDS_TEST == 0 {
        believe(|| {
            *DEVICE_MODE.lock().unwrap() = None;
            *GAME_MODE.lock().unwrap() = mode;
            if let Some(mode) = mode {
                window::change_mode(mode.size);
            }
        });
    }
    DISP_CHANGE_SUCCESSFUL
}

/// What the game asks for. Windows does not look at a value that is not mentioned in the fields.
macro_rules! wanted {
    ($mode:expr) => {
        $mode.as_ref().map(|mode| {
            let has = |field| mode.dmFields & field != 0;
            let size = if has(Gdi::DM_PELSWIDTH) && has(Gdi::DM_PELSHEIGHT) {
                (mode.dmPelsWidth as i32, mode.dmPelsHeight as i32)
            } else {
                (0, 0)
            };
            let rate = if has(Gdi::DM_DISPLAYFREQUENCY) {
                mode.dmDisplayFrequency
            } else {
                0
            };
            Mode::new(size, rate)
        })
    };
}

pub unsafe extern "system" fn change_display_settings_a(mode: *const DEVMODEA, flags: u32) -> i32 {
    pretend("ChangeDisplaySettingsA", wanted!(mode), flags)
}

pub unsafe extern "system" fn change_display_settings_w(mode: *const DEVMODEW, flags: u32) -> i32 {
    pretend("ChangeDisplaySettingsW", wanted!(mode), flags)
}

pub unsafe extern "system" fn change_display_settings_ex_a(
    _: *const u8,
    mode: *const DEVMODEA,
    _: HWND,
    flags: u32,
    _: *const c_void,
) -> i32 {
    pretend("ChangeDisplaySettingsExA", wanted!(mode), flags)
}

pub unsafe extern "system" fn change_display_settings_ex_w(
    _: *const u16,
    mode: *const DEVMODEW,
    _: HWND,
    flags: u32,
    _: *const c_void,
) -> i32 {
    pretend("ChangeDisplaySettingsExW", wanted!(mode), flags)
}

/// The mode of a monitor in the eyes of the game, if it is not the real one. There can be more than
/// one monitor, and this one has its upper left corner here.
fn visible_mode_at((left, top): (i32, i32)) -> Option<Mode> {
    let switched = window::current().map_or((0, 0), |view| (view.monitor.left, view.monitor.top));
    visible_mode().filter(|_| switched == (left, top))
}

/// The same for a monitor that is known by its handle
pub fn visible_mode_of(monitor: HMONITOR) -> Option<Mode> {
    let rect = window::monitor_rect(monitor)?;
    visible_mode_at((rect.left, rect.top))
}

/// Makes the rectangle of a monitor as large as the game believes the monitor to be
fn shrink(monitor: &mut RECT) {
    if let Some(Mode { size: (w, h), .. }) = visible_mode_at((monitor.left, monitor.top)) {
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
            if let Some(visible) = visible_mode_at((corner.x, corner.y)) {
                let (w, h) = visible.size;
                (mode.dmPelsWidth, mode.dmPelsHeight) = (w as u32, h as u32);
                mode.dmDisplayFrequency = visible.rate_on(mode.dmDisplayFrequency);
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
    let Some(Mode { size: (w, h), .. }) = visible_mode_at((0, 0)) else {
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

/// Windows calls a function of the game for each monitor, and it has to get the size that the game knows
pub unsafe extern "system" fn enum_display_monitors(
    dc: HDC,
    area: *const RECT,
    function: MONITORENUMPROC,
    data: LPARAM,
) -> BOOL {
    type Wanted = (MONITORENUMPROC, LPARAM);
    unsafe extern "system" fn tell(
        monitor: HMONITOR,
        dc: HDC,
        rect: *mut RECT,
        wanted: LPARAM,
    ) -> BOOL {
        let (function, data) = *(wanted as *const Wanted);
        let mut rect = *rect;
        shrink(&mut rect);
        function.map_or(0, |function| function(monitor, dc, &mut rect, data))
    }
    let wanted: Wanted = (function, data);
    Gdi::EnumDisplayMonitors(dc, area, Some(tell), &raw const wanted as LPARAM)
}

pub unsafe extern "system" fn system_parameters_info_a(
    action: u32,
    number: u32,
    data: *mut c_void,
    update: u32,
) -> BOOL {
    let ok = user32::SystemParametersInfoA(action, number, data, update);
    show_work_area(ok, action, data)
}

pub unsafe extern "system" fn system_parameters_info_w(
    action: u32,
    number: u32,
    data: *mut c_void,
    update: u32,
) -> BOOL {
    let ok = user32::SystemParametersInfoW(action, number, data, update);
    show_work_area(ok, action, data)
}

/// The first monitor without the task bar. Everything else that one can ask for is not about the size
/// of the screen.
unsafe fn show_work_area(ok: BOOL, action: u32, data: *mut c_void) -> BOOL {
    if ok != 0 && action == SPI_GETWORKAREA {
        let work = &mut *(data as *mut RECT);
        let shrunk_by = |index| user32::GetSystemMetrics(index) - get_system_metrics(index);
        work.right -= shrunk_by(SM_CXSCREEN);
        work.bottom -= shrunk_by(SM_CYSCREEN);
    }
    ok
}

pub unsafe extern "system" fn get_device_caps(dc: HDC, index: i32) -> i32 {
    let real = Gdi::GetDeviceCaps(dc, index);
    let size = match index as u32 {
        Gdi::HORZRES | Gdi::DESKTOPHORZRES => SM_CXSCREEN,
        Gdi::VERTRES | Gdi::DESKTOPVERTRES => SM_CYSCREEN,
        // It is zero for a printer
        Gdi::VREFRESH => {
            let mode = visible_mode_at((0, 0));
            return mode.map_or(real, |mode| mode.rate_on(real as u32) as i32);
        }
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
fn spans(rect: RECT) -> [Span; 2] {
    [
        (rect.left, rect.right - rect.left),
        (rect.top, rect.bottom - rect.top),
    ]
}

/// The coordinates of made-up input go from 0 to 65535, whatever the size of the screen is. This is
/// the pixel that such a coordinate stands for, as Windows calculates it.
pub fn pixel_at(place: i32, (from, size): Span) -> i32 {
    from + window::scale(place, size, 65536)
}

/// The way back, to the middle of the pixel
pub fn place_of(pixel: i32, (from, size): Span) -> i32 {
    window::scale(pixel - from, 65536, size) + 32768 / size.max(1)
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
    let p = view.cursor_target(POINT {
        x: pixel_at(x, across),
        y: pixel_at(y, down),
    });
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
        moved = window::pack(point.x - before.x, point.y - before.y) as i32;
    }
    moved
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

/// A game may remember where its window has been
pub unsafe extern "system" fn get_window_placement(
    hwnd: HWND,
    placement: *mut WINDOWPLACEMENT,
) -> BOOL {
    let ok = user32::GetWindowPlacement(hwnd, placement);
    let view = window::current().filter(|view| view.manages(hwnd));
    if let (true, Some(view)) = (ok != 0, view) {
        (*placement).rcNormalPosition = window::window_rect(view, hwnd);
    }
    ok
}

/// The desktop is a window as well, and many games ask it for the size of the screen
unsafe fn show_desktop(hwnd: HWND, ok: BOOL, rect: *mut RECT) -> BOOL {
    if ok != 0 && hwnd == user32::GetDesktopWindow() {
        shrink(&mut *rect);
    }
    ok
}

pub unsafe extern "system" fn get_window_long_a(hwnd: HWND, index: WINDOW_LONG_PTR_INDEX) -> i32 {
    window_long(hwnd, index, false, user32::GetWindowLongA(hwnd, index))
}

pub unsafe extern "system" fn get_window_long_w(hwnd: HWND, index: WINDOW_LONG_PTR_INDEX) -> i32 {
    window_long(hwnd, index, true, user32::GetWindowLongW(hwnd, index))
}

/// A game that is about to resize its window asks for the style, to know how large the frame is. The
/// procedure is that of the game, although ours is in front of it.
fn window_long(hwnd: HWND, index: WINDOW_LONG_PTR_INDEX, unicode: bool, real: i32) -> i32 {
    match (window::current(), index) {
        (_, GWL_WNDPROC) => window::procedure(hwnd, unicode).unwrap_or(real),
        (Some(view), GWL_STYLE) => window::style(view, hwnd, real as u32) as i32,
        (Some(view), GWL_EXSTYLE) => window::ex_style(view, hwnd, real as u32) as i32,
        _ => real,
    }
}

pub unsafe extern "system" fn set_window_long_a(
    hwnd: HWND,
    index: WINDOW_LONG_PTR_INDEX,
    value: i32,
) -> i32 {
    let before = get_window_long_a(hwnd, index);
    if index == GWL_WNDPROC && window::change_procedure(hwnd, false, value) {
        return before;
    }
    value_before(index, before, || user32::SetWindowLongA(hwnd, index, value))
}

pub unsafe extern "system" fn set_window_long_w(
    hwnd: HWND,
    index: WINDOW_LONG_PTR_INDEX,
    value: i32,
) -> i32 {
    let before = get_window_long_w(hwnd, index);
    if index == GWL_WNDPROC && window::change_procedure(hwnd, true, value) {
        return before;
    }
    value_before(index, before, || user32::SetWindowLongW(hwnd, index, value))
}

/// A game may keep the last style to bring it back later, so it has to be the one that the game knows
unsafe fn value_before(index: WINDOW_LONG_PTR_INDEX, known: i32, set: impl FnOnce() -> i32) -> i32 {
    // Zero may be the last value, or stand for an error
    SetLastError(0);
    let real = set();
    let has_worked = real != 0 || GetLastError() == 0;
    match index {
        GWL_STYLE | GWL_EXSTYLE if has_worked => known,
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
