//! What the log tells about the PC.

use crate::d3d9::AdapterIdentifier;
use crate::pc::name_of;
use crate::pc::name_of_card;
use crate::pc::windows;
use std::mem::offset_of;
use std::mem::zeroed;

#[test]
fn windows_has_the_name_that_players_know() {
    let names = [
        ((10, 0), 19045, "Windows 10, build 19045"),
        ((10, 0), 21999, "Windows 10, build 21999"),
        ((10, 0), 22000, "Windows 11, build 22000"),
        // Some compatibility modes tell a program that it runs on an old one
        ((5, 1), 2600, "Windows 5.1, build 2600"),
    ];
    for (numbers, build, name) in names {
        assert_eq!(name_of(numbers, build), name);
    }
    // The DLL does not run on anything older
    assert!(windows().starts_with("Windows 1"), "{}", windows());
}

#[test]
fn graphics_card_has_a_name_and_a_driver() {
    let mut card: AdapterIdentifier = unsafe { zeroed() };
    let name = b"NVIDIA GeForce GTX 750 Ti";
    card.description[..name.len()].copy_from_slice(name);
    card.driver_version = [6094, 15, 0, 32];
    let expected = "NVIDIA GeForce GTX 750 Ti, driver 32.0.15.6094";
    assert_eq!(name_of_card(&card), expected);

    // As in the header of Direct3D, where all of it has 1100 bytes
    assert_eq!(offset_of!(AdapterIdentifier, driver_version), 1056);
    assert_eq!(size_of::<AdapterIdentifier>(), 1100);
}
