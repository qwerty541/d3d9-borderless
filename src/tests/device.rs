//! What Direct3D and the game get to see when a device is created, reset and used.

use crate::device::EXPAND_WINDOWS;
use crate::device::PresentParams;
use crate::device::between_bars;
use crate::device::fullscreen_size;
use crate::screen;
use crate::tests::fake_d3d::Direct3D;
use crate::tests::fake_d3d::INVALID_CALL;
use crate::tests::fake_d3d::viewport;
use crate::tests::helpers::GameWindow;
use crate::tests::helpers::edges;
use crate::tests::helpers::exclusive;
use crate::window;
use crate::window::Role;
use crate::window::pack;
use std::ptr::null_mut;
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::DEVMODEA;
use windows_sys::Win32::Graphics::Gdi::FillRect;
use windows_sys::Win32::Graphics::Gdi::GetDC;
use windows_sys::Win32::Graphics::Gdi::GetPixel;
use windows_sys::Win32::Graphics::Gdi::GetStockObject;
use windows_sys::Win32::Graphics::Gdi::ReleaseDC;
use windows_sys::Win32::Graphics::Gdi::WHITE_BRUSH;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_SIZE;

const X8R8G8B8: u32 = 22;
const INTERVAL_ONE: u32 = 1;
const INTERVAL_TWO: u32 = 2;

fn windowed(width: u32, height: u32, window: HWND) -> PresentParams {
    PresentParams {
        width,
        height,
        format: X8R8G8B8,
        back_buffers: 0,
        multisample: 0,
        multisample_quality: 0,
        swap_effect: 1,
        window,
        windowed: 1,
        auto_depth_stencil: 1,
        depth_stencil_format: 75,
        flags: 0,
        refresh_rate: 0,
        interval: INTERVAL_ONE,
    }
}

pub fn fullscreen(width: u32, height: u32, window: HWND) -> PresentParams {
    PresentParams {
        windowed: 0,
        refresh_rate: 60,
        ..windowed(width, height, window)
    }
}

/// The game calls ChangeDisplaySettings
fn request_mode(width: u32, height: u32) {
    let mode = DEVMODEA {
        dmPelsWidth: width,
        dmPelsHeight: height,
        ..Default::default()
    };
    unsafe { screen::change_display_settings_a(&mode, 0) };
}

#[test]
fn device_for_the_whole_screen_is_recognized() {
    let no_window = null_mut();
    let window = || (300, 200);
    let mode = Some((1024, 768));
    for (asked, mode, expected) in [
        (fullscreen(1024, 768, no_window), None, Some((1024, 768))),
        (fullscreen(640, 480, no_window), mode, Some((640, 480))),
        (fullscreen(0, 0, no_window), mode, None),
        // A windowed device needs a display mode of the same size
        (windowed(1024, 768, no_window), mode, mode),
        (windowed(1024, 768, no_window), None, None),
        (windowed(800, 600, no_window), mode, None),
        // and without a size it is as large as its window
        (windowed(0, 0, no_window), mode, None),
        (
            windowed(0, 0, no_window),
            Some((300, 200)),
            Some((300, 200)),
        ),
    ] {
        let case = (asked.width, asked.height, asked.windowed, mode);
        assert_eq!(fullscreen_size(&asked, mode, window), expected, "{case:?}");
    }
}

#[test]
fn fullscreen_device_becomes_a_windowed_one() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let mut params = fullscreen(1024, 768, game.0);
    params.interval = INTERVAL_TWO;
    let device = d3d.create_device(game.0, &mut params).unwrap();
    let view = window::current().expect("no borderless window");

    let [got] = d3d.requests()[..] else {
        panic!("one device was needed")
    };
    assert_eq!((got.width, got.height), (1024, 768));
    assert_eq!((got.windowed, got.window), (1, view.canvas));
    // Neither of the two works in a window
    assert_eq!((got.refresh_rate, got.interval), (0, INTERVAL_ONE));

    // The game keeps the structure for the next Reset, so it must find its own values there, next
    // to those that Direct3D has filled in
    assert_eq!((params.windowed, params.window), (0, game.0));
    assert_eq!((params.refresh_rate, params.interval), (60, INTERVAL_TWO));
    assert_eq!(params.back_buffers, 1);
    assert_eq!(device.present(), view.canvas);
}

#[test]
fn regular_window_is_left_alone() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let mut params = windowed(800, 600, game.0);
    let device = d3d.create_device(game.0, &mut params).unwrap();

    assert!(window::current().is_none());
    let got = d3d.requests()[0];
    assert_eq!((got.width, got.height, got.window), (800, 600, game.0));
    for _ in 0..40 {
        assert!(device.present().is_null());
    }
    assert_eq!(device.set_cursor_position(10, 20), (10, 20));
}

