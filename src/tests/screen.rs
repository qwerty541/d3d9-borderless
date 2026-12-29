//! The Windows functions as the game sees them.

use crate::iat;
use crate::iat::Hook;
use crate::screen;
use crate::screen::*;
use crate::tests::helpers::GameWindow;
use crate::tests::helpers::edges;
use crate::tests::helpers::exclusive;
use crate::tests::helpers::for_any;
use crate::tests::helpers::primary_monitor;
use crate::tests::helpers::rect;
use crate::window;
use crate::window::Role;
use std::collections::BTreeSet;
use std::path::Path;
use std::ptr::null;
use std::ptr::null_mut;
use std::thread::sleep;
use std::time::Duration;
use windows_sys::Win32::Foundation::ERROR_MOD_NOT_FOUND;
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::LPARAM;
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::BITSPIXEL;
use windows_sys::Win32::Graphics::Gdi::CDS_FULLSCREEN;
use windows_sys::Win32::Graphics::Gdi::CDS_TEST;
use windows_sys::Win32::Graphics::Gdi::DESKTOPHORZRES;
use windows_sys::Win32::Graphics::Gdi::DESKTOPVERTRES;
use windows_sys::Win32::Graphics::Gdi::DEVMODEA;
use windows_sys::Win32::Graphics::Gdi::DEVMODEW;
use windows_sys::Win32::Graphics::Gdi::DISP_CHANGE_SUCCESSFUL;
use windows_sys::Win32::Graphics::Gdi::DM_BITSPERPEL;
use windows_sys::Win32::Graphics::Gdi::DM_DISPLAYFREQUENCY;
use windows_sys::Win32::Graphics::Gdi::DM_PELSHEIGHT;
use windows_sys::Win32::Graphics::Gdi::DM_PELSWIDTH;
use windows_sys::Win32::Graphics::Gdi::ENUM_CURRENT_SETTINGS;
use windows_sys::Win32::Graphics::Gdi::EnumDisplaySettingsA;
use windows_sys::Win32::Graphics::Gdi::EnumDisplaySettingsExA;
use windows_sys::Win32::Graphics::Gdi::EnumDisplaySettingsExW;
use windows_sys::Win32::Graphics::Gdi::EnumDisplaySettingsW;
use windows_sys::Win32::Graphics::Gdi::GetDC;
use windows_sys::Win32::Graphics::Gdi::GetDeviceCaps;
use windows_sys::Win32::Graphics::Gdi::GetMonitorInfoA;
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::Graphics::Gdi::HMONITOR;
use windows_sys::Win32::Graphics::Gdi::HORZRES;
use windows_sys::Win32::Graphics::Gdi::MONITORINFO;
use windows_sys::Win32::Graphics::Gdi::ReleaseDC;
use windows_sys::Win32::Graphics::Gdi::VERTRES;
use windows_sys::Win32::Graphics::Gdi::VREFRESH;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::INPUT;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::INPUT_MOUSE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_ABSOLUTE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_MOVE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_VIRTUALDESK;
use windows_sys::Win32::UI::WindowsAndMessaging::AdjustWindowRect;
use windows_sys::Win32::UI::WindowsAndMessaging::CURSORINFO;
use windows_sys::Win32::UI::WindowsAndMessaging::GWL_EXSTYLE;
use windows_sys::Win32::UI::WindowsAndMessaging::GWL_STYLE;
use windows_sys::Win32::UI::WindowsAndMessaging::GetClipCursor;
use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
use windows_sys::Win32::UI::WindowsAndMessaging::GetDesktopWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::GetMessagePos;
use windows_sys::Win32::UI::WindowsAndMessaging::GetSystemMetrics;
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowLongW;
use windows_sys::Win32::UI::WindowsAndMessaging::HWND_TOPMOST;
use windows_sys::Win32::UI::WindowsAndMessaging::MSG;
use windows_sys::Win32::UI::WindowsAndMessaging::PM_REMOVE;
use windows_sys::Win32::UI::WindowsAndMessaging::PeekMessageW;
use windows_sys::Win32::UI::WindowsAndMessaging::PostThreadMessageW;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CXFULLSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CXMAXIMIZED;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CXSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CXVIRTUALSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CYFULLSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CYMAXIMIZED;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CYSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CYVIRTUALSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_MOUSEPRESENT;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_XVIRTUALSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_YVIRTUALSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SPI_GETKEYBOARDSPEED;
use windows_sys::Win32::UI::WindowsAndMessaging::SPI_GETWORKAREA;
use windows_sys::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE;
use windows_sys::Win32::UI::WindowsAndMessaging::SWP_SHOWWINDOW;
use windows_sys::Win32::UI::WindowsAndMessaging::SYSTEM_METRICS_INDEX;
use windows_sys::Win32::UI::WindowsAndMessaging::SetCursorPos;
use windows_sys::Win32::UI::WindowsAndMessaging::SetWindowLongW;
use windows_sys::Win32::UI::WindowsAndMessaging::SetWindowPos;
use windows_sys::Win32::UI::WindowsAndMessaging::SystemParametersInfoW;
use windows_sys::Win32::UI::WindowsAndMessaging::WINDOW_LONG_PTR_INDEX;
use windows_sys::Win32::UI::WindowsAndMessaging::WINDOWPLACEMENT;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_APP;
use windows_sys::Win32::UI::WindowsAndMessaging::WS_EX_ACCEPTFILES;
use windows_sys::Win32::UI::WindowsAndMessaging::WS_OVERLAPPEDWINDOW;
use windows_sys::core::BOOL;
use windows_sys::core::s;
use windows_sys::core::w;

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

