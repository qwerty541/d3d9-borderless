//! A `d3d9.dll` proxy that runs fullscreen Direct3D 9 games in a borderless window.
//!
//! A game can change the display mode in two ways: by calling `ChangeDisplaySettings` itself, and
//! by asking Direct3D for exclusive fullscreen. This DLL swallows the first, turns the second into
//! a borderless window, and lets the game believe that it got the screen it asked for.
//!
//! - `screen`: the Windows functions as the game sees them (display mode, window size, mouse);
//! - `device`: the Direct3D methods that turn fullscreen into a window;
//! - `window`: the borderless window and the mapping of coordinates;
//! - `iat` and `com`: how the functions of Windows and the methods of Direct3D get replaced;
//! - `log`: the log file.
//!
//! `docs/technical-overview.md` explains how the parts work together.

// Almost every function here is called by the game or calls Windows, so an `unsafe` block inside
// each of them would only repeat the signature.
#![allow(unsafe_op_in_unsafe_fn)]

#[cfg(not(all(windows, target_arch = "x86")))]
compile_error!("32-bit Windows only: build for i686-pc-windows-gnu or i686-pc-windows-msvc");

mod com;
mod device;
mod iat;
mod log;
mod screen;
#[cfg(test)]
mod tests;
mod window;

use std::ffi::CStr;
use std::ffi::c_void;
use std::mem::transmute;
use std::ptr::null_mut;
use std::sync::OnceLock;
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows_sys::Win32::UI::WindowsAndMessaging::SetProcessDPIAware;
use windows_sys::core::BOOL;
use windows_sys::core::HRESULT;

#[unsafe(no_mangle)]
unsafe extern "system" fn DllMain(module: HMODULE, reason: u32, _: *mut c_void) -> BOOL {
    if reason == DLL_PROCESS_ATTACH {
        let exe = iat::module_path(null_mut());
        if let Some(dir) = exe.parent() {
            log::init(dir);
            log!(
                "d3d9-borderless {} loaded into {}",
                env!("CARGO_PKG_VERSION"),
                exe.display()
            );
            // Without this, Windows virtualises sizes and coordinates when display scaling is
            // above 100%
            SetProcessDPIAware();
            if std::env::args_os().any(|arg| arg.eq_ignore_ascii_case(device::OPTION)) {
                log!(
                    "{}: regular windows get the whole screen too",
                    device::OPTION
                );
                device::EXPAND_WINDOWS.store(true, Relaxed);
            }
            iat::init(module, dir, screen::hooks());
        }
    }
    1
}

/// Address of a function from the real d3d9.dll. In a 32-bit process on 64-bit Windows the path
/// is redirected to SysWOW64.
unsafe fn real(name: &CStr) -> usize {
    static SYSTEM_D3D9: OnceLock<usize> = OnceLock::new();
    let module = *SYSTEM_D3D9.get_or_init(|| {
        let mut path = [0u16; 512];
        let len = GetSystemDirectoryW(path.as_mut_ptr(), 260) as usize;
        for (slot, c) in path[len..].iter_mut().zip("\\d3d9.dll".encode_utf16()) {
            *slot = c;
        }
        LoadLibraryW(path.as_ptr()) as usize
    });
    GetProcAddress(module as HMODULE, name.as_ptr() as *const u8).map_or(0, |f| f as usize)
}

#[unsafe(no_mangle)]
unsafe extern "system" fn Direct3DCreate9(sdk_version: u32) -> *mut c_void {
    let create: unsafe extern "system" fn(u32) -> *mut c_void = transmute(real(c"Direct3DCreate9"));
    let d3d = create(sdk_version);
    if !d3d.is_null() {
        device::hook_factory(d3d);
    }
    d3d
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
    DebugSetMute() -> () = c"DebugSetMute";
    D3DPERF_BeginEvent(color: u32, name: *const u16) -> i32 = c"D3DPERF_BeginEvent";
    D3DPERF_EndEvent() -> i32 = c"D3DPERF_EndEvent";
    D3DPERF_SetMarker(color: u32, name: *const u16) -> () = c"D3DPERF_SetMarker";
    D3DPERF_SetRegion(color: u32, name: *const u16) -> () = c"D3DPERF_SetRegion";
    D3DPERF_QueryRepeatFrame() -> BOOL = c"D3DPERF_QueryRepeatFrame";
    D3DPERF_SetOptions(options: u32) -> () = c"D3DPERF_SetOptions";
    D3DPERF_GetStatus() -> u32 = c"D3DPERF_GetStatus";
}
