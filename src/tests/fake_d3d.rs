//! A stand-in for Direct3D 9: COM objects that write down how they are called.
//!
//! A test plays the part of the game. It calls methods through the vtable and so gets into the
//! replacements from `device.rs` and `release.rs`, which call the methods below as if they were the
//! real ones.
//!
//! The objects keep the rules of Direct3D that are easy to break: everything has to be released
//! before a reset and before the device goes, nothing may be used after that, a new render target
//! changes the viewport. They also have the habits of Direct3D that are easy to forget, those of
//! Windows and those of Wine.

use crate::com::Object;
use crate::d3d9;
use crate::d3d9::A8R8G8B8;
use crate::d3d9::AdapterIdentifier;
use crate::d3d9::DO_NOT_WAIT;
use crate::d3d9::DisplayMode;
use crate::d3d9::FORMAT_UNKNOWN;
use crate::d3d9::INVALID_CALL;
use crate::d3d9::MULTISAMPLE_NONE;
use crate::d3d9::PresentParams;
use crate::d3d9::SurfaceDesc;
use crate::d3d9::Viewport;
use crate::d3d9::Z_ENABLE;
use crate::factory;
use crate::tests::clock::RATE;
use crate::tests::clock::every_picture;
use crate::tests::helpers::edges;
use crate::tests::helpers::is_in_dll_main;
use crate::tests::helpers::method;
use crate::tests::helpers::primary_monitor;
use crate::tests::helpers::rect;
use crate::window;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::io::Write;
use std::io::stderr;
use std::mem::forget;
use std::mem::take;
use std::mem::transmute;
use std::process;
use std::ptr::null;
use std::ptr::null_mut;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::thread;
use windows_sys::Wdk::Graphics::Direct3D::D3DKMT_WAITFORVERTICALBLANKEVENT;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::NTSTATUS;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::HMONITOR;
use windows_sys::core::BOOL;
use windows_sys::core::HRESULT;

const NOT_FOUND: HRESULT = 0x8876_0866_u32 as HRESULT;
/// The graphics card is busy, and the program does not want to wait for it
pub const STILL_DRAWING: HRESULT = 0x8876_021c_u32 as HRESULT;

/// The format of the desktop
pub const X8R8G8B8: u32 = 22;

/// (left, top, right, bottom)
type Edges = (i32, i32, i32, i32);

/// Calls a method as a program does it, by way of the vtable: `call!(device::reset(object, params))`
macro_rules! call {
    ($($path:ident)::+($object:expr $(, $argument:expr)* $(,)?)) => {{
        let address = method($object, d3d9::$($path::)+INDEX);
        transmute::<usize, d3d9::$($path::)+Method>(address)($object $(, $argument)*)
    }};
}

/// A call that has reached Direct3D
#[derive(Clone, Copy)]
pub enum Call {
    CheckDeviceFormat([u32; 6]),
    CreateDevice(PresentParams),
    Reset(PresentParams),
    Present(Frame),
    SetCursorPosition(i32, i32),
    /// With the left edge and the width
    SetViewport(u32, u32),
    /// With the number of samples and whether it can be locked
    CreateRenderTarget(u32, BOOL),
    /// With the render target
    Clear(Object),
    /// From one surface to another, into this part of it
    StretchRect(Object, Object, Edges),
    /// From this render target into the memory
    GetRenderTargetData(Object),
    /// With the number of references that are left
    ReleaseDevice(u32),
    /// Not a call of Direct3D: somebody waits for the monitor
    Wait,
}

// Nothing but numbers, window handles and addresses inside
unsafe impl Send for Call {}

/// How a frame gets to the monitor
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// The window that `Present` has got. Null means that of the device.
    pub window: HWND,
    /// Where the frame is in the back buffer, if it has been copied there right before
    pub place: Option<Edges>,
}

static CALLS: Mutex<Vec<(usize, Call)>> = Mutex::new(Vec::new());

/// What a game with a mind of its own is going to do, for the message if Direct3D gives up on it
pub static STORY: Mutex<String> = Mutex::new(String::new());

/// What a test wants to go in another way than usual
struct Wishes {
    /// What CreateDevice and Reset are going to return; success when there is nothing here
    results: VecDeque<HRESULT>,
    /// The index of a method of the device that does not work
    refused: Option<usize>,
    overlay: Option<Overlay>,
    /// What the game has loaded on another thread, if it does that
    loaded: Option<Vec<usize>>,
    /// The handle of the monitor, if it is not the real one
    monitor: Option<usize>,
    /// Whether the device is that of Windows and not that of Wine. The one of Wine asks its swap
    /// chain for the back buffer by way of the vtable. The one of Windows is held for a moment
    /// whenever one of its objects gets back a reference, even if that is not the last one.
    windows: bool,
}

/// Something that draws over the picture and creates objects of its own for that. These hold the
/// device, so the overlay is behind `Release` as well: when nobody else holds the device any more, it
/// gives them back.
struct Overlay {
    habit: Habit,
    /// The device that it has met
    device: usize,
    /// What it has created there so far
    objects: Vec<usize>,
    /// Whether it is counting or cleaning up. What it does meanwhile does not matter to it.
    is_busy: bool,
}

/// How an overlay finds out that nobody else holds the device
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Habit {
    /// It counts the references before it lets a `Release` through. As any other program it takes one
    /// by way of the vtable, but then it gives this one back past its own function.
    CountsBefore,
    /// It looks at what `Release` has returned
    LooksAfter,
    /// It counts after a `Release`, and does all of it by way of the vtable
    CountsAfter,
    /// It does not care, and the device stays for as long as the overlay does
    Careless,
}

impl Habit {
    /// Whether the overlay holds the device itself, too, and not only by its objects
    fn holds_device(self) -> bool {
        matches!(self, Self::CountsBefore | Self::LooksAfter)
    }

