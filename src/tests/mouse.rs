//! The mouse and the points of the windows as the game sees them.

use crate::mouse::spans;
use crate::mouse::*;
use crate::screen::*;
use crate::tests::helpers::GameWindow;
use crate::tests::helpers::desktop;
use crate::tests::helpers::edges;
use crate::tests::helpers::exclusive;
use crate::tests::helpers::for_any;
use crate::tests::helpers::rect;
use crate::tests::screen::mode_a;
use crate::view;
use crate::view::Role;
use crate::window;
use std::ptr::null;
use std::ptr::null_mut;
use std::thread::sleep;
use std::time::Duration;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::LPARAM;
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::CDS_FULLSCREEN;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::INPUT;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::INPUT_MOUSE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_ABSOLUTE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_MOVE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_VIRTUALDESK;
use windows_sys::Win32::UI::WindowsAndMessaging::CURSORINFO;
use windows_sys::Win32::UI::WindowsAndMessaging::GetClipCursor;
use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
use windows_sys::Win32::UI::WindowsAndMessaging::GetMessagePos;
use windows_sys::Win32::UI::WindowsAndMessaging::HWND_TOPMOST;
use windows_sys::Win32::UI::WindowsAndMessaging::MSG;
use windows_sys::Win32::UI::WindowsAndMessaging::PM_REMOVE;
use windows_sys::Win32::UI::WindowsAndMessaging::PeekMessageW;
use windows_sys::Win32::UI::WindowsAndMessaging::PostThreadMessageW;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CXVIRTUALSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CYVIRTUALSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_XVIRTUALSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_YVIRTUALSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE;
use windows_sys::Win32::UI::WindowsAndMessaging::SWP_SHOWWINDOW;
use windows_sys::Win32::UI::WindowsAndMessaging::SetCursorPos;
use windows_sys::Win32::UI::WindowsAndMessaging::SetWindowPos;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_APP;
use windows_sys::core::BOOL;