/// How large the first monitor is for the game, by all the ways to ask Windows for that
pub fn sizes_of_the_screen() -> Vec<(&'static str, (i32, i32))> {
    let metrics = |cx, cy| unsafe { (get_system_metrics(cx), get_system_metrics(cy)) };
    let caps = |w, h| unsafe {
        let dc = GetDC(null_mut());
        let size = (get_device_caps(dc, w as i32), get_device_caps(dc, h as i32));
        ReleaseDC(null_mut(), dc);
        size
    };
    type RectOf = unsafe extern "system" fn(HWND, *mut RECT) -> BOOL;
    let desktop = |rect_of: RectOf| {
        let mut rect = RECT::default();
        assert_ne!(unsafe { rect_of(GetDesktopWindow(), &mut rect) }, 0);
        (rect.right, rect.bottom)
    };
    type InfoOf = unsafe extern "system" fn(HMONITOR, *mut MONITORINFO) -> BOOL;
    let monitor = |info_of: InfoOf| {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        assert_ne!(unsafe { info_of(primary_monitor().0, &mut info) }, 0);
        (info.rcMonitor.right, info.rcMonitor.bottom)
    };
    let monitors = || {
        unsafe extern "system" fn add(_: HMONITOR, _: HDC, rect: *mut RECT, list: LPARAM) -> BOOL {
            unsafe { (*(list as *mut Vec<RECT>)).push(*rect) };
            1
        }
        let mut list: Vec<RECT> = Vec::new();
        let data = &raw mut list as LPARAM;
        assert_ne!(
            unsafe { enum_display_monitors(null_mut(), null(), Some(add), data) },
            0
        );
        let first = list.iter().find(|rect| (rect.left, rect.top) == (0, 0));
        let first = first.expect("no monitor");
        (first.right, first.bottom)
    };
    let clip = || {
        let mut rect = RECT::default();
        assert_ne!(unsafe { get_clip_cursor(&mut rect) }, 0);
        (rect.right, rect.bottom)
    };
    macro_rules! current_mode {
        ($function:ident, $empty:expr $(, $flags:expr)?) => {{
            let mut mode = $empty;
            let which = ENUM_CURRENT_SETTINGS;
            assert_ne!(unsafe { $function(null(), which, &mut mode $(, $flags)?) }, 0);
            (mode.dmPelsWidth as i32, mode.dmPelsHeight as i32)
        }};
    }
    let (empty_a, empty_w) = (|| mode_a(0, 0), || mode_w(0, 0));
    vec![
        ("GetSystemMetrics", metrics(SM_CXSCREEN, SM_CYSCREEN)),
        ("GetDeviceCaps", caps(HORZRES, VERTRES)),
        (
            "GetDeviceCaps, desktop",
            caps(DESKTOPHORZRES, DESKTOPVERTRES),
        ),
        ("GetWindowRect of the desktop", desktop(get_window_rect)),
        ("GetClientRect of the desktop", desktop(get_client_rect)),
        ("GetMonitorInfoA", monitor(get_monitor_info_a)),
        ("GetMonitorInfoW", monitor(get_monitor_info_w)),
        ("EnumDisplayMonitors", monitors()),
        ("GetClipCursor", clip()),
        (
            "EnumDisplaySettingsA",
            current_mode!(enum_display_settings_a, empty_a()),
        ),
        (
            "EnumDisplaySettingsW",
            current_mode!(enum_display_settings_w, empty_w()),
        ),
        (
            "EnumDisplaySettingsExA",
            current_mode!(enum_display_settings_ex_a, empty_a(), 0),
        ),
        (
            "EnumDisplaySettingsExW",
            current_mode!(enum_display_settings_ex_w, empty_w(), 0),
        ),
    ]
}

