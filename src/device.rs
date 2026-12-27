//! Direct3D 9 interception: a fullscreen device becomes a windowed one.
//!
//! The frames of one device go to the borderless window. Any other device is left alone: the game,
//! or one of its libraries, may create a tiny device for its own needs while the main one is busy
//! with the picture.

use crate::com;
use crate::com::Object;
use crate::iat;
use crate::screen;
use crate::window;
use crate::window::Role;
use crate::window::View;
use std::ffi::c_void;
use std::mem::transmute;
use std::ptr::null;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicI32;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::HMONITOR;
use windows_sys::core::BOOL;
use windows_sys::core::HRESULT;

/// D3DPRESENT_PARAMETERS from d3d9types.h; windows-sys has no Direct3D 9 types
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PresentParams {
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub back_buffers: u32,
    pub multisample: u32,
    pub multisample_quality: u32,
    pub swap_effect: u32,
    pub window: HWND,
    pub windowed: BOOL,
    pub auto_depth_stencil: BOOL,
    pub depth_stencil_format: u32,
    pub flags: u32,
    pub refresh_rate: u32,
    pub interval: u32,
}

// Nothing but numbers and a window handle inside
unsafe impl Send for PresentParams {}

/// D3DVIEWPORT9 from d3d9types.h: the part of the screen that the game is going to draw into
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Viewport {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub min_z: f32,
    pub max_z: f32,
}

const D3DFMT_UNKNOWN: u32 = 0;
// Windowed mode accepts only these three presentation intervals
const INTERVAL_DEFAULT: u32 = 0;
const INTERVAL_ONE: u32 = 1;
const INTERVAL_IMMEDIATE: u32 = 0x8000_0000;

type GetAdapterMonitor = unsafe extern "system" fn(Object, u32) -> HMONITOR;
type CreateDevice = unsafe extern "system" fn(
    Object,
    u32,
    i32,
    HWND,
    u32,
    *mut PresentParams,
    *mut Object,
) -> HRESULT;
type Release = unsafe extern "system" fn(Object) -> u32;
type GetDirect3D = unsafe extern "system" fn(Object, *mut Object) -> HRESULT;
type Reset = unsafe extern "system" fn(Object, *mut PresentParams) -> HRESULT;
type SetCursorPosition = unsafe extern "system" fn(Object, i32, i32, u32);
type Present =
    unsafe extern "system" fn(Object, *const c_void, *const c_void, HWND, *const c_void) -> HRESULT;
type SetViewport = unsafe extern "system" fn(Object, *const Viewport) -> HRESULT;

// Method indices in the IDirect3D9 vtable, from d3d9.h
const GET_ADAPTER_MONITOR: usize = 15;
pub const CREATE_DEVICE: usize = 16;

// Method indices in the IDirect3DDevice9 vtable, from d3d9.h
const RELEASE: usize = 2;
const GET_DIRECT3D: usize = 6;
const SET_CURSOR_POSITION: usize = 11;
const RESET: usize = 16;
const PRESENT: usize = 17;
const SET_VIEWPORT: usize = 47;
/// How many methods IDirect3DDevice9 has
const METHODS: usize = 119;

/// What is known about one device
#[derive(Clone, Copy)]
struct Device {
    object: usize,
    /// The Direct3D object that the game has created it with
    factory: usize,
    /// Monitor and focus window from CreateDevice; Reset does not receive them
    monitor: usize,
    focus: usize,
    /// What the game asked for last time
    asked: PresentParams,
    /// `enter_late` gets one attempt per CreateDevice or Reset
    late_tried: bool,
}

static DEVICES: Mutex<Vec<Device>> = Mutex::new(Vec::new());

/// The device whose frames go to the borderless window, or zero
static OWNER: AtomicUsize = AtomicUsize::new(0);

/// The player adds this to the command line of the game to give the whole screen to a regular
/// window. The game sees it too, so the name is one that no game has an option for.
pub const OPTION: &str = "-d3d9-borderless";

/// Whether the option is there
pub static EXPAND_WINDOWS: AtomicBool = AtomicBool::new(false);

fn find(object: Object) -> Option<Device> {
    let devices = DEVICES.lock().unwrap();
    devices
        .iter()
        .copied()
        .find(|d| d.object == object as usize)
}

