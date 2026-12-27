//! The Windows functions as the game sees them.

use crate::screen;
use crate::screen::*;
use crate::tests::helpers::GameWindow;
use crate::tests::helpers::edges;
use crate::tests::helpers::exclusive;
use crate::window;
use crate::window::Role;
use std::collections::BTreeSet;
use std::ptr::null;
use std::ptr::null_mut;
use std::thread::sleep;
use std::time::Duration;
use std::time::Instant;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::CDS_FULLSCREEN;
use windows_sys::Win32::Graphics::Gdi::CDS_TEST;
use windows_sys::Win32::Graphics::Gdi::DEVMODEA;
use windows_sys::Win32::Graphics::Gdi::DEVMODEW;
use windows_sys::Win32::Graphics::Gdi::DISP_CHANGE_SUCCESSFUL;
use windows_sys::Win32::Graphics::Gdi::DM_PELSHEIGHT;
use windows_sys::Win32::Graphics::Gdi::DM_PELSWIDTH;
use windows_sys::Win32::UI::WindowsAndMessaging::AdjustWindowRect;
use windows_sys::Win32::UI::WindowsAndMessaging::GWL_EXSTYLE;
use windows_sys::Win32::UI::WindowsAndMessaging::GWL_STYLE;
use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
use windows_sys::Win32::UI::WindowsAndMessaging::GetSystemMetrics;
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowLongW;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CXSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CYSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_MOUSEPRESENT;
use windows_sys::Win32::UI::WindowsAndMessaging::SetCursorPos;
use windows_sys::Win32::UI::WindowsAndMessaging::WS_OVERLAPPEDWINDOW;
use windows_sys::Win32::UI::WindowsAndMessaging::WS_VISIBLE;
use windows_sys::core::BOOL;

fn mode_a(width: u32, height: u32) -> DEVMODEA {
    DEVMODEA {
        dmSize: size_of::<DEVMODEA>() as u16,
        dmFields: DM_PELSWIDTH | DM_PELSHEIGHT,
        dmPelsWidth: width,
        dmPelsHeight: height,
        ..Default::default()
    }
}

fn mode_w(width: u32, height: u32) -> DEVMODEW {
    DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        dmFields: DM_PELSWIDTH | DM_PELSHEIGHT,
        dmPelsWidth: width,
        dmPelsHeight: height,
        ..Default::default()
    }
}

/// The size of the monitor: what the game asks for and what is really there
fn screens() -> ((i32, i32), (i32, i32)) {
    unsafe {
        let game = (
            get_system_metrics(SM_CXSCREEN),
            get_system_metrics(SM_CYSCREEN),
        );
        let real = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        (game, real)
    }
}

#[test]
fn mode_changes_only_in_the_eyes_of_the_game() {
    let _guard = exclusive();
    let (before, desktop) = screens();
    assert_eq!(before, desktop);

    for (function, size) in [("A", (800, 600)), ("W", (1024, 768)), ("ExA", (640, 480))] {
        let (w, h) = size;
        let result = unsafe {
            match function {
                "A" => change_display_settings_a(&mode_a(w, h), CDS_FULLSCREEN),
                "W" => change_display_settings_w(&mode_w(w, h), CDS_FULLSCREEN),
                _ => change_display_settings_ex_a(null(), &mode_a(w, h), null_mut(), 0, null()),
            }
        };
        let size = (w as i32, h as i32);
        assert_eq!(result, DISP_CHANGE_SUCCESSFUL, "{function}");
        assert_eq!(screen::game_mode(), Some(size), "{function}");
        assert_eq!(screens(), (size, desktop), "{function}");
    }

    unsafe { change_display_settings_ex_w(null(), null(), null_mut(), 0, null()) };
    assert_eq!(screen::game_mode(), None);
    assert_eq!(screens(), (desktop, desktop));
    assert_eq!(
        unsafe { get_system_metrics(SM_MOUSEPRESENT) },
        unsafe { GetSystemMetrics(SM_MOUSEPRESENT) },
        "other metrics are none of our business"
    );
}

/// A game tries the modes one by one before it picks one
#[test]
fn testing_a_mode_does_not_count() {
    let _guard = exclusive();
    unsafe {
        change_display_settings_a(&mode_a(1024, 768), CDS_FULLSCREEN);
        change_display_settings_a(&mode_a(1600, 1200), CDS_TEST);
    }
    assert_eq!(screen::game_mode(), Some((1024, 768)));
}

/// Without a size it is only about the refresh rate or the colour depth
#[test]
fn mode_without_a_size_keeps_the_last_one() {
    let _guard = exclusive();
    unsafe {
        change_display_settings_a(&mode_a(1024, 768), CDS_FULLSCREEN);
        change_display_settings_a(&mode_a(0, 0), CDS_FULLSCREEN);
    }
    assert_eq!(screen::game_mode(), Some((1024, 768)));
}

