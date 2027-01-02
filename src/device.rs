//! Direct3D 9 interception: a fullscreen device becomes a windowed one.

use crate::back_buffer;
use crate::back_buffer::BackBuffer;
use crate::back_buffer::behind_the_scenes;
use crate::clock::Clock;
use crate::com;
use crate::com::Object;
use crate::d3d9::DEVICE_LOST;
use crate::d3d9::DISCARD_DEPTH_STENCIL;
use crate::d3d9::DO_NOT_WAIT;
use crate::d3d9::DisplayMode;
use crate::d3d9::FORMAT_UNKNOWN;
use crate::d3d9::INTERVAL_DEFAULT;
use crate::d3d9::INTERVAL_IMMEDIATE;
use crate::d3d9::INTERVAL_ONE;
use crate::d3d9::LOCKABLE_BACK_BUFFER;
use crate::d3d9::MULTISAMPLE_NONE;
use crate::d3d9::PresentParams;
use crate::d3d9::SWAP_EFFECT_DISCARD;
use crate::d3d9::Viewport;
use crate::d3d9::check;
use crate::d3d9::device as real;
use crate::d3d9::direct3d;
use crate::d3d9::swap_chain as real_chain;
use crate::d3d9::unknown;
use crate::iat;
use crate::mouse;
use crate::owner;
use crate::owner::Cover;
use crate::owner::Device;
use crate::owner::device_of;
use crate::owner::failed;
use crate::owner::find;
use crate::owner::forget;
use crate::owner::has_a_say;
use crate::owner::may_take_the_screen;
use crate::owner::remember;
use crate::owner::take_the_screen;
use crate::owner::update;
use crate::owner::view_of;
use crate::pc;
use crate::release::release;
use crate::screen;
use crate::screen::Mode;
use crate::steam;
use crate::view;
use crate::view::Role;
use crate::view::View;
use crate::window;
use std::ffi::c_void;
use std::ptr::null;
use std::ptr::null_mut;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicI32;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::HMONITOR;
use windows_sys::core::HRESULT;

/// The player adds this to the command line of the game to give the whole screen to a regular
/// window. The game sees it too, so the name is one that no game has an option for.
pub const OPTION: &str = "-d3d9-borderless";

/// Whether the option is there
pub static EXPAND_WINDOWS: AtomicBool = AtomicBool::new(false);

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

/// How the device should cover the monitor, or `None` if it should be left alone
unsafe fn cover_for(device: &Device) -> Option<Cover> {
    let asked = &device.asked;
    let mode = screen::game_mode();
    let target = device.window();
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
        let game = Mode::new(size, asked.refresh_rate);
        return Some(Cover { game, role });
    }

    // A window next to the borderless one must not take the screen away from it
    let free = has_a_say(device.object) || view.is_some();
    let size = match (asked.width as i32, asked.height as i32) {
        (0, 0) => window(),
        size => size,
    };
    (EXPAND_WINDOWS.load(Relaxed) && free && is_large(size)).then_some(Cover {
        game: Mode::new(size, 0),
        role: Role::Window,
    })
}

unsafe fn enter(device: &Device, cover: Cover, stretched: bool) -> Option<View> {
    let Cover { game, role } = cover;
    window::enter(
        device.window(),
        device.monitor(),
        game.size,
        role,
        stretched,
    )
}

/// The parameters of a windowed device with a back buffer of this size, for a game that has asked for
/// something else
fn windowed(asked: PresentParams, (width, height): (i32, i32), window: HWND) -> PresentParams {
    PresentParams {
        width: width as u32,
        height: height as u32,
        window,
        windowed: 1,
        refresh_rate: 0,
        interval: match asked.interval {
            INTERVAL_DEFAULT | INTERVAL_ONE | INTERVAL_IMMEDIATE => asked.interval,
            _ => INTERVAL_ONE,
        },
        ..asked
    }
}

/// The same for a back buffer that the game does not get to see
fn windowed_for_us(asked: PresentParams, size: (i32, i32), window: HWND) -> PresentParams {
    PresentParams {
        format: FORMAT_UNKNOWN,
        multisample: MULTISAMPLE_NONE,
        multisample_quality: 0,
        swap_effect: SWAP_EFFECT_DISCARD,
        auto_depth_stencil: 0,
        flags: asked.flags & !(LOCKABLE_BACK_BUFFER | DISCARD_DEPTH_STENCIL),
        ..windowed(asked, size, window)
    }
}

