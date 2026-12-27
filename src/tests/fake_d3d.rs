//! A stand-in for Direct3D 9: COM objects that write down how they are called.
//!
//! A test plays the part of the game. It calls methods through the vtable and so gets into the
//! replacements from `device.rs`, which call the methods below as if they were the real ones.

use crate::com::Object;
use crate::device::PresentParams;
use crate::device::Viewport;
use crate::factory;
use crate::tests::helpers::method;
use crate::tests::helpers::primary_monitor;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::mem::transmute;
use std::process;
use std::ptr::copy_nonoverlapping;
use std::ptr::null;
use std::ptr::null_mut;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::HMONITOR;
use windows_sys::core::HRESULT;

pub const INVALID_CALL: HRESULT = 0x8876_086C_u32 as HRESULT;

/// A call that has reached Direct3D
#[derive(Clone, Copy)]
pub enum Call {
    CheckDeviceFormat([u32; 6]),
    CreateDevice(PresentParams),
    Reset(PresentParams),
    /// With the window that the frame goes to, if it is not the default one
    Present(HWND),
    SetCursorPosition(i32, i32),
    /// With the left edge and the width
    SetViewport(u32, u32),
}

// Nothing but numbers and window handles inside
unsafe impl Send for Call {}

static CALLS: Mutex<Vec<(usize, Call)>> = Mutex::new(Vec::new());
/// What CreateDevice and Reset are going to return; success when there is nothing here
static RESULTS: Mutex<VecDeque<HRESULT>> = Mutex::new(VecDeque::new());

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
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

#[repr(C)]
struct Com {
    vtable: *mut usize,
    /// Direct3D of Windows keeps the vtable of a device in the device itself, so it always knows where
    /// it is
    own_vtable: *mut usize,
    references: u32,
    /// The object that has created this one
    parent: Object,
}

fn new_table(methods: usize, known: &[(usize, *const ())]) -> Vec<usize> {
    let mut vtable = vec![unexpected as *const () as usize; methods];
    for (index, method) in known {
        vtable[*index] = *method as usize;
    }
    vtable
}

/// Objects are never freed, so no two of them ever have the same address
fn new_object(parent: Object, methods: usize, known: &[(usize, *const ())]) -> Object {
    let vtable = new_table(methods, known).leak().as_mut_ptr();
    let object = Com {
        vtable,
        own_vtable: vtable,
        references: 1,
        parent,
    };
    Box::into_raw(Box::new(object)) as Object
}

extern "system" fn unexpected() {
    eprintln!("a Direct3D method that nobody should call");
    process::abort();
}

unsafe extern "system" fn query_interface(
    this: Object,
    _: *const c_void,
    out: *mut Object,
) -> HRESULT {
    (*(this as *mut Com)).references += 1;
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
    lock(&CALLS).push((this as usize, Call::CheckDeviceFormat(arguments)));
    INVALID_CALL
}

unsafe extern "system" fn get_adapter_monitor(_: Object, _: u32) -> HMONITOR {
    primary_monitor().0
}

unsafe extern "system" fn create_device(
    this: Object,
    _: u32,
    _: i32,
    _: HWND,
    _: u32,
    params: *mut PresentParams,
    device: *mut Object,
) -> HRESULT {
    lock(&CALLS).push((this as usize, Call::CreateDevice(*params)));
    let hr = lock(&RESULTS).pop_front().unwrap_or(0);
    if hr >= 0 {
        // Direct3D tells the program what it has got
        (*params).back_buffers = 1;
        *device = new_object(this, DEVICE_METHODS, DEVICE);
    }
    hr
}

const DEVICE_METHODS: usize = 119;
const DEVICE: &[(usize, *const ())] = &[
    (2, release as *const ()),
    (6, get_direct3d as *const ()),
    (11, set_cursor_position as *const ()),
    (16, reset as *const ()),
    (17, present as *const ()),
    (47, set_viewport as *const ()),
];

unsafe extern "system" fn release(this: Object) -> u32 {
    let com = &mut *(this as *mut Com);
    com.references -= 1;
    com.references
}

unsafe extern "system" fn get_direct3d(this: Object, out: *mut Object) -> HRESULT {
    let parent = (*(this as *const Com)).parent;
    (*(parent as *mut Com)).references += 1;
    *out = parent;
    0
}

unsafe extern "system" fn set_cursor_position(this: Object, x: i32, y: i32, _: u32) {
    lock(&CALLS).push((this as usize, Call::SetCursorPosition(x, y)));
}

unsafe extern "system" fn reset(this: Object, params: *mut PresentParams) -> HRESULT {
    lock(&CALLS).push((this as usize, Call::Reset(*params)));
    lock(&RESULTS).pop_front().unwrap_or(0)
}

unsafe extern "system" fn present(
    this: Object,
    _: *const c_void,
    _: *const c_void,
    window: HWND,
    _: *const c_void,
) -> HRESULT {
    lock(&CALLS).push((this as usize, Call::Present(window)));
    0
}

