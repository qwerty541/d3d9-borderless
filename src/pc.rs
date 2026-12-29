//! What the PC is like. Whoever reads the log of a player wants to know that, and does not have to ask.

use crate::com::Object;
use crate::d3d9::AdapterIdentifier;
use crate::d3d9::direct3d;
use std::ffi::CStr;
use std::mem::zeroed;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;

/// Such as `Windows 11, build 26100`
pub fn windows() -> String {
    let mut version = OSVERSIONINFOW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    unsafe { RtlGetVersion(&mut version) };
    let numbers = (version.dwMajorVersion, version.dwMinorVersion);
    name_of(numbers, version.dwBuildNumber)
}

pub fn name_of(numbers: (u32, u32), build: u32) -> String {
    let name = match numbers {
        // Windows 11 has kept the number of Windows 10
        (10, 0) if build >= 22000 => "11".to_owned(),
        (10, 0) => "10".to_owned(),
        (major, minor) => format!("{major}.{minor}"),
    };
    format!("Windows {name}, build {build}")
}

/// Writes down the graphics card, when the game creates its first device
pub unsafe fn log_graphics_card(d3d: Object, adapter: u32) {
    static LOGGED: AtomicBool = AtomicBool::new(false);
    if LOGGED.swap(true, Relaxed) {
        return;
    }
    let mut card = zeroed();
    if direct3d::get_adapter_identifier(d3d, adapter, 0, &mut card) == 0 {
        crate::log!("graphics card: {}", name_of_card(&card));
    }
}

/// Such as `NVIDIA GeForce GTX 750 Ti, driver 32.0.15.6094`
pub fn name_of_card(card: &AdapterIdentifier) -> String {
    let name = CStr::from_bytes_until_nul(&card.description).unwrap_or_default();
    let [d, c, b, a] = card.driver_version;
    format!("{}, driver {a}.{b}.{c}.{d}", name.to_string_lossy())
}