/// How the frames of a device get to the monitor
#[derive(Clone, Copy, Default)]
struct Way {
    /// By way of the borderless window, or as the game wants it
    cover: Option<Cover>,
    back_buffer: Option<BackBuffer>,
    clock: Option<Clock>,
}

/// The real CreateDevice or Reset. With a view, the real back buffer is as large as the monitor,
/// and the game gets one of its own.
type Call<'a> =
    &'a dyn Fn(*mut PresentParams, Option<&View>) -> Result<Option<BackBuffer>, HRESULT>;

fn log_request(name: &str, device: &Device) {
    let asked = &device.asked;
    let kind = if asked.windowed == 0 {
        "fullscreen"
    } else {
        "windowed"
    };
    let rate = match asked.refresh_rate {
        0 => String::new(),
        rate => format!(" at {rate} Hz"),
    };
    crate::log!(
        "{name}: {}x{}, {kind}{rate}, format {}, multisampling {}, window {:p}, focus {:#x}",
        asked.width,
        asked.height,
        asked.format,
        asked.multisample,
        asked.window,
        device.focus
    );
}

/// The device gets a regular window. Only the one that draws into the borderless window, or the one that
/// comes after it, may turn that window back into a regular one.
unsafe fn leave_alone(device: &Device, params: &mut PresentParams) {
    if has_a_say(device.object) {
        crate::log!("a regular window, left alone (see {OPTION} in the README)");
        owner::give_the_window_back();
        return;
    }
    crate::log!("not the main device, left alone");
    let view = window::current().filter(|view| view.manages(device.window()));
    if let (Some(view), (0, 0)) = (view, (params.width, params.height)) {
        // It should be as large as the window, but the window is larger than the game knows
        (params.width, params.height) = (view.game.0 as u32, view.game.1 as u32);
    }
}

/// Prepares the window and the parameters and makes the call, in more than one way if necessary
unsafe fn with_borderless(
    name: &str,
    device: &Device,
    params: *mut PresentParams,
    call: Call,
) -> Result<Way, HRESULT> {
    let asked = device.asked;
    log_request(name, device);
    let as_asked = move || call(params, None).map(|_| Way::default());
    let Some(cover) = cover_for(device) else {
        leave_alone(device, &mut *params);
        return as_asked();
    };
    let Some(mut view) = enter(device, cover, false) else {
        return as_asked();
    };
    let game = cover.game.size;
    // Waiting is up to us if the game wants to wait at all
    let clock = (asked.interval != INTERVAL_IMMEDIATE).then(|| Clock::of(device.monitor()));
    let interval = |ours: PresentParams| PresentParams {
        interval: if clock.is_some_and(|clock| clock.tick.is_some()) {
            INTERVAL_IMMEDIATE
        } else {
            ours.interval
        },
        ..ours
    };

    let done = |ours: PresentParams, back_buffer| {
        crate::log!(
            "{name}: ok, the device is windowed, with a back buffer of {}x{}",
            ours.width,
            ours.height
        );
        // The game finds what it has asked for, together with the values that Direct3D has filled
        // in. It will hand the same structure to the next Reset.
        *params = PresentParams {
            width: game.0 as u32,
            height: game.1 as u32,
            format: match asked.format {
                FORMAT_UNKNOWN => ours.format,
                format => format,
            },
            back_buffers: ours.back_buffers,
            ..asked
        };
        Way {
            cover: Some(cover),
            back_buffer,
            clock,
        }
    };

    if !view.stretched {
        let mut ours = interval(windowed_for_us(asked, view.monitor_size(), view.window()));
        match call(&mut ours, Some(&view)) {
            Ok(back_buffer) => return Ok(done(ours, back_buffer)),
            Err(DEVICE_LOST) => return not_now(name),
            Err(hr) => crate::log!("{name}: {hr:#010x}, no back buffer of the size of the monitor"),
        }
        view = match enter(device, cover, true) {
            Some(view) => view,
            None => return as_asked(),
        };
    }
    for format in [asked.format, FORMAT_UNKNOWN] {
        let mut ours = interval(PresentParams {
            format,
            ..windowed(asked, game, view.window())
        });
        match call(&mut ours, None) {
            Ok(_) => return Ok(done(ours, None)),
            Err(DEVICE_LOST) => return not_now(name),
            Err(hr) => crate::log!("{name}: {hr:#010x}, windowed mode failed with format {format}"),
        }
    }
    crate::log!("{name}: falling back to real fullscreen");
    owner::give_the_window_back();
    as_asked()
}

