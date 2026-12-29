//! The display mode, the screen and the window as the game sees them.

use crate::mouse::*;
use crate::screen;
use crate::screen::*;
use crate::tests::helpers::GameWindow;
use crate::tests::helpers::desktop;
use crate::tests::helpers::edges;
use crate::tests::helpers::exclusive;
use crate::tests::helpers::primary_monitor;
use crate::view::Role;
use std::ptr::null;
use std::ptr::null_mut;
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
use windows_sys::Win32::UI::WindowsAndMessaging::AdjustWindowRect;
use windows_sys::Win32::UI::WindowsAndMessaging::GWL_EXSTYLE;
use windows_sys::Win32::UI::WindowsAndMessaging::GWL_STYLE;
use windows_sys::Win32::UI::WindowsAndMessaging::GetDesktopWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::GetSystemMetrics;
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowLongW;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CXFULLSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CXMAXIMIZED;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CXSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CYFULLSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CYMAXIMIZED;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CYSCREEN;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_MOUSEPRESENT;
use windows_sys::Win32::UI::WindowsAndMessaging::SPI_GETKEYBOARDSPEED;
use windows_sys::Win32::UI::WindowsAndMessaging::SPI_GETWORKAREA;
use windows_sys::Win32::UI::WindowsAndMessaging::SYSTEM_METRICS_INDEX;
use windows_sys::Win32::UI::WindowsAndMessaging::SetWindowLongW;
use windows_sys::Win32::UI::WindowsAndMessaging::SystemParametersInfoW;
use windows_sys::Win32::UI::WindowsAndMessaging::WINDOW_LONG_PTR_INDEX;
use windows_sys::Win32::UI::WindowsAndMessaging::WINDOWPLACEMENT;
use windows_sys::Win32::UI::WindowsAndMessaging::WS_EX_ACCEPTFILES;
use windows_sys::Win32::UI::WindowsAndMessaging::WS_OVERLAPPEDWINDOW;
use windows_sys::core::BOOL;

pub fn mode_a(width: u32, height: u32) -> DEVMODEA {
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
        // This is no size, either
        change_display_settings_a(&mode_a(u32::MAX, 600), CDS_FULLSCREEN);
        change_display_settings_a(&mode_a(800, u32::MAX), CDS_FULLSCREEN);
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
