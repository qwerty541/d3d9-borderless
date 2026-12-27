//! The cursor of Windows while the overlay of Steam is open, and what is left of it afterwards.

use crate::cursor;
use crate::tests::helpers::GameWindow;
use crate::tests::helpers::exclusive;
use crate::tests::helpers::set_overlay_of_steam;
use crate::window::pack;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const NOTHING: HCURSOR = null_mut();

fn load(name: windows_sys::core::PCWSTR) -> HCURSOR {
    let shape = unsafe { LoadCursorW(null_mut(), name) };
    assert!(!shape.is_null());
    shape
}

/// The cursor that Windows takes for this window whenever the mouse moves
fn class_cursor(hwnd: HWND) -> HCURSOR {
    unsafe { GetClassLongW(hwnd, GCL_HCURSOR) as HCURSOR }
}

fn shape() -> HCURSOR {
    unsafe { GetCursor() }
}

/// Windows tells the count only when it changes
fn count() -> i32 {
    unsafe {
        ShowCursor(1);
        ShowCursor(0)
    }
}

/// Without a mouse the count does not begin with zero
fn begin_with_count_zero() {
    unsafe {
        while ShowCursor(1) < 0 {}
        while ShowCursor(0) > 0 {}
    }
    assert_eq!(count(), 0);
}

fn move_mouse(game: &GameWindow) {
    let what = pack(HTCLIENT as i32, WM_MOUSEMOVE as i32);
    unsafe { SendMessageA(game.0, WM_SETCURSOR, game.0 as usize, what) };
}

/// A window of a class with this cursor, in a borderless window
fn enter(class_cursor: HCURSOR) -> GameWindow {
    let game = GameWindow::new();
    unsafe { SetClassLongW(game.0, GCL_HCURSOR, class_cursor as i32) };
    game.enter((1024, 768));
    game
}

/// What the overlay does according to its log. Afterwards it puts back the shape and the count, but
/// not the cursor of the window class, if there was none.
fn open_overlay(game: &GameWindow) {
    set_overlay_of_steam(true);
    let arrow = load(IDC_ARROW);
    unsafe {
        SetClassLongW(game.0, GCL_HCURSOR, arrow as i32);
        SetCursor(arrow);
    }
    move_mouse(game);
    assert_eq!((class_cursor(game.0), shape()), (arrow, arrow));
}

fn close_overlay(game: &GameWindow) {
    set_overlay_of_steam(false);
    move_mouse(game);
}

#[test]
fn arrow_of_the_overlay_does_not_stay() {
    let _guard = exclusive();
    let game = enter(NOTHING);
    unsafe { cursor::set_cursor(NOTHING) };
    for _ in 0..2 {
        open_overlay(&game);
        close_overlay(&game);
        assert_eq!((class_cursor(game.0), shape()), (NOTHING, NOTHING));
        move_mouse(&game);
        assert_eq!(shape(), NOTHING);
    }
}

/// A game may give another cursor to its window class at any time, even while the overlay is open
#[test]
fn cursor_of_the_window_class_is_that_of_the_game() {
    let _guard = exclusive();
    let game = enter(load(IDC_CROSS));
    let another_of_the_same_class = GameWindow::new();
    open_overlay(&game);
    close_overlay(&game);
    assert_eq!(class_cursor(game.0), load(IDC_CROSS));
    assert_eq!(shape(), load(IDC_CROSS), "Windows has taken it");

    type Function = unsafe extern "system" fn(HWND, i32, i32) -> u32;
    for (function, name) in [
        (cursor::set_class_long_a as Function, IDC_HAND),
        (cursor::set_class_long_w, IDC_WAIT),
    ] {
        let (before, new) = (class_cursor(game.0), load(name));
        let hwnd = another_of_the_same_class.0;
        let old = unsafe { function(hwnd, GCL_HCURSOR, new as i32) };
        assert_eq!((old as HCURSOR, class_cursor(game.0)), (before, new));
        open_overlay(&game);
        close_overlay(&game);
        assert_eq!(class_cursor(game.0), new);

        // Anything else about the class is not about the cursor
        let icon = unsafe { LoadIconW(null_mut(), IDI_APPLICATION) } as u32;
        let old = unsafe { function(hwnd, GCL_HICON, icon as i32) };
        assert_eq!(unsafe { function(hwnd, GCL_HICON, old as i32) }, icon);
        open_overlay(&game);
        close_overlay(&game);
        assert_eq!(class_cursor(game.0), new);
    }
    unsafe { SetClassLongW(game.0, GCL_HCURSOR, 0) };
}

/// Direct3D can draw the cursor, too, and calls Windows by itself
#[test]
fn shape_that_does_not_come_from_the_overlay_stays() {
    let _guard = exclusive();
    let game = enter(NOTHING);
    unsafe { cursor::set_cursor(NOTHING) };
    open_overlay(&game);
    unsafe { SetCursor(load(IDC_CROSS)) };
    close_overlay(&game);
    assert_eq!(class_cursor(game.0), NOTHING);
    assert_eq!(shape(), load(IDC_CROSS));
}

/// After the overlay has been closed, the cursor is put back once. Then it is up to others again.
#[test]
fn others_can_change_the_cursor() {
    let _guard = exclusive();
    let game = enter(NOTHING);
    open_overlay(&game);
    close_overlay(&game);
    let hand = load(IDC_HAND);
    unsafe { SetClassLongW(game.0, GCL_HCURSOR, hand as i32) };
    move_mouse(&game);
    assert_eq!((class_cursor(game.0), shape()), (hand, hand));
    unsafe { SetClassLongW(game.0, GCL_HCURSOR, 0) };
}