    /// How many references an overlay has
    pub fn references(self) -> u32 {
        OBJECTS + u32::from(self.holds_device())
    }
}

const WRONG_NUMBER: &str = "a wrong number of references for an overlay";

/// How many objects an overlay creates
const OBJECTS: u32 = 2;

static WISHES: Mutex<Wishes> = Mutex::new(Wishes {
    results: VecDeque::new(),
    refused: None,
    overlay: None,
    loaded: None,
    monitor: None,
    windows: false,
});

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn write_down(object: Object, call: Call) {
    lock(&CALLS).push((object as usize, call));
}

fn is_refused(method: usize) -> bool {
    lock(&WISHES).refused == Some(method)
}

pub fn viewport(x: u32, y: u32, width: u32, height: u32) -> Viewport {
    let (min_z, max_z) = (0.0, 1.0);
    Viewport {
        x,
        y,
        width,
        height,
        min_z,
        max_z,
    }
}

// --- Objects --------------------------------------------------------------------------------------

const TABLE_SIZE: usize = d3d9::device::METHODS;

/// An object of any kind. COM wants the pointer to the vtable to come first.
#[repr(C)]
struct Com {
    vtable: *mut usize,
    /// Direct3D of Windows keeps the vtable of a device in the device itself
    table: [usize; TABLE_SIZE],
    references: u32,
    /// Whether the last reference is gone, and the object with it
    is_gone: bool,
    /// The device that this object belongs to. As long as somebody holds the object, the object
    /// holds the device.
    device: Object,
    /// Whether the object has come with the device. It stays, even if nobody holds it.
    implicit: bool,
    kind: Kind,
}

enum Kind {
    Direct3D,
    Device(State),
    SwapChain,
    Surface(SurfaceDesc),
    StateBlock,
}

struct State {
    direct3d: Object,
    focus: HWND,
    params: PresentParams,
    chain: Object,
    back_buffer: Object,
    targets: [Object; 4],
    depth: Object,
    viewport: Viewport,
    scissor: RECT,
    z_enable: u32,
    /// How many objects of this device there are, besides those that have come with it
    children: u32,
}

type Methods = &'static [(usize, *const ())];

const DEVICE: Methods = &[
    (1, add_ref as *const ()),
    (2, release_device as *const ()),
    (6, get_direct3d as *const ()),
    (8, get_display_mode as *const ()),
    (11, set_cursor_position as *const ()),
    (14, get_swap_chain as *const ()),
    (16, reset as *const ()),
    (17, present as *const ()),
    (18, get_back_buffer as *const ()),
    (28, create_render_target as *const ()),
    (29, create_depth_stencil as *const ()),
    (32, get_render_target_data as *const ()),
    (33, get_front_buffer_data as *const ()),
    (34, stretch_rect as *const ()),
    (35, color_fill as *const ()),
    (37, set_render_target as *const ()),
    (38, get_render_target as *const ()),
    (39, set_depth_stencil as *const ()),
    (40, get_depth_stencil as *const ()),
    (43, clear as *const ()),
    (47, set_viewport as *const ()),
    (48, get_viewport as *const ()),
    (57, set_render_state as *const ()),
    (BEGIN_STATE_BLOCK, begin_state_block as *const ()),
    (END_STATE_BLOCK, end_state_block as *const ()),
    (75, set_scissor_rect as *const ()),
    (76, get_scissor_rect as *const ()),
];

fn methods_of(kind: &Kind) -> Methods {
    match kind {
        Kind::Direct3D => &[
            (0, query_interface as *const ()),
            (1, add_ref as *const ()),
            (2, release as *const ()),
            (5, get_adapter_identifier as *const ()),
            (8, get_adapter_display_mode as *const ()),
            (10, check_device_format as *const ()),
            (15, get_adapter_monitor as *const ()),
            (16, create_device as *const ()),
        ],
        Kind::Device(_) => DEVICE,
        Kind::SwapChain => &[
            (1, add_ref as *const ()),
            (2, release as *const ()),
            (3, chain_present as *const ()),
            (4, chain_get_front_buffer_data as *const ()),
            (5, chain_get_back_buffer as *const ()),
            (7, chain_get_display_mode as *const ()),
            (9, chain_get_parameters as *const ()),
        ],
        Kind::Surface(_) => &[
            (1, add_ref as *const ()),
            (2, release as *const ()),
            (12, get_desc as *const ()),
        ],
        Kind::StateBlock => &[(2, release as *const ())],
    }
}

/// Fills a vtable, no matter what is there already
fn fill(table: &mut [usize; TABLE_SIZE], methods: Methods) {
    table.fill(unexpected as *const () as usize);
    for (index, method) in methods {
        table[*index] = *method as usize;
    }
}

/// Objects are never freed, so no two of them ever have the same address
fn new_object(device: Object, implicit: bool, kind: Kind) -> Object {
    let com = Box::leak(Box::new(Com {
        vtable: null_mut(),
        table: [0; TABLE_SIZE],
        references: 0,
        is_gone: false,
        device,
        implicit,
        kind,
    }));
    com.vtable = com.table.as_mut_ptr();
    fill(&mut com.table, methods_of(&com.kind));
    let object = (&raw mut *com).cast();
    if !implicit {
        if !device.is_null() {
            state(device).children += 1;
        }
        unsafe { add_ref(object) };
    }
    object
}

fn com<'a>(object: Object) -> &'a mut Com {
    let com = unsafe { &mut *object.cast::<Com>() };
    if com.is_gone {
        give_up("an object that has been released already");
    }
    com
}

fn state<'a>(device: Object) -> &'a mut State {
    match &mut com(device).kind {
        Kind::Device(state) => state,
        _ => give_up("something else instead of a device"),
    }
}

