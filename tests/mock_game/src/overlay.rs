//! A stand-in for the overlays that Steam, Discord and others put into a game to draw over its
//! picture. It gets between the game and Direct3D, as this project does, and the two must not
//! lead to each other in a circle.
//!
//! It begins with `Direct3DCreate9`, finds `CreateDevice` in the object that comes out, and
//! `Reset` and `Present` in the device. For each of the four it has one replacement and one
//! pointer to the original, and looks at the methods again whenever a new object appears.

use std::ffi::c_void;
use std::mem::transmute;
use std::ptr::copy_nonoverlapping;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering::Relaxed;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows::Win32::System::LibraryLoader::GetModuleHandleA;
use windows::Win32::System::LibraryLoader::GetProcAddress;
use windows::Win32::System::LibraryLoader::LoadLibraryA;
use windows::Win32::System::Memory::PAGE_EXECUTE_READWRITE;
use windows::Win32::System::Memory::VirtualProtect;
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::core::s;

type Object = *mut *mut usize;
type Handle = *mut c_void;
type Params = *mut c_void;

/// Whether the overlay puts jumps at the beginning of the methods. Otherwise it changes the
/// addresses in the vtables.
static JUMPS: AtomicBool = AtomicBool::new(true);
/// Whether the overlay is still waiting for the library of Windows to come
static WAITING: AtomicBool = AtomicBool::new(false);
static FRAMES: AtomicU32 = AtomicU32::new(0);

/// `jmp` and a distance
type Jump = [u8; 5];

unsafe fn write<const N: usize>(address: usize, bytes: [u8; N]) {
    let (page, mut old) = (address as *const c_void, Default::default());
    unsafe {
        VirtualProtect(page, N, PAGE_EXECUTE_READWRITE, &mut old).unwrap();
        copy_nonoverlapping(bytes.as_ptr(), address as *mut u8, N);
        VirtualProtect(page, N, old, &mut old).unwrap();
        let _ = FlushInstructionCache(GetCurrentProcess(), Some(page), N);
    }
}

/// One function that the overlay replaces, wherever it finds it
struct Hook {
    /// The last function that was found
    original: AtomicUsize,
    /// Functions that begin with a jump to the overlay now, with what they began with
    jumps: Mutex<Vec<(usize, Jump)>>,
}

impl Hook {
    const fn new() -> Self {
        Self {
            original: AtomicUsize::new(0),
            jumps: Mutex::new(Vec::new()),
        }
    }

    unsafe fn put_jump(&self, function: usize, replacement: usize) {
        let mut jumps = self.jumps.lock().unwrap();
        if jumps.iter().any(|(known, _)| *known == function) {
            return;
        }
        jumps.push((function, unsafe { *(function as *const Jump) }));
        drop(jumps);
        self.original.store(function, Relaxed);
        unsafe { write(function, jump(function, replacement)) };
    }

    unsafe fn replace_method(&self, object: Object, index: usize, replacement: usize) {
        unsafe {
            let slot = (*object).add(index);
            if JUMPS.load(Relaxed) {
                self.put_jump(*slot, replacement);
            } else if *slot != replacement {
                self.original.store(*slot, Relaxed);
                write(slot as usize, replacement.to_ne_bytes());
            }
        }
    }

    /// Lets the original run. While it does, the jump at its beginning is not there.
    unsafe fn with_original<R>(&self, replacement: usize, call: impl FnOnce(usize) -> R) -> R {
        let original = self.original.load(Relaxed);
        let beginning = self
            .jumps
            .lock()
            .unwrap()
            .iter()
            .find(|(function, _)| *function == original)
            .map(|(_, beginning)| *beginning);
        let Some(beginning) = beginning else {
            return call(original);
        };
        unsafe { write(original, beginning) };
        let result = call(original);
        unsafe { write(original, jump(original, replacement)) };
        result
    }
}

fn jump(from: usize, to: usize) -> Jump {
    let [a, b, c, d] = to.wrapping_sub(from + 5).to_le_bytes();
    [0xe9, a, b, c, d]
}

static CREATE9: Hook = Hook::new();
static CREATE_DEVICE: Hook = Hook::new();
static RESET: Hook = Hook::new();
static PRESENT: Hook = Hook::new();

unsafe extern "system" fn direct3d_create9(version: u32) -> Object {
    type Function = unsafe extern "system" fn(u32) -> Object;
    let ours = direct3d_create9 as *const () as usize;
    unsafe {
        let object = CREATE9.with_original(ours, |f| {
            // The library of the game is going to load that of Windows
            if WAITING.swap(false, Relaxed) {
                hook_library(windows_library());
            }
            transmute::<usize, Function>(f)(version)
        });
        if !object.is_null() {
            CREATE_DEVICE.replace_method(object, 16, create_device as *const () as usize);
        }
        object
    }
}

unsafe extern "system" fn create_device(
    this: Object,
    adapter: u32,
    kind: i32,
    focus: Handle,
    flags: u32,
    params: Params,
    out: *mut Object,
) -> i32 {
    type Method =
        unsafe extern "system" fn(Object, u32, i32, Handle, u32, Params, *mut Object) -> i32;
    let ours = create_device as *const () as usize;
    unsafe {
        let result = CREATE_DEVICE.with_original(ours, |f| {
            transmute::<usize, Method>(f)(this, adapter, kind, focus, flags, params, out)
        });
        if result >= 0 {
            RESET.replace_method(*out, 16, reset as *const () as usize);
            PRESENT.replace_method(*out, 17, present as *const () as usize);
        }
        result
    }
}

unsafe extern "system" fn reset(this: Object, params: Params) -> i32 {
    type Method = unsafe extern "system" fn(Object, Params) -> i32;
    let ours = reset as *const () as usize;
    unsafe { RESET.with_original(ours, |f| transmute::<usize, Method>(f)(this, params)) }
}

unsafe extern "system" fn present(
    this: Object,
    from: Handle,
    to: Handle,
    window: Handle,
    dirty: Handle,
) -> i32 {
    type Method = unsafe extern "system" fn(Object, Handle, Handle, Handle, Handle) -> i32;
    let ours = present as *const () as usize;
    FRAMES.fetch_add(1, Relaxed);
    unsafe {
        PRESENT.with_original(ours, |f| {
            transmute::<usize, Method>(f)(this, from, to, window, dirty)
        })
    }
}

unsafe fn windows_library() -> HMODULE {
    // A 32-bit program gets the right one of the two folders under this name
    unsafe { LoadLibraryA(s!(r"C:\Windows\System32\d3d9.dll")).unwrap() }
}

unsafe fn hook_library(module: HMODULE) {
    unsafe {
        let function = GetProcAddress(module, s!("Direct3DCreate9")).unwrap();
        CREATE9.put_jump(function as usize, direct3d_create9 as *const () as usize);
    }
}

/// Gets into the game. The overlay looks for Direct3D in the `d3d9.dll` that the game has loaded,
/// in that of Windows, or in both.
#[unsafe(no_mangle)]
pub extern "system" fn start_overlay(jumps: bool, game: bool, windows: bool) {
    JUMPS.store(jumps, Relaxed);
    WAITING.store(game && windows, Relaxed);
    unsafe {
        hook_library(if game {
            GetModuleHandleA(s!("d3d9.dll")).unwrap()
        } else {
            windows_library()
        });
    }
}

/// How many frames the overlay could have drawn over
#[unsafe(no_mangle)]
extern "system" fn frames_with_overlay() -> u32 {
    FRAMES.load(Relaxed)
}
