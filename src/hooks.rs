//! The functions of Windows that the modules of the game get from this DLL instead of the real ones.
//!
//! What they do is in the modules for the screen, the mouse, its messages and the cursor. The functions that
//! load more modules are here: the import tables of those need the same change.

use crate::cursor;
use crate::iat;
use crate::iat::Hook;
use crate::messages;
use crate::mouse;
use crate::screen;
use crate::steam;
use std::ffi::c_void;
use std::mem::transmute;
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::Foundation::SetLastError;
use windows_sys::Win32::System::LibraryLoader;

/// All of them. That of Direct3D is up to `DllMain`.
pub fn all() -> Vec<Hook> {
    macro_rules! table {
        ($($dll:literal: $($name:literal => $new:path),+ $(,)?;)+) => {
            vec![$($(Hook::new($dll, $name, $new as *const ())),+),+]
        };
    }
    table! {
        c"user32.dll":
            c"ChangeDisplaySettingsA" => screen::change_display_settings_a,
            c"ChangeDisplaySettingsW" => screen::change_display_settings_w,
            c"ChangeDisplaySettingsExA" => screen::change_display_settings_ex_a,
            c"ChangeDisplaySettingsExW" => screen::change_display_settings_ex_w,
            c"EnumDisplaySettingsA" => screen::enum_display_settings_a,
            c"EnumDisplaySettingsW" => screen::enum_display_settings_w,
            c"EnumDisplaySettingsExA" => screen::enum_display_settings_ex_a,
            c"EnumDisplaySettingsExW" => screen::enum_display_settings_ex_w,
            c"GetSystemMetrics" => screen::get_system_metrics,
            c"GetMonitorInfoA" => screen::get_monitor_info_a,
            c"GetMonitorInfoW" => screen::get_monitor_info_w,
            c"EnumDisplayMonitors" => screen::enum_display_monitors,
            c"SystemParametersInfoA" => screen::system_parameters_info_a,
            c"SystemParametersInfoW" => screen::system_parameters_info_w,
            c"GetClientRect" => screen::get_client_rect,
            c"GetWindowRect" => screen::get_window_rect,
            c"GetWindowPlacement" => screen::get_window_placement,
            c"GetWindowLongA" => screen::get_window_long_a,
            c"GetWindowLongW" => screen::get_window_long_w,
            c"SetWindowLongA" => screen::set_window_long_a,
            c"SetWindowLongW" => screen::set_window_long_w,
            c"GetCursorPos" => mouse::get_cursor_pos,
            c"GetCursorInfo" => mouse::get_cursor_info,
            c"GetMessagePos" => mouse::get_message_pos,
            c"SetCursorPos" => mouse::set_cursor_pos,
            c"mouse_event" => mouse::mouse_event,
            c"SendInput" => mouse::send_input,
            c"WindowFromPoint" => mouse::window_from_point,
            c"ClipCursor" => mouse::clip_cursor,
            c"GetClipCursor" => mouse::get_clip_cursor,
            c"ScreenToClient" => mouse::screen_to_client,
            c"ClientToScreen" => mouse::client_to_screen,
            c"MapWindowPoints" => mouse::map_window_points,
            c"PeekMessageA" => messages::peek_message_a,
            c"PeekMessageW" => messages::peek_message_w,
            c"GetMessageA" => messages::get_message_a,
            c"GetMessageW" => messages::get_message_w,
            c"DispatchMessageA" => messages::dispatch_message_a,
            c"DispatchMessageW" => messages::dispatch_message_w,
            c"IsDialogMessageA" => messages::is_dialog_message_a,
            c"IsDialogMessageW" => messages::is_dialog_message_w,
            c"SendMessageA" => messages::send_message_a,
            c"SendMessageW" => messages::send_message_w,
            c"PostMessageA" => messages::post_message_a,
            c"PostMessageW" => messages::post_message_w,
            c"ShowCursor" => cursor::show_cursor,
            c"SetCursor" => cursor::set_cursor,
            c"SetClassLongA" => cursor::set_class_long_a,
            c"SetClassLongW" => cursor::set_class_long_w;
        c"gdi32.dll":
            c"GetDeviceCaps" => screen::get_device_caps;
        c"kernel32.dll":
            c"LoadLibraryA" => load_library_a,
            c"LoadLibraryW" => load_library_w,
            c"LoadLibraryExA" => load_library_ex_a,
            c"LoadLibraryExW" => load_library_ex_w,
            c"GetProcAddress" => get_proc_address;
    }
}

pub unsafe extern "system" fn load_library_a(name: *const u8) -> HMODULE {
    loaded(LibraryLoader::LoadLibraryA(name))
}

pub unsafe extern "system" fn load_library_w(name: *const u16) -> HMODULE {
    loaded(LibraryLoader::LoadLibraryW(name))
}

pub unsafe extern "system" fn load_library_ex_a(
    name: *const u8,
    file: *mut c_void,
    flags: u32,
) -> HMODULE {
    loaded(LibraryLoader::LoadLibraryExA(name, file, flags))
}

pub unsafe extern "system" fn load_library_ex_w(
    name: *const u16,
    file: *mut c_void,
    flags: u32,
) -> HMODULE {
    loaded(LibraryLoader::LoadLibraryExW(name, file, flags))
}

type AnyFunction = Option<unsafe extern "system" fn() -> isize>;

pub unsafe extern "system" fn get_proc_address(module: HMODULE, name: *const u8) -> AnyFunction {
    let real = LibraryLoader::GetProcAddress(module, name);
    match real.and_then(|f| iat::replacement_for(f as usize)) {
        Some(ours) => transmute::<usize, AnyFunction>(ours),
        None => real,
    }
}

unsafe fn loaded(module: HMODULE) -> HMODULE {
    // If this one has not been found, the game may want to know why
    let error = GetLastError();
    steam::load_overlay();
    iat::patch_game_modules();
    SetLastError(error);
    module
}