fn remember(device: Device) {
    let mut devices = DEVICES.lock().unwrap();
    devices.retain(|d| d.object != device.object);
    devices.push(device);
}

fn forget(object: Object) {
    let object = object as usize;
    DEVICES.lock().unwrap().retain(|d| d.object != object);
    // The window stays as it is: most likely the game is about to create the next device
    let _ = OWNER.compare_exchange(object, 0, Relaxed, Relaxed);
}

/// The size of the screen to emulate, if the device is meant to cover the whole screen. Not every
/// such device is a fullscreen one: some games switch the display to `mode` themselves and create
/// a windowed device of the same size.
pub fn fullscreen_size(
    asked: &PresentParams,
    mode: Option<(i32, i32)>,
    window: impl FnOnce() -> (i32, i32),
) -> Option<(i32, i32)> {
    let mut size = (asked.width as i32, asked.height as i32);
    if asked.windowed != 0 {
        // A zero size means "same as the window"
        if size == (0, 0) {
            size = window();
        }
        if Some(size) != mode {
            return None;
        }
    }
    Some(size).filter(|&(w, h)| w > 0 && h > 0)
}

/// Whether a device of this size can be the one that draws the game. The devices that games and
/// their libraries create for their own needs are tiny.
fn is_large((w, h): (i32, i32)) -> bool {
    w >= 320 && h >= 200
}

/// The size of the game screen and what the window is to the game, or `None` if the device should be
/// left alone
unsafe fn game_screen(device: &Device) -> Option<((i32, i32), Role)> {
    let asked = &device.asked;
    let mode = screen::game_mode();
    let target = window::target(device.focus as HWND, asked.window);
    let view = window::current().filter(|view| view.manages(target));
    // The borderless window is as large as the monitor, but the game does not know that
    let window = || match (view, mode) {
        (Some(_), Some(mode)) => mode,
        (Some(view), None) => view.game,
        (None, _) => window::client_size(target),
    };
    if let Some(size) = fullscreen_size(asked, mode, window) {
        let role = if asked.windowed == 0 {
            Role::Fullscreen
        } else {
            Role::Screen
        };
        return Some((size, role));
    }

    // A window next to the borderless one must not take the screen away from it
    let owner = OWNER.load(Relaxed);
    let free = owner == 0 || owner == device.object || view.is_some();
    let size = match (asked.width as i32, asked.height as i32) {
        (0, 0) => window(),
        size => size,
    };
    (EXPAND_WINDOWS.load(Relaxed) && free && is_large(size)).then_some((size, Role::Window))
}

unsafe fn enter(device: &Device, game: (i32, i32), role: Role) -> Option<HWND> {
    let target = window::target(device.focus as HWND, device.asked.window);
    window::enter(target, device.monitor as HMONITOR, game, role)
}

/// Prepares the window and the parameters. `None` means that this device should be left alone.
unsafe fn make_borderless(device: &Device) -> Option<PresentParams> {
    let asked = device.asked;
    let Some((game, role)) = game_screen(device) else {
        // A regular window. Only the device that draws into the borderless window, or the one that
        // comes after it, may turn that window back into a regular one.
        let owner = OWNER.load(Relaxed);
        if owner == 0 || owner == device.object {
            crate::log!("a regular window, left alone (see {OPTION} in the README)");
            OWNER.store(0, Relaxed);
            window::leave();
        } else {
            crate::log!("not the main device, left alone");
        }
        return None;
    };
    let window = enter(device, game, role)?;
    let interval = match asked.interval {
        INTERVAL_DEFAULT | INTERVAL_ONE | INTERVAL_IMMEDIATE => asked.interval,
        _ => INTERVAL_ONE,
    };
    Some(PresentParams {
        width: game.0 as u32,
        height: game.1 as u32,
        window,
        windowed: 1,
        refresh_rate: 0,
        interval,
        ..asked
    })
}

