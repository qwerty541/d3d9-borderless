//! What a game finds in a message that it takes out of the queue, and what becomes of the message then.

use crate::messages;
use crate::subclass;
use crate::tests::helpers::GameWindow;
use crate::tests::helpers::exclusive;
use crate::tests::helpers::set_overlay_of_steam;
use crate::view::View;
use crate::view::pack;
use crate::window;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::LPARAM;
use windows_sys::Win32::Foundation::LRESULT;
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Foundation::WPARAM;
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::BOOL;

/// The functions that a game uses. There are two of each, for ANSI and for Unicode.
struct Functions {
    peek: unsafe extern "system" fn(*mut MSG, HWND, u32, u32, u32) -> BOOL,
    get: unsafe extern "system" fn(*mut MSG, HWND, u32, u32) -> BOOL,
    dispatch: unsafe extern "system" fn(*const MSG) -> LRESULT,
    is_for_dialog: unsafe extern "system" fn(HWND, *const MSG) -> BOOL,
    send: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    post: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> BOOL,
}

const ANSI: Functions = Functions {
    peek: messages::peek_message_a,
    get: messages::get_message_a,
    dispatch: messages::dispatch_message_a,
    is_for_dialog: messages::is_dialog_message_a,
    send: messages::send_message_a,
    post: messages::post_message_a,
};

const UNICODE: Functions = Functions {
    peek: messages::peek_message_w,
    get: messages::get_message_w,
    dispatch: messages::dispatch_message_w,
    is_for_dialog: messages::is_dialog_message_w,
    send: messages::send_message_w,
    post: messages::post_message_w,
};

/// The messages of the mouse with coordinates of the window, and those with coordinates of the screen
const IN_WINDOW: [u32; 3] = [WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_XBUTTONUP];
const ON_SCREEN: [u32; 2] = [WM_MOUSEWHEEL, WM_MOUSEHWHEEL];

/// Every message of the mouse at this point of the game screen, as Windows sends it
fn from_windows(view: View, x: i32, y: i32) -> impl Iterator<Item = (u32, LPARAM)> {
    let there = view.to_screen(POINT { x, y });
    let on_screen = pack(there.x, there.y);
    let mut there_in_window = there;
    unsafe { ScreenToClient(view.target, &mut there_in_window) };
    let in_window = pack(there_in_window.x, there_in_window.y);
    let in_window = IN_WINDOW.map(|msg| (msg, in_window));
    in_window
        .into_iter()
        .chain(ON_SCREEN.map(|msg| (msg, on_screen)))
}

/// Many games look at the mouse in their message loop, and do not wait for the window procedure
#[test]
fn message_loop_finds_game_coordinates() {
    let _guard = exclusive();
    let game = GameWindow::new();
    let view = game.enter((1024, 768));
    for functions in [ANSI, UNICODE] {
        for (msg, lp) in from_windows(view, 200, 100) {
            let mut found = [MSG::default(); 3];
            let [first, second, third] = &mut found;
            unsafe {
                PostMessageW(game.0, msg, 5, lp);
                PostMessageW(game.0, msg, 5, lp);
                assert_eq!((functions.peek)(first, game.0, msg, msg, PM_NOREMOVE), 1);
                assert_eq!((functions.peek)(second, game.0, msg, msg, PM_REMOVE), 1);
                assert_eq!((functions.get)(third, game.0, msg, msg), 1);
            }
            for found in found {
                assert_eq!((found.message, found.wParam), (msg, 5));
                assert_eq!(found.lParam, pack(200, 100), "{msg:#x}");
            }
        }
        // The overlay may be behind these functions, and it covers the whole monitor
        set_overlay_of_steam(true);
        let mut found = MSG::default();
        unsafe {
            let msg = WM_MOUSEMOVE;
            PostMessageW(game.0, msg, 5, pack(5, 6));
            (functions.peek)(&mut found, game.0, msg, msg, PM_REMOVE);
        }
        assert_eq!((found.wParam, found.lParam), (5, pack(5, 6)));
        set_overlay_of_steam(false);
    }
}