/// It is not about the parameters, so other ones would not help. The game is going to try it again.
fn not_now(name: &str) -> Result<Way, HRESULT> {
    crate::log!("{name}: the device is lost for now");
    Err(DEVICE_LOST)
}

/// Writes down who is in front of these methods of Direct3D, if anybody is
unsafe fn log_go_between(object: Object, methods: &[(&str, usize)]) {
    let mut found: Vec<(String, Vec<&str>)> = Vec::new();
    for &(name, method) in methods {
        let module = iat::runs_in(com::original(object, method));
        match found.iter_mut().find(|(known, _)| *known == module) {
            Some((_, names)) => names.push(name),
            None => found.push((module, vec![name])),
        }
    }
    found.retain(|(module, _)| !module.eq_ignore_ascii_case("d3d9.dll"));
    for (module, names) in found {
        let go = if names.len() == 1 { "goes" } else { "go" };
        crate::log!("{} {go} to {module} first", names.join(", "));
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
    let mut device = Device {
        object: 0,
        factory: factory as usize,
        monitor: direct3d::get_adapter_monitor(d3d, adapter) as usize,
        focus: focus as usize,
        asked: *params,
        late_tried: false,
        back_buffer: None,
        cover: None,
        chain: 0,
        clock: None,
    };
    iat::patch_game_modules();
    pc::log_graphics_card(d3d, adapter);
    iat::log_foreign_modules();
    steam::find_overlay();
    log_go_between(d3d, &[("CreateDevice", direct3d::create_device::INDEX)]);

    let result = with_borderless("CreateDevice", &device, params, &|p, view| {
        check(direct3d::create_device(
            d3d, adapter, kind, focus, flags, p, out,
        ))?;
        replace_methods(*out);
        let back_buffer = behind_the_scenes(|| own_back_buffer(*out, view, &device.asked));
        if back_buffer.is_err() {
            release(*out);
            *out = null_mut();
        }
        back_buffer
    });
    let way = match result {
        Ok(way) => way,
        Err(hr) => return failed(hr),
    };
    device.object = *out as usize;
    device.asked.format = (*params).format;
    device.back_buffer = way.back_buffer;
    device.cover = way.cover;
    device.clock = way.clock;
    device.chain = replace_chain_methods(*out);
    remember(device);
    take_the_screen(device.object, way.cover);
    0
}

/// Gives a back buffer of its own to the game if there is a view
unsafe fn own_back_buffer(
    device: Object,
    view: Option<&View>,
    asked: &PresentParams,
) -> Result<Option<BackBuffer>, HRESULT> {
    view.map(|view| BackBuffer::create(device, view, asked))
        .transpose()
}

/// Gets between the game and a new device
unsafe fn replace_methods(device: Object) {
    // There may have been another one at this address
    forget(device);
    log_go_between(
        device,
        &[
            ("Present", real::present::INDEX),
            ("Reset", real::reset::INDEX),
            ("Release", unknown::release::INDEX),
            // An overlay that draws there sees two of them for each frame, that of the game and ours
            ("EndScene", real::end_scene::INDEX),
        ],
    );
    com::replace(
        device,
        real::METHODS,
        &[
            (unknown::release::INDEX, release as *const ()),
            (real::get_direct3d::INDEX, get_direct3d as *const ()),
            (real::get_display_mode::INDEX, get_display_mode as *const ()),
            (
                real::set_cursor_position::INDEX,
                set_cursor_position as *const (),
            ),
            (real::reset::INDEX, reset as *const ()),
            (real::present::INDEX, present as *const ()),
            (real::get_back_buffer::INDEX, get_back_buffer as *const ()),
            (
                real::get_front_buffer_data::INDEX,
                get_front_buffer_data as *const (),
            ),
            (real::set_viewport::INDEX, set_viewport as *const ()),
        ],
    );
}

/// A game can also get to the screen by way of the swap chain. Returns the chain, or zero if there is
/// none.
unsafe fn replace_chain_methods(device: Object) -> usize {
    let mut chain = null_mut();
    if real::get_swap_chain(device, 0, &mut chain) < 0 {
        return 0;
    }
    com::replace(
        chain,
        real_chain::METHODS,
        &[
            (real_chain::present::INDEX, chain_present as *const ()),
            (
                real_chain::get_front_buffer_data::INDEX,
                chain_get_front_buffer_data as *const (),
            ),
            (
                real_chain::get_back_buffer::INDEX,
                chain_get_back_buffer as *const (),
            ),
            (
                real_chain::get_display_mode::INDEX,
                chain_get_display_mode as *const (),
            ),
            (
                real_chain::get_parameters::INDEX,
                chain_get_parameters as *const (),
            ),
        ],
    );
    // It stays where it is: it belongs to the device
    unknown::release(chain);
    chain as usize
}

unsafe extern "system" fn get_direct3d(this: Object, out: *mut Object) -> HRESULT {
    let hr = real::get_direct3d(this, out);
    if let (0.., Some(device)) = (hr, known_to_game(find(this))) {
        // The reference is counted already: the wrapper hands it over to the real object
        *out = device.factory as Object;
    }
    hr
}

unsafe extern "system" fn reset(this: Object, params: *mut PresentParams) -> HRESULT {
    let Some(old) = find(this) else {
        crate::log!("Reset: a device that should be gone");
        return real::reset(this, params);
    };
    let device = Device {
        asked: *params,
        late_tried: false,
        back_buffer: None,
        cover: None,
        chain: 0,
        clock: None,
        ..old
    };
    remember(device);
    if let Some(back_buffer) = old.back_buffer {
        back_buffer.release(this);
    }
    let result = with_borderless("Reset", &device, params, &|p, view| {
        behind_the_scenes(|| {
            check(real::reset(this, p))?;
            own_back_buffer(this, view, &device.asked)
        })
    });
    let way = match result {
        Ok(way) => way,
        Err(hr) => return failed(hr),
    };
    let chain = replace_chain_methods(this);
    let format = (*params).format;
    update(this, |d| {
        d.asked.format = format;
        d.cover = way.cover;
        (d.back_buffer, d.chain, d.clock) = (way.back_buffer, chain, way.clock)
    });
    take_the_screen(device.object, way.cover);
    0
}

/// Puts the display mode that the game believes in into the place of the real one
pub unsafe fn show_mode(monitor: HMONITOR, mode: *mut DisplayMode) {
    if let Some(visible) = screen::visible_mode_of(monitor) {
        let ((width, height), mode) = (visible.size, &mut *mode);
        (mode.width, mode.height) = (width as u32, height as u32);
        mode.refresh_rate = visible.rate_on(mode.refresh_rate);
    }
}

unsafe extern "system" fn get_display_mode(
    this: Object,
    chain: u32,
    out: *mut DisplayMode,
) -> HRESULT {
    let hr = real::get_display_mode(this, chain, out);
    if let (0.., Some(device)) = (hr, known_to_game(find(this))) {
        show_mode(device.monitor(), out);
    }
    hr
}

/// The device, if it is the game that wants to know something about it
fn known_to_game(device: Option<Device>) -> Option<Device> {
    device.filter(|_| !back_buffer::is_behind_the_scenes())
}

/// What the game has to find instead of the real back buffer
fn in_place_of_real(device: Option<Device>) -> Option<(BackBuffer, PresentParams)> {
    let device = known_to_game(device)?;
    Some((device.back_buffer?, device.asked))
}

unsafe extern "system" fn get_back_buffer(
    this: Object,
    chain: u32,
    index: u32,
    kind: i32,
    out: *mut Object,
) -> HRESULT {
    match in_place_of_real(find(this)) {
        Some((back_buffer, asked)) if chain == 0 && index < asked.back_buffers.max(1) => {
            *out = back_buffer.get();
            0
        }
        _ => real::get_back_buffer(this, chain, index, kind, out),
    }
}

/// What is on the screen of the game. The real method copies the whole monitor, and it does not take
/// a surface of another size.
unsafe extern "system" fn get_front_buffer_data(this: Object, chain: u32, to: Object) -> HRESULT {
    let ours = in_place_of_real(find(this)).filter(|_| chain == 0);
    match ours.map(|(back_buffer, _)| back_buffer.read(this, to)) {
        Some(Ok(())) => 0,
        _ => real::get_front_buffer_data(this, chain, to),
    }
}

unsafe extern "system" fn chain_get_back_buffer(
    this: Object,
    index: u32,
    kind: i32,
    out: *mut Object,
) -> HRESULT {
    match in_place_of_real(device_of(this)) {
        Some((back_buffer, asked)) if index < asked.back_buffers.max(1) => {
            *out = back_buffer.get();
            0
        }
        _ => real_chain::get_back_buffer(this, index, kind, out),
    }
}

unsafe extern "system" fn chain_get_front_buffer_data(this: Object, to: Object) -> HRESULT {
    let device = device_of(this);
    let ours = in_place_of_real(device).zip(device);
    match ours.map(|((back_buffer, _), device)| back_buffer.read(device.object as Object, to)) {
        Some(Ok(())) => 0,
        _ => real_chain::get_front_buffer_data(this, to),
    }
}

unsafe extern "system" fn chain_get_display_mode(this: Object, out: *mut DisplayMode) -> HRESULT {
    let hr = real_chain::get_display_mode(this, out);
    if let (0.., Some(device)) = (hr, known_to_game(device_of(this))) {
        show_mode(device.monitor(), out);
    }
    hr
}

unsafe extern "system" fn chain_get_parameters(this: Object, out: *mut PresentParams) -> HRESULT {
    let hr = real_chain::get_parameters(this, out);
    let device = known_to_game(device_of(this)).filter(|device| device.cover.is_some());
    if let (0.., Some(device)) = (hr, device) {
        let real = *out;
        let (width, height) = match device.back_buffer {
            Some(back_buffer) => back_buffer.size(),
            None => (real.width, real.height),
        };
        *out = PresentParams {
            width,
            height,
            back_buffers: real.back_buffers,
            window: device.window(),
            ..device.asked
        };
    }
    hr
}

/// The Direct3D hardware cursor: in windowed mode these coordinates go straight to SetCursorPos
unsafe extern "system" fn set_cursor_position(this: Object, x: i32, y: i32, flags: u32) {
    let p = POINT { x, y };
    let p = view_of(this).map_or(p, |view| mouse::target(view, p));
    real::set_cursor_position(this, p.x, p.y, flags);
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
    // An overlay draws into the whole monitor
    let view = view_of(this).filter(|_| !back_buffer::is_behind_the_scenes());
    if let (Some(view), Some(viewport)) = (view, viewport.as_ref()) {
        let mut drawn = DRAWN.lock().unwrap();
        match between_bars(*viewport, view.game) {
            Some(area) => *drawn = Some((view.game, area)),
            None => {
                drawn.get_or_insert((view.game, view::whole(view.game)));
            }
        }
    }
    real::set_viewport(this, viewport)
}

/// Gives the screen to a device that is already there, if it may have it. Either another device had
/// taken it, or the game has only now asked for a display mode as large as its window.
unsafe fn enter_late(this: Object) -> Option<View> {
    let device = find(this)?;
    if device.late_tried || !may_take_the_screen(&device) {
        return None;
    }
    let cover = match device.cover {
        None if device.asked.windowed != 0 => cover_for(&device)?,
        // This one has had the screen before. The game may have hidden the window since then.
        Some(cover) if window::is_visible(device.window()) => cover,
        _ => return None,
    };
    update(this, |d| d.late_tried = true);
    crate::log!("the window of a device that is already there gets the whole screen");
    // The back buffer cannot get another size without a Reset
    let view = enter(&device, cover, device.back_buffer.is_none())?;
    update(this, |d| (d.late_tried, d.cover) = (false, Some(cover)));
    take_the_screen(device.object, Some(cover));
    Some(view)
}

/// Some checks are not free, and twice a second is often enough. So many frames are from one of them to
/// the next. It is a prime number, so each of several devices has its turn.
pub const CHECK_EVERY: u32 = 31;

/// The borderless window, if the next frame of `device` goes there. Also does what has to be done from
/// time to time.
unsafe fn prepare_frame(device: Object) -> Option<View> {
    static FRAMES: AtomicU32 = AtomicU32::new(0);
    static OVERLAY_WAS_OPEN: AtomicBool = AtomicBool::new(false);
    let time_to_check = FRAMES.fetch_add(1, Relaxed).is_multiple_of(CHECK_EVERY);
    // Without the screen, this one has no place for its picture
    let is_waiting = || find(device).is_some_and(|device| device.cover.is_some());
    let view = match view_of(device) {
        None if time_to_check || is_waiting() => enter_late(device),
        view => view,
    }?;
    if time_to_check {
        let drawn = DRAWN.lock().unwrap().take();
        if let Some((game, area)) = drawn {
            window::set_area(game, area);
        }
        view.clean_bars();
    }
    let overlay_is_open = steam::overlay_is_open();
    let has_changed = OVERLAY_WAS_OPEN.swap(overlay_is_open, Relaxed) != overlay_is_open;
    if time_to_check || has_changed {
        // Windows drops the cursor clip when the active window changes, so put it back
        window::current().unwrap_or(view).confine_cursor();
    }
    Some(view)
}

/// Shows the next frame of the device. `whole` sends all of it to a window, and null means that of the
/// device. `as_asked` does what the game wants.
unsafe fn show_frame(
    device: Object,
    whole: impl Fn(HWND) -> HRESULT,
    as_asked: impl Fn() -> HRESULT,
) -> HRESULT {
    static LAST_ERROR: AtomicI32 = AtomicI32::new(0);
    if back_buffer::is_behind_the_scenes() {
        return as_asked();
    }
    let view = prepare_frame(device);
    let known = find(device);
    let back_buffer = known.and_then(|device| device.back_buffer);
    let hr = behind_the_scenes(|| match (back_buffer, &view) {
        (Some(back_buffer), _) => back_buffer.show(device, view.as_ref(), || whole(null_mut())),
        // Direct3D itself stretches the whole frame to the size of the window
        (None, Some(view)) => whole(view.window()),
        (None, None) => as_asked(),
    });
    if view.is_some() {
        window::picture_shown();
    }
    if hr < 0 && LAST_ERROR.swap(hr, Relaxed) != hr {
        crate::log!("Present: {hr:#010x}");
    }
    if let Some((device, clock)) = known.and_then(|device| Some((device, device.clock?))) {
        clock.wait(device.pictures(), screen::refresh_rate());
    }
    hr
}

unsafe extern "system" fn present(
    this: Object,
    src: *const c_void,
    dst: *const c_void,
    hwnd: HWND,
    dirty: *const c_void,
) -> HRESULT {
    show_frame(
        this,
        |window| real::present(this, null(), null(), window, null()),
        || real::present(this, src, dst, hwnd, dirty),
    )
}

/// The same by way of the swap chain
unsafe extern "system" fn chain_present(
    this: Object,
    src: *const c_void,
    dst: *const c_void,
    hwnd: HWND,
    dirty: *const c_void,
    flags: u32,
) -> HRESULT {
    let as_asked = || real_chain::present(this, src, dst, hwnd, dirty, flags);
    let Some(device) = device_of(this) else {
        return as_asked();
    };
    // The game has to wait after the frame in any case. If Direct3D refused the frame because it is busy,
    // the game would wait once more for the same one.
    let flags = flags & !DO_NOT_WAIT;
    show_frame(
        device.object as Object,
        |window| real_chain::present(this, null(), null(), window, null(), flags),
        as_asked,
    )
}

/// Forgets the devices and what they have drawn. Some tests leave one behind, and the next test has
/// nothing to do with it.
#[cfg(test)]
pub fn start_over() {
    owner::start_over();
    *DRAWN.lock().unwrap() = None;
}
