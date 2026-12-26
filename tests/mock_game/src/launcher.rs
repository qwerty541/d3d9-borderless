//! The launcher of the mock game. Some launchers switch the display mode before the game starts,
//! so the DLL is not there yet to stop it.
//!
//! Usage: `launcher.exe 1024x768 player.exe <arguments of the player>`

use std::env::args;
use std::process::Command;
use std::process::exit;
use windows::Win32::Graphics::Gdi::CDS_FULLSCREEN;
use windows::Win32::Graphics::Gdi::ChangeDisplaySettingsA;
use windows::Win32::Graphics::Gdi::DEVMODEA;
use windows::Win32::Graphics::Gdi::DM_PELSHEIGHT;
use windows::Win32::Graphics::Gdi::DM_PELSWIDTH;

fn main() {
    let args = args().skip(1).collect::<Vec<_>>();
    let [mode, program, args @ ..] = &args[..] else {
        panic!("usage: launcher 1024x768 player.exe ...")
    };
    let (width, height) = mode.split_once('x').expect("not a mode");
    let mode = DEVMODEA {
        dmSize: size_of::<DEVMODEA>() as u16,
        dmFields: DM_PELSWIDTH | DM_PELSHEIGHT,
        dmPelsWidth: width.parse().expect("not a width"),
        dmPelsHeight: height.parse().expect("not a height"),
        ..Default::default()
    };
    let result = unsafe { ChangeDisplaySettingsA(Some(&mode), CDS_FULLSCREEN) };
    println!("launcher: mode {width}x{height}, result {}", result.0);

    let status = Command::new(program).args(args).status();
    unsafe { ChangeDisplaySettingsA(None, Default::default()) };
    exit(status.expect("cannot start the player").code().unwrap_or(1));
}
