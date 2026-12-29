//! The messages of the mouse, on their way to the game and back.
//!
//! A message tells where the mouse is, and `subclass::window_proc` puts it on the screen of the game
//! before the window procedure of the game gets it. But a game does not have to wait for that. Many
//! have a loop that takes the messages out of the queue, and some of them look at the mouse right
//! there. So a message changes as soon as the game takes it out of the queue, and changes back when it
//! goes on to its window. A message that the game sends by itself takes the same way.

use crate::steam;
use crate::view;
use crate::view::View;
use crate::window;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::LPARAM;
use windows_sys::Win32::Foundation::LRESULT;
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Foundation::WPARAM;
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::UI::WindowsAndMessaging as user32;
use windows_sys::Win32::UI::WindowsAndMessaging::MSG;
use windows_sys::Win32::UI::WindowsAndMessaging::PEEK_MESSAGE_REMOVE_TYPE;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_MOUSEFIRST;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_MOUSEHWHEEL;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_MOUSELAST;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_MOUSEWHEEL;
use windows_sys::core::BOOL;

/// The view, if this is a message of the mouse for the window of the game. While the overlay of Steam is
/// open, the mouse belongs to the overlay, and that needs the real coordinates.
fn view_for(hwnd: HWND, msg: u32) -> Option<View> {
    if !(WM_MOUSEFIRST..=WM_MOUSELAST).contains(&msg) {
        return None;
    }
    window::current().filter(|view| view.manages(hwnd) && !steam::overlay_is_open())
}

/// Whether the message tells a point of the screen, and not one of the window
fn is_about_screen(msg: u32) -> bool {
    msg == WM_MOUSEWHEEL || msg == WM_MOUSEHWHEEL
}

/// Where the mouse is on the monitor, as the message tells it
pub unsafe fn place_on_monitor(hwnd: HWND, msg: u32, lp: LPARAM) -> POINT {
    let mut p = view::unpack(lp);
    if !is_about_screen(msg) {
        ClientToScreen(hwnd, &mut p);
    }
    p
}

/// From Windows to the game
unsafe fn to_game(hwnd: HWND, msg: u32, lp: LPARAM) -> LPARAM {
    let Some(view) = view_for(hwnd, msg) else {
        return lp;
    };
    let p = view.to_game(place_on_monitor(hwnd, msg, lp));
    view::pack(p.x, p.y)
}

/// From the game to Windows
unsafe fn to_monitor(hwnd: HWND, msg: u32, lp: LPARAM) -> LPARAM {
    let Some(view) = view_for(hwnd, msg) else {
        return lp;
    };
    let mut p = view.to_screen(view::unpack(lp));
    if !is_about_screen(msg) {
        ScreenToClient(hwnd, &mut p);
    }
    view::pack(p.x, p.y)
}

/// The game has got a message, or an answer that there is none
unsafe fn received(answer: BOOL, msg: *mut MSG) -> BOOL {
    // -1 is an error
    if answer > 0 {
        let msg = &mut *msg;
        msg.lParam = to_game(msg.hwnd, msg.message, msg.lParam);
        if let Some(view) = window::current() {
            msg.pt = view.to_game(msg.pt);
        }
    }
    answer
}

/// The message as it was before the game got it
unsafe fn original(msg: *const MSG) -> MSG {
    let mut msg = *msg;
    msg.lParam = to_monitor(msg.hwnd, msg.message, msg.lParam);
    msg
}

pub unsafe extern "system" fn peek_message_a(
    msg: *mut MSG,
    hwnd: HWND,
    first: u32,
    last: u32,
    remove: PEEK_MESSAGE_REMOVE_TYPE,
) -> BOOL {
    received(user32::PeekMessageA(msg, hwnd, first, last, remove), msg)
}

pub unsafe extern "system" fn peek_message_w(
    msg: *mut MSG,
    hwnd: HWND,
    first: u32,
    last: u32,
    remove: PEEK_MESSAGE_REMOVE_TYPE,
) -> BOOL {
    received(user32::PeekMessageW(msg, hwnd, first, last, remove), msg)
}

pub unsafe extern "system" fn get_message_a(
    msg: *mut MSG,
    hwnd: HWND,
    first: u32,
    last: u32,
) -> BOOL {
    received(user32::GetMessageA(msg, hwnd, first, last), msg)
}

pub unsafe extern "system" fn get_message_w(
    msg: *mut MSG,
    hwnd: HWND,
    first: u32,
    last: u32,
) -> BOOL {
    received(user32::GetMessageW(msg, hwnd, first, last), msg)
}

pub unsafe extern "system" fn dispatch_message_a(msg: *const MSG) -> LRESULT {
    user32::DispatchMessageA(&original(msg))
}

pub unsafe extern "system" fn dispatch_message_w(msg: *const MSG) -> LRESULT {
    user32::DispatchMessageW(&original(msg))
}

/// Dispatches the message as well, if it is for this window
pub unsafe extern "system" fn is_dialog_message_a(dialog: HWND, msg: *const MSG) -> BOOL {
    user32::IsDialogMessageA(dialog, &original(msg))
}

pub unsafe extern "system" fn is_dialog_message_w(dialog: HWND, msg: *const MSG) -> BOOL {
    user32::IsDialogMessageW(dialog, &original(msg))
}

pub unsafe extern "system" fn send_message_a(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    user32::SendMessageA(hwnd, msg, wp, to_monitor(hwnd, msg, lp))
}

pub unsafe extern "system" fn send_message_w(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    user32::SendMessageW(hwnd, msg, wp, to_monitor(hwnd, msg, lp))
}

pub unsafe extern "system" fn post_message_a(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> BOOL {
    user32::PostMessageA(hwnd, msg, wp, to_monitor(hwnd, msg, lp))
}

pub unsafe extern "system" fn post_message_w(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> BOOL {
    user32::PostMessageW(hwnd, msg, wp, to_monitor(hwnd, msg, lp))
}
