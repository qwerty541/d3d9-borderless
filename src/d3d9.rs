//! What this DLL needs from `d3d9.h`: windows-sys has no Direct3D 9.

use crate::com;
use crate::com::Object;
use std::ffi::c_void;
use std::mem::transmute;
use std::ptr::null;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::HMONITOR;
use windows_sys::core::BOOL;
use windows_sys::core::HRESULT;

/// D3DPRESENT_PARAMETERS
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

/// D3DVIEWPORT9: the part of the screen that the game is going to draw into
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Viewport {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub min_z: f32,
    pub max_z: f32,
}

/// D3DDISPLAYMODE
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DisplayMode {
    pub width: u32,
    pub height: u32,
    pub refresh_rate: u32,
    pub format: u32,
}

/// D3DSURFACE_DESC
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SurfaceDesc {
    pub format: u32,
    pub kind: u32,
    pub usage: u32,
    pub pool: u32,
    pub multisample: u32,
    pub multisample_quality: u32,
    pub width: u32,
    pub height: u32,
}

/// D3DADAPTER_IDENTIFIER9. The texts end with a zero.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AdapterIdentifier {
    pub driver: [u8; 512],
    /// The name of the graphics card
    pub description: [u8; 512],
    pub device_name: [u8; 32],
    /// The four numbers of the version, the last one first
    pub driver_version: [u16; 4],
    pub vendor_device_subsystem_revision: [u32; 4],
    pub id: [u32; 4],
    pub whql_level: u32,
}

pub const FORMAT_UNKNOWN: u32 = 0;
pub const A8R8G8B8: u32 = 21;
pub const MULTISAMPLE_NONE: u32 = 0;
pub const SWAP_EFFECT_DISCARD: u32 = 1;
/// Flags of `PresentParams`
pub const LOCKABLE_BACK_BUFFER: u32 = 1;
pub const DISCARD_DEPTH_STENCIL: u32 = 2;
// Windowed mode accepts only the first two of these presentation intervals, and the last one
pub const INTERVAL_DEFAULT: u32 = 0;
pub const INTERVAL_ONE: u32 = 1;
pub const INTERVAL_TWO: u32 = 2;
pub const INTERVAL_THREE: u32 = 4;
pub const INTERVAL_FOUR: u32 = 8;
pub const INTERVAL_IMMEDIATE: u32 = 0x8000_0000;
/// D3DPRESENT_DONOTWAIT, for the method of the swap chain
pub const DO_NOT_WAIT: u32 = 1;
/// D3DCREATE_ADAPTERGROUP_DEVICE: there are parameters for more than one monitor
pub const FOR_ALL_MONITORS: u32 = 0x200;
/// D3DTEXF_NONE and D3DTEXF_LINEAR
pub const FILTER_NONE: u32 = 0;
pub const FILTER_LINEAR: u32 = 2;
/// D3DRS_ZENABLE
pub const Z_ENABLE: u32 = 7;

/// D3DERR_INVALIDCALL
pub const INVALID_CALL: HRESULT = 0x8876_086c_u32 as HRESULT;
/// D3DERR_DEVICELOST: not now, but maybe later
pub const DEVICE_LOST: HRESULT = 0x8876_0868_u32 as HRESULT;

/// An error, if that is what the method has returned
pub fn check(result: HRESULT) -> Result<(), HRESULT> {
    if result < 0 { Err(result) } else { Ok(()) }
}

/// Functions that call a method of a COM object, past whatever this DLL has put into its place. The
/// numbers are the indices in the vtable. `name::INDEX` and `name::Method` are the index and the type
/// of the method that `name` calls.
macro_rules! methods {
    ($($index:literal $name:ident($($arg:ident: $ty:ty),*) $(-> $ret:ty)?;)+) => {
        $(
            #[allow(clippy::too_many_arguments)]
            pub unsafe fn $name(this: Object, $($arg: $ty),*) $(-> $ret)? {
                let method = com::original(this, $index);
                transmute::<usize, $name::Method>(method)(this, $($arg),*)
            }

            pub mod $name {
                use super::*;

                #[allow(dead_code)]
                pub const INDEX: usize = $index;
                pub type Method = unsafe extern "system" fn(Object, $($ty),*) $(-> $ret)?;
            }
        )+
    };
}

