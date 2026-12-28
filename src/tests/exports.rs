//! What the DLL exports.

use crate::D3DPERF_GetStatus;
use crate::FORWARDED;
use crate::iat::exports;
use crate::iat::module_path;
use crate::real;
use crate::system_library;
use crate::winmm;
use std::env::temp_dir;
use std::fs::create_dir_all;
use std::fs::remove_dir_all;
use std::fs::write;
use std::mem::transmute;
use std::process::id;
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::System::SystemInformation::GetTickCount;

/// A name with a typo would crash the game at the first call, and nothing else would notice it
#[test]
fn forwarded_functions_exist_in_the_system_library() {
    for name in FORWARDED {
        assert_ne!(unsafe { real(name) }, 0, "{name:?}");
    }
    assert_ne!(unsafe { real(c"Direct3DCreate9") }, 0);
    assert_eq!(unsafe { real(c"NoSuchFunction") }, 0);
}

#[test]
fn forwarded_call_comes_back() {
    // Not zero only under a graphics debugger
    assert_eq!(unsafe { D3DPERF_GetStatus() }, 0);
}

/// Somebody in the process of a game may need any of them
#[test]
fn second_name_has_all_functions_of_the_real_library() {
    let real = unsafe { exports(system_library(winmm::NAME).cast()) };
    let names = real.map(|(name, _)| name).collect::<Vec<_>>();
    assert!(names.len() > 100, "{names:?}");
    let missing = names
        .iter()
        .filter(|name| !winmm::FUNCTIONS.iter().any(|(ours, _)| ours == *name))
        .collect::<Vec<_>>();
    assert!(missing.is_empty(), "{missing:?}");
}

/// In the process of this test there is only the one of Windows
#[test]
fn second_name_that_is_not_in_use_is_noticed() {
    let folder = temp_dir().join(format!("second name {}", id()));
    create_dir_all(&folder).unwrap();
    assert_eq!(winmm::why_not_first(&folder), None);

    write(folder.join(winmm::NAME), "").unwrap();
    let system = unsafe { module_path(system_library(winmm::NAME)) };
    let reason = winmm::why_not_first(&folder);
    remove_dir_all(folder).unwrap();
    assert!(reason.is_some_and(|reason| reason.starts_with("too late")));

    assert_eq!(winmm::why_not_first(system.parent().unwrap()), None);
}

/// The arguments have to be where the real function looks for them, and so has the way back
#[test]
fn functions_of_the_second_name_come_back() {
    type GetTime = unsafe extern "system" fn() -> u32;
    type GetCaps = unsafe extern "system" fn(*mut [u32; 2], u32) -> u32;
    unsafe {
        winmm::load();
        let time = transmute::<unsafe extern "C" fn(), GetTime>(winmm::timeGetTime);
        assert!(time().abs_diff(GetTickCount()) < 100);

        let mut period = [0; 2];
        let caps = transmute::<unsafe extern "C" fn(), GetCaps>(winmm::timeGetDevCaps);
        assert_eq!(caps(&mut period, 8), 0);
        assert!(period[0] <= period[1] && period[1] > 0, "{period:?}");
        // Another size of the structure is a mistake
        assert_ne!(caps(&mut period, 1), 0);
    }
    let missing = winmm::FUNCTIONS
        .iter()
        .filter(|(_, address)| address.load(Relaxed) == 0)
        .count();
    assert!(missing < 20, "{missing}");
}