/// The refresh rate of the first monitor by all the ways to ask Windows for that: what the game gets, and
/// what there really is
pub fn refresh_rates_of_the_screen() -> Vec<(&'static str, u32, u32)> {
    macro_rules! current_mode {
        ($ours:ident, $real:ident, $empty:expr $(, $flags:expr)?) => {{
            let [mut ours, mut real] = [$empty; 2];
            let which = ENUM_CURRENT_SETTINGS;
            assert_ne!(unsafe { $ours(null(), which, &mut ours $(, $flags)?) }, 0);
            assert_ne!(unsafe { $real(null(), which, &mut real $(, $flags)?) }, 0);
            (stringify!($real), ours.dmDisplayFrequency, real.dmDisplayFrequency)
        }};
    }
    let (empty_a, empty_w) = (mode_a(0, 0), mode_w(0, 0));
    let caps = unsafe {
        let (dc, index) = (GetDC(null_mut()), VREFRESH as i32);
        let rates = (get_device_caps(dc, index), GetDeviceCaps(dc, index));
        ReleaseDC(null_mut(), dc);
        ("GetDeviceCaps", rates.0 as u32, rates.1 as u32)
    };
    vec![
        caps,
        current_mode!(enum_display_settings_a, EnumDisplaySettingsA, empty_a),
        current_mode!(enum_display_settings_w, EnumDisplaySettingsW, empty_w),
        current_mode!(
            enum_display_settings_ex_a,
            EnumDisplaySettingsExA,
            empty_a,
            0
        ),
        current_mode!(
            enum_display_settings_ex_w,
            EnumDisplaySettingsExW,
            empty_w,
            0
        ),
    ]
}

/// Whatever the game asks, the answer is this one
#[track_caller]
fn expect_screen(expected: (i32, i32)) {
    for (function, size) in sizes_of_the_screen() {
        assert_eq!(size, expected, "{function}");
    }
}

/// What is really there
fn desktop() -> (i32, i32) {
    unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }
}

#[test]
fn mode_changes_only_in_the_eyes_of_the_game() {
    let _guard = exclusive();
    let real = desktop();
    expect_screen(real);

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
        expect_screen(size);
        assert_eq!(desktop(), real, "{function}");
    }

    unsafe { change_display_settings_ex_w(null(), null(), null_mut(), 0, null()) };
    assert_eq!(screen::game_mode(), None);
    expect_screen(real);
}

/// A game may count the pictures of the monitor to know how much time has gone by
#[test]
fn refresh_rate_is_the_one_that_the_game_has_asked_for() {
    let _guard = exclusive();
    let size = DM_PELSWIDTH | DM_PELSHEIGHT;
    let with_rate = size | DM_DISPLAYFREQUENCY;
    // There may be a monitor that shows less than 50 pictures per second, but none shows 10000
    for (fields, rate, expected) in [
        (with_rate, 50, Some(50)),
        // The rate does not count if it is not among the fields
        (size, 50, None),
        (with_rate, 10_000, None),
        // Nobody wants to play a game like a film
        (with_rate, 24, None),
        // Both stand for whatever Windows likes best
        (with_rate, 0, None),
        (with_rate, 1, None),
    ] {
        let mode = DEVMODEA {
            dmFields: fields,
            dmDisplayFrequency: rate,
            ..mode_a(1024, 768)
        };
        unsafe { change_display_settings_a(&mode, CDS_FULLSCREEN) };
        for (function, found, real) in refresh_rates_of_the_screen() {
            // Zero or one means here that Windows does not know it
            let expected = expected.unwrap_or(real).min(real);
            assert_eq!(found, expected, "{function}: {rate}");
        }
        unsafe { change_display_settings_a(null(), 0) };
        for (function, found, real) in refresh_rates_of_the_screen() {
            assert_eq!(found, real, "{function}");
        }
    }
}