/// What every object has
pub mod unknown {
    use super::*;

    methods! {
        1 add_ref() -> u32;
        2 release() -> u32;
    }
}

/// `IDirect3D9`
pub mod direct3d {
    use super::*;

    methods! {
        0 query_interface(id: *const c_void, out: *mut Object) -> HRESULT;
        5 get_adapter_identifier(adapter: u32, flags: u32, out: *mut AdapterIdentifier) -> HRESULT;
        8 get_adapter_display_mode(adapter: u32, out: *mut DisplayMode) -> HRESULT;
        15 get_adapter_monitor(adapter: u32) -> HMONITOR;
        16 create_device(adapter: u32, kind: i32, focus: HWND, flags: u32, params: *mut PresentParams, out: *mut Object) -> HRESULT;
    }
}

/// `IDirect3DDevice9`
pub mod device {
    use super::*;

    pub const METHODS: usize = 119;

    /// Fills the render target, and nothing else
    pub unsafe fn clear(this: Object, color: u32) -> HRESULT {
        const TARGET: u32 = 1;
        clear_areas(this, 0, null(), TARGET, color, 1.0, 0)
    }

    methods! {
        6 get_direct3d(out: *mut Object) -> HRESULT;
        8 get_display_mode(chain: u32, out: *mut DisplayMode) -> HRESULT;
        11 set_cursor_position(x: i32, y: i32, flags: u32);
        14 get_swap_chain(index: u32, out: *mut Object) -> HRESULT;
        16 reset(params: *mut PresentParams) -> HRESULT;
        17 present(from: *const c_void, to: *const c_void, window: HWND, dirty: *const c_void) -> HRESULT;
        18 get_back_buffer(chain: u32, index: u32, kind: i32, out: *mut Object) -> HRESULT;
        28 create_render_target(width: u32, height: u32, format: u32, multisample: u32, quality: u32, lockable: BOOL, out: *mut Object, shared: *mut c_void) -> HRESULT;
        29 create_depth_stencil(width: u32, height: u32, format: u32, multisample: u32, quality: u32, discard: BOOL, out: *mut Object, shared: *mut c_void) -> HRESULT;
        32 get_render_target_data(from: Object, to: Object) -> HRESULT;
        33 get_front_buffer_data(chain: u32, to: Object) -> HRESULT;
        34 stretch_rect(from: Object, from_area: *const RECT, to: Object, to_area: *const RECT, filter: u32) -> HRESULT;
        35 color_fill(surface: Object, area: *const RECT, color: u32) -> HRESULT;
        37 set_render_target(index: u32, surface: Object) -> HRESULT;
        38 get_render_target(index: u32, out: *mut Object) -> HRESULT;
        39 set_depth_stencil(surface: Object) -> HRESULT;
        40 get_depth_stencil(out: *mut Object) -> HRESULT;
        43 clear_areas(count: u32, areas: *const RECT, what: u32, color: u32, z: f32, stencil: u32) -> HRESULT;
        47 set_viewport(viewport: *const Viewport) -> HRESULT;
        48 get_viewport(viewport: *mut Viewport) -> HRESULT;
        57 set_render_state(state: u32, value: u32) -> HRESULT;
        75 set_scissor_rect(area: *const RECT) -> HRESULT;
        76 get_scissor_rect(area: *mut RECT) -> HRESULT;
    }
}

/// `IDirect3DSwapChain9`
pub mod swap_chain {
    use super::*;

    pub const METHODS: usize = 10;

    methods! {
        3 present(from: *const c_void, to: *const c_void, window: HWND, dirty: *const c_void, flags: u32) -> HRESULT;
        4 get_front_buffer_data(to: Object) -> HRESULT;
        5 get_back_buffer(index: u32, kind: i32, out: *mut Object) -> HRESULT;
        7 get_display_mode(out: *mut DisplayMode) -> HRESULT;
        9 get_parameters(params: *mut PresentParams) -> HRESULT;
    }
}

/// `IDirect3DSurface9`
pub mod surface {
    use super::*;

    methods! {
        12 get_desc(desc: *mut SurfaceDesc) -> HRESULT;
    }
}