unsafe extern "system" fn set_viewport(this: Object, viewport: *const Viewport) -> HRESULT {
    let call = Call::SetViewport((*viewport).x, (*viewport).width);
    lock(&CALLS).push((this as usize, call));
    0
}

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
        lock(&RESULTS).clear();
        let real = new_object(
            null_mut(),
            17,
            &[
                (0, query_interface as *const ()),
                (2, release as *const ()),
                (10, check_device_format as *const ()),
                (15, get_adapter_monitor as *const ()),
                (16, create_device as *const ()),
            ],
        );
        let object = unsafe { factory::wrap(real) };
        Self { object, real }
    }

    /// Asks whether the device supports a format, with these six arguments
    pub fn check_device_format(&self, [a, b, c, d, e, f]: [u32; 6]) -> HRESULT {
        type Method = unsafe extern "system" fn(Object, u32, u32, u32, u32, u32, u32) -> HRESULT;
        unsafe {
            let method: Method = transmute(method(self.object, 10));
            method(self.object, a, b, c, d, e, f)
        }
    }

    /// The arguments of every such call that has reached the real object
    pub fn checked_formats(&self) -> Vec<[u32; 6]> {
        lock(&CALLS)
            .iter()
            .filter_map(|(this, call)| match call {
                Call::CheckDeviceFormat(arguments) if *this == self.real as usize => {
                    Some(*arguments)
                }
                _ => None,
            })
            .collect()
    }

    /// The interface that the game gets if it asks for one more
    pub fn query_interface(&self) -> Object {
        type Method = unsafe extern "system" fn(Object, *const c_void, *mut Object) -> HRESULT;
        let mut found = null_mut();
        unsafe {
            let method: Method = transmute(method(self.object, 0));
            assert_eq!(method(self.object, null(), &mut found), 0);
        }
        found
    }

    pub fn release(&self) -> u32 {
        unsafe {
            let method: unsafe extern "system" fn(Object) -> u32 =
                transmute(method(self.object, 2));
            method(self.object)
        }
    }

    /// How many times the real object still has to be released
    pub fn references(&self) -> u32 {
        unsafe { (*(self.real as *const Com)).references }
    }

    pub fn create_device(
        &self,
        focus: HWND,
        params: &mut PresentParams,
    ) -> Result<Device, HRESULT> {
        type Method = unsafe extern "system" fn(
            Object,
            u32,
            i32,
            HWND,
            u32,
            *mut PresentParams,
            *mut Object,
        ) -> HRESULT;
        let mut device = null_mut();
        let hr = unsafe {
            let method: Method = transmute(method(self.object, 16));
            method(self.object, 0, 1, focus, 0, params, &mut device)
        };
        if hr < 0 { Err(hr) } else { Ok(Device(device)) }
    }

    /// Makes the next calls of CreateDevice and Reset end like this
    pub fn will_return(&self, results: &[HRESULT]) {
        lock(&RESULTS).extend(results);
    }

    /// The parameters of every CreateDevice and Reset that has reached Direct3D
    pub fn requests(&self) -> Vec<PresentParams> {
        lock(&CALLS)
            .iter()
            .filter_map(|(_, call)| match call {
                Call::CreateDevice(params) | Call::Reset(params) => Some(*params),
                _ => None,
            })
            .collect()
    }
}

/// IDirect3DDevice9. Released at the end, as the game would do.
pub struct Device(Object);

impl Device {
    /// What Direct3D of Windows does whenever a program records a state block: it brings back all of
    /// its own methods
    pub fn record_state_block(&self) {
        let methods = new_table(DEVICE_METHODS, DEVICE);
        unsafe {
            let vtable = (*(self.0 as *const Com)).own_vtable;
            copy_nonoverlapping(methods.as_ptr(), vtable, DEVICE_METHODS);
        }
    }

    /// The object that the game gets from GetDirect3D
    pub fn direct3d(&self) -> Object {
        type Method = unsafe extern "system" fn(Object, *mut Object) -> HRESULT;
        let mut found = null_mut();
        unsafe {
            let method: Method = transmute(method(self.0, 6));
            assert_eq!(method(self.0, &mut found), 0);
        }
        found
    }

    pub fn reset(&self, params: &mut PresentParams) -> HRESULT {
        type Method = unsafe extern "system" fn(Object, *mut PresentParams) -> HRESULT;
        unsafe {
            let method: Method = transmute(method(self.0, 16));
            method(self.0, params)
        }
    }

    /// Returns the window that the frame went to; null means the window of the device
    pub fn present(&self) -> HWND {
        type Method = unsafe extern "system" fn(
            Object,
            *const c_void,
            *const c_void,
            HWND,
            *const c_void,
        ) -> HRESULT;
        unsafe {
            let method: Method = transmute(method(self.0, 17));
            assert_eq!(method(self.0, null(), null(), null_mut(), null()), 0);
        }
        match lock(&CALLS).last() {
            Some((device, Call::Present(window))) if *device == self.0 as usize => *window,
            _ => panic!("the frame got lost"),
        }
    }

    /// Draws into this part of the screen, as (left, top, width, height)
    pub fn set_viewport(&self, (x, y, width, height): (u32, u32, u32, u32)) {
        type Method = unsafe extern "system" fn(Object, *const Viewport) -> HRESULT;
        let viewport = viewport(x, y, width, height);
        unsafe {
            let method: Method = transmute(method(self.0, 47));
            assert_eq!(method(self.0, &viewport), 0);
        }
        match lock(&CALLS).last() {
            Some((_, Call::SetViewport(left, w))) if (*left, *w) == (x, width) => {}
            _ => panic!("the viewport got lost"),
        }
    }

    /// Returns the point that Direct3D was given
    pub fn set_cursor_position(&self, x: i32, y: i32) -> (i32, i32) {
        type Method = unsafe extern "system" fn(Object, i32, i32, u32);
        unsafe {
            let method: Method = transmute(method(self.0, 11));
            method(self.0, x, y, 0);
        }
        match lock(&CALLS).last() {
            Some((_, Call::SetCursorPosition(x, y))) => (*x, *y),
            _ => panic!("the cursor got lost"),
        }
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        type Method = unsafe extern "system" fn(Object) -> u32;
        unsafe {
            let method: Method = transmute(method(self.0, 2));
            method(self.0);
        }
    }
}
