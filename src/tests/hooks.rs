//! The table of the replaced functions, and those that load more modules.

use crate::hooks;
use crate::hooks::*;
use crate::iat;
use crate::iat::Hook;
use crate::tests::helpers::exclusive;
use std::collections::BTreeSet;
use std::path::Path;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::ERROR_MOD_NOT_FOUND;
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
use windows_sys::core::s;
use windows_sys::core::w;

/// Hooks are looked up by name at run time, so a typo would silently disable one
#[test]
fn every_hook_is_for_an_existing_function() {
    let mut replacements = BTreeSet::new();
    for hook in hooks::all() {
        assert_ne!(hook.original, 0, "{:?} in {:?}", hook.name, hook.dll);
        assert!(replacements.insert(hook.replacement), "{:?}", hook.name);
    }
    assert!(replacements.len() > 30, "only {}", replacements.len());
}

/// The DLL as in a game that has nothing to patch. One function has a replacement.
fn start() {
    let hook = Hook::new(c"kernel32.dll", c"Beep", 0xBEEB as *const ());
    iat::init(Path::new(r"C:\nowhere"), vec![hook]);
}

/// `LoadLibrary` is replaced to patch the new module. If there is none, the game may ask why.
#[test]
fn game_gets_to_know_why_a_library_does_not_load() {
    let _guard = exclusive();
    start();
    let load = |ansi, unicode| unsafe {
        let (file, flags) = (null_mut(), 0);
        let with_error = |module| (module, GetLastError());
        [
            with_error(load_library_a(ansi)),
            with_error(load_library_w(unicode)),
            with_error(load_library_ex_a(ansi, file, flags)),
            with_error(load_library_ex_w(unicode, file, flags)),
        ]
    };
    let missing = load(s!("no such library.dll"), w!("no such library.dll"));
    assert_eq!(missing, [(null_mut(), ERROR_MOD_NOT_FOUND); 4]);
    let there = load(s!("kernel32.dll"), w!("kernel32.dll"));
    let expected = unsafe { GetModuleHandleW(w!("kernel32.dll")) };
    assert_eq!(there.map(|(module, _)| module), [expected; 4]);
}

/// Virtools, for one, looks up most of its functions like this
#[test]
fn replacements_are_found_by_name_too() {
    let _guard = exclusive();
    start();
    let kernel32 = unsafe { GetModuleHandleW(w!("kernel32.dll")) };
    let ours = |name| unsafe { get_proc_address(kernel32, name) }.map(|f| f as usize);
    let real = |name| unsafe { GetProcAddress(kernel32, name) }.map(|f| f as usize);
    assert_eq!(ours(s!("Beep")), Some(0xBEEB));
    assert!(real(s!("Sleep")).is_some());
    assert_eq!(ours(s!("Sleep")), real(s!("Sleep")));
    assert_eq!(ours(s!("NoSuchFunction")), None);
}
