//! A `d3d9.dll` proxy that runs fullscreen Direct3D 9 games in a borderless window.
//!
//! A game can change the display mode in two ways: by calling `ChangeDisplaySettings` itself, and
//! by asking Direct3D for exclusive fullscreen. This DLL swallows the first, turns the second into
//! a borderless window, and lets the game believe that it got the screen it asked for.
//!
//! The functions of Windows that the game gets:
//! - `hooks`: the list of them, and those that load more modules;
//! - `screen`: the display mode, the screen and the window as the game sees them;
//! - `mouse`: where the cursor is, and which point of a window is which point of the screen;
//! - `messages`: what a game finds when it looks at a message before its window gets it;
//! - `cursor`: the cursor of Windows, which has to stay as the game has left it.
//!
//! Direct3D:
//! - `factory`: the object that the game gets instead of the real one;
//! - `device`: the methods that turn fullscreen into a window;
//! - `owner`: what is known about the devices, and which of them has the screen;
//! - `release`: the end of a device;
//! - `back_buffer`: what the game draws into, while the real back buffer is as large as the monitor;
//! - `fsr`: what enlarges the picture and keeps it sharp;
//! - `state`: what the device has been told by the game, which has to stay like that;
//! - `clock`: the monitor, which the game waits for after a frame;
//! - `d3d9`: the structures and methods of Direct3D 9.
//!
//! The rest:
//! - `window`: the borderless window;
//! - `subclass`: our window procedure in front of that of the game;
//! - `view`: the mapping between the monitor and the screen of the game;
//! - `iat` and `com`: how the functions of Windows and the methods of Direct3D get replaced;
//! - `loader`: whether Windows is busy with a library, which is no time to end anything;
//! - `steam`: the overlay of Steam, if it has got lost on the way;
//! - `winmm`: the second name of this DLL, which gets it into the game earlier;
//! - `ordinals`: the functions that have a number instead of a name;
//! - `log`: the log file;
//! - `pc`: what the PC is like, for the log.
//!
//! `docs/technical-overview.md` explains how the parts work together.

// Almost every function here is called by the game or calls Windows, so an `unsafe` block inside
// each of them would only repeat the signature.
#![allow(unsafe_op_in_unsafe_fn)]

#[cfg(not(all(windows, target_arch = "x86")))]
compile_error!("32-bit Windows only: build for i686-pc-windows-gnu or i686-pc-windows-msvc");

mod back_buffer;
mod clock;
mod com;
mod cursor;
mod d3d9;
mod device;
mod factory;
mod fsr;
mod hooks;
mod iat;
mod loader;
mod log;
mod messages;
mod mouse;
mod ordinals;
mod owner;
mod pc;
mod release;
mod screen;
mod state;
mod steam;
mod subclass;
#[cfg(test)]
mod tests;
mod view;
mod window;
mod winmm;

use com::Object;
use iat::Hook;
use std::cell::Cell;
use std::env;
use std::ffi::CStr;
use std::ffi::c_void;
use std::hint::black_box;
use std::mem::transmute;
use std::ptr::null_mut;
use std::sync::OnceLock;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::LibraryLoader::GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS;
use windows_sys::Win32::System::LibraryLoader::GET_MODULE_HANDLE_EX_FLAG_PIN;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleExW;
use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows_sys::Win32::System::SystemServices::DLL_PROCESS_DETACH;
use windows_sys::Win32::UI::WindowsAndMessaging::SetProcessDPIAware;
use windows_sys::core::BOOL;
use windows_sys::core::HRESULT;
use windows_sys::core::w;

#[unsafe(no_mangle)]
unsafe extern "system" fn DllMain(module: HMODULE, reason: u32, _: *mut c_void) -> BOOL {
    match reason {
        DLL_PROCESS_ATTACH => begin(module),
        // The DLL stays until the very end, see `stay_loaded`
        DLL_PROCESS_DETACH => log::end(),
        _ => {}
    }
    1
}

