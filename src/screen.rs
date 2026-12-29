//! The display mode, the screen and the window as the game sees them.

use crate::subclass;
use crate::view;
use crate::window;
use std::ffi::c_void;
use std::ptr::null;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::LPARAM;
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
use windows_sys::Win32::UI::WindowsAndMessaging as user32;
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
use windows_sys::Win32::UI::WindowsAndMessaging::SPI_GETWORKAREA;
use windows_sys::Win32::UI::WindowsAndMessaging::SYSTEM_METRICS_INDEX;
use windows_sys::Win32::UI::WindowsAndMessaging::WINDOW_LONG_PTR_INDEX;
use windows_sys::Win32::UI::WindowsAndMessaging::WINDOWPLACEMENT;
use windows_sys::core::BOOL;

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

pub unsafe extern "system" fn get_client_rect(hwnd: HWND, rect: *mut RECT) -> BOOL {
    match window::current() {
        Some(view) if view.manages(hwnd) => {
            *rect = view::whole(view.game);
            1
        }
        _ => show_desktop(hwnd, user32::GetClientRect(hwnd, rect), rect),
    }
}

pub unsafe extern "system" fn get_window_rect(hwnd: HWND, rect: *mut RECT) -> BOOL {
    match window::current() {
        Some(view) if view.manages(hwnd) => {
            *rect = subclass::window_rect(view, hwnd);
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
        (*placement).rcNormalPosition = subclass::window_rect(view, hwnd);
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
    let framed = || window::current().and_then(|view| subclass::with_a_frame(view, hwnd));
    match index {
        GWL_WNDPROC => subclass::procedure(hwnd, unicode).unwrap_or(real),
        GWL_STYLE => framed().map_or(real, |window| window.style(real as u32) as i32),
        GWL_EXSTYLE => framed().map_or(real, |window| window.ex_style(real as u32) as i32),
        _ => real,
    }
}

pub unsafe extern "system" fn set_window_long_a(
    hwnd: HWND,
    index: WINDOW_LONG_PTR_INDEX,
    value: i32,
) -> i32 {
    let before = get_window_long_a(hwnd, index);
    if index == GWL_WNDPROC && subclass::change_procedure(hwnd, false, value) {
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
    if index == GWL_WNDPROC && subclass::change_procedure(hwnd, true, value) {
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