/// The player has started the game in a window and has added our option
#[test]
fn window_gets_the_whole_screen_if_the_player_wants_that() {
    let _guard = exclusive();
    EXPAND_WINDOWS.store(true, Relaxed);
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let mut params = windowed(1024, 768, game.0);
    let device = d3d.create_device(game.0, &mut params).unwrap();
    let view = window::current().expect("no borderless window");
    assert_eq!((view.game, view.role), ((1024, 768), Role::Window));
    assert_eq!(d3d.requests()[0].window, view.canvas);
    assert_eq!((params.window, device.present()), (game.0, view.canvas));

    // Another size, and then the size of the window in the eyes of the game
    for size in [(1280, 720), (0, 0)] {
        device.reset(&mut windowed(size.0, size.1, game.0));
        assert_eq!(window::current().unwrap().game, (1280, 720));
        assert_eq!(device.present(), view.canvas);
    }

    // The game goes fullscreen and comes back
    device.reset(&mut fullscreen(800, 600, game.0));
    assert_eq!(window::current().unwrap().role, Role::Fullscreen);
    device.reset(&mut params);
    let now = window::current().unwrap();
    assert_eq!((now.game, now.role), ((1024, 768), Role::Window));
}

#[test]
fn only_one_window_gets_the_whole_screen() {
    let _guard = exclusive();
    EXPAND_WINDOWS.store(true, Relaxed);
    let (game, other, d3d) = (GameWindow::new(), GameWindow::new(), Direct3D::new());
    let create = |window: &GameWindow, size| {
        let device = d3d.create_device(window.0, &mut windowed(size, size, window.0));
        (device.unwrap(), window::current())
    };
    let (_tiny, view) = create(&game, 8);
    assert!(view.is_none());

    let (main, view) = create(&game, 0);
    let canvas = view.expect("no borderless window").canvas;
    let (_tiny, _) = create(&other, 8);
    let (second, view) = create(&other, 600);
    assert_eq!(view.unwrap().canvas, canvas);
    assert_eq!(main.present(), canvas);
    for _ in 0..40 {
        assert!(second.present().is_null());
    }

    // The screen is free again
    drop(main);
    for _ in 0..30 {
        second.present();
    }
    let view = window::current().unwrap();
    assert_eq!((view.root, view.game), (other.0, (600, 600)));
    assert_eq!(second.present(), view.canvas);
}

/// What the player of Virtools does: it switches the display mode and creates a windowed device
#[test]
fn windowed_device_of_the_requested_mode_covers_the_screen() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    request_mode(1024, 768);
    let mut params = windowed(1024, 768, game.0);
    let device = d3d.create_device(game.0, &mut params).unwrap();
    let view = window::current().expect("no borderless window");
    assert_eq!(d3d.requests()[0].window, view.canvas);
    assert_eq!(device.present(), view.canvas);

    // The same size again, then another mode
    device.reset(&mut params);
    assert_eq!(device.present(), view.canvas);
    request_mode(1280, 720);
    let mut params = windowed(1280, 720, game.0);
    device.reset(&mut params);
    assert_eq!(window::current().unwrap().game, (1280, 720));
    assert_eq!(device.present(), view.canvas);
}

/// The window is already as large as the monitor by the time of Reset, but the game does not know
#[test]
fn device_without_a_size_follows_the_requested_mode() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let (w, h) = window::client_size(game.0);
    request_mode(w as u32, h as u32);
    let device = d3d.create_device(game.0, &mut windowed(0, 0, game.0));
    let device = device.unwrap();
    assert_eq!(window::current().unwrap().game, (w, h));

    request_mode(1280, 720);
    device.reset(&mut windowed(0, 0, game.0));
    assert_eq!(window::current().unwrap().game, (1280, 720));
}