/// Shared by CreateDevice and Reset. `call` runs the real method with the given parameters. Also
/// tells whether the frames of this device should go to the borderless window.
unsafe fn with_borderless(
    name: &str,
    device: &Device,
    params: *mut PresentParams,
    call: impl Fn(*mut PresentParams) -> HRESULT,
) -> (HRESULT, bool) {
    let asked = device.asked;
    crate::log!(
        "{name}: {}x{}, {}, format {}, multisampling {}, window {:p}, focus {:#x}",
        asked.width,
        asked.height,
        if asked.windowed == 0 {
            "fullscreen"
        } else {
            "windowed"
        },
        asked.format,
        asked.multisample,
        asked.window,
        device.focus
    );
    let Some(mut ours) = make_borderless(device) else {
        return (call(params), false);
    };

    let mut hr = call(&mut ours);
    if hr < 0 {
        crate::log!("{name}: {hr:#010x}, retrying with the desktop format");
        ours.format = D3DFMT_UNKNOWN;
        hr = call(&mut ours);
    }
    if hr < 0 {
        crate::log!("{name}: {hr:#010x}, windowed mode failed, falling back to real fullscreen");
        OWNER.store(0, Relaxed);
        window::leave();
        return (call(params), false);
    }
    crate::log!("{name}: ok, the device is windowed");
    // Direct3D writes the actual values back. Pass them on, but let the game believe that it is
    // fullscreen: it will hand the same structure to the next Reset.
    *params = PresentParams {
        windowed: asked.windowed,
        refresh_rate: asked.refresh_rate,
        window: asked.window,
        interval: asked.interval,
        format: asked.format,
        ..ours
    };
    (hr, true)
}

/// Writes down who is in front of a method of Direct3D, if anybody is
unsafe fn log_go_between(name: &str, method: usize) {
    let module = iat::runs_in(method);
    if !module.eq_ignore_ascii_case("d3d9.dll") {
        crate::log!("{name} goes to {module} first");
    }
}

/// `IDirect3D9::CreateDevice` as the game gets it. `d3d` is the real object, and `factory` is the
/// one that the game knows.
#[allow(clippy::too_many_arguments)]
pub unsafe fn create(
    d3d: Object,
    factory: Object,
    adapter: u32,
    kind: i32,
    focus: HWND,
    flags: u32,
    params: *mut PresentParams,
    out: *mut Object,
) -> HRESULT {
    let real: CreateDevice = transmute(com::original(d3d, CREATE_DEVICE));
    let monitor: GetAdapterMonitor = transmute(com::original(d3d, GET_ADAPTER_MONITOR));
    let mut device = Device {
        object: 0,
        factory: factory as usize,
        monitor: monitor(d3d, adapter) as usize,
        focus: focus as usize,
        asked: *params,
        late_tried: false,
    };
    iat::patch_game_modules();
    iat::log_foreign_modules();
    log_go_between("CreateDevice", real as usize);

    let (hr, borderless) = with_borderless("CreateDevice", &device, params, |p| {
        real(d3d, adapter, kind, focus, flags, p, out)
    });
    if hr >= 0 {
        log_go_between("Present", com::original(*out, PRESENT));
        com::replace(
            *out,
            METHODS,
            &[
                (RELEASE, release as *const ()),
                (GET_DIRECT3D, get_direct3d as *const ()),
                (SET_CURSOR_POSITION, set_cursor_position as *const ()),
                (RESET, reset as *const ()),
                (PRESENT, present as *const ()),
                (SET_VIEWPORT, set_viewport as *const ()),
            ],
        );
        device.object = *out as usize;
        remember(device);
        if borderless {
            OWNER.store(device.object, Relaxed);
        }
    }
    hr
}

unsafe extern "system" fn release(this: Object) -> u32 {
    let real: Release = transmute(com::original(this, RELEASE));
    let left = real(this);
    if left == 0 {
        forget(this);
    }
    left
}

unsafe extern "system" fn get_direct3d(this: Object, out: *mut Object) -> HRESULT {
    let real: GetDirect3D = transmute(com::original(this, GET_DIRECT3D));
    let hr = real(this, out);
    if let (0.., Some(device)) = (hr, find(this)) {
        // The reference is counted already: the wrapper hands it over to the real object
        *out = device.factory as Object;
    }
    hr
}

unsafe extern "system" fn reset(this: Object, params: *mut PresentParams) -> HRESULT {
    let real: Reset = transmute(com::original(this, RESET));
    let Some(mut device) = find(this) else {
        return real(this, params);
    };
    device.asked = *params;
    device.late_tried = false;
    remember(device);
    let (hr, borderless) = with_borderless("Reset", &device, params, |p| real(this, p));
    if borderless {
        OWNER.store(device.object, Relaxed);
    }
    hr
}

