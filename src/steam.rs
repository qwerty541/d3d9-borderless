//! The overlay of Steam.
//!
//! Steam loads its overlay into the program that it starts, and the overlay follows to the programs
//! that this one starts. It does not follow console programs, though. If the launch options start
//! the game by way of `cmd`, the overlay never gets there. So this DLL loads it, just like the
//! library that games use to talk to Steam.

use std::env;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;
use windows_sys::Win32::System::Registry::HKEY_CURRENT_USER;
use windows_sys::Win32::System::Registry::RRF_RT_REG_SZ;
use windows_sys::Win32::System::Registry::RegGetValueW;
use windows_sys::core::w;

const OVERLAY: &str = "GameOverlayRenderer.dll";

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

/// Where Steam is installed
fn folder() -> Option<PathBuf> {
    let folder = env::var("SteamPath").ok().or_else(folder_from_registry)?;
    // Steam writes it with slashes, which `LoadLibrary` does not like
    Some(PathBuf::from(folder.replace('/', "\\")))
}

fn folder_from_registry() -> Option<String> {
    let mut buf = [0u16; 512];
    let mut bytes = size_of_val(&buf) as u32;
    let error = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Valve\\Steam"),
            w!("SteamPath"),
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
