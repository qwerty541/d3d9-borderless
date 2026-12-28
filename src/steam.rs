//! The overlay of Steam.
//!
//! Steam loads its overlay into the program that it starts, and the overlay follows to the programs
//! that this one starts. It does not follow console programs, though. If the launch options start
//! the game by way of `cmd`, the overlay never gets there. So this DLL loads it, just like the
//! library that games use to talk to Steam.
//!
//! While the overlay is open, the mouse belongs to it and not to the game.

use crate::iat;
use std::env;
use std::ffi::OsStr;
use std::mem::transmute;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;
use windows_sys::Win32::System::Registry::HKEY;
use windows_sys::Win32::System::Registry::HKEY_CURRENT_USER;
use windows_sys::Win32::System::Registry::RRF_RT_REG_SZ;
use windows_sys::Win32::System::Registry::RegGetValueW;

const OVERLAY: &str = "GameOverlayRenderer.dll";

/// The function of the overlay that tells whether it takes the mouse now, or zero
pub static IS_USING_MOUSE: AtomicUsize = AtomicUsize::new(0);

/// Loads the overlay if Steam has started the game and the overlay is not there. It looks for the
/// functions of Direct3D as soon as they are loaded, so it has to come first.
pub fn load_overlay() {
    static TRIED: AtomicBool = AtomicBool::new(false);
    // Not a `Once`: a thread that waited here with the loader lock would stop the other one
    if TRIED.swap(true, Relaxed) {
        return;
    }
    // Steam sets these for the game. The overlay reads them too, to know which game it is in.
    let started_by_steam = ["SteamOverlayGameId", "SteamGameId"]
        .iter()
        .any(|name| env::var_os(name).is_some());
    if !started_by_steam || unsafe { !GetModuleHandleW(wide(OVERLAY).as_ptr()).is_null() } {
        return;
    }
    let Some(path) = folder().map(|folder| folder.join(OVERLAY)) else {
        return crate::log!("Steam has not brought its overlay along, and its folder is unknown");
    };
    if unsafe { LoadLibraryW(wide(&path).as_ptr()).is_null() } {
        let error = unsafe { GetLastError() };
        crate::log!("cannot load {}: error {error}", path.display());
    } else {
        crate::log!(
            "Steam has not brought its overlay along, loaded {}",
            path.display()
        );
    }
}

/// Looks for the function that `overlay_is_open` needs
pub unsafe fn find_overlay() {
    let find = |module: &str| GetModuleHandleW(wide(module).as_ptr());
    let overlay = find(OVERLAY);
    // Proton has a library of its own behind this one, and a call of a function that is missing
    // there would be the end of the game
    if overlay.is_null() || !find("lsteamclient.dll").is_null() {
        return;
    }
    let name = c"SteamOverlayIsUsingMouse".as_ptr().cast();
    let function = GetProcAddress(overlay, name).map_or(0, |f| f as usize);
    if function != 0 && iat::runs_in(function).eq_ignore_ascii_case(OVERLAY) {
        IS_USING_MOUSE.store(function, Relaxed);
    }
}

/// Whether the overlay has been open since `overlay_has_been_closed` was true
static HAS_BEEN_OPEN: AtomicBool = AtomicBool::new(false);

/// Whether the player has opened the overlay
pub fn overlay_is_open() -> bool {
    type Function = unsafe extern "C" fn() -> u8;
    let is_open = match IS_USING_MOUSE.load(Relaxed) {
        0 => false,
        function => unsafe { transmute::<usize, Function>(function)() != 0 },
    };
    if is_open {
        HAS_BEEN_OPEN.store(true, Relaxed);
    }
    is_open
}

/// Whether the overlay has been closed since the last call. Somebody has to ask whether it is open
/// from time to time, and `Present` does.
pub fn overlay_has_been_closed() -> bool {
    !overlay_is_open() && HAS_BEEN_OPEN.swap(false, Relaxed)
}

/// Where Steam is installed
fn folder() -> Option<PathBuf> {
    let name = "SteamPath";
    let in_the_registry = || registry_text(HKEY_CURRENT_USER, "Software\\Valve\\Steam", name);
    let folder = env::var(name).ok().or_else(in_the_registry)?;
    // Steam writes it with slashes, which `LoadLibrary` does not like
    Some(PathBuf::from(folder.replace('/', "\\")))
}

/// A text from the registry
pub fn registry_text(root: HKEY, key: &str, name: &str) -> Option<String> {
    let mut buf = [0u16; 512];
    let mut bytes = size_of_val(&buf) as u32;
    let error = unsafe {
        RegGetValueW(
            root,
            wide(key).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buf.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    // The size includes the zero at the end
    let text = &buf[..(bytes as usize / 2).saturating_sub(1).min(buf.len())];
    (error == 0).then(|| String::from_utf16_lossy(text))
}

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}
