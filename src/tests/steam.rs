//! The overlay of Steam, as far as there is something to see without Steam. The rest is up to the
//! integration test.

use crate::steam::registry_text;
use std::env;
use windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;

/// The folder of Steam is there, in case that nobody else knows it
#[test]
fn texts_are_read_from_the_registry() {
    let key = "Software\\Microsoft\\Windows NT\\CurrentVersion";
    let text = |name| registry_text(HKEY_LOCAL_MACHINE, key, name);
    let expected = env::var("SystemRoot").unwrap();
    assert!(expected.eq_ignore_ascii_case(&text("SystemRoot").unwrap()));
    assert_eq!(text("no such text"), None);
}