#[test]
fn cursor_that_the_game_has_hidden_is_hidden_again() {
    let _guard = exclusive();
    let game = enter(NOTHING);
    begin_with_count_zero();
    unsafe {
        assert_eq!(cursor::show_cursor(0), -1);
        assert_eq!(cursor::show_cursor(0), -2);
        open_overlay(&game);
        ShowCursor(1);
        ShowCursor(1);
        // The game goes on, but the count is not its own now
        assert_eq!(cursor::show_cursor(0), -1);
        assert_eq!(cursor::show_cursor(1), 0);
        assert_eq!(cursor::show_cursor(1), 1);
        close_overlay(&game);
    }
    assert_eq!(count(), -1);
}

/// The game has hidden the cursor before the DLL was there. The overlay comes later and shows it.
#[test]
fn cursor_that_was_hidden_early_is_hidden_again() {
    let _guard = exclusive();
    let game = enter(load(IDC_ARROW));
    begin_with_count_zero();
    unsafe {
        ShowCursor(0);
        ShowCursor(0);
        cursor::look();
        ShowCursor(1);
        ShowCursor(1);
    }
    move_mouse(&game);
    assert_eq!(count(), -2);

    // Now it is the game that wants to see it
    unsafe {
        assert_eq!(cursor::show_cursor(1), -1);
        assert_eq!(cursor::show_cursor(1), 0);
    }
    move_mouse(&game);
    assert_eq!((count(), shape()), (0, load(IDC_ARROW)));
}

/// This is how the count begins, with and without a mouse
#[test]
fn cursor_that_nobody_has_hidden_is_left_alone() {
    let _guard = exclusive();
    let game = enter(load(IDC_ARROW));
    begin_with_count_zero();
    unsafe {
        if GetSystemMetrics(SM_MOUSEPRESENT) == 0 {
            ShowCursor(0);
        }
        cursor::look();
        while ShowCursor(1) < 1 {}
    }
    move_mouse(&game);
    assert_eq!(count(), 1);
}

/// A player with a gamepad may never touch the mouse
#[test]
fn hidden_cursor_does_not_wait_for_the_mouse() {
    let _guard = exclusive();
    let game = enter(load(IDC_ARROW));
    begin_with_count_zero();
    let messages_after_a_check = || unsafe {
        let mut message = MSG::default();
        let mut next = || PeekMessageA(&mut message, game.0, WM_SETCURSOR, WM_SETCURSOR, PM_REMOVE);
        while next() != 0 {}
        cursor::check(game.0);
        next()
    };
    unsafe { SetForegroundWindow(game.0) };
    // It depends on Windows whether it lets the window of a test come to the front
    let in_front = unsafe { GetForegroundWindow() } == game.0;
    assert_eq!(messages_after_a_check(), 0, "nobody hides it");

    unsafe {
        while cursor::show_cursor(0) >= -1 {}
        assert_eq!(messages_after_a_check(), 0, "it is hidden");
        while ShowCursor(1) < 0 {}
        // Without a mouse Windows may keep the cursor to itself
        let mut info = CURSORINFO {
            cbSize: size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        GetCursorInfo(&mut info);
        let is_shown = info.flags == CURSOR_SHOWING;
        assert_eq!(messages_after_a_check(), (in_front && is_shown) as i32);
        set_overlay_of_steam(true);
        assert_eq!(messages_after_a_check(), 0, "the overlay needs it");
        set_overlay_of_steam(false);
        assert_eq!(cursor::show_cursor(1), 1);
        assert_eq!(messages_after_a_check(), 0, "the game wants to see it");
    }
}

#[test]
fn count_stays_if_it_does_not_show_a_hidden_cursor() {
    let _guard = exclusive();
    let game = enter(NOTHING);
    // How the game calls it, then somebody else
    let count_after_the_overlay = |by_the_game: &[i32], by_others: &[i32]| {
        for show in by_the_game {
            unsafe { cursor::show_cursor(*show) };
        }
        for show in by_others {
            unsafe { ShowCursor(*show) };
        }
        open_overlay(&game);
        close_overlay(&game);
        count()
    };
    begin_with_count_zero();
    assert_eq!(count_after_the_overlay(&[], &[]), 0, "nobody hides it");
    assert_eq!(count_after_the_overlay(&[1], &[1]), 2, "nor now");
    let by_others = count_after_the_overlay(&[], &[0, 0, 0]);
    assert_eq!(by_others, -1, "it is not the game that hides it");
    assert_eq!(
        count_after_the_overlay(&[0], &[0]),
        -3,
        "it is hidden anyway"
    );
}

/// The game sees the results of the real functions
#[test]
fn functions_of_the_game_do_what_they_should() {
    let _guard = exclusive();
    begin_with_count_zero();
    let (cross, hand) = (load(IDC_CROSS), load(IDC_HAND));
    unsafe {
        SetCursor(cross);
        assert_eq!(cursor::set_cursor(hand), cross);
        assert_eq!((cursor::set_cursor(NOTHING), shape()), (hand, NOTHING));
        assert_eq!((cursor::show_cursor(1), count()), (1, 1));
        assert_eq!((cursor::show_cursor(0), count()), (0, 0));
    }
}