fn desc_of(surface: Object) -> SurfaceDesc {
    match com(surface).kind {
        Kind::Surface(desc) => desc,
        _ => give_up("something else instead of a surface"),
    }
}

/// Stands in for the function that waits for the monitor
pub unsafe extern "system" fn wait(output: *const D3DKMT_WAITFORVERTICALBLANKEVENT) -> NTSTATUS {
    write_down(null_mut(), Call::Wait);
    every_picture(output)
}

/// Ends the whole run: a panic cannot leave a method of Direct3D, and Wine would wait for a debugger
/// after a crash
fn give_up(what: &str) -> ! {
    let thread = thread::current();
    let test = thread.name().unwrap_or("a test");
    // `eprintln!` would keep it until the test has ended
    let _ = writeln!(stderr(), "{test}: Direct3D has got {what}");
    let story = lock(&STORY);
    if !story.is_empty() {
        let _ = writeln!(stderr(), "after {story}");
    }
    process::exit(101);
}

extern "system" fn unexpected() {
    give_up("a call of a method that nobody should use");
}

unsafe extern "system" fn add_ref(this: Object) -> u32 {
    let com = com(this);
    if com.references == 0 && !com.device.is_null() {
        call!(unknown::add_ref(com.device));
    }
    com.references += 1;
    com.references
}

unsafe extern "system" fn release(this: Object) -> u32 {
    let com = com(this);
    if com.references == 0 {
        give_up("an object back that nobody holds");
    }
    let is_held = !com.device.is_null() && lock(&WISHES).windows;
    if is_held {
        call!(unknown::add_ref(com.device));
    }
    com.references -= 1;
    let left = com.references;
    com.is_gone = left == 0 && !com.implicit;
    if let Kind::Device(state) = &com.kind {
        write_down(this, Call::ReleaseDevice(left));
        if left == 0 && state.children > 0 {
            give_up("the last reference to a device that still has other objects");
        }
    }
    let ends_a_driver = matches!(com.kind, Kind::Device(_) | Kind::Direct3D);
    if left == 0 && ends_a_driver && is_in_dll_main() {
        give_up("a last reference from a DllMain, where a driver may wait forever");
    }
    if left == 0 && !com.device.is_null() {
        if !com.implicit {
            state(com.device).children -= 1;
        }
        // Direct3D of Wine does it by way of the vtable, too
        call!(unknown::release(com.device));
    }
    if is_held {
        call!(unknown::release(com.device));
    }
    left
}

/// The same for a device, where an overlay may have put itself in front of the method
unsafe extern "system" fn release_device(this: Object) -> u32 {
    let Some(habit) = begin_to_count(this) else {
        return release(this);
    };
    let is_alone = |count| count == habit.references();
    let left = match habit {
        Habit::CountsBefore => {
            call!(unknown::add_ref(this));
            if is_alone(release(this) - 1) {
                give_back_overlay(this);
            }
            release(this)
        }
        Habit::LooksAfter => {
            let left = release(this);
            if is_alone(left) {
                if give_back_overlay(this) != 0 {
                    give_up(WRONG_NUMBER);
                }
                0
            } else {
                left
            }
        }
        Habit::CountsAfter => {
            let left = release(this);
            if left == 0 {
                left
            } else {
                call!(unknown::add_ref(this));
                if is_alone(call!(unknown::release(this))) {
                    give_back_overlay(this);
                }
                left
            }
        }
        Habit::Careless => release(this),
    };
    if let Some(overlay) = &mut lock(&WISHES).overlay {
        overlay.is_busy = false;
    }
    left
}

/// If there is an overlay that has met this device, and it is not busy already
fn begin_to_count(device: Object) -> Option<Habit> {
    let mut wishes = lock(&WISHES);
    let overlay = wishes.overlay.as_mut()?;
    let has_met = overlay.device == device as usize && !overlay.objects.is_empty();
    if !has_met || overlay.is_busy {
        return None;
    }
    overlay.is_busy = true;
    Some(overlay.habit)
}

/// The overlay gives back what it has. Returns how many references to the device are left then, if
/// it has heard that.
unsafe fn give_back_overlay(device: Object) -> u32 {
    let mut wishes = lock(&WISHES);
    let Some(overlay) = wishes.overlay.as_mut() else {
        return 0;
    };
    let (objects, habit) = (take(&mut overlay.objects), overlay.habit);
    drop(wishes);
    if objects.is_empty() {
        return 0;
    }
    for object in objects {
        call!(unknown::release(object as Object));
    }
    match habit {
        // Past its own function, again
        Habit::CountsBefore => release(device),
        // As any other program
        Habit::LooksAfter => call!(unknown::release(device)),
        _ => 0,
    }
}

// --- IDirect3D9 -----------------------------------------------------------------------------------

unsafe extern "system" fn query_interface(
    this: Object,
    _: *const c_void,
    out: *mut Object,
) -> HRESULT {
    add_ref(this);
    *out = this;
    0
}

unsafe extern "system" fn check_device_format(
    this: Object,
    adapter: u32,
    kind: u32,
    adapter_format: u32,
    usage: u32,
    resource: u32,
    format: u32,
) -> HRESULT {
    let arguments = [adapter, kind, adapter_format, usage, resource, format];
    write_down(this, Call::CheckDeviceFormat(arguments));
    INVALID_CALL
}

unsafe extern "system" fn get_adapter_identifier(
    _: Object,
    _: u32,
    _: u32,
    _: *mut AdapterIdentifier,
) -> HRESULT {
    INVALID_CALL
}

unsafe extern "system" fn get_adapter_monitor(_: Object, _: u32) -> HMONITOR {
    let another = lock(&WISHES).monitor;
    another.map_or(primary_monitor().0, |monitor| monitor as HMONITOR)
}