/// The DLL has just been loaded, and Windows does not let any other library in until this is over
unsafe fn begin(module: HMODULE) {
    stay_loaded();
    let is_winmm = iat::module_name(module).eq_ignore_ascii_case(winmm::NAME);
    if is_winmm {
        winmm::load();
    }
    if another_copy_is_active() {
        return;
    }
    D3D9_BORDERLESS_IS_ACTIVE.store(true, Relaxed);

    let exe = iat::module_path(null_mut());
    let Some(dir) = exe.parent() else { return };
    log::init(dir, iat::module_name(null_mut()));
    log!(
        "d3d9-borderless {} loaded into {}{}",
        env!("CARGO_PKG_VERSION"),
        exe.display(),
        if is_winmm { " as winmm.dll" } else { "" }
    );
    log!("{}", pc::windows());
    let fixes = iat::compatibility_fixes();
    if !fixes.is_empty() {
        log!("Windows has fixes for this game: {}", fixes.join(", "));
    }
    if !is_winmm && let Some(reason) = winmm::why_not_first(dir) {
        log!("winmm.dll of this folder: {reason}");
    }
    let create9_before = take_the_place_of_direct3d(module, is_winmm);
    // Without this, Windows virtualises sizes and coordinates when display scaling is above 100%
    SetProcessDPIAware();
    read_options();

    let mut hooks = hooks::all();
    let ours = direct3d_create9 as *const ();
    let create9 = Hook::new(c"d3d9.dll", c"Direct3DCreate9", ours);
    hooks.push(create9);
    // The modules that Windows has connected with Direct3D already know another address
    hooks.extend(create9_before.map(|original| Hook {
        original,
        ..create9
    }));
    iat::init(dir, hooks);
}

/// The player can add options to the command line of the game
fn read_options() {
    let has_option = |option: &str| env::args_os().any(|arg| arg.eq_ignore_ascii_case(option));
    if has_option(device::OPTION) {
        log!(
            "{}: regular windows get the whole screen too",
            device::OPTION
        );
        device::EXPAND_WINDOWS.store(true, Relaxed);
    }
    if has_option(cursor::OPTION) {
        log!("{}: the cursor of Windows stays away", cursor::OPTION);
        cursor::HIDE.store(true, Relaxed);
    }
    if has_option(fsr::OPTION_OFF) {
        log!("{}: the picture is enlarged without FSR 1", fsr::OPTION_OFF);
        fsr::OFF.store(true, Relaxed);
    }
    if has_option(fsr::OPTION_ON) {
        log!("{}: FSR 1 may take its time", fsr::OPTION_ON);
        fsr::ON.store(true, Relaxed);
    }
}

/// An engine with plug-ins unloads them before it ends, and this DLL would go together with the one
/// that uses Direct3D. But the window of the game still has our window procedure then, and its other
/// modules go on calling our functions.
unsafe fn stay_loaded() {
    let flags = GET_MODULE_HANDLE_EX_FLAG_PIN | GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS;
    GetModuleHandleExW(flags, DllMain as *const () as *const u16, &mut null_mut());
}

/// From now on, whoever looks for `Direct3DCreate9` finds `create9`. Returns what the others have found
/// before.
///
/// Under the second name, the `d3d9.dll` of the game is another file: that of Windows, a second copy
/// of this one, or another wrapper. It is loaded right now, before an overlay can look into it.
unsafe fn take_the_place_of_direct3d(module: HMODULE, is_winmm: bool) -> Option<usize> {
    let mut library = module;
    if is_winmm {
        library = LoadLibraryW(w!("d3d9.dll"));
        if library.is_null() {
            log!("d3d9.dll does not load, error {}", GetLastError());
            return None;
        }
        log!("Direct3D is in {}", iat::module_path(library).display());
        REAL_D3D9.get_or_init(|| library as usize);
        REAL_CREATE9.get_or_init(|| real(c"Direct3DCreate9"));
    }
    iat::replace_export(
        library.cast(),
        c"Direct3DCreate9",
        create9 as *const () as usize,
    )
}

/// Whether this copy of the DLL does the work. The player may put it into the folder under both
/// names, and the two have to find each other.
#[unsafe(no_mangle)]
static D3D9_BORDERLESS_IS_ACTIVE: AtomicBool = AtomicBool::new(false);

unsafe fn another_copy_is_active() -> bool {
    let name = c"D3D9_BORDERLESS_IS_ACTIVE".as_ptr().cast();
    iat::modules()
        .filter_map(|module| GetProcAddress(module, name))
        .any(|flag| (*(flag as *const AtomicBool)).load(Relaxed))
}

/// Loads a library of Windows, past everything that has its name in the folder of the game. In a
/// 32-bit process on 64-bit Windows the path is redirected to SysWOW64.
unsafe fn system_library(name: &str) -> HMODULE {
    let mut path = [0u16; 512];
    let len = GetSystemDirectoryW(path.as_mut_ptr(), 260) as usize;
    let name = ['\\' as u16].into_iter().chain(name.encode_utf16());
    for (slot, c) in path[len..].iter_mut().zip(name) {
        *slot = c;
    }
    LoadLibraryW(path.as_ptr())
}

