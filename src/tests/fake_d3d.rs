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
use crate::d3d9::DEVICE_LOST;
use crate::d3d9::DO_NOT_WAIT;
use crate::d3d9::DisplayMode;
use crate::d3d9::EVENT;
use crate::d3d9::FORMAT_UNKNOWN;
use crate::d3d9::INVALID_CALL;
use crate::d3d9::MULTISAMPLE_NONE;
use crate::d3d9::PresentParams;
use crate::d3d9::RENDER_TARGET;
use crate::d3d9::SurfaceDesc;
use crate::d3d9::TRIANGLE_STRIP;
use crate::d3d9::VertexElement;
use crate::d3d9::Viewport;
use crate::d3d9::render_state::Z_ENABLE;
use crate::factory;
use crate::tests::clock::RATE;
use crate::tests::clock::every_picture;
use crate::tests::helpers::edges;
use crate::tests::helpers::is_in_dll_main;
use crate::tests::helpers::method;
use crate::tests::helpers::primary_monitor;
use crate::tests::helpers::rect;
use crate::tests::time;
use crate::window;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::io::Write;
use std::io::stderr;
use std::mem;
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
use std::time::Duration;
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
    /// A picture has been drawn with a shader
    Draw(Draw),
    /// From this render target into the memory
    GetRenderTargetData(Object),
    /// With the number of references that are left
    ReleaseDevice(u32),
    /// Not a call of Direct3D: somebody waits for the monitor
    Wait,
}

// Nothing but numbers, window handles and addresses inside
unsafe impl Send for Call {}

/// A rectangle with a picture in it
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Draw {
    /// The surface that the picture comes from, and the one that it gets into
    pub from: Object,
    pub to: Object,
    pub area: Edges,
    /// How many words the pixel shader has, and what it knows besides the picture
    pub shader: usize,
    pub constant: [f32; 4],
}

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
    /// How long this graphics card needs for everything between BeginScene and EndScene, and for how many
    /// of these it needs ten times as long, because it is not awake yet
    time: Duration,
    slow_scenes: u32,
    /// Whether nobody hears from the graphics card any more
    hangs: bool,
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
    time: Duration::ZERO,
    slow_scenes: 0,
    hangs: false,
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
    /// The texture that this surface is a part of. The two have one count of references, and the texture
    /// holds the device for both.
    texture: Object,
    kind: Kind,
}

enum Kind {
    Direct3D,
    Device(Box<State>),
    SwapChain,
    Surface(SurfaceDesc),
    /// With its only surface
    Texture(Object),
    /// With its version and the number of its words
    Shader(u32, usize),
    Query,
    /// A state block, or anything else that only has to be there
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
    settings: Settings,
    is_in_scene: bool,
    /// What the graphics card has not done yet
    work: Duration,
    /// How many objects of this device there are, besides those that have come with it
    children: u32,
}

/// How the device draws, as far as somebody has told it
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    render: [u32; 210],
    sampler: [u32; 14],
    texture: Object,
    vertex_shader: Object,
    pixel_shader: Object,
    constant: [f32; 4],
    declaration: Object,
    buffer: Object,
    offset: u32,
    stride: u32,
    frequency: u32,
}

impl Settings {
    const fn new() -> Self {
        Self {
            render: [0; _],
            sampler: [0; _],
            texture: null_mut(),
            vertex_shader: null_mut(),
            pixel_shader: null_mut(),
            constant: [0.0; _],
            declaration: null_mut(),
            buffer: null_mut(),
            offset: 0,
            stride: 0,
            frequency: 1,
        }
    }

    /// The objects that the device keeps, even if nobody else holds them
    fn objects(&self) -> [Object; 5] {
        [
            self.texture,
            self.vertex_shader,
            self.pixel_shader,
            self.declaration,
            self.buffer,
        ]
    }
}