unsafe extern "system" fn get_adapter_display_mode(
    _: Object,
    _: u32,
    out: *mut DisplayMode,
) -> HRESULT {
    let (width, height) = monitor_size();
    *out = DisplayMode {
        width,
        height,
        refresh_rate: RATE,
        format: X8R8G8B8,
    };
    0
}

/// No device in these tests is a fullscreen one, unless nothing else works. So the monitor is what it
/// has always been.
fn monitor_size() -> (u32, u32) {
    let monitor = primary_monitor().1;
    (monitor.right as u32, monitor.bottom as u32)
}

unsafe extern "system" fn create_device(
    this: Object,
    _: u32,
    _: i32,
    focus: HWND,
    _: u32,
    params: *mut PresentParams,
    out: *mut Object,
) -> HRESULT {
    write_down(this, Call::CreateDevice(*params));
    let hr = lock(&WISHES).results.pop_front().unwrap_or(0);
    if hr >= 0 {
        let device = State {
            direct3d: this,
            focus,
            params: *params,
            chain: null_mut(),
            back_buffer: null_mut(),
            targets: [null_mut(); 4],
            depth: null_mut(),
            viewport: Viewport::default(),
            scissor: RECT::default(),
            z_enable: 0,
            children: 0,
        };
        *out = new_object(null_mut(), false, Kind::Device(device));
        state(*out).chain = new_object(*out, true, Kind::SwapChain);
        begin(*out, params);
    }
    hr
}

// --- IDirect3DDevice9 -----------------------------------------------------------------------------

/// How a device is after CreateDevice and Reset
unsafe fn begin(device: Object, params: *mut PresentParams) {
    // Direct3D tells the program what it has got
    let window = window::target(state(device).focus, (*params).window);
    if ((*params).width, (*params).height) == (0, 0) {
        let (width, height) = window::client_size(window);
        ((*params).width, (*params).height) = (width as u32, height as u32);
    }
    if (*params).format == FORMAT_UNKNOWN {
        (*params).format = X8R8G8B8;
    }
    (*params).back_buffers = (*params).back_buffers.max(1);
    // Only the swap chain tells which window it is
    let params = PresentParams { window, ..*params };
    let surface = |format| {
        let desc = SurfaceDesc {
            format,
            multisample: params.multisample,
            multisample_quality: params.multisample_quality,
            width: params.width,
            height: params.height,
            ..Default::default()
        };
        new_object(device, true, Kind::Surface(desc))
    };
    let state = state(device);
    state.params = params;
    state.back_buffer = surface(params.format);
    state.targets = [null_mut(); 4];
    set_render_target(device, 0, state.back_buffer);
    let has_depth = params.auto_depth_stencil != 0;
    state.z_enable = has_depth.into();
    state.depth = if has_depth {
        surface(params.depth_stencil_format)
    } else {
        null_mut()
    };
}

unsafe extern "system" fn get_direct3d(this: Object, out: *mut Object) -> HRESULT {
    *out = state(this).direct3d;
    add_ref(*out);
    0
}

unsafe extern "system" fn get_display_mode(this: Object, _: u32, out: *mut DisplayMode) -> HRESULT {
    // Direct3D of Wine does it by way of the vtable, too
    call!(swap_chain::get_display_mode(state(this).chain, out))
}

unsafe extern "system" fn set_cursor_position(this: Object, x: i32, y: i32, _: u32) {
    write_down(this, Call::SetCursorPosition(x, y));
}

unsafe extern "system" fn reset(this: Object, params: *mut PresentParams) -> HRESULT {
    write_down(this, Call::Reset(*params));
    // The overlay will create everything again with the next frame
    give_back_overlay(this);
    if state(this).children > 0 {
        return INVALID_CALL;
    }
    let hr = lock(&WISHES).results.pop_front().unwrap_or(0);
    if hr >= 0 {
        begin(this, params);
    }
    hr
}

unsafe extern "system" fn present(
    this: Object,
    _: *const c_void,
    _: *const c_void,
    window: HWND,
    _: *const c_void,
) -> HRESULT {
    show(this, window);
    0
}

unsafe fn show(device: Object, window: HWND) {
    let state = state(device);
    let place = match lock(&CALLS).last() {
        Some((_, Call::StretchRect(_, to, place))) if *to == state.back_buffer => Some(*place),
        _ => None,
    };
    // An overlay draws now. It asks for the back buffer, or it draws into the render target and
    // takes it for the back buffer.
    let mut found = null_mut();
    call!(device::get_back_buffer(device, 0, 0, 0, &mut found));
    let others = null_mut();
    if found != state.back_buffer || state.targets != [found, others, others, others] {
        give_up("something else for an overlay instead of the back buffer");
    }
    if !state.depth.is_null() {
        let [target, depth] = [found, state.depth].map(desc_of);
        if (target.width, target.multisample) != (depth.width, depth.multisample) {
            give_up("a depth buffer that does not fit the render target");
        }
    }
    call!(unknown::release(found));
    // Its viewport is as large as the real back buffer, and it must not find a function of this DLL
    let before = state.viewport;
    let (width, height) = monitor_size();
    call!(device::set_viewport(device, &viewport(0, 0, width, height)));
    state.viewport = before;
    call!(device::get_direct3d(device, &mut found));
    if found != state.direct3d {
        give_up("something else for an overlay instead of the real Direct3D");
    }
    release(found);
    // It may also want to know who else holds the device
    let known = [
        references(device) + 1,
        call!(unknown::add_ref(device)),
        call!(unknown::release(device)) + 1,
    ];
    if known != [known[0]; 3] {
        give_up(WRONG_NUMBER);
    }
    let is_new = |overlay: &Overlay| overlay.objects.is_empty();
    if lock(&WISHES).overlay.as_ref().is_some_and(is_new) {
        let create = |_| new_object(device, false, Kind::StateBlock) as usize;
        let objects = (0..OBJECTS).map(create).collect();
        let mut wishes = lock(&WISHES);
        let overlay = wishes.overlay.as_mut().unwrap();
        (overlay.objects, overlay.device) = (objects, device as usize);
        let holds_device = overlay.habit.holds_device();
        drop(wishes);
        if holds_device {
            call!(unknown::add_ref(device));
        }
    }
    // Meanwhile the game loads something on another thread
    if lock(&WISHES).loaded.is_some() {
        let device = device as usize;
        let load = move || new_object(device as Object, false, Kind::StateBlock) as usize;
        let loaded = thread::spawn(load).join().unwrap_or_default();
        lock(&WISHES).loaded.as_mut().unwrap().push(loaded);
    }
    write_down(device, Call::Present(Frame { window, place }));
}

