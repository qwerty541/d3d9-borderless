//! Replacing methods of COM objects.

use crate::com;
use crate::com::Object;

/// An object that consists of a vtable pointer, as COM requires
fn object(vtable: &mut [usize]) -> [usize; 1] {
    [vtable.as_mut_ptr() as usize]
}

fn pointer(object: &mut [usize; 1]) -> Object {
    object.as_mut_ptr() as Object
}

const NEW: *const () = 0x9999 as *const ();

#[test]
fn method_is_replaced_and_the_original_is_kept() {
    let mut vtable = [10, 20, 30];
    let mut object = object(&mut vtable);
    let object = pointer(&mut object);
    unsafe {
        com::replace(object, 1, NEW);
        assert_eq!(com::method(object, 1), 0x9999);
        assert_eq!(com::original(object, 1), 20);
        assert_eq!((com::method(object, 0), com::method(object, 2)), (10, 30));
    }
}

/// The second pass must not mistake the replacement for the original: it would call itself forever
#[test]
fn replacing_twice_keeps_the_first_original() {
    let mut vtable = [10, 20];
    let mut object = object(&mut vtable);
    let object = pointer(&mut object);
    unsafe {
        com::replace(object, 0, NEW);
        com::replace(object, 0, NEW);
        assert_eq!(com::original(object, 0), 10);
    }
}

#[test]
fn objects_with_a_shared_vtable_share_the_replacement() {
    let mut vtable = [10, 20];
    let (mut a, mut b) = (object(&mut vtable), object(&mut vtable));
    let (a, b) = (pointer(&mut a), pointer(&mut b));
    unsafe {
        com::replace(a, 0, NEW);
        com::replace(b, 0, NEW);
        assert_eq!((com::original(a, 0), com::original(b, 0)), (10, 10));
    }
}

/// Two devices of one process may be of different kinds, each with methods of its own
#[test]
fn objects_with_their_own_vtables_keep_their_own_originals() {
    let (mut first, mut second) = ([10, 20], [30, 40]);
    let (mut a, mut b) = (object(&mut first), object(&mut second));
    let (a, b) = (pointer(&mut a), pointer(&mut b));
    unsafe {
        com::replace(a, 0, NEW);
        com::replace(b, 0, NEW);
        assert_eq!((com::original(a, 0), com::original(b, 0)), (10, 30));
    }
}

/// The vtable of a class, a constant in the library, as Direct3D of Wine has it
static SHARED: [usize; 3] = [10, 20, 30];

#[test]
fn object_gets_a_vtable_of_its_own_only_if_it_has_to_share_one() {
    let shared = || [SHARED.as_ptr() as usize];
    let (mut a, mut b) = (shared(), shared());
    let (a, b) = (pointer(&mut a), pointer(&mut b));
    let mut vtable = vec![40, 50];
    let mut own = object(&mut vtable);
    unsafe {
        com::own_vtable(a);
        com::replace(a, 1, NEW);
        assert_eq!((com::method(a, 1), com::original(a, 1)), (0x9999, 20));
        assert_eq!([0, 2].map(|i| com::method(a, i)), [10, 30]);
        assert_eq!([0, 1, 2].map(|i| com::method(b, i)), [10, 20, 30]);

        com::own_vtable(pointer(&mut own));
    }
    assert_eq!(own[0], vtable.as_ptr() as usize);
}
