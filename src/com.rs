//! Replaces methods of COM objects right in their vtables.

use crate::iat;
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::Mutex;

pub type Object = *mut c_void;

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
