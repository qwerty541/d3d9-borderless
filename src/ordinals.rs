//! The functions that have a number instead of a name.
//!
//! The compatibility layer of Windows tells Direct3D by way of such functions what it should do in
//! another way for a game. It takes the first `d3d9.dll` of the process for the one of Windows, and that
//! is this one. The linker gives a number to everything that a DLL exports, but it does not know which
//! numbers have a meaning. In version 0.2.0 number 17 was a function of `winmm.dll` by chance. The layer
//! called it, and every game in one of the compatibility modes crashed as soon as this DLL was loaded.
//!
//! So here they are, with nothing inside. The layer calls them before `DllMain`, when nothing of ours is
//! ready yet, and we have nothing to do either. With number 17, for one, it asks for a window instead of
//! exclusive fullscreen.

use std::arch::global_asm;

/// Tells the linker which number belongs to which function
macro_rules! numbered {
    ($($number:literal $name:literal is $function:literal;)+) => {
        global_asm!(
            // The arguments are taken off the stack by the function that gets them
            ".globl _ignore_one_argument",
            "_ignore_one_argument: ret 4",
            ".globl _ignore_two_arguments",
            "_ignore_two_arguments: ret 8",
            ".section .drectve, \"yn\"",
            $(export!($number, $name, $function),)+
            ".text",
        );
    };
}

#[cfg(target_env = "msvc")]
macro_rules! export {
    ($number:literal, $name:literal, $function:literal) => {
        concat!(
            ".ascii \" /EXPORT:",
            $name,
            "=_",
            $function,
            ",@",
            $number,
            ",NONAME\""
        )
    };
}

#[cfg(target_env = "gnu")]
macro_rules! export {
    ($number:literal, $name:literal, $function:literal) => {
        concat!(
            ".ascii \" -export:",
            $name,
            "=",
            $function,
            " @",
            $number,
            ",NONAME\""
        )
    };
}

// The names are those that Microsoft uses itself
numbered! {
    // This one is for the second name of the DLL
    2 "PlaySoundByNumber" is "PlaySound";
    16 "Direct3D9ForceHybridEnumeration" is "ignore_one_argument";
    17 "Direct3D9SetMaximizedWindowedModeShim" is "ignore_two_arguments";
    18 "Direct3D9SetSwapEffectUpgradeShim" is "ignore_one_argument";
    19 "Direct3D9Force9on12" is "ignore_one_argument";
    22 "Direct3D9SetMaximizedWindowHwndOverride" is "ignore_one_argument";
    23 "Direct3D9SetVendorIDLieFor9on12" is "ignore_one_argument";
}