/// Without a borderless window, the cursor is confined to what the game wants
#[test]
fn game_finds_the_area_that_it_has_confined_the_cursor_to() {
    let _guard = exclusive();
    unsafe { change_display_settings_a(&mode_a(800, 600), CDS_FULLSCREEN) };
    let clip = || {
        let mut rect = RECT::default();
        unsafe { get_clip_cursor(&mut rect) };
        edges(rect)
    };
    let area = rect(100, 100, 300, 200);
    unsafe { clip_cursor(&area) };
    // Windows does not let everybody do that
    let mut real = RECT::default();
    unsafe { GetClipCursor(&mut real) };
    if edges(real) == edges(area) {
        assert_eq!(clip(), edges(area));
    }
    unsafe { clip_cursor(null()) };
    assert_eq!(clip(), (0, 0, 800, 600));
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

/// There is another function that does the same for several points at once
#[test]
fn points_get_from_one_window_to_another() {
    let _guard = exclusive();
    let (game, dialog) = (GameWindow::new(), GameWindow::unicode());
    let start = [POINT { x: 512, y: 384 }, POINT { x: 12, y: 34 }];
    let map = |from, to| {
        let mut points = start;
        let moved = unsafe { map_window_points(from, to, points.as_mut_ptr(), 2) };
        (points.map(|p| (p.x, p.y)), moved)
    };
    let convert = |functions: &[(ConvertPoint, &GameWindow)]| {
        start.map(|mut point| {
            for (convert, window) in functions {
                unsafe { convert(window.0, &mut point) };
            }
            (point.x, point.y)
        })
    };
    let to_screen: ConvertPoint = client_to_screen;
    let to_client: ConvertPoint = screen_to_client;
    for is_borderless in [false, true] {
        if is_borderless {
            game.enter((1024, 768));
            let (points, moved) = map(game.0, null_mut());
            assert_eq!((points, moved), (start.map(|p| (p.x, p.y)), 0));
        }
        for (from, to, expected) in [
            (&dialog, None, convert(&[(to_screen, &dialog)])),
            (
                &dialog,
                Some(&game),
                convert(&[(to_screen, &dialog), (to_client, &game)]),
            ),
            (
                &game,
                Some(&dialog),
                convert(&[(to_screen, &game), (to_client, &dialog)]),
            ),
        ] {
            let (points, moved) = map(from.0, to.map_or(null_mut(), |window| window.0));
            assert_eq!(points, expected);
            let last = (points[1].0 - start[1].x, points[1].1 - start[1].y);
            assert_eq!(moved, view::pack(last.0, last.1) as i32);
        }
        let expected = convert(&[(to_client, &dialog)]);
        assert_eq!(map(null_mut(), dialog.0).0, expected);
        // Without any points there is nothing to do
        unsafe { map_window_points(dialog.0, game.0, null_mut(), 0) };
    }
}

type ConvertPoint = unsafe extern "system" fn(HWND, *mut POINT) -> BOOL;

type Position = unsafe extern "system" fn(*mut POINT) -> BOOL;

/// Windows reports success at once, but now and then the cursor gets there up to 40 ms later
#[track_caller]
fn expect_position(position: Position, expected: (i32, i32)) {
    let mut p = POINT::default();
    // So many times, and not for so long: a busy machine may need the whole time for one of them
    for _ in 0..1000 {
        assert_ne!(unsafe { position(&mut p) }, 0);
        if (p.x, p.y) == expected {
            return;
        }
        sleep(Duration::from_millis(1));
    }
    assert_eq!((p.x, p.y), expected);
}

#[test]
fn cursor_moves_in_game_coordinates() {
    let _guard = exclusive();
    let game = GameWindow::new();
    let view = game.enter((1024, 768));
    let (left, middle) = (
        view.picture.left,
        (view.monitor.top + view.monitor.bottom) / 2,
    );
    unsafe { SetCursorPos(left, middle) };
    expect_position(get_cursor_pos, (0, 384));
    unsafe extern "system" fn by_info(point: *mut POINT) -> BOOL {
        let mut info = CURSORINFO {
            cbSize: size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        let ok = get_cursor_info(&mut info);
        *point = info.ptScreenPos;
        ok
    }
    expect_position(by_info, (0, 384));

    unsafe { set_cursor_pos(100, 200) };
    let there = view.to_screen(POINT { x: 100, y: 200 });
    expect_position(GetCursorPos, (there.x, there.y));
}

/// Art of Murder calls `mouse_event` whenever the cursor has left its picture. The place that it
/// wants to have is a part of the screen, and it divides by the size of the current display mode.
#[test]
fn cursor_goes_where_made_up_input_wants_it() {
    let _guard = exclusive();
    let game = GameWindow::new();
    let place = |pixel: i32, size: i32| (pixel * 2 + 1) * 32768 / size;
    let input = |flags, (x, y): (i32, i32)| {
        let mut input = INPUT {
            r#type: INPUT_MOUSE,
            ..Default::default()
        };
        (input.Anonymous.mi.dx, input.Anonymous.mi.dy) = (x, y);
        input.Anonymous.mi.dwFlags = flags;
        input
    };
    let send = |inputs: &[INPUT]| unsafe {
        let (count, size) = (inputs.len() as u32, size_of::<INPUT>() as i32);
        assert_eq!(send_input(count, inputs.as_ptr(), size), count);
    };
    let to_place = MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE;
    // Bars at the sides, then a regular window of a game that knows the size of the desktop
    for (role, (width, height)) in [(Role::Screen, (1024, 768)), (Role::Window, desktop())] {
        if role == Role::Screen {
            unsafe { change_display_settings_a(&mode_a(1024, 768), CDS_FULLSCREEN) };
        }
        let view = game.enter_as(role, (1024, 768));
        let expect = |x, y| {
            let there = view.to_screen(POINT { x, y });
            expect_position(GetCursorPos, (there.x, there.y));
            expect_position(get_cursor_pos, (x, y));
        };
        unsafe { mouse_event(to_place, place(300, width), place(400, height), 0, 0) };
        expect(300, 400);
        send(&[
            input(to_place, (place(1000, width), place(700, height))),
            input(to_place, (place(20, width), place(30, height))),
        ]);
        expect(20, 30);
        // Not to a place, but by a distance
        send(&[input(MOUSEEVENTF_MOVE, (0, 0))]);
        sleep(Duration::from_millis(50));
        expect(20, 30);

        // On all monitors together, and it does not hurt if there is only one
        let [left, top, all_width, all_height] = [
            SM_XVIRTUALSCREEN,
            SM_YVIRTUALSCREEN,
            SM_CXVIRTUALSCREEN,
            SM_CYVIRTUALSCREEN,
        ]
        .map(|index| unsafe { get_system_metrics(index) });
        let (x, y) = (place(500 - left, all_width), place(600 - top, all_height));
        send(&[input(to_place | MOUSEEVENTF_VIRTUALDESK, (x, y))]);
        expect(500, 600);
        unsafe { window::leave() };
        unsafe { change_display_settings_a(null(), 0) };
    }

    // Without a borderless window it is up to Windows
    let (width, height) = desktop();
    unsafe { mouse_event(to_place, place(50, width), place(60, height), 0, 0) };
    expect_position(GetCursorPos, (50, 60));
    let (good, size) = (input(to_place, (0, 0)), size_of::<INPUT>() as i32);
    for (inputs, size) in [(&raw const good, 1), (null(), size)] {
        assert_eq!(unsafe { send_input(1, inputs, size) }, 0);
    }
}

/// Art of Murder looks at the cursor at the beginning of a frame. The setting "Save the aspect ratio"
/// changes the mode in the middle of it, and the picture is only a part of the new screen. So the game
/// finds its cursor beside the picture, and puts it back with the coordinates from the old screen.
#[test]
fn cursor_stays_if_the_game_has_seen_it_on_its_old_screen() {
    let _guard = exclusive();
    let game = GameWindow::new();
    let mode = |(width, height)| unsafe {
        change_display_settings_a(&mode_a(width, height), CDS_FULLSCREEN);
    };
    let place = |pixel: i32, size: i32| (pixel * 2 + 1) * 32768 / size;
    mode((1024, 768));
    let start = game.enter((1024, 768)).to_screen(POINT { x: 86, y: 423 });
    let expect_no_move = || {
        sleep(Duration::from_millis(50));
        expect_position(GetCursorPos, (start.x, start.y));
    };

    unsafe { SetCursorPos(start.x, start.y) };
    expect_position(get_cursor_pos, (86, 423));
    mode((1280, 720));
    let to_place = MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE;
    unsafe { mouse_event(to_place, place(160, 1280), place(423, 720), 0, 0) };
    expect_no_move();
    // Others put it back where it was, because Windows moves the cursor when the mode changes
    unsafe { set_cursor_pos(86, 423) };
    expect_no_move();

    // This has nothing to do with the old place
    let view = window::current().unwrap();
    let expect = |x, y| {
        let there = view.to_screen(POINT { x, y });
        expect_position(GetCursorPos, (there.x, there.y));
    };
    unsafe { set_cursor_pos(640, 360) };
    expect(640, 360);
    // And now the game has seen its new screen
    expect_position(get_cursor_pos, (640, 360));
    unsafe { set_cursor_pos(86, 360) };
    expect(86, 360);
}

/// The middle of the new screen is as far down as that of the old one
#[test]
fn cursor_gets_to_the_middle_even_if_the_game_never_looks_at_it_again() {
    let _guard = exclusive();
    let game = GameWindow::new();
    let start = game.enter((1024, 768)).to_screen(POINT { x: 512, y: 384 });
    unsafe { SetCursorPos(start.x, start.y) };
    expect_position(get_cursor_pos, (512, 384));

    let middle = game.enter((1280, 768)).to_screen(POINT { x: 640, y: 384 });
    let aside = (middle.x + 50, middle.y);
    for frame in 0..20 {
        unsafe {
            SetCursorPos(aside.0, aside.1);
            expect_position(GetCursorPos, aside);
            set_cursor_pos(640, 384);
        }
        if frame >= 10 {
            expect_position(GetCursorPos, (middle.x, middle.y));
        }
    }
}

/// Windows has less than 65536 pixels along one axis
#[test]
fn every_pixel_has_a_place_on_the_scale() {
    for_any((-9000..9000, 1..30_000, 0..30_000), |(from, size, i)| {
        let pixel = from + i % size;
        let place = place_of(pixel, (from, size));
        assert!((0..65536).contains(&place), "{place}");
        assert_eq!(pixel_at(place, (from, size)), pixel);
    });
}

/// The main monitor is not always the first one from the left
#[test]
fn screen_can_begin_anywhere() {
    let monitors = rect(-1920, 40, 1024, 1120);
    assert_eq!(spans(monitors), [(-1920, 2944), (40, 1080)]);
}

#[test]
fn window_under_a_point_of_the_game_screen_is_found() {
    let _guard = exclusive();
    let (game, other) = (GameWindow::new(), GameWindow::new());
    // A square picture is not at the left edge of the monitor
    let view = game.enter((600, 600));
    let middle = POINT { x: 300, y: 300 };
    let there = view.to_screen(middle);
    unsafe {
        let (x, y, flags) = (there.x - 70, there.y - 50, SWP_SHOWWINDOW | SWP_NOACTIVATE);
        SetWindowPos(other.0, HWND_TOPMOST, x, y, 140, 100, flags);
        assert_eq!(window_from_point(middle), other.0);
        window::leave();
        assert_eq!(window_from_point(there), other.0);
    }
}

/// Where the cursor was when the last message came
#[test]
fn messages_come_from_a_point_on_the_game_screen() {
    let _guard = exclusive();
    let place = |packed: u32| {
        let p = view::unpack(packed as LPARAM);
        (p.x, p.y)
    };
    unsafe {
        // Somewhere else than in the corner, where everybody would be right
        SetCursorPos(300, 400);
        expect_position(GetCursorPos, (300, 400));
        let mut message = MSG::default();
        PostThreadMessageW(GetCurrentThreadId(), WM_APP, 0, 0);
        PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE);
    }
    let real = place(unsafe { GetMessagePos() });
    assert_eq!(place(unsafe { get_message_pos() }), real);
    let game = GameWindow::new();
    let view = game.enter((1024, 768));
    let expected = view.to_game(POINT {
        x: real.0,
        y: real.1,
    });
    let got = place(unsafe { get_message_pos() });
    assert_eq!(got, (expected.x, expected.y));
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