unsafe extern "system" fn get_swap_chain(this: Object, index: u32, out: *mut Object) -> HRESULT {
    if is_refused(14) || index > 0 {
        return INVALID_CALL;
    }
    hand_out(state(this).chain, out)
}

unsafe extern "system" fn get_back_buffer(
    this: Object,
    _: u32,
    index: u32,
    kind: i32,
    out: *mut Object,
) -> HRESULT {
    let chain = state(this).chain;
    if lock(&WISHES).windows {
        return chain_get_back_buffer(chain, index, kind, out);
    }
    call!(swap_chain::get_back_buffer(chain, index, kind, out))
}

unsafe extern "system" fn create_render_target(
    this: Object,
    width: u32,
    height: u32,
    format: u32,
    multisample: u32,
    multisample_quality: u32,
    lockable: BOOL,
    out: *mut Object,
    _: *mut c_void,
) -> HRESULT {
    if is_refused(28) || format == FORMAT_UNKNOWN {
        return INVALID_CALL;
    }
    write_down(this, Call::CreateRenderTarget(multisample, lockable));
    let desc = SurfaceDesc {
        format,
        multisample,
        multisample_quality,
        width,
        height,
        ..Default::default()
    };
    *out = new_object(this, false, Kind::Surface(desc));
    0
}

unsafe extern "system" fn create_depth_stencil(
    this: Object,
    width: u32,
    height: u32,
    format: u32,
    multisample: u32,
    multisample_quality: u32,
    _: BOOL,
    out: *mut Object,
    _: *mut c_void,
) -> HRESULT {
    let desc = SurfaceDesc {
        format,
        multisample,
        multisample_quality,
        width,
        height,
        ..Default::default()
    };
    *out = new_object(this, false, Kind::Surface(desc));
    0
}

unsafe extern "system" fn stretch_rect(
    this: Object,
    from: Object,
    _: *const RECT,
    to: Object,
    area: *const RECT,
    _: u32,
) -> HRESULT {
    let has_samples = desc_of(from).multisample != MULTISAMPLE_NONE;
    let whole = desc_of(to);
    // Multisampling goes away in a copy of the same size only
    if is_refused(34) || (has_samples && !area.is_null()) {
        return INVALID_CALL;
    }
    let whole = (0, 0, whole.width as i32, whole.height as i32);
    let area = area.as_ref().copied().map_or(whole, edges);
    write_down(this, Call::StretchRect(from, to, area));
    0
}

/// Copies nothing but surfaces that are alike, except that one of them is in the memory
unsafe extern "system" fn get_render_target_data(
    this: Object,
    from: Object,
    to: Object,
) -> HRESULT {
    let ([from_desc, to_desc], none) = ([from, to].map(desc_of), MULTISAMPLE_NONE);
    let look = |d: SurfaceDesc| (d.width, d.height, d.format);
    if look(from_desc) != look(to_desc) || from_desc.multisample != none {
        return INVALID_CALL;
    }
    write_down(this, Call::GetRenderTargetData(from));
    0
}

unsafe extern "system" fn get_front_buffer_data(this: Object, _: u32, to: Object) -> HRESULT {
    let chain = state(this).chain;
    if lock(&WISHES).windows {
        return chain_get_front_buffer_data(chain, to);
    }
    call!(swap_chain::get_front_buffer_data(chain, to))
}

unsafe extern "system" fn color_fill(
    _: Object,
    surface: Object,
    _: *const RECT,
    _: u32,
) -> HRESULT {
    desc_of(surface);
    0
}

unsafe extern "system" fn set_render_target(this: Object, index: u32, target: Object) -> HRESULT {
    let state = state(this);
    if index == 0 || !target.is_null() {
        let desc = desc_of(target);
        if index == 0 {
            state.viewport = viewport(0, 0, desc.width, desc.height);
            state.scissor = rect(0, 0, desc.width as i32, desc.height as i32);
        }
    }
    state.targets[index as usize] = target;
    0
}

/// Gives the caller one more reference to an object, if there is one
unsafe fn hand_out(object: Object, out: *mut Object) -> HRESULT {
    *out = object;
    if object.is_null() {
        return NOT_FOUND;
    }
    add_ref(object);
    0
}

unsafe extern "system" fn get_render_target(this: Object, index: u32, out: *mut Object) -> HRESULT {
    hand_out(state(this).targets[index as usize], out)
}

unsafe extern "system" fn set_depth_stencil(this: Object, depth: Object) -> HRESULT {
    if !depth.is_null() {
        desc_of(depth);
    }
    state(this).depth = depth;
    0
}

unsafe extern "system" fn get_depth_stencil(this: Object, out: *mut Object) -> HRESULT {
    hand_out(state(this).depth, out)
}

unsafe extern "system" fn clear(
    this: Object,
    _: u32,
    _: *const RECT,
    _: u32,
    _: u32,
    _: f32,
    _: u32,
) -> HRESULT {
    write_down(this, Call::Clear(state(this).targets[0]));
    0
}