/// The numbers of some states in `d3d9types.h`, and the values with which a picture gets on the screen as it
/// is: solid and from both sides, without a depth buffer, a stencil, fog, an alpha test, blending, clip
/// planes, a scissor rectangle and sRGB
const RENDER_STATES: [(usize, u32); 12] = [
    (7, 0),
    (8, 3),
    (15, 0),
    (22, 1),
    (27, 0),
    (28, 0),
    (52, 0),
    (136, 1),
    (152, 0),
    (168, 0xf),
    (174, 0),
    (194, 0),
];

/// The same for a texture that is read pixel by pixel, up to its edges: clamp, point, no smaller versions, no
/// bias and no sRGB
const SAMPLER_STATES: [(usize, u32); 8] = [
    (1, 3),
    (2, 3),
    (5, 1),
    (6, 1),
    (7, 0),
    (8, 0),
    (9, 0),
    (11, 0),
];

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
    (23, create_texture as *const ()),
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
    (41, begin_scene as *const ()),
    (42, end_scene as *const ()),
    (43, clear as *const ()),
    (47, set_viewport as *const ()),
    (48, get_viewport as *const ()),
    (57, set_render_state as *const ()),
    (58, get_render_state as *const ()),
    (BEGIN_STATE_BLOCK, begin_state_block as *const ()),
    (END_STATE_BLOCK, end_state_block as *const ()),
    (64, get_texture as *const ()),
    (65, set_texture as *const ()),
    (68, get_sampler_state as *const ()),
    (69, set_sampler_state as *const ()),
    (75, set_scissor_rect as *const ()),
    (76, get_scissor_rect as *const ()),
    (83, draw_primitive_up as *const ()),
    (86, create_vertex_declaration as *const ()),
    (87, set_vertex_declaration as *const ()),
    (88, get_vertex_declaration as *const ()),
    (91, create_vertex_shader as *const ()),
    (92, set_vertex_shader as *const ()),
    (93, get_vertex_shader as *const ()),
    (100, set_stream_source as *const ()),
    (101, get_stream_source as *const ()),
    (102, set_stream_source_frequency as *const ()),
    (103, get_stream_source_frequency as *const ()),
    (106, create_pixel_shader as *const ()),
    (107, set_pixel_shader as *const ()),
    (108, get_pixel_shader as *const ()),
    (109, set_pixel_shader_constants as *const ()),
    (110, get_pixel_shader_constants as *const ()),
    (118, create_query as *const ()),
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
        Kind::Texture(_) => &[
            (1, add_ref as *const ()),
            (2, release as *const ()),
            (18, get_surface_level as *const ()),
        ],
        Kind::Query => &[
            (2, release as *const ()),
            (6, issue as *const ()),
            (7, get_data as *const ()),
        ],
        Kind::Shader(..) | Kind::StateBlock => {
            &[(1, add_ref as *const ()), (2, release as *const ())]
        }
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
        texture: null_mut(),
        kind,
    }));
    com.vtable = com.table.as_mut_ptr();
    fill(&mut com.table, methods_of(&com.kind));
    let object = (&raw mut *com).cast();
    if !implicit {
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
    if !com.texture.is_null() {
        return add_ref(com.texture);
    }
    if com.references == 0 && !com.device.is_null() {
        if !com.implicit {
            state(com.device).children += 1;
        }
        call!(unknown::add_ref(com.device));
    }
    com.references += 1;
    com.references
}

/// Whether the device needs the object to draw. Then it stays, even if nobody holds it.
fn is_in_use(com: &Com, object: Object) -> bool {
    !com.device.is_null() && state(com.device).settings.objects().contains(&object)
}

/// The device does not need the object any more
fn put_away(object: Object) {
    if object.is_null() {
        return;
    }
    let com = com(object);
    com.is_gone = com.references == 0;
}

