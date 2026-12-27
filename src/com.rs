//! Replaces methods of COM objects right in their vtables.

use crate::iat;
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::slice;
use std::sync::Mutex;
use windows_sys::Win32::System::Memory::MEM_IMAGE;
use windows_sys::Win32::System::Memory::MEMORY_BASIC_INFORMATION;
use windows_sys::Win32::System::Memory::VirtualQuery;

pub type Object = *mut c_void;

/// How much of a vtable is copied. Compilers keep the type information right before the methods,
/// and a library may add methods of its own after those of the interface, so this is more than any
/// interface of Direct3D needs.
const BEFORE: usize = 4;
const AFTER: usize = 256;

/// What was in the replaced slots, by the address of the slot. Objects of one class may share a
/// vtable or have one each, and a replacement has to work either way.
static ORIGINAL: Mutex<BTreeMap<usize, usize>> = Mutex::new(BTreeMap::new());

unsafe fn slot(object: Object, index: usize) -> *mut usize {
    (*(object as *mut *mut usize)).add(index)
}

/// Address of the method that callers get now
pub unsafe fn method(object: Object, index: usize) -> usize {
    *slot(object, index)
}

/// Gives the object a vtable of its own if it has to share one with the whole class. After that a
/// replacement concerns only those who hold this very object.
pub unsafe fn own_vtable(object: Object) {
    let vtable = object as *mut *mut usize;
    let mut region = MEMORY_BASIC_INFORMATION::default();
    VirtualQuery(*vtable as *const c_void, &mut region, size_of_val(&region));
    // The vtable of a class is a constant in some library, and that of one object is on the heap
    if region.Type != MEM_IMAGE {
        return;
    }
    let (start, size) = (region.BaseAddress as *mut usize, region.RegionSize);
    let end = start.byte_add(size);
    let first = (*vtable).wrapping_sub(BEFORE).max(start);
    let last = (*vtable).wrapping_add(AFTER).min(end);
    let copy = slice::from_raw_parts(first, last.offset_from(first) as usize).to_vec();
    // It is a kilobyte, and nobody knows for how long somebody is going to need it
    *vtable = copy
        .leak()
        .as_mut_ptr()
        .offset((*vtable).offset_from(first));
}

/// Safe to call repeatedly: a method that is already replaced stays as it is.
pub unsafe fn replace(object: Object, index: usize, new: *const ()) {
    let slot = slot(object, index);
    if *slot != new as usize {
        ORIGINAL.lock().unwrap().insert(slot as usize, *slot);
        iat::write_pointer(slot, new as usize);
    }
}

/// Address of the method that was there before `replace`
pub unsafe fn original(object: Object, index: usize) -> usize {
    let slot = slot(object, index) as usize;
    ORIGINAL.lock().unwrap()[&slot]
}