unsafe extern "system" fn set_viewport(this: Object, viewport: *const Viewport) -> HRESULT {
    let viewport = *viewport;
    write_down(this, Call::SetViewport(viewport.x, viewport.width));
    state(this).viewport = viewport;
    0
}

unsafe extern "system" fn get_viewport(this: Object, out: *mut Viewport) -> HRESULT {
    *out = state(this).viewport;
    0
}

unsafe extern "system" fn set_render_state(this: Object, name: u32, value: u32) -> HRESULT {
    if name == Z_ENABLE {
        state(this).z_enable = value;
    }
    0
}

unsafe extern "system" fn set_scissor_rect(this: Object, area: *const RECT) -> HRESULT {
    state(this).scissor = *area;
    0
}

unsafe extern "system" fn get_scissor_rect(this: Object, out: *mut RECT) -> HRESULT {
    *out = state(this).scissor;
    0
}

const BEGIN_STATE_BLOCK: usize = 60;
const END_STATE_BLOCK: usize = 61;

/// Direct3D of Windows may need other methods while a state block is recorded, so it fills the whole
/// vtable of the device anew, and once more after that.
unsafe extern "system" fn begin_state_block(this: Object) -> HRESULT {
    fill(&mut com(this).table, DEVICE);
    0
}

unsafe extern "system" fn end_state_block(this: Object, out: *mut Object) -> HRESULT {
    fill(&mut com(this).table, DEVICE);
    *out = new_object(this, false, Kind::StateBlock);
    0
}

// --- Objects that belong to a device --------------------------------------------------------------

unsafe extern "system" fn get_desc(this: Object, out: *mut SurfaceDesc) -> HRESULT {
    *out = desc_of(this);
    0
}

unsafe extern "system" fn chain_present(
    this: Object,
    _: *const c_void,
    _: *const c_void,
    window: HWND,
    _: *const c_void,
    flags: u32,
) -> HRESULT {
    if flags & DO_NOT_WAIT != 0 {
        // This graphics card is always busy
        return STILL_DRAWING;
    }
    show(com(this).device, window);
    0
}

/// A windowed device copies what is on the monitor, and all of it
unsafe extern "system" fn chain_get_front_buffer_data(_: Object, to: Object) -> HRESULT {
    let desc = desc_of(to);
    if (desc.width, desc.height) != monitor_size() {
        return INVALID_CALL;
    }
    0
}

unsafe extern "system" fn chain_get_display_mode(this: Object, out: *mut DisplayMode) -> HRESULT {
    get_adapter_display_mode(this, 0, out)
}

unsafe extern "system" fn chain_get_back_buffer(
    this: Object,
    index: u32,
    _: i32,
    out: *mut Object,
) -> HRESULT {
    let state = state(com(this).device);
    if index >= state.params.back_buffers {
        return INVALID_CALL;
    }
    hand_out(state.back_buffer, out)
}

unsafe extern "system" fn chain_get_parameters(this: Object, out: *mut PresentParams) -> HRESULT {
    *out = state(com(this).device).params;
    0
}

// --- What the tests use ---------------------------------------------------------------------------

/// IDirect3D9
pub struct Direct3D {
    /// As the game gets it from this DLL
    pub object: Object,
    /// As Direct3D has made it
    pub real: Object,
}

impl Direct3D {
    /// Forgets whatever other tests have done, so hold the `exclusive` guard
    pub fn new() -> Self {
        lock(&CALLS).clear();
        let mut wishes = lock(&WISHES);
        wishes.results.clear();
        (wishes.refused, wishes.overlay, wishes.loaded) = (None, None, None);
        (wishes.monitor, wishes.windows) = (None, false);
        let real = new_object(null_mut(), false, Kind::Direct3D);
        let object = unsafe { factory::wrap(real) };
        Self { object, real }
    }

    /// Asks whether the device supports a format, with these six arguments
    pub fn check_device_format(&self, [a, b, c, d, e, f]: [u32; 6]) -> HRESULT {
        type Method = unsafe extern "system" fn(Object, u32, u32, u32, u32, u32, u32) -> HRESULT;
        unsafe {
            let check: Method = transmute(method(self.object, 10));
            check(self.object, a, b, c, d, e, f)
        }
    }

    /// The arguments of every such call that has reached the real object
    pub fn checked_formats(&self) -> Vec<[u32; 6]> {
        self.calls(|this, call| match call {
            Call::CheckDeviceFormat(arguments) if this == self.real => Some(arguments),
            _ => None,
        })
    }

    /// The interface that the game gets if it asks for one more
    pub fn query_interface(&self) -> Object {
        let mut found = null_mut();
        let hr = unsafe { call!(direct3d::query_interface(self.object, null(), &mut found)) };
        assert_eq!(hr, 0);
        found
    }

    pub fn release(&self) -> u32 {
        unsafe { call!(unknown::release(self.object)) }
    }

    /// How many times the real object still has to be released
    pub fn references(&self) -> u32 {
        references(self.real)
    }

    /// The display mode of the first monitor
    pub fn display_mode(&self) -> (u32, u32) {
        let mode = self.mode();
        (mode.width, mode.height)
    }

    pub fn refresh_rate(&self) -> u32 {
        self.mode().refresh_rate
    }

    fn mode(&self) -> DisplayMode {
        let mut mode = DisplayMode::default();
        let get = || unsafe {
            call!(direct3d::get_adapter_display_mode(
                self.object,
                0,
                &mut mode
            ))
        };
        assert_eq!({ get }(), 0);
        mode
    }

    pub fn create_device(
        &self,
        focus: HWND,
        params: &mut PresentParams,
    ) -> Result<Device, HRESULT> {
        self.create_device_with(0, focus, params)
    }