/// The borderless window, if `device` draws into it
fn view_of(device: Object) -> Option<View> {
    window::current().filter(|_| OWNER.load(Relaxed) == device as usize)
}

/// The Direct3D hardware cursor: in windowed mode these coordinates go straight to SetCursorPos
unsafe extern "system" fn set_cursor_position(this: Object, x: i32, y: i32, flags: u32) {
    let real: SetCursorPosition = transmute(com::original(this, SET_CURSOR_POSITION));
    let p = POINT { x, y };
    let p = view_of(this).map_or(p, |view| view.cursor_target(p));
    real(this, p.x, p.y, flags)
}

/// The part of the game screen between two black bars that the game draws by itself, if this is
/// what the viewport looks like: a picture for an old monitor in the middle of a wide screen. A
/// narrower one could be a playing field with something useful at its sides.
pub fn between_bars(viewport: Viewport, game: (i32, i32)) -> Option<RECT> {
    let [left, top, width, height] =
        [viewport.x, viewport.y, viewport.width, viewport.height].map(|v| v as i32);
    let (right, bottom) = (left.saturating_add(width), top.saturating_add(height));
    let full_height = (top, bottom) == (0, game.1);
    let in_the_middle = left > 0 && (game.0 - right - left).abs() <= 1;
    // 5:4 or wider, rounded
    let wide_enough = (width + 1) * 4 >= height * 5;
    (full_height && in_the_middle && wide_enough).then_some(RECT {
        left,
        top,
        right,
        bottom,
    })
}

/// Where the game has been drawing since the last check, with its display mode. The bars themselves
/// are drawn into the whole screen, so one viewport between them is enough to know about them.
static DRAWN: Mutex<Option<((i32, i32), RECT)>> = Mutex::new(None);

unsafe extern "system" fn set_viewport(this: Object, viewport: *const Viewport) -> HRESULT {
    let real: SetViewport = transmute(com::original(this, SET_VIEWPORT));
    if let (Some(view), Some(viewport)) = (view_of(this), viewport.as_ref()) {
        let mut drawn = DRAWN.lock().unwrap();
        match between_bars(*viewport, view.game) {
            Some(area) => *drawn = Some((view.game, area)),
            None => {
                drawn.get_or_insert((view.game, window::whole(view.game)));
            }
        }
    }
    real(this, viewport)
}

/// The game already has a windowed device and only now asked for a display mode, or the window can
/// have the screen now
unsafe fn enter_late(this: Object) -> Option<View> {
    let mut device = find(this)?;
    if device.asked.windowed == 0 || device.late_tried || OWNER.load(Relaxed) != 0 {
        return None;
    }
    let (game, role) = game_screen(&device)?;
    device.late_tried = true;
    remember(device);
    crate::log!("expanding the window of a device that is already there");
    enter(&device, game, role)?;
    OWNER.store(device.object, Relaxed);
    window::current()
}

unsafe extern "system" fn present(
    this: Object,
    src: *const c_void,
    dst: *const c_void,
    hwnd: HWND,
    dirty: *const c_void,
) -> HRESULT {
    static FRAMES: AtomicU32 = AtomicU32::new(0);
    static LAST_ERROR: AtomicI32 = AtomicI32::new(0);
    let real: Present = transmute(com::original(this, PRESENT));
    // These checks are not free, and twice a second is often enough
    let time_to_check = FRAMES.fetch_add(1, Relaxed).is_multiple_of(30);
    let view = match view_of(this) {
        None if time_to_check => enter_late(this),
        view => view,
    };
    let Some(view) = view else {
        return real(this, src, dst, hwnd, dirty);
    };
    if time_to_check {
        let drawn = DRAWN.lock().unwrap().take();
        if let Some((game, area)) = drawn {
            window::set_area(game, area);
        }
        // Windows drops the cursor clip when the active window changes, so put it back
        window::current().unwrap_or(view).confine_cursor();
        view.clean_bars();
    }
    // The whole frame goes to the canvas; Direct3D itself stretches it to the size of that window
    let hr = real(this, null(), null(), view.canvas, null());
    if hr < 0 && LAST_ERROR.swap(hr, Relaxed) != hr {
        crate::log!("Present: {hr:#010x}");
    }
    hr
}