/// The answers that are not about the size of the screen are none of our business
#[test]
fn everything_else_stays_as_it_is() {
    let _guard = exclusive();
    let game = GameWindow::new();
    let ask = || unsafe {
        let mut listed = mode_a(0, 0);
        enum_display_settings_a(null(), 0, &mut listed);
        let mut window = RECT::default();
        get_window_rect(game.0, &mut window);
        let dc = GetDC(null_mut());
        let depth = get_device_caps(dc, BITSPIXEL as i32);
        ReleaseDC(null_mut(), dc);
        let mode = (listed.dmPelsWidth, listed.dmPelsHeight);
        let mouse = get_system_metrics(SM_MOUSEPRESENT);
        (mode, edges(window), depth, mouse)
    };
    let before = ask();
    assert_eq!(before.1, (30, 40, 670, 520));
    unsafe { change_display_settings_a(&mode_a(1024, 768), CDS_FULLSCREEN) };
    assert_eq!(ask(), before);
}

/// The task bar is as high as before, and so is the title bar of a maximised window
#[test]
fn edges_of_the_screen_move_together() {
    let _guard = exclusive();
    type InfoOf = unsafe extern "system" fn(HMONITOR, *mut MONITORINFO) -> BOOL;
    type Metric = unsafe extern "system" fn(SYSTEM_METRICS_INDEX) -> i32;
    let ask = |info_of: InfoOf, metric: Metric| unsafe {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        info_of(primary_monitor().0, &mut info);
        let (whole, work) = (info.rcMonitor, info.rcWork);
        let (cx, cy) = (metric(SM_CXSCREEN), metric(SM_CYSCREEN));
        (
            (whole.right - work.right, whole.bottom - work.bottom),
            [SM_CXFULLSCREEN, SM_CXMAXIMIZED].map(|index| cx - metric(index)),
            [SM_CYFULLSCREEN, SM_CYMAXIMIZED].map(|index| cy - metric(index)),
        )
    };
    let real = ask(GetMonitorInfoA, GetSystemMetrics);
    assert_eq!(ask(get_monitor_info_a, get_system_metrics), real);
    unsafe { change_display_settings_a(&mode_a(1024, 768), CDS_FULLSCREEN) };
    assert_eq!(ask(get_monitor_info_a, get_system_metrics), real);
}

