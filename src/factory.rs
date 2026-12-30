//! The Direct3D object of the game, a wrapper around the real one.
//!
//! This DLL may not be alone in the process: overlays replace `CreateDevice`, too. An overlay finds
//! the method in the vtable of `IDirect3D9`, which all such objects share. If our replacement were
//! in there, it would take that for one more original, and the two would call each other forever.
//! So the real object stays as Direct3D has made it, and only the game gets to see this one.

use crate::back_buffer::references;
use crate::com::Object;
use crate::d3d9::DisplayMode;
use crate::d3d9::FOR_ALL_MONITORS;
use crate::d3d9::PresentParams;
use crate::d3d9::direct3d;
use crate::d3d9::unknown;
use crate::device;
use crate::loader;
use std::arch::naked_asm;
use std::ffi::c_void;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::core::HRESULT;

#[repr(C)]
struct Factory {
    vtable: *const *const (),
    /// `forward` relies on it being the second field
    real: Object,
}

/// Calls a method of the real object: puts it into the place of ours among the arguments, whatever
/// the others are, and goes on in the real method.
#[unsafe(naked)]
unsafe extern "system" fn forward<const METHOD: usize>() {
    naked_asm!(
        "mov eax, [esp + 4]",
        "mov eax, [eax + 4]",
        "mov [esp + 4], eax",
        "mov eax, [eax]",
        "jmp dword ptr [eax + {offset}]",
        offset = const METHOD * 4,
    )
}

macro_rules! forward_all {
    ($($method:literal)+) => { [$(forward::<$method> as *const ()),+] };
}

/// The last five are those of `IDirect3D9Ex`, in case somebody asks for this interface
const METHODS: usize = 22;

struct Vtable([*const (); METHODS]);

// Nothing but addresses of functions inside
unsafe impl Sync for Vtable {}

static VTABLE: Vtable = {
    let mut methods = forward_all!(0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21);
    methods[direct3d::query_interface::INDEX] = query_interface as *const ();
    methods[unknown::release::INDEX] = release as *const ();
    methods[direct3d::get_adapter_display_mode::INDEX] = get_adapter_display_mode as *const ();
    methods[direct3d::create_device::INDEX] = create_device as *const ();
    Vtable(methods)
};

/// Wraps an object that has come from `Direct3DCreate9`. The reference that belongs to the caller
/// goes over to the wrapper.
pub unsafe fn wrap(real: Object) -> Object {
    let vtable = VTABLE.0.as_ptr();
    // Eight bytes that are never freed: the references are counted by the real object
    Box::into_raw(Box::new(Factory { vtable, real })) as Object
}

/// The real object behind the wrapper
unsafe fn real(this: Object) -> Object {
    (*(this as *const Factory)).real
}

unsafe extern "system" fn query_interface(
    this: Object,
    id: *const c_void,
    out: *mut Object,
) -> HRESULT {
    let real = real(this);
    let hr = direct3d::query_interface(real, id, out);
    if hr >= 0 && *out == real {
        *out = this;
    }
    hr
}

/// With the last reference Direct3D lets go of the driver. That does not belong into a `DllMain` any
/// more than the end of a device, see `release.rs`.
unsafe extern "system" fn release(this: Object) -> u32 {
    let real = real(this);
    if loader::is_at_work() && references(real) == 1 {
        return 0;
    }
    unknown::release(real)
}

unsafe extern "system" fn get_adapter_display_mode(
    this: Object,
    adapter: u32,
    out: *mut DisplayMode,
) -> HRESULT {
    let real = real(this);
    let hr = direct3d::get_adapter_display_mode(real, adapter, out);
    if hr >= 0 {
        device::show_mode(direct3d::get_adapter_monitor(real, adapter), out);
    }
    hr
}

unsafe extern "system" fn create_device(
    this: Object,
    adapter: u32,
    kind: i32,
    focus: HWND,
    flags: u32,
    params: *mut PresentParams,
    out: *mut Object,
) -> HRESULT {
    let real = real(this);
    if flags & FOR_ALL_MONITORS != 0 {
        crate::log!("CreateDevice: for more than one monitor, left alone");
        return direct3d::create_device(real, adapter, kind, focus, flags, params, out);
    }
    device::create(real, this, adapter, kind, focus, flags, params, out)
}