/// Games and their libraries create devices for their own needs: Art of Murder does it when the
/// menu gives way to the game itself. The picture used to go black at that moment.
#[test]
fn tiny_device_does_not_disturb_the_main_one() {
    let _guard = exclusive();
    let (game, other, d3d) = (GameWindow::new(), GameWindow::new(), Direct3D::new());
    request_mode(1024, 768);
    let mut params = windowed(1024, 768, game.0);
    let main = d3d.create_device(game.0, &mut params).unwrap();
    let view = window::current().expect("no borderless window");

    for (focus, window, size) in [
        (game.0, null_mut(), 8),
        (other.0, null_mut(), 8),
        (other.0, other.0, 0),
    ] {
        let mut params = windowed(size, size, window);
        let tiny = d3d.create_device(focus, &mut params).unwrap();
        let got = *d3d.requests().last().unwrap();
        assert_eq!((got.width, got.window), (size, window));

        let now = window::current().expect("the borderless window is gone");
        assert_eq!((now.root, now.canvas), (game.0, view.canvas));
        assert_eq!(main.present(), view.canvas);
        // The tiny device goes on by itself
        assert!(tiny.present().is_null());
        assert_eq!(tiny.set_cursor_position(5, 5), (5, 5));
        tiny.reset(&mut params);
        drop(tiny);
        assert_eq!(main.present(), view.canvas);
    }
}

#[test]
fn main_device_can_go_back_to_a_regular_window() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let mut params = fullscreen(1024, 768, game.0);
    let device = d3d.create_device(game.0, &mut params).unwrap();
    assert!(window::current().is_some());

    device.reset(&mut windowed(800, 600, game.0));
    assert!(window::current().is_none());
    assert_eq!(d3d.requests()[1].window, game.0);
    assert!(device.present().is_null());

    device.reset(&mut params);
    assert!(window::current().is_some());
}

#[test]
fn state_blocks_do_not_undo_anything() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let mut params = fullscreen(1024, 768, game.0);
    let device = d3d.create_device(game.0, &mut params).unwrap();
    device.record_state_block();
    let canvas = window::current().expect("no borderless window").canvas;
    assert_eq!(device.present(), canvas);
    device.reset(&mut params);
    assert_eq!(d3d.requests()[1].windowed, 1);
}

/// Direct3D resizes the window of a fullscreen device, but not that of a windowed one
#[test]
fn only_a_fullscreen_device_resizes_the_window() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let mut params = fullscreen(1024, 768, game.0);
    let device = d3d.create_device(game.0, &mut params).unwrap();
    let told = || game.received(WM_SIZE)[0].1;
    assert_eq!(told(), pack(1024, 768));
    device.reset(&mut fullscreen(1280, 720, game.0));
    assert_eq!(told(), pack(1280, 720));

    request_mode(800, 600);
    device.reset(&mut windowed(800, 600, game.0));
    assert_eq!(window::current().unwrap().game, (800, 600));
    assert_eq!(told(), pack(1280, 720));
}

/// Many games change the resolution by creating the device anew
#[test]
fn next_device_decides_what_becomes_of_the_window() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let mut params = fullscreen(1024, 768, game.0);
    let first = d3d.create_device(game.0, &mut params).unwrap();
    let canvas = window::current().unwrap().canvas;
    drop(first);
    assert!(window::current().is_some(), "too early to give up");

    let mut params = fullscreen(1280, 720, game.0);
    let second = d3d.create_device(game.0, &mut params).unwrap();
    assert_eq!(window::current().unwrap().canvas, canvas);
    assert_eq!(second.present(), canvas);
    drop(second);

    let mut params = windowed(800, 600, game.0);
    let third = d3d.create_device(game.0, &mut params).unwrap();
    assert!(window::current().is_none());
    assert!(third.present().is_null());
}

/// Windowed mode does not take every format of the back buffer
#[test]
fn refused_format_is_replaced_with_that_of_the_desktop() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    d3d.will_return(&[INVALID_CALL]);
    let mut params = fullscreen(1024, 768, game.0);
    let _device = d3d.create_device(game.0, &mut params).unwrap();

    let formats = d3d.requests().iter().map(|p| p.format).collect::<Vec<_>>();
    assert_eq!(formats, [X8R8G8B8, 0]);
    assert_eq!(params.format, X8R8G8B8);
    assert!(window::current().is_some());
}

/// A game in ugly fullscreen is better than a game that does not start
#[test]
fn real_fullscreen_is_the_last_resort() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    d3d.will_return(&[INVALID_CALL, INVALID_CALL]);
    let mut params = fullscreen(1024, 768, game.0);
    let device = d3d.create_device(game.0, &mut params).unwrap();
    let got = d3d.requests()[2];
    assert_eq!((got.windowed, got.window), (0, game.0));
    assert_eq!((got.refresh_rate, got.format), (60, X8R8G8B8));
    assert!(window::current().is_none());
    assert!(device.present().is_null());

    // The answer to the last attempt is the answer to the game
    d3d.will_return(&[INVALID_CALL; 3]);
    assert_eq!(device.reset(&mut params), INVALID_CALL);
}