unsafe extern "system" fn release(this: Object) -> u32 {
    let com = com(this);
    if !com.texture.is_null() {
        return release(com.texture);
    }
    if com.references == 0 {
        give_up("an object back that nobody holds");
    }
    let is_held = !com.device.is_null() && lock(&WISHES).windows;
    if is_held {
        call!(unknown::add_ref(com.device));
    }
    com.references -= 1;
    let left = com.references;
    com.is_gone = left == 0 && !com.implicit && !is_in_use(com, this);
    if let (true, Kind::Texture(surface)) = (com.is_gone, &com.kind) {
        self::com(*surface).is_gone = true;
    }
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
            settings: Settings::new(),
            is_in_scene: false,
            work: Duration::ZERO,
            children: 0,
        };
        *out = new_object(null_mut(), false, Kind::Device(Box::new(device)));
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
    let before = mem::replace(&mut state.settings, Settings::new());
    before.objects().into_iter().for_each(put_away);
    state.settings.render[Z_ENABLE as usize] = has_depth.into();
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
    if state.is_in_scene {
        give_up("a frame before the end of the scene");
    }
    let is_about_the_picture = |call: &&(usize, Call)| !matches!(call.1, Call::ReleaseDevice(_));
    let place = match lock(&CALLS).iter().rfind(is_about_the_picture) {
        Some((_, Call::StretchRect(_, to, place))) if *to == state.back_buffer => Some(*place),
        Some((_, Call::Draw(draw))) if draw.to == state.back_buffer => Some(draw.area),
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

unsafe extern "system" fn create_texture(
    this: Object,
    width: u32,
    height: u32,
    levels: u32,
    usage: u32,
    format: u32,
    pool: u32,
    out: *mut Object,
    _: *mut c_void,
) -> HRESULT {
    let is_usual = (levels, usage, pool) == (1, RENDER_TARGET, 0);
    if is_refused(23) || !is_usual || format == FORMAT_UNKNOWN {
        return INVALID_CALL;
    }
    let desc = SurfaceDesc {
        format,
        width,
        height,
        ..Default::default()
    };
    let surface = new_object(this, true, Kind::Surface(desc));
    *out = new_object(this, false, Kind::Texture(surface));
    com(surface).texture = *out;
    0
}

unsafe extern "system" fn get_surface_level(this: Object, _: u32, out: *mut Object) -> HRESULT {
    match com(this).kind {
        Kind::Texture(_) if is_refused(18) => INVALID_CALL,
        Kind::Texture(surface) => hand_out(surface, out),
        _ => give_up("something else instead of a texture"),
    }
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
    state(this).settings.render[name as usize] = value;
    0
}

unsafe extern "system" fn get_render_state(this: Object, name: u32, out: *mut u32) -> HRESULT {
    if is_refused(58) {
        return INVALID_CALL;
    }
    *out = state(this).settings.render[name as usize];
    0
}

unsafe extern "system" fn set_sampler_state(
    this: Object,
    sampler: u32,
    name: u32,
    value: u32,
) -> HRESULT {
    assert_first(sampler);
    state(this).settings.sampler[name as usize] = value;
    0
}

unsafe extern "system" fn get_sampler_state(
    this: Object,
    sampler: u32,
    name: u32,
    out: *mut u32,
) -> HRESULT {
    assert_first(sampler);
    *out = state(this).settings.sampler[name as usize];
    0
}

/// This device has one sampler, one texture and one stream
fn assert_first(number: u32) {
    if number != 0 {
        give_up("the number of a texture that nobody needs");
    }
}

/// Methods that give the device an object that it needs for drawing, and tell which one it has. Having none is
/// fine.
macro_rules! bind {
    ($($set:ident $get:ident($($number:ident)?) = $field:ident;)+) => {
        $(
            unsafe extern "system" fn $set(this: Object, $($number: u32,)? new: Object) -> HRESULT {
                $(assert_first($number);)?
                if !new.is_null() {
                    com(new);
                }
                let old = mem::replace(&mut state(this).settings.$field, new);
                if old != new {
                    put_away(old);
                }
                0
            }

            unsafe extern "system" fn $get(
                this: Object,
                $($number: u32,)?
                out: *mut Object,
            ) -> HRESULT {
                $(assert_first($number);)?
                let found = state(this).settings.$field;
                hand_out(found, out);
                0
            }
        )+
    };
}

bind! {
    set_texture get_texture(number) = texture;
    set_vertex_shader get_vertex_shader() = vertex_shader;
    set_pixel_shader get_pixel_shader() = pixel_shader;
    set_vertex_declaration get_vertex_declaration() = declaration;
    set_buffer get_buffer() = buffer;
}

unsafe extern "system" fn set_stream_source(
    this: Object,
    number: u32,
    buffer: Object,
    offset: u32,
    stride: u32,
) -> HRESULT {
    assert_first(number);
    let settings = &mut state(this).settings;
    (settings.offset, settings.stride) = (offset, stride);
    set_buffer(this, buffer)
}

unsafe extern "system" fn get_stream_source(
    this: Object,
    number: u32,
    out: *mut Object,
    offset: *mut u32,
    stride: *mut u32,
) -> HRESULT {
    assert_first(number);
    let settings = &state(this).settings;
    (*offset, *stride) = (settings.offset, settings.stride);
    get_buffer(this, out)
}

unsafe extern "system" fn set_stream_source_frequency(
    this: Object,
    number: u32,
    value: u32,
) -> HRESULT {
    assert_first(number);
    state(this).settings.frequency = value;
    0
}

unsafe extern "system" fn get_stream_source_frequency(
    this: Object,
    number: u32,
    out: *mut u32,
) -> HRESULT {
    assert_first(number);
    if is_refused(103) {
        return INVALID_CALL;
    }
    *out = state(this).settings.frequency;
    0
}

unsafe extern "system" fn set_pixel_shader_constants(
    this: Object,
    first: u32,
    values: *const [f32; 4],
    count: u32,
) -> HRESULT {
    assert_first(first + count - 1);
    state(this).settings.constant = *values;
    0
}

unsafe extern "system" fn get_pixel_shader_constants(
    this: Object,
    first: u32,
    out: *mut [f32; 4],
    count: u32,
) -> HRESULT {
    assert_first(first + count - 1);
    *out = state(this).settings.constant;
    0
}

/// Creates a shader, if its version is the right one. Whoever reads it goes from one instruction to the
/// next.
unsafe fn create_shader(
    device: Object,
    code: *const u32,
    version: u32,
    out: *mut Object,
) -> HRESULT {
    const COMMENT: u32 = 0xfffe;
    const END: u32 = 0xffff;
    if *code != version {
        return INVALID_CALL;
    }
    let mut words = 1;
    while *code.add(words) != END {
        let token = *code.add(words);
        if token & 0xffff == COMMENT {
            give_up("a shader with comments for nobody");
        }
        words += 1 + (token >> 24 & 0xf) as usize;
    }
    *out = new_object(device, false, Kind::Shader(version, words + 1));
    0
}

const VS_3_0: u32 = 0xfffe_0300;
const PS_3_0: u32 = 0xffff_0300;

unsafe extern "system" fn create_vertex_shader(
    this: Object,
    code: *const u32,
    out: *mut Object,
) -> HRESULT {
    if is_refused(91) {
        return INVALID_CALL;
    }
    create_shader(this, code, VS_3_0, out)
}

unsafe extern "system" fn create_pixel_shader(
    this: Object,
    code: *const u32,
    out: *mut Object,
) -> HRESULT {
    if is_refused(106) {
        return INVALID_CALL;
    }
    create_shader(this, code, PS_3_0, out)
}

/// The only vertices that this device knows are places with two numbers
unsafe extern "system" fn create_vertex_declaration(
    this: Object,
    elements: *const VertexElement,
    out: *mut Object,
) -> HRESULT {
    let [place, end] = &*elements.cast::<[VertexElement; 2]>();
    let all = |e: &VertexElement| [e.offset as u8, e.kind, e.method, e.usage, e.usage_index];
    let is_place = place.stream == 0 && all(place) == [0, 1, 0, 0, 0];
    let is_end = end.stream == 0xff && all(end) == [0, 17, 0, 0, 0];
    if is_refused(86) || !is_place || !is_end {
        return INVALID_CALL;
    }
    *out = new_object(this, false, Kind::StateBlock);
    0
}

unsafe extern "system" fn begin_scene(this: Object) -> HRESULT {
    if is_refused(41) || state(this).is_in_scene {
        return INVALID_CALL;
    }
    state(this).is_in_scene = true;
    0
}

unsafe extern "system" fn end_scene(this: Object) -> HRESULT {
    let state = state(this);
    if !state.is_in_scene {
        return INVALID_CALL;
    }
    state.is_in_scene = false;
    let mut wishes = lock(&WISHES);
    let is_slow = wishes.slow_scenes > 0;
    wishes.slow_scenes -= u32::from(is_slow);
    state.work += wishes.time * if is_slow { 10 } else { 1 };
    0
}

/// Draws nothing but a rectangle with a picture in it, and only if nothing can go wrong
unsafe extern "system" fn draw_primitive_up(
    this: Object,
    kind: u32,
    count: u32,
    corners: *const c_void,
    stride: u32,
) -> HRESULT {
    let state = state(this);
    if is_refused(83) || !state.is_in_scene || (kind, count, stride) != (TRIANGLE_STRIP, 2, 8) {
        return INVALID_CALL;
    }
    let settings = &mut state.settings;
    for (values, wanted) in [
        (&settings.render[..], &RENDER_STATES[..]),
        (&settings.sampler[..], &SAMPLER_STATES[..]),
    ] {
        if let Some((name, _)) = wanted.iter().find(|(name, value)| values[*name] != *value) {
            give_up(&format!("a wrong value for state {name}"));
        }
    }
    if settings.frequency != 1 || settings.declaration.is_null() {
        give_up("corners that it does not understand");
    }
    let shaders = [settings.vertex_shader, settings.pixel_shader].map(|shader| {
        if shader.is_null() {
            give_up("no shader");
        }
        match com(shader).kind {
            Kind::Shader(version, words) => (version, words),
            _ => give_up("something else instead of a shader"),
        }
    });
    let [(VS_3_0, _), (PS_3_0, shader)] = shaders else {
        give_up("shaders that do not fit together");
    };
    let from = match com(settings.texture).kind {
        Kind::Texture(surface) => surface,
        _ => give_up("something else instead of a texture"),
    };
    let to = state.targets[0];
    if from == to {
        give_up("a picture that it should draw into itself");
    }
    let desc = desc_of(to);
    let whole = viewport(0, 0, desc.width, desc.height);
    let viewport = [state.viewport, whole].map(|v| [v.x, v.y, v.width, v.height]);
    if viewport[0] != viewport[1] {
        give_up("a viewport that hides a part of the picture");
    }
    // The middle of a pixel is a whole number, so the edges of the rectangle are between two of them
    let pixel = |v: f32, size: u32| {
        let edge = (v + 1.0) / 2.0 * size as f32 + 0.5;
        if (edge - edge.round()).abs() > 0.01 {
            give_up("an edge in the middle of a pixel");
        }
        edge.round() as i32
    };
    let [left_top, right_top, left_bottom, right_bottom] = &*corners.cast::<[[f32; 2]; 4]>();
    let [left, top] = [
        pixel(left_top[0], desc.width),
        pixel(-left_top[1], desc.height),
    ];
    let [right, bottom] = [
        pixel(right_bottom[0], desc.width),
        pixel(-right_bottom[1], desc.height),
    ];
    let others = [right_bottom[0], left_top[1], left_top[0], right_bottom[1]];
    if [right_top[0], right_top[1], left_bottom[0], left_bottom[1]] != others {
        give_up("something that is not a rectangle");
    }
    let draw = Draw {
        from,
        to,
        area: (left, top, right, bottom),
        shader,
        constant: settings.constant,
    };
    write_down(this, Call::Draw(draw));
    // The stream is empty after that
    set_stream_source(this, 0, null_mut(), 0, 0)
}

unsafe extern "system" fn create_query(this: Object, kind: u32, out: *mut Object) -> HRESULT {
    if is_refused(118) || kind != EVENT {
        return INVALID_CALL;
    }
    *out = new_object(this, false, Kind::Query);
    0
}

unsafe extern "system" fn issue(_: Object, flags: u32) -> HRESULT {
    if flags == 1 { 0 } else { INVALID_CALL }
}

/// Whether the graphics card has done everything. It has to be told that somebody waits for it.
unsafe extern "system" fn get_data(
    this: Object,
    out: *mut c_void,
    size: u32,
    flags: u32,
) -> HRESULT {
    const NOT_YET: HRESULT = 1;
    if is_refused(7) {
        return DEVICE_LOST;
    }
    if (size, flags) != (4, 1) {
        return INVALID_CALL;
    }
    if lock(&WISHES).hangs {
        time::sleep(Duration::from_millis(7));
        return NOT_YET;
    }
    let work = take(&mut state(com(this).device).work);
    if work == Duration::ZERO {
        out.cast::<BOOL>().write(1);
        return 0;
    }
    time::sleep(work);
    NOT_YET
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
        (wishes.time, wishes.slow_scenes) = (Duration::ZERO, 0);
        wishes.hangs = false;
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

    /// The graphics card needs so much time for a frame that is enlarged by a shader, and ten times as
    /// much for the first ones
    pub fn will_take(&self, time: Duration, slow: u32) {
        let mut wishes = lock(&WISHES);
        (wishes.time, wishes.slow_scenes) = (time, slow);
    }

    /// The graphics card never says that it is done
    pub fn will_hang(&self) {
        lock(&WISHES).hangs = true;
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

/// What a device knows, and the game must find again after a frame
#[derive(Clone, Debug, PartialEq)]
pub struct Everything {
    pub targets: [Object; 4],
    pub depth: Object,
    pub viewport: [u32; 4],
    pub scissor: Edges,
    pub settings: Settings,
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

    /// The object that the game has
    pub fn object(&self) -> Object {
        self.0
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

    /// Everything about the device that `Present` must not change
    pub fn state(&self) -> Everything {
        let state = state(self.0);
        let v = state.viewport;
        Everything {
            targets: state.targets,
            depth: state.depth,
            viewport: [v.x, v.y, v.width, v.height],
            scissor: edges(state.scissor),
            settings: state.settings.clone(),
        }
    }

    /// Whether the depth buffer is in use
    pub fn has_depth_test(&self) -> bool {
        state(self.0).settings.render[Z_ENABLE as usize] != 0
    }

    /// The game tells the device to draw in another way, and leaves it like that. The objects that it takes
    /// for that belong to nobody but the device afterwards.
    pub fn change_settings(&self, number: u32) {
        let desc = SurfaceDesc {
            width: 8,
            height: 8,
            ..Default::default()
        };
        let surface = new_object(self.0, true, Kind::Surface(desc));
        let texture = new_object(self.0, false, Kind::Texture(surface));
        com(surface).texture = texture;
        let shader = |version| new_object(self.0, false, Kind::Shader(version, 5));
        let [vertex_shader, pixel_shader] = [0xfffe_0101, 0xffff_0101].map(shader);
        let other = |_| new_object(self.0, false, Kind::StateBlock);
        let [declaration, buffer] = [0, 1].map(other);
        let constant = [1.0, 2.0, 3.0, number as f32];
        unsafe {
            for (state, _) in RENDER_STATES {
                let value = number + state as u32;
                call!(device::set_render_state(self.0, state as u32, value));
            }
            for (state, _) in SAMPLER_STATES {
                let value = number + state as u32;
                call!(device::set_sampler_state(self.0, 0, state as u32, value));
            }
            call!(device::set_texture(self.0, 0, texture));
            call!(device::set_vertex_shader(self.0, vertex_shader));
            call!(device::set_pixel_shader(self.0, pixel_shader));
            call!(device::set_pixel_shader_constants(self.0, 0, &constant, 1));
            call!(device::set_vertex_declaration(self.0, declaration));
            call!(device::set_stream_source(self.0, 0, buffer, number, number));
            call!(device::set_stream_source_frequency(self.0, 0, number));
            for object in [texture, vertex_shader, pixel_shader, declaration, buffer] {
                call!(unknown::release(object));
            }
        }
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