#[test]
fn work_area_is_that_of_the_first_monitor() {
    let _guard = exclusive();
    for mode in [None, Some((1024, 768))] {
        if let Some((width, height)) = mode {
            unsafe { change_display_settings_a(&mode_a(width, height), CDS_FULLSCREEN) };
        }
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        unsafe { get_monitor_info_a(primary_monitor().0, &mut info) };
        for ask in [system_parameters_info_a, system_parameters_info_w] {
            let mut work = RECT::default();
            let data = (&raw mut work).cast();
            assert_ne!(unsafe { ask(SPI_GETWORKAREA, 0, data, 0) }, 0);
            assert_eq!(edges(work), edges(info.rcWork));

            // The speed of the keyboard is only one number, and not about the screen
            let [mut ours, mut real] = [[1234; 4]; 2];
            unsafe {
                ask(SPI_GETKEYBOARDSPEED, 0, ours.as_mut_ptr().cast(), 0);
                SystemParametersInfoW(SPI_GETKEYBOARDSPEED, 0, real.as_mut_ptr().cast(), 0);
            }
            assert_eq!(ours, real);
        }
    }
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

/// Without a size it is only about the refresh rate or the colour depth. A size that is not among the
/// fields does not count.
#[test]
fn mode_without_a_size_keeps_the_last_one() {
    let _guard = exclusive();
    let depth = DEVMODEA {
        dmFields: DM_BITSPERPEL,
        ..mode_a(800, 600)
    };
    unsafe {
        change_display_settings_a(&mode_a(1024, 768), CDS_FULLSCREEN);
        change_display_settings_a(&mode_a(0, 0), CDS_FULLSCREEN);
        change_display_settings_a(&mode_a(800, 0), CDS_FULLSCREEN);
        change_display_settings_a(&mode_a(0, 600), CDS_FULLSCREEN);
        change_display_settings_a(&depth, CDS_FULLSCREEN);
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

    // Screen coordinates equal client coordinates, and the desktop is as large as the screen, too
    for window in [game.0, unsafe { GetDesktopWindow() }] {
        for convert in [screen_to_client, client_to_screen] {
            let mut p = POINT { x: 12, y: 34 };
            assert_ne!(unsafe { convert(window, &mut p) }, 0);
            assert_eq!((p.x, p.y), (12, 34));
        }
    }
}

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

/// A game may save the place of its window for the next time
#[test]
fn window_has_the_same_place_for_everybody_who_asks() {
    let _guard = exclusive();
    let (game, dialog) = (GameWindow::new(), GameWindow::unicode());
    let places = |window: &GameWindow| {
        let mut rect = RECT::default();
        let mut placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        unsafe {
            get_window_rect(window.0, &mut rect);
            assert_ne!(get_window_placement(window.0, &mut placement), 0);
        }
        [edges(rect), edges(placement.rcNormalPosition)]
    };
    let regular = [(30, 40, 670, 520); 2];
    assert_eq!(places(&game), regular);
    game.enter((1024, 768));
    assert_eq!(places(&game), [(0, 0, 1024, 768); 2]);
    assert_eq!(places(&dialog), regular);
    game.enter_as(Role::Window, (1024, 768));
    let [rect, placement] = places(&game);
    assert_eq!(rect, placement);
    // There is a frame around it
    assert!(rect.1 < 0 && rect.3 > 768, "{rect:?}");
}

/// A game that knows nothing about a borderless window finds the one that it has created
#[test]
fn regular_window_keeps_its_frame_in_the_eyes_of_the_game() {
    let _guard = exclusive();
    let game = GameWindow::new();
    type StyleOf = unsafe extern "system" fn(HWND, WINDOW_LONG_PTR_INDEX) -> i32;
    let styles_by = |style_of: StyleOf| {
        [GWL_STYLE, GWL_EXSTYLE].map(|index| unsafe { style_of(game.0, index) })
    };
    let expect_styles = |expected| {
        for style_of in [get_window_long_a as StyleOf, get_window_long_w] {
            assert_eq!(styles_by(style_of), expected);
        }
    };
    game.show();
    unsafe { SetWindowLongW(game.0, GWL_EXSTYLE, WS_EX_ACCEPTFILES as i32) };
    let real = styles_by(GetWindowLongW);
    expect_styles(real);
    game.enter_as(Role::Window, (1024, 768));
    assert_ne!(styles_by(GetWindowLongW), real);
    expect_styles(real);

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
    expect_styles(styles_by(GetWindowLongW));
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
            assert_eq!(moved, window::pack(last.0, last.1) as i32);
        }
        let expected = convert(&[(to_client, &dialog)]);
        assert_eq!(map(null_mut(), dialog.0).0, expected);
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
        let p = window::unpack(packed as LPARAM);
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

/// Hooks are looked up by name at run time, so a typo would silently disable one
#[test]
fn every_hook_is_for_an_existing_function() {
    let mut replacements = BTreeSet::new();
    for hook in screen::hooks() {
        assert_ne!(hook.original(), 0, "{:?} in {:?}", hook.name, hook.dll);
        assert!(replacements.insert(hook.replacement), "{:?}", hook.name);
    }
    assert!(replacements.len() > 30, "only {}", replacements.len());
}

/// The DLL as in a game that has nothing to patch. One function has a replacement.
fn start() {
    let hook = Hook {
        dll: c"kernel32.dll",
        name: c"Beep",
        replacement: 0xBEEB,
    };
    iat::init(Path::new(r"C:\nowhere"), vec![hook]);
}

/// `LoadLibrary` is replaced to patch the new module. If there is none, the game may ask why.
#[test]
fn game_gets_to_know_why_a_library_does_not_load() {
    let _guard = exclusive();
    start();
    let load = |ansi, unicode| unsafe {
        let (file, flags) = (null_mut(), 0);
        let with_error = |module| (module, GetLastError());
        [
            with_error(load_library_a(ansi)),
            with_error(load_library_w(unicode)),
            with_error(load_library_ex_a(ansi, file, flags)),
            with_error(load_library_ex_w(unicode, file, flags)),
        ]
    };
    let missing = load(s!("no such library.dll"), w!("no such library.dll"));
    assert_eq!(missing, [(null_mut(), ERROR_MOD_NOT_FOUND); 4]);
    let there = load(s!("kernel32.dll"), w!("kernel32.dll"));
    let expected = unsafe { GetModuleHandleW(w!("kernel32.dll")) };
    assert_eq!(there.map(|(module, _)| module), [expected; 4]);
}

/// Virtools, for one, looks up most of its functions like this
#[test]
fn replacements_are_found_by_name_too() {
    let _guard = exclusive();
    start();
    let kernel32 = unsafe { GetModuleHandleW(w!("kernel32.dll")) };
    let ours = |name| unsafe { get_proc_address(kernel32, name) }.map(|f| f as usize);
    let real = |name| unsafe { GetProcAddress(kernel32, name) }.map(|f| f as usize);
    assert_eq!(ours(s!("Beep")), Some(0xBEEB));
    assert!(real(s!("Sleep")).is_some());
    assert_eq!(ours(s!("Sleep")), real(s!("Sleep")));
    assert_eq!(ours(s!("NoSuchFunction")), None);
}