#[test]
fn display_mode_can_be_requested_after_the_device() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let mut params = windowed(1024, 768, game.0);
    let device = d3d.create_device(game.0, &mut params).unwrap();
    assert!(window::current().is_none());

    request_mode(1024, 768);
    // Noticed within half a second
    for _ in 0..30 {
        device.present();
    }
    let view = window::current().expect("no borderless window");
    assert_eq!(device.present(), view.canvas);
}

/// A frame that was on its way to the window can land on the bars after they have been painted
#[test]
fn bars_are_black_even_if_a_frame_comes_late() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    // A square picture leaves bars on every monitor
    let mut params = fullscreen(600, 600, game.0);
    let device = d3d.create_device(game.0, &mut params).unwrap();
    let on_the_bar = unsafe {
        let dc = GetDC(game.0);
        let whole = RECT {
            right: 400,
            bottom: 400,
            ..Default::default()
        };
        FillRect(dc, &whole, GetStockObject(WHITE_BRUSH));
        assert_eq!(GetPixel(dc, 5, 5), 0xffffff);
        // One second
        for _ in 0..60 {
            device.present();
        }
        let color = GetPixel(dc, 5, 5);
        ReleaseDC(game.0, dc);
        color
    };
    assert_eq!(on_the_bar, 0);
}

#[test]
fn bars_that_the_game_draws_are_recognized() {
    let (hd, full_hd) = ((1280, 720), (1920, 1080));
    for ((x, y, w, h), game, expected) in [
        ((160, 0, 960, 720), hd, true),
        ((240, 0, 1440, 1080), full_hd, true),
        // 5:4
        ((285, 0, 1350, 1080), full_hd, true),
        // The size is rounded, and the bars differ by one pixel
        ((171, 0, 1024, 768), (1366, 768), true),
        ((106, 0, 1067, 800), (1280, 800), true),
        // No bars
        ((0, 0, 1280, 720), hd, false),
        // Something else at the left side only
        ((160, 0, 1120, 720), hd, false),
        // Above and below: the text of a dialogue may be there
        ((0, 90, 1280, 540), hd, false),
        // A playing field, a picture in the picture and a shadow
        ((400, 0, 480, 720), hd, false),
        ((160, 10, 960, 700), hd, false),
        ((0, 0, 512, 512), hd, false),
        ((u32::MAX, 0, 960, 720), hd, false),
    ] {
        let got = between_bars(viewport(x, y, w, h), game).map(edges);
        let area = (x as i32, 0, (x.wrapping_add(w)) as i32, h as i32);
        assert_eq!(got, expected.then_some(area), "{w}x{h} at ({x}, {y})");
    }
}

/// Art of Murder draws like this when its option "Save the aspect ratio" is on
#[test]
fn cursor_area_follows_what_the_game_draws() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let mut params = fullscreen(1280, 720, game.0);
    let device = d3d.create_device(game.0, &mut params).unwrap();
    let area_after = |viewports: &[(u32, u32, u32, u32)]| {
        for _ in 0..30 {
            viewports.iter().for_each(|&v| device.set_viewport(v));
            device.present();
        }
        edges(window::current().unwrap().area)
    };
    let (whole, middle) = ((0, 0, 1280, 720), (160, 0, 960, 720));
    assert_eq!(area_after(&[whole]), (0, 0, 1280, 720));
    // The bars are cleared first, and sprites come last
    assert_eq!(area_after(&[whole, middle, whole]), (160, 0, 1120, 720));
    // Nothing is known about frames without a viewport, so nothing changes
    assert_eq!(area_after(&[]), (160, 0, 1120, 720));
    assert_eq!(area_after(&[whole]), (0, 0, 1280, 720));

    // The option is turned off, and the game has another display mode
    assert_eq!(area_after(&[middle]), (160, 0, 1120, 720));
    params = fullscreen(1024, 768, game.0);
    assert_eq!(device.reset(&mut params), 0);
    assert_eq!(area_after(&[]), (0, 0, 1024, 768));
}

#[test]
fn hardware_cursor_is_put_where_the_game_wants_it() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let mut params = fullscreen(1024, 768, game.0);
    let device = d3d.create_device(game.0, &mut params).unwrap();
    let view = window::current().unwrap();

    // Somewhere else first, or the cursor may happen to be there already
    unsafe { screen::set_cursor_pos(700, 500) };
    let expected = view.to_screen(POINT { x: 100, y: 200 });
    let got = device.set_cursor_position(100, 200);
    assert_eq!(got, (expected.x, expected.y));
}
