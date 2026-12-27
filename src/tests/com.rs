//! Replacing methods of COM objects.

use crate::com::Object;
use crate::com::original;
use crate::com::replace;
use crate::tests::helpers::method;
use std::mem::transmute;
use std::ptr::null;
use windows_sys::Win32::System::Memory::MEM_COMMIT;
use windows_sys::Win32::System::Memory::MEM_RELEASE;
use windows_sys::Win32::System::Memory::MEM_RESERVE;
use windows_sys::Win32::System::Memory::PAGE_NOACCESS;
use windows_sys::Win32::System::Memory::PAGE_READWRITE;
use windows_sys::Win32::System::Memory::VirtualAlloc;
use windows_sys::Win32::System::Memory::VirtualFree;
use windows_sys::Win32::System::Memory::VirtualProtect;

/// An object that consists of a vtable pointer, as COM requires
fn object(vtable: &[usize]) -> [usize; 1] {
    [vtable.as_ptr() as usize]
}

fn pointer(object: &mut [usize; 1]) -> Object {
    object.as_mut_ptr() as Object
}

const NEW: *const () = 0x9999 as *const ();

#[test]
fn method_is_replaced_and_the_original_is_kept() {
    let vtable = [10, 20, 30];
    let (mut a, mut b) = (object(&vtable), object(&vtable));
    let (a, b) = (pointer(&mut a), pointer(&mut b));
    unsafe {
        replace(a, 3, &[(1, NEW)]);
        assert_eq!(method(a, 1), 0x9999);
        assert_eq!([0, 1, 2].map(|i| original(a, i)), vtable);
        // It concerns this object only, even if others share the table
        assert_eq!([0, 1, 2].map(|i| method(b, i)), vtable);
        assert_eq!(original(b, 1), 20);
    }
    assert_eq!(vtable, [10, 20, 30]);
}

/// The second pass must not mistake the replacement for the original: it would call itself forever
#[test]
fn replacing_twice_keeps_the_first_original() {
    let vtable = [10, 20];
    let mut object = object(&vtable);
    let object = pointer(&mut object);
    unsafe {
        replace(object, 2, &[(0, NEW)]);
        replace(object, 2, &[(0, NEW), (1, NEW)]);
        assert_eq!([0, 1].map(|i| method(object, i)), [0x9999; 2]);
        assert_eq!([0, 1].map(|i| original(object, i)), vtable);
    }
}

/// A library may keep something of its own around the methods of the interface
#[test]
fn neighbours_of_the_methods_are_kept() {
    let memory = [1, 2, 3, 4, 10, 20, 30, 40];
    let mut object = object(&memory[4..]);
    let object = pointer(&mut object);
    unsafe {
        replace(object, 2, &[(0, NEW)]);
        assert_eq!([2, 3].map(|i| method(object, i)), [30, 40]);
        let table = *(object as *const *const usize);
        assert_eq!(*(table.sub(4) as *const [usize; 4]), [1, 2, 3, 4]);
    }
}

/// Windows tells about the memory page by page, and what comes before the methods may be in the page
/// before
#[test]
fn neighbours_in_another_page_are_kept_if_they_can_be_read() {
    const PAGE: usize = 4096;
    unsafe {
        let memory = VirtualAlloc(null(), 2 * PAGE, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
        let vtable = memory.byte_add(PAGE) as *mut [usize; 3];
        let before = vtable.byte_sub(16) as *mut [usize; 4];
        vtable.write([10, 20, 30]);
        before.write([1, 2, 3, 4]);
        let neighbours = || {
            let mut object = object(&*vtable);
            let object = pointer(&mut object);
            replace(object, 2, &[(0, NEW)]);
            let table = *(object as *const *const usize);
            (*(table.sub(4) as *const [usize; 4]), method(object, 2))
        };
        assert_eq!(neighbours(), ([1, 2, 3, 4], 30));

        assert_ne!(VirtualProtect(memory, PAGE, PAGE_NOACCESS, &mut 0), 0);
        assert_eq!(neighbours(), ([0; 4], 30));
        assert_ne!(VirtualFree(memory, 0, MEM_RELEASE), 0);
    }
}

type Method = unsafe extern "system" fn(Object, u32, u32) -> u32;

unsafe extern "system" fn add(_: Object, a: u32, b: u32) -> u32 {
    a + b
}

unsafe extern "system" fn multiply(_: Object, a: u32, b: u32) -> u32 {
    a * b
}

/// Direct3D of Windows does it to the devices
#[test]
fn table_can_be_filled_anew_at_any_time() {
    let mut vtable = [add as *const () as usize, add as *const () as usize];
    let mut object = object(&vtable);
    let object = pointer(&mut object);
    let call = |index| unsafe { transmute::<usize, Method>(method(object, index))(object, 6, 7) };
    unsafe { replace(object, 2, &[(1, multiply as *const ())]) };
    assert_eq!([0, 1].map(call), [13, 42]);

    // Through a pointer, because the compiler believes that nobody else looks at the array
    let entries = vtable.as_mut_ptr();
    unsafe {
        entries.write_volatile(multiply as *const () as usize);
        entries.add(1).write_volatile(30);
    }
    assert_eq!([0, 1].map(call), [42, 42]);
    assert_eq!(unsafe { original(object, 1) }, 30);
}