    pub fn create_device_with(
        &self,
        flags: u32,
        focus: HWND,
        params: *mut PresentParams,
    ) -> Result<Device, HRESULT> {
        let mut device = null_mut();
        let hr = unsafe {
            call!(direct3d::create_device(
                self.object,
                0,
                1,
                focus,
                flags,
                params,
                &mut device
            ))
        };
        d3d9::check(hr).map(|()| Device(device))
    }

    /// Makes the next calls of CreateDevice and Reset end like this
    pub fn will_return(&self, results: &[HRESULT]) {
        lock(&WISHES).results.extend(results);
    }

    /// The next calls work again
    pub fn will_return_nothing(&self) {
        lock(&WISHES).results.clear();
    }

    /// Makes a method of the devices fail from now on, given by its index
    pub fn will_refuse(&self, method: usize) {
        lock(&WISHES).refused = Some(method);
    }

    /// An overlay is going to notice the next frame
    pub fn will_meet_an_overlay(&self, habit: Habit) {
        lock(&WISHES).overlay = Some(Overlay {
            habit,
            device: 0,
            objects: Vec::new(),
            is_busy: false,
        });
    }

    /// Direct3D knows the monitor by a handle that Windows does not know any more
    pub fn will_lose_the_monitor(&self) {
        lock(&WISHES).monitor = Some(0x1234);
    }

    /// Without this it is more like that of Wine
    pub fn is_that_of_windows(&self) {
        lock(&WISHES).windows = true;
    }

    /// The game is going to load something on another thread during every frame
    pub fn will_load_on_another_thread(&self) {
        lock(&WISHES).loaded = Some(Vec::new());
    }

    /// The game gives back what it has loaded. Returns how much that was.
    pub fn unload(&self) -> usize {
        let loaded = lock(&WISHES).loaded.take().unwrap_or_default();
        for &object in &loaded {
            unsafe { call!(unknown::release(object as Object)) };
        }
        loaded.len()
    }

    /// The parameters of every CreateDevice and Reset that has reached Direct3D
    pub fn requests(&self) -> Vec<PresentParams> {
        self.calls(|_, call| match call {
            Call::CreateDevice(params) | Call::Reset(params) => Some(params),
            _ => None,
        })
    }

    /// Something about each of the calls that are of interest
    pub fn calls<R>(&self, choose: impl Fn(Object, Call) -> Option<R>) -> Vec<R> {
        let calls = lock(&CALLS);
        calls
            .iter()
            .filter_map(|(object, call)| choose(*object as Object, *call))
            .collect()
    }
}

fn references(object: Object) -> u32 {
    unsafe { (*object.cast::<Com>()).references }
}

/// IDirect3DDevice9. Released at the end, as the game would do.
pub struct Device(Object);

impl Device {
    /// The object that the game gets from GetDirect3D
    pub fn direct3d(&self) -> Object {
        let mut found = null_mut();
        let hr = unsafe { call!(device::get_direct3d(self.0, &mut found)) };
        assert_eq!(hr, 0);
        found
    }

    pub fn reset(&self, params: &mut PresentParams) -> HRESULT {
        unsafe { call!(device::reset(self.0, params)) }
    }

    pub fn present(&self) -> Frame {
        let (whole, window) = (null(), null_mut());
        self.only_frame(|| unsafe { call!(device::present(self.0, whole, whole, window, whole)) })
    }

    /// The same by way of the swap chain
    pub fn present_by_chain(&self) -> Frame {
        self.only_frame(|| self.try_to_present(0))
    }

    /// The game has something else to do if Direct3D is busy
    pub fn present_by_chain_if_not_busy(&self) -> Frame {
        self.only_frame(|| self.try_to_present(DO_NOT_WAIT))
    }

    /// By way of the swap chain, which is the only one that takes flags
    pub fn try_to_present(&self, flags: u32) -> HRESULT {
        let (whole, window) = (null(), null_mut());
        self.with_chain(|chain| unsafe {
            call!(swap_chain::present(
                chain, whole, whole, window, whole, flags
            ))
        })
    }

    /// Makes the call and tells how the frame has come to Direct3D
    fn only_frame(&self, present: impl FnOnce() -> HRESULT) -> Frame {
        let before = lock(&CALLS).len();
        assert_eq!(present(), 0);
        let mut frames = lock(&CALLS)[before..].to_vec();
        frames.retain(|(_, call)| matches!(call, Call::Present(_)));
        match frames[..] {
            [(device, Call::Present(frame))] if device == self.0 as usize => frame,
            _ => panic!("{} frames instead of one", frames.len()),
        }
    }

    fn with_chain<R>(&self, f: impl FnOnce(Object) -> R) -> R {
        let mut chain = null_mut();
        unsafe {
            assert_eq!(call!(device::get_swap_chain(self.0, 0, &mut chain)), 0);
            let result = f(chain);
            call!(unknown::release(chain));
            result
        }
    }

    /// The back buffer with this index, as the game gets it
    pub fn back_buffer(&self, index: u32) -> Result<Object, HRESULT> {
        let mut found = null_mut();
        unsafe {
            let hr = call!(device::get_back_buffer(self.0, 0, index, 0, &mut found));
            d3d9::check(hr)?;
            call!(unknown::release(found));
        }
        Ok(found)
    }

    /// The back buffer that the game gets from the swap chain
    pub fn back_buffer_of_chain(&self) -> Object {
        let mut found = null_mut();
        self.with_chain(|chain| unsafe {
            let hr = call!(swap_chain::get_back_buffer(chain, 0, 0, &mut found));
            assert_eq!(hr, 0);
            call!(unknown::release(found));
        });
        found
    }

    /// What the swap chain tells about itself
    pub fn parameters_of_chain(&self) -> PresentParams {
        let mut params = unsafe { std::mem::zeroed::<PresentParams>() };
        self.with_chain(|chain| unsafe {
            assert_eq!(call!(swap_chain::get_parameters(chain, &mut params)), 0);
        });
        params
    }