#[test]
fn game_window_fills_the_game_screen() {
    let _guard = exclusive();
    let game = GameWindow::new();
    let seen = |f: unsafe extern "system" fn(HWND, *mut RECT) -> BOOL| {
        let mut r = RECT::default();
        assert_ne!(unsafe { f(game.0, &mut r) }, 0);
        edges(r)
    };
    assert_eq!(seen(get_window_rect), (30, 40, 670, 520));

    game.enter((1024, 768));
    assert_eq!(seen(get_window_rect), (0, 0, 1024, 768));
    assert_eq!(seen(get_client_rect), (0, 0, 1024, 768));

    // Screen coordinates equal client coordinates
    let mut p = POINT { x: 12, y: 34 };
    unsafe { screen_to_client(game.0, &mut p) };
    unsafe { client_to_screen(game.0, &mut p) };
    assert_eq!((p.x, p.y), (12, 34));
}

/// A game that knows nothing about a borderless window finds the one that it has created
#[test]
fn regular_window_keeps_its_frame_in_the_eyes_of_the_game() {
    let _guard = exclusive();
    let game = GameWindow::new();
    let styles = || unsafe {
        [
            get_window_long_a(game.0, GWL_STYLE),
            get_window_long_w(game.0, GWL_STYLE),
            get_window_long_w(game.0, GWL_EXSTYLE),
        ]
    };
    let before = styles();
    game.enter_as(Role::Window, (1024, 768));
    let visible = WS_VISIBLE as i32;
    assert_eq!(
        styles(),
        [before[0] | visible, before[1] | visible, before[2]]
    );

    let (mut client, mut outer, mut expected) = Default::default();
    unsafe {
        get_client_rect(game.0, &mut client);
        get_window_rect(game.0, &mut outer);
        expected = RECT {
            right: 1024,
            bottom: 768,
            ..expected
        };
        AdjustWindowRect(&mut expected, WS_OVERLAPPEDWINDOW, 0);
    }
    assert_eq!(edges(client), (0, 0, 1024, 768));
    assert_eq!(edges(outer), edges(expected));

    // A window that covers the screen has nothing to hide
    game.enter((1024, 768));
    let real = unsafe { GetWindowLongW(game.0, GWL_STYLE) };
    assert_eq!(styles()[0], real);
}

/// A window that the DLL does not manage, such as a dialog, has honest coordinates of its own
#[test]
fn other_windows_convert_through_the_picture() {
    let _guard = exclusive();
    let (game, dialog) = (GameWindow::new(), GameWindow::unicode());
    let view = game.enter((1024, 768));
    let origin = POINT { x: 0, y: 0 };

    let mut p = origin;
    unsafe { client_to_screen(dialog.0, &mut p) };
    let mut real = origin;
    unsafe { windows_sys::Win32::Graphics::Gdi::ClientToScreen(dialog.0, &mut real) };
    let expected = view.to_game(real);
    assert_eq!((p.x, p.y), (expected.x, expected.y));

    // A point of the game screen is somewhere else on the monitor
    let mut p = POINT { x: 512, y: 384 };
    let there = view.to_screen(p);
    unsafe { screen_to_client(dialog.0, &mut p) };
    assert_eq!((p.x, p.y), (there.x - real.x, there.y - real.y));

    let mut r = RECT::default();
    unsafe { get_window_rect(dialog.0, &mut r) };
    assert_eq!(edges(r), (30, 40, 670, 520));
}

#[test]
fn cursor_moves_in_game_coordinates() {
    let _guard = exclusive();
    let game = GameWindow::new();
    let view = game.enter((1024, 768));
    // Windows reports success at once, but now and then the cursor gets there up to 40 ms later
    type Position = unsafe extern "system" fn(*mut POINT) -> BOOL;
    let expect = |position: Position, expected: (i32, i32)| {
        let start = Instant::now();
        loop {
            let mut p = POINT::default();
            assert_ne!(unsafe { position(&mut p) }, 0);
            if (p.x, p.y) == expected || start.elapsed() > Duration::from_secs(1) {
                return assert_eq!((p.x, p.y), expected);
            }
            sleep(Duration::from_millis(1));
        }
    };
    let (left, middle) = (
        view.picture.left,
        (view.monitor.top + view.monitor.bottom) / 2,
    );
    unsafe { SetCursorPos(left, middle) };
    expect(get_cursor_pos, (0, 384));

    unsafe { set_cursor_pos(100, 200) };
    let there = view.to_screen(POINT { x: 100, y: 200 });
    expect(GetCursorPos, (there.x, there.y));
}

/// The rectangle is in game coordinates, and on the monitor it would lock the cursor in a corner
#[test]
fn game_does_not_clip_the_cursor_of_a_borderless_window() {
    let _guard = exclusive();
    let clip = || {
        let mut r = RECT::default();
        unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetClipCursor(&mut r) };
        edges(r)
    };
    let game = GameWindow::new();
    let view = game.enter((1024, 768));
    let small = crate::tests::helpers::rect(0, 0, 64, 48);
    assert_eq!(unsafe { clip_cursor(&small) }, 1);
    assert_ne!(clip(), (0, 0, 64, 48));
    assert!([edges(view.picture), edges(view.monitor)].contains(&clip()));
    unsafe { window::leave() };
}

/// Hooks are looked up by name at run time, so a typo would silently disable one
#[test]
fn every_hook_is_for_an_existing_function() {
    let mut replacements = BTreeSet::new();
    for hook in screen::hooks() {
        assert_ne!(hook.original(), 0, "{:?} in {:?}", hook.name, hook.dll);
        assert!(replacements.insert(hook.replacement), "{:?}", hook.name);
    }
}
