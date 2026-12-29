//! The borderless window: where the windows of the game are, and what they look like.

use crate::screen;
use crate::tests::helpers::GameWindow;
use crate::tests::helpers::edges;
use crate::tests::helpers::exclusive;
use crate::tests::helpers::primary_monitor;
use crate::tests::helpers::rect;
use crate::tests::helpers::set_overlay_of_steam;
use crate::tests::helpers::view;
use crate::tests::helpers::window_rect;
use crate::view::Role;
use crate::view::View;
use crate::view::pack;
use crate::window;
use std::ptr::null;
use std::ptr::null_mut;
use std::sync::mpsc;
use std::thread;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::DEVMODEA;
use windows_sys::Win32::Graphics::Gdi::DM_PELSHEIGHT;
use windows_sys::Win32::Graphics::Gdi::DM_PELSWIDTH;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[test]
fn window_covers_the_monitor_without_a_frame() {
    let _guard = exclusive();
    let game = GameWindow::new();
    let (_, monitor) = primary_monitor();
    let view = game.enter((1024, 768));

    assert_eq!(window_rect(game.0), edges(monitor));
    assert_eq!(view.root, game.0);
    assert_eq!(view.target, game.0);
    let style = unsafe { GetWindowLongW(game.0, GWL_STYLE) } as u32;
    assert_eq!(style & (WS_THICKFRAME | WS_SYSMENU), 0);
    assert_ne!(style & WS_CAPTION, WS_CAPTION);
    let ex_style = unsafe { GetWindowLongW(game.0, GWL_EXSTYLE) } as u32;
    assert_eq!(ex_style & (WS_EX_TOPMOST | WS_EX_WINDOWEDGE), 0);

    let mut client = Default::default();
    unsafe { GetClientRect(game.0, &mut client) };
    let (w, h) = (monitor.right - monitor.left, monitor.bottom - monitor.top);
    assert_eq!((client.right, client.bottom), (w, h));
}

/// A frame consists of several parts, and the extended style has some of them. Whatever else is in
/// there is up to the game.
#[test]
fn every_kind_of_frame_goes_and_comes_back() {
    let _guard = exclusive();
    let game = GameWindow::new();
    let ex_style = || unsafe { GetWindowLongW(game.0, GWL_EXSTYLE) } as u32;
    let set = |ex: u32| unsafe { SetWindowLongW(game.0, GWL_EXSTYLE, ex as i32) };
    let frame = WS_EX_DLGMODALFRAME | WS_EX_CLIENTEDGE | WS_EX_STATICEDGE;
    set(ex_style() | frame | WS_EX_ACCEPTFILES);
    let before = ex_style();
    assert_eq!(before & frame, frame);

    game.enter((1024, 768));
    assert_eq!(ex_style(), WS_EX_ACCEPTFILES);
    unsafe { window::leave() };
    assert_eq!(ex_style(), before);

    // The game wants another one meanwhile
    game.enter((1024, 768));
    set(WS_EX_CLIENTEDGE | WS_EX_NOPARENTNOTIFY);
    assert_eq!(ex_style(), WS_EX_NOPARENTNOTIFY);
    unsafe { window::leave() };
    let after = ex_style() & !WS_EX_WINDOWEDGE;
    assert_eq!(after, WS_EX_CLIENTEDGE | WS_EX_NOPARENTNOTIFY);
}