    /// The display mode as the device tells it, and then its swap chain
    pub fn display_modes(&self) -> [(u32, u32); 2] {
        self.modes().map(|mode| (mode.width, mode.height))
    }

    pub fn refresh_rates(&self) -> [u32; 2] {
        self.modes().map(|mode| mode.refresh_rate)
    }

    fn modes(&self) -> [DisplayMode; 2] {
        let [mut of_device, mut of_chain] = [DisplayMode::default(); 2];
        unsafe {
            let hr = call!(device::get_display_mode(self.0, 0, &mut of_device));
            assert_eq!(hr, 0);
        }
        self.with_chain(|chain| unsafe {
            let hr = call!(swap_chain::get_display_mode(chain, &mut of_chain));
            assert_eq!(hr, 0);
        });
        [of_device, of_chain]
    }

    /// A picture of the screen, as games take it for their saves. The game creates a surface of this
    /// size and gets the picture from the device, or from the swap chain.
    pub fn take_a_picture(&self, (width, height): (u32, u32), by_chain: bool) -> HRESULT {
        let desc = SurfaceDesc {
            format: A8R8G8B8,
            width,
            height,
            ..Default::default()
        };
        let surface = new_object(self.0, false, Kind::Surface(desc));
        let hr = if by_chain {
            self.with_chain(|chain| unsafe {
                call!(swap_chain::get_front_buffer_data(chain, surface))
            })
        } else {
            unsafe { call!(device::get_front_buffer_data(self.0, 0, surface)) }
        };
        unsafe { call!(unknown::release(surface)) };
        hr
    }

    /// Everything about the device that `Present` must not change: the render targets, the depth
    /// buffer, the viewport and the scissor rectangle
    pub fn state(&self) -> ([Object; 4], Object, [u32; 4], Edges) {
        let state = state(self.0);
        let v = state.viewport;
        let viewport = [v.x, v.y, v.width, v.height];
        (state.targets, state.depth, viewport, edges(state.scissor))
    }

    /// Whether the depth buffer is in use
    pub fn has_depth_test(&self) -> bool {
        state(self.0).z_enable != 0
    }

    /// Draws into this part of the screen, as (left, top, width, height)
    pub fn set_viewport(&self, (x, y, width, height): (u32, u32, u32, u32)) {
        let viewport = viewport(x, y, width, height);
        let hr = unsafe { call!(device::set_viewport(self.0, &viewport)) };
        assert_eq!(hr, 0);
        match lock(&CALLS).last() {
            Some((_, Call::SetViewport(left, w))) if (*left, *w) == (x, width) => {}
            _ => panic!("the viewport got lost"),
        }
    }

    /// Limits drawing to this rectangle, as (left, top, right, bottom)
    pub fn set_scissor(&self, (left, top, right, bottom): Edges) {
        let area = rect(left, top, right, bottom);
        let hr = unsafe { call!(device::set_scissor_rect(self.0, &area)) };
        assert_eq!(hr, 0);
    }

    /// Creates a render target of 16x16 and draws into it together with the first one
    pub fn add_render_target(&self) {
        let (size, format, shared) = (16, X8R8G8B8, null_mut());
        let mut target = null_mut();
        unsafe {
            let hr = call!(device::create_render_target(
                self.0,
                size,
                size,
                format,
                0,
                0,
                0,
                &mut target,
                shared
            ));
            assert_eq!(hr, 0);
            assert_eq!(call!(device::set_render_target(self.0, 1, target)), 0);
        }
    }

    /// Records a state block, as games and the helper library of Direct3D do
    pub fn record_state_block(&self) {
        type Begin = unsafe extern "system" fn(Object) -> HRESULT;
        type End = unsafe extern "system" fn(Object, *mut Object) -> HRESULT;
        let mut block = null_mut();
        unsafe {
            transmute::<usize, Begin>(method(self.0, BEGIN_STATE_BLOCK))(self.0);
            transmute::<usize, End>(method(self.0, END_STATE_BLOCK))(self.0, &mut block);
            call!(unknown::release(block));
        }
    }

    /// Returns the point that Direct3D was given
    pub fn set_cursor_position(&self, x: i32, y: i32) -> (i32, i32) {
        unsafe { call!(device::set_cursor_position(self.0, x, y, 0)) };
        match lock(&CALLS).last() {
            Some((_, Call::SetCursorPosition(x, y))) => (*x, *y),
            _ => panic!("the cursor got lost"),
        }
    }

    /// The game takes one more reference and gives it back. Returns the numbers that it gets.
    pub fn count_references(&self) -> (u32, u32) {
        unsafe {
            let more = call!(unknown::add_ref(self.0));
            (more, call!(unknown::release(self.0)))
        }
    }

    /// The game asks for its back buffer and its depth buffer, and gives both back
    pub fn look_at_surfaces(&self) {
        let mut depth = null_mut();
        self.back_buffer(0).expect("no back buffer");
        unsafe {
            if call!(device::get_depth_stencil(self.0, &mut depth)) >= 0 {
                call!(unknown::release(depth));
            }
        }
    }

    /// The game gives the device back. Returns the number of references that are left, first what the
    /// game gets to know and then the truth.
    pub fn release(self) -> (u32, u32) {
        let object = self.0;
        forget(self);
        let left = unsafe { call!(unknown::release(object)) };
        (left, references(object))
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        unsafe { call!(unknown::release(self.0)) };
    }
}

/// The size, the format and the multisampling of a surface
pub fn describe(surface: Object) -> ((u32, u32), u32, u32) {
    let desc = desc_of(surface);
    ((desc.width, desc.height), desc.format, desc.multisample)
}
