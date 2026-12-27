//! Replaces methods of COM objects.
//!
//! An object begins with a pointer to its vtable, the table of its methods. The object gets another
//! table from us, so a replacement concerns only those who hold this very object.
//!
//! The original table remains in use. Direct3D of Windows keeps one in every device and fills it
//! anew whenever a program records a state block. A replacement in there would be gone by then, and
//! a copy would soon be out of date. So our table has nothing but the replacements, and functions
//! that look into the original one at the last moment.

use std::arch::naked_asm;
use std::collections::BTreeSet;
use std::ffi::c_void;
use std::sync::Mutex;
use windows_sys::Win32::System::Memory::MEMORY_BASIC_INFORMATION;
use windows_sys::Win32::System::Memory::VirtualQuery;

pub type Object = *mut c_void;

/// How many entries before and after the beginning of a table are copied. Compilers keep the type
/// information right before the methods, and a library may add methods of its own after those of the
/// interface, so this is more than any interface of Direct3D needs.
const BEFORE: usize = 4;
const AFTER: usize = 256;

/// The table that an object gets from us. The object points to `methods`.
#[repr(C)]
struct Table {
    before: [usize; BEFORE],
    methods: [usize; AFTER],
    /// The methods in the original table. `forward` relies on it being the next field.
    original: *const usize,
}

/// Where the methods of our tables are
static OURS: Mutex<BTreeSet<usize>> = Mutex::new(BTreeSet::new());

/// Calls the method that is in the original table now. Whatever the arguments are, the object is the
/// first one.
#[unsafe(naked)]
unsafe extern "system" fn forward<const METHOD: usize>() {
    naked_asm!(
        "mov eax, [esp + 4]",
        "mov eax, [eax]",
        "mov eax, [eax + {original}]",
        "jmp dword ptr [eax + {method}]",
        original = const AFTER * 4,
        method = const METHOD * 4,
    )
}

macro_rules! forward_all {
    ($($tens:literal)+) => {
        [$(
            forward::<{ $tens * 10 }>,
            forward::<{ $tens * 10 + 1 }>,
            forward::<{ $tens * 10 + 2 }>,
            forward::<{ $tens * 10 + 3 }>,
            forward::<{ $tens * 10 + 4 }>,
            forward::<{ $tens * 10 + 5 }>,
            forward::<{ $tens * 10 + 6 }>,
            forward::<{ $tens * 10 + 7 }>,
            forward::<{ $tens * 10 + 8 }>,
            forward::<{ $tens * 10 + 9 }>,
        )+]
    };
}

/// Enough for `IDirect3DDevice9`, which has 119 methods
static FORWARD: [unsafe extern "system" fn(); 120] = forward_all!(0 1 2 3 4 5 6 7 8 9 10 11);

unsafe fn table(object: Object) -> *mut usize {
    *(object as *const *mut usize)
}

/// Address of the method that callers would get without us
pub unsafe fn original(object: Object, index: usize) -> usize {
    let methods = table(object);
    if OURS.lock().unwrap().contains(&(methods as usize)) {
        let original = *(methods.add(AFTER) as *const *const usize);
        *original.add(index)
    } else {
        *methods.add(index)
    }
}

/// Replaces methods of an object, given by their indices. `count` is how many methods its interface
/// has. Safe to call repeatedly.
pub unsafe fn replace(object: Object, count: usize, replacements: &[(usize, *const ())]) {
    let mut methods = table(object);
    if !OURS.lock().unwrap().contains(&(methods as usize)) {
        methods = own_table(methods, count);
        *(object as *mut *mut usize) = methods;
    }
    for &(index, replacement) in replacements {
        *methods.add(index) = replacement as usize;
    }
}

/// A new table, which leads to the original one for now
unsafe fn own_table(original: *const usize, count: usize) -> *mut usize {
    let mut table = Table {
        before: [0; BEFORE],
        methods: [0; AFTER],
        original,
    };
    let all = table.before.iter_mut().chain(&mut table.methods);
    for (entry, at) in all.zip(readable(original)) {
        // What comes after the methods of the interface is copied: it may be anything
        *entry = at.map_or(0, |at| *at);
    }
    for (entry, function) in table.methods.iter_mut().zip(&FORWARD[..count]) {
        *entry = *function as usize;
    }
    // It is a kilobyte, and nobody knows for how long somebody is going to need it
    let methods = Box::leak(Box::new(table)).methods.as_mut_ptr();
    OURS.lock().unwrap().insert(methods as usize);
    methods
}

/// The entries around the beginning of a table, except for those that are not in the same part of
/// the memory
unsafe fn readable(table: *const usize) -> impl Iterator<Item = Option<*const usize>> {
    let region = |address: *const usize| {
        let mut region = MEMORY_BASIC_INFORMATION::default();
        VirtualQuery(address as *const c_void, &mut region, size_of_val(&region));
        let start = region.BaseAddress as usize;
        start..start + region.RegionSize
    };
    let first = table.wrapping_sub(BEFORE);
    // Windows does not look back: a region begins with the page of the address that one asks for
    let mut memory = region(first);
    if !memory.contains(&(table as usize)) {
        memory = region(table);
    }
    (0..BEFORE + AFTER)
        .map(move |index| first.wrapping_add(index))
        .map(move |entry| memory.contains(&(entry as usize)).then_some(entry))
}