/// The player may be somewhere else when the game does something with its device
#[test]
fn window_comes_to_the_front_only_once() {
    let _guard = exclusive();
    let (game, other) = (GameWindow::new(), GameWindow::new());
    let active = || {
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        assert_ne!(
            unsafe { GetGUIThreadInfo(GetCurrentThreadId(), &mut info) },
            0
        );
        info.hwndActive
    };
    let activate = |hwnd| unsafe {
        SetWindowPos(hwnd, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
    };
    game.show();
    other.show();
    assert_eq!(active(), other.0);
    // Windows does not let every test have the foreground
    let has_foreground = unsafe { GetForegroundWindow() } == other.0;
    game.enter((1024, 768));
    if has_foreground {
        assert_eq!(active(), game.0);
    }

    activate(other.0);
    game.enter((800, 600));
    assert_eq!(active(), other.0);
    unsafe { window::leave() };
    assert_eq!(active(), other.0);
}

/// It covers the bars as well
#[test]
fn cursor_can_leave_the_picture_while_the_overlay_of_steam_is_open() {
    let _guard = exclusive();
    let clip = || {
        let mut r = RECT::default();
        unsafe { GetClipCursor(&mut r) };
        edges(r)
    };
    let monitor = primary_monitor().1;
    let is_free = |r: (i32, i32, i32, i32)| r.0 <= monitor.left && r.2 >= monitor.right;
    // Windows does not let every test have the foreground, so the game is whatever is there now
    let root = unsafe { GetForegroundWindow() };
    let view = View {
        root,
        ..view(monitor, SQUARE)
    };
    let picture = edges(view.cursor_rect());
    assert!(!is_free(picture));
    for _ in 0..2 {
        set_overlay_of_steam(false);
        for _ in 0..2 {
            view.confine_cursor();
            assert_eq!(clip(), picture);
        }
        set_overlay_of_steam(true);
        for _ in 0..2 {
            view.confine_cursor();
            assert!(is_free(clip()), "{:?}", clip());
        }
    }

    // Where the overlay wants the cursor is its own business, and so it is with another program
    let other = rect(1, 2, 30, 40);
    unsafe { ClipCursor(&other) };
    view.confine_cursor();
    assert_eq!(clip(), edges(other));
    set_overlay_of_steam(false);
    let game = GameWindow::new();
    let in_the_background = View {
        root: game.0,
        ..view
    };
    in_the_background.confine_cursor();
    assert_eq!(clip(), edges(other));
    unsafe { ClipCursor(null()) };
}

/// Windows tells the game when the player goes to another program and when he comes back
#[test]
fn another_program_gets_the_whole_monitor_for_the_cursor() {
    let _guard = exclusive();
    let game = GameWindow::new();
    game.enter((1024, 768));
    let limits = rect(1, 2, 30, 40);
    let clip_after = |is_active: usize| unsafe {
        ClipCursor(&limits);
        SendMessageA(game.0, WM_ACTIVATEAPP, is_active, 0);
        let mut r = RECT::default();
        GetClipCursor(&mut r);
        edges(r)
    };
    assert_eq!(clip_after(1), edges(limits));
    assert_ne!(clip_after(0), edges(limits));
    assert_eq!(game.received(WM_ACTIVATEAPP), [(0, 0), (1, 0)]);
}

/// Leaves bars at the sides of every monitor that is wider than high
pub const SQUARE: (i32, i32) = (600, 600);

#[test]
fn canvas_is_as_large_as_the_picture_and_lets_the_mouse_through() {
    let _guard = exclusive();
    // Bars at the sides, then above and below
    for size in [SQUARE, (1200, 200)] {
        let game = GameWindow::new();
        let view = game.enter_stretched(size);
        assert_eq!(view.window(), view.canvas);
        assert_eq!(window_rect(view.canvas), edges(view.picture));
        assert_eq!(unsafe { GetParent(view.canvas) }, game.0);
        let style = unsafe { GetWindowLongW(view.canvas, GWL_STYLE) } as u32;
        assert_ne!(style & WS_DISABLED, 0);
        assert_ne!(style & WS_VISIBLE, 0);
    }
}

#[test]
fn canvas_is_there_only_if_the_bars_would_be_lost() {
    let _guard = exclusive();
    let game = GameWindow::new();
    game.show();
    let is_visible = |view: View| unsafe { IsWindowVisible(view.canvas) } != 0;
    let first = game.enter_stretched(SQUARE);
    assert!(is_visible(first));

    // The bars are a part of the frames now
    let second = game.enter(SQUARE);
    assert_eq!(second.window(), game.0);
    assert!(!is_visible(first));

    // The same canvas is of use again
    let third = game.enter_stretched((600, 800));
    assert_eq!(third.window(), first.canvas);
    assert!(is_visible(third));
    assert_eq!(window_rect(third.canvas), edges(third.picture));

    // There are no bars
    let (w, h) = third.monitor_size();
    assert_eq!(game.enter_stretched((w * 2, h * 2)).window(), game.0);
    assert!(!is_visible(first));
}

/// Virtools, for one, can render into a child of its main window
#[test]
fn child_window_is_stretched_together_with_its_parent() {
    let _guard = exclusive();
    let main = GameWindow::new();
    let render = GameWindow::child_of(&main);
    let view = render.enter_stretched(SQUARE);

    assert_eq!((view.root, view.target), (main.0, render.0));
    let (_, monitor) = primary_monitor();
    assert_eq!(window_rect(main.0), edges(monitor));
    assert_eq!(window_rect(render.0), edges(monitor));
    assert_eq!(unsafe { GetParent(view.canvas) }, render.0);
    for hwnd in [main.0, render.0] {
        let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
        assert_ne!(style & WS_CLIPCHILDREN, 0);
        assert!(view.manages(hwnd));
    }
    assert!(!view.manages(view.canvas));
}

#[test]
fn window_that_does_not_exist_is_refused() {
    let _guard = exclusive();
    let gone = GameWindow::new().0;
    let (monitor, _) = primary_monitor();
    for hwnd in [gone, null_mut()] {
        let view = unsafe { window::enter(hwnd, monitor, (1024, 768), Role::Screen, false) };
        assert!(view.is_none());
    }
    assert!(window::current().is_none());
}

/// A window can only be rearranged by its own thread. Waiting for it forever would hang the game.
#[test]
fn window_that_does_not_respond_is_given_up() {
    let _guard = exclusive();
    let (sender, receiver) = mpsc::channel();
    let (finish, finished) = mpsc::channel();
    let busy = thread::spawn(move || {
        let game = GameWindow::new();
        sender.send(game.0 as usize).unwrap();
        // No message gets through in the meantime
        finished.recv().unwrap();
    });
    let hwnd = receiver.recv().unwrap() as HWND;
    let (monitor, _) = primary_monitor();
    let view = unsafe { window::enter(hwnd, monitor, (1024, 768), Role::Screen, false) };
    assert!(view.is_none());
    assert!(window::current().is_none());
    finish.send(()).unwrap();
    busy.join().unwrap();
}

/// Windows tells all windows about a new mode, whether there is a device already or not
#[test]
fn every_window_hears_about_a_new_mode() {
    let _guard = exclusive();
    let (first, second) = (GameWindow::new(), GameWindow::unicode());
    let mode = |width, height| DEVMODEA {
        dmFields: DM_PELSWIDTH | DM_PELSHEIGHT,
        dmPelsWidth: width,
        dmPelsHeight: height,
        ..Default::default()
    };
    // The third one changes nothing
    for (width, height) in [(640, 480), (800, 600), (800, 600)] {
        unsafe { screen::change_display_settings_a(&mode(width, height), 0) };
    }
    unsafe { screen::change_display_settings_a(null(), 0) };
    let monitor = primary_monitor().1;
    let expected = [
        (32, pack(monitor.right, monitor.bottom)),
        (32, pack(800, 600)),
        (32, pack(640, 480)),
    ];
    for game in [&first, &second] {
        assert_eq!(game.received(WM_DISPLAYCHANGE), expected);
    }
}

/// Only a fullscreen device shows a window that the game has hidden. The game still has to hear when
/// its window appears.
#[test]
fn hidden_window_stays_hidden() {
    let _guard = exclusive();
    let game = GameWindow::new();
    let is_visible = || unsafe { IsWindowVisible(game.0) } != 0;
    for role in [Role::Screen, Role::Window] {
        game.enter_as(role, (1024, 768));
        assert!(!is_visible(), "{role:?}");
    }
    game.show();
    assert_eq!(game.received(WM_SHOWWINDOW), [(1, 0)]);
    let (_, monitor) = primary_monitor();
    assert_eq!(window_rect(game.0), edges(monitor));

    unsafe { ShowWindow(game.0, SW_HIDE) };
    game.enter_as(Role::Fullscreen, (1024, 768));
    assert!(is_visible());
}

/// The window looks as the game has left it, and is where it would be without us
#[test]
fn window_gets_its_frame_back() {
    let _guard = exclusive();
    let (frame_x, frame_y) = frame_size(WS_OVERLAPPEDWINDOW as i32);
    for (role, size) in [
        // Direct3D makes the window as large as the screen, together with the frame
        (Role::Fullscreen, (800, 600)),
        (Role::Screen, (800, 600)),
        // A regular window has this size without the frame
        (Role::Window, (800 + frame_x, 600 + frame_y)),
    ] {
        let game = GameWindow::new();
        let child = GameWindow::child_of(&game);
        game.show();
        let styles =
            || [GWL_STYLE, GWL_EXSTYLE].map(|index| unsafe { GetWindowLongW(game.0, index) });
        let before = styles();
        child.enter_as(role, (800, 600));
        assert_ne!(styles(), before, "{role:?}");
        unsafe { window::leave() };
        assert_eq!(styles(), before, "{role:?}");
        assert_eq!(window_rect(game.0), (0, 0, size.0, size.1), "{role:?}");
        let inside = (size.0 - frame_x, size.1 - frame_y);
        assert_eq!(window::client_size(game.0), inside, "{role:?}");
        assert_eq!(window::client_size(child.0), (800, 600), "{role:?}");

        // The game changes its mind meanwhile
        child.enter_as(role, (800, 600));
        let popup = (WS_POPUP | WS_VISIBLE) as i32;
        unsafe {
            SetWindowLongA(game.0, GWL_STYLE, popup);
            SetWindowPos(game.0, null_mut(), 10, 20, 400, 300, SWP_NOZORDER);
            window::leave();
        }
        let ours = WS_CLIPSIBLINGS as i32;
        assert_eq!(styles()[0] & !ours, popup, "{role:?}");
        assert_eq!(window_rect(game.0), (10, 20, 410, 320), "{role:?}");

        // That was for this time only
        child.enter_as(role, (640, 480));
        unsafe { window::leave() };
        assert_eq!(window_rect(game.0), (0, 0, 640, 480), "{role:?}");
    }
}

/// How much larger than its client area a window with this style is
pub fn frame_size(style: i32) -> (i32, i32) {
    let mut frame = RECT::default();
    unsafe { AdjustWindowRect(&mut frame, style as u32, 0) };
    (frame.right - frame.left, frame.bottom - frame.top)
}

#[test]
fn regular_window_gets_its_messages_untouched_again() {
    let _guard = exclusive();
    let game = GameWindow::new();
    let view = game.enter_stretched(SQUARE);
    unsafe { window::leave() };

    assert!(window::current().is_none());
    let style = unsafe { GetWindowLongW(view.canvas, GWL_STYLE) } as u32;
    assert_eq!(style & WS_VISIBLE, 0, "the canvas is still in the way");
    unsafe {
        SendMessageA(game.0, WM_LBUTTONDOWN, 0, pack(300, 200));
        assert_eq!(game.received(WM_LBUTTONDOWN)[0].1, pack(300, 200));
        SetWindowPos(game.0, null_mut(), 10, 20, 800, 600, SWP_NOZORDER);
    }
    assert_eq!(window_rect(game.0), (10, 20, 810, 620));
}