/// The window procedure gets the same as the message loop, and not something that has been changed twice.
/// So it is with a message that the game sends by itself.
#[test]
fn messages_get_to_the_window_as_the_game_knows_them() {
    let _guard = exclusive();
    let ansi = GameWindow::new();
    let unicode = GameWindow::unicode();
    for (game, functions) in [(ansi, ANSI), (unicode, UNICODE)] {
        let view = game.enter((1024, 768));
        // The coordinates of a window and those of the screen are not the same if the monitor is not the
        // first one. There is only one here, so the window gets to another place.
        let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        subclass::unnoticed(|| unsafe { SetWindowPos(game.0, null_mut(), 50, 70, 0, 0, flags) });
        let take = |msg| {
            let mut found = MSG::default();
            unsafe { (functions.peek)(&mut found, game.0, msg, msg, PM_REMOVE) };
            found
        };
        // Every point of the game screen is another one on the way through the monitor
        for (x, y) in [(0, 0), (200, 101), (333, 444), (1023, 767)] {
            for (msg, lp) in from_windows(view, x, y) {
                let expected = pack(x, y);
                unsafe {
                    PostMessageW(game.0, msg, 0, lp);
                    (functions.dispatch)(&take(msg));
                    // Dispatches a message for the dialog, and the window plays that part
                    PostMessageW(game.0, msg, 0, lp);
                    assert_eq!((functions.is_for_dialog)(game.0, &take(msg)), 1);
                    (functions.send)(game.0, msg, 0, expected);
                    assert_eq!((functions.post)(game.0, msg, 0, expected), 1);
                    let posted = take(msg);
                    assert_eq!(posted.lParam, expected);
                    (functions.dispatch)(&posted);
                }
                let received = game.received(msg);
                let received = received.iter().map(|&(_, lp)| lp).take(4);
                assert_eq!(received.collect::<Vec<_>>(), [expected; 4], "{msg:#x}");
            }
        }
    }
}

/// What is not about the mouse, or not about the window of the game, stays as it is
#[test]
fn other_messages_stay_as_they_are() {
    let _guard = exclusive();
    let (game, dialog) = (GameWindow::new(), GameWindow::new());
    game.enter((1024, 768));
    for functions in [ANSI, UNICODE] {
        for (hwnd, msg) in [
            (game.0, WM_CHAR),
            (game.0, WM_APP),
            (dialog.0, WM_MOUSEMOVE),
        ] {
            let mut found = MSG::default();
            unsafe {
                (functions.post)(hwnd, msg, 7, pack(300, 400));
                (functions.get)(&mut found, hwnd, msg, msg);
                assert_eq!((found.wParam, found.lParam), (7, pack(300, 400)));
                (functions.dispatch)(&found);
                (functions.send)(hwnd, msg, 7, pack(300, 400));
            }
            let window = if hwnd == game.0 { &game } else { &dialog };
            assert_eq!(window.received(msg)[..2], [(7, pack(300, 400)); 2]);
        }
    }

    unsafe { window::leave() };
    let mut found = MSG::default();
    unsafe {
        PostMessageW(game.0, WM_MOUSEMOVE, 0, pack(300, 400));
        (ANSI.get)(&mut found, game.0, WM_MOUSEMOVE, WM_MOUSEMOVE);
    }
    assert_eq!(found.lParam, pack(300, 400));
}

/// Every message also tells where the cursor was at that time
#[test]
fn message_comes_from_a_point_on_the_game_screen() {
    let _guard = exclusive();
    let game = GameWindow::new();
    let view = game.enter((1024, 768));
    for functions in [ANSI, UNICODE] {
        let (mut real, mut found) = (MSG::default(), MSG::default());
        unsafe {
            PostThreadMessageW(GetCurrentThreadId(), WM_APP, 0, 0);
            PeekMessageW(&mut real, null_mut(), WM_APP, WM_APP, PM_NOREMOVE);
            (functions.peek)(&mut found, null_mut(), WM_APP, WM_APP, PM_REMOVE);
        }
        let expected = view.to_game(real.pt);
        assert_eq!((found.pt.x, found.pt.y), (expected.x, expected.y));
        // There is no message any more, so nothing has changed
        let there = unsafe { (functions.peek)(&mut found, null_mut(), WM_APP, WM_APP, PM_REMOVE) };
        assert_eq!((there, found.pt.x, found.pt.y), (0, expected.x, expected.y));
    }
}