/// The library that does the work in the end
static REAL_D3D9: OnceLock<usize> = OnceLock::new();
static REAL_CREATE9: OnceLock<usize> = OnceLock::new();

/// Address of a function from the real library
unsafe fn real(name: &CStr) -> usize {
    let module = *REAL_D3D9.get_or_init(|| system_library("d3d9.dll") as usize);
    iat::exported(module as *mut u8, name)
}

type Direct3DCreate = unsafe extern "system" fn(u32) -> Object;

thread_local! {
    /// Whether `direct3d_create9` is at work, which wraps the object by itself
    // It is `const` already, but clippy does not see that on this target
    #[allow(clippy::missing_const_for_thread_local)]
    static WRAPPED_LATER: Cell<bool> = const { Cell::new(false) };
}

/// The function that this DLL exports, until `create9` takes its place in `DllMain`.
///
/// Windows has a compatibility layer, which is there in the compatibility modes and whenever Windows
/// starts a program for the first time. It knows this function by its address, and whoever looks for
/// it gets a function of the layer. This is where an overlay would put itself, and the calls from
/// `direct3d_create9` would go past both of them. With another address the layer keeps out of it.
#[unsafe(no_mangle)]
unsafe extern "system" fn Direct3DCreate9(sdk_version: u32) -> Object {
    black_box(create9 as Direct3DCreate)(sdk_version)
}

/// The function that programs find under the name of the one above
#[inline(never)]
unsafe extern "system" fn create9(sdk_version: u32) -> Object {
    let real = *REAL_CREATE9.get_or_init(|| real(c"Direct3DCreate9"));
    let d3d = transmute::<usize, Direct3DCreate>(real)(sdk_version);
    if d3d.is_null() || WRAPPED_LATER.get() || !D3D9_BORDERLESS_IS_ACTIVE.load(Relaxed) {
        return d3d;
    }
    factory::wrap(d3d)
}

/// The function that the modules of the game get instead, by way of their import tables.
///
/// An overlay may have put itself in front of the function above, too, and looks for `CreateDevice`
/// in whatever comes out. It has to find the real method there, see `factory`. So the object is
/// wrapped here, where nobody but the game is going to see it.
unsafe extern "system" fn direct3d_create9(sdk_version: u32) -> Object {
    steam::load_overlay();
    WRAPPED_LATER.set(true);
    // The compiler must not skip the beginning of the function: this is where the overlay is
    let d3d = black_box(create9 as Direct3DCreate)(sdk_version);
    WRAPPED_LATER.set(false);
    if d3d.is_null() {
        return d3d;
    }
    factory::wrap(d3d)
}

/// The other exports go straight to the real library: a game module may import any of them.
macro_rules! forward {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty = $c_name:literal;)+) => {
    $(
        #[unsafe(no_mangle)]
        unsafe extern "system" fn $name($($arg: $ty),*) -> $ret {
            let f: unsafe extern "system" fn($($ty),*) -> $ret = transmute(real($c_name));
            f($($arg),*)
        }
    )+

    #[cfg(test)]
    const FORWARDED: &[&CStr] = &[$($c_name),+];
    };
}

forward! {
    Direct3DCreate9Ex(sdk: u32, out: *mut *mut c_void) -> HRESULT = c"Direct3DCreate9Ex";
    Direct3DShaderValidatorCreate9() -> *mut c_void = c"Direct3DShaderValidatorCreate9";
    PSGPError(device: *mut c_void, error: u32, value: u32) -> () = c"PSGPError";
    PSGPSampleTexture(device: *mut c_void, stage: u32, places: *const c_void, count: u32, colors: *mut c_void) -> () = c"PSGPSampleTexture";
    DebugSetLevel() -> () = c"DebugSetLevel";
    DebugSetMute() -> () = c"DebugSetMute";
    D3DPERF_BeginEvent(color: u32, name: *const u16) -> i32 = c"D3DPERF_BeginEvent";
    D3DPERF_EndEvent() -> i32 = c"D3DPERF_EndEvent";
    D3DPERF_SetMarker(color: u32, name: *const u16) -> () = c"D3DPERF_SetMarker";
    D3DPERF_SetRegion(color: u32, name: *const u16) -> () = c"D3DPERF_SetRegion";
    D3DPERF_QueryRepeatFrame() -> BOOL = c"D3DPERF_QueryRepeatFrame";
    D3DPERF_SetOptions(options: u32) -> () = c"D3DPERF_SetOptions";
    D3DPERF_GetStatus() -> u32 = c"D3DPERF_GetStatus";
}
