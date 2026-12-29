//! What Direct3D and the game get to see when a device is created, reset and used.

use crate::clock::Clock;
use crate::com::Object;
use crate::d3d9::DEVICE_LOST;
use crate::d3d9::DO_NOT_WAIT;
use crate::d3d9::INTERVAL_DEFAULT;
use crate::d3d9::INTERVAL_FOUR;
use crate::d3d9::INTERVAL_IMMEDIATE;
use crate::d3d9::INTERVAL_ONE;
use crate::d3d9::INTERVAL_THREE;
use crate::d3d9::INTERVAL_TWO;
use crate::d3d9::INVALID_CALL;
use crate::d3d9::LOCKABLE_BACK_BUFFER;
use crate::d3d9::PresentParams;
use crate::d3d9::SWAP_EFFECT_DISCARD;
use crate::d3d9::device as methods;
use crate::device::CHECK_EVERY;
use crate::device::EXPAND_WINDOWS;
use crate::device::between_bars;
use crate::device::fullscreen_size;
use crate::screen;
use crate::tests::clock::PICTURE;
use crate::tests::clock::RATE;
use crate::tests::clock::WITHOUT_TICK;
use crate::tests::clock::clock;
use crate::tests::clock::every_picture;
use crate::tests::clock::time_of;
use crate::tests::fake_d3d;
use crate::tests::fake_d3d::Call;
use crate::tests::fake_d3d::Device;
use crate::tests::fake_d3d::Direct3D;
use crate::tests::fake_d3d::Frame;
use crate::tests::fake_d3d::Habit;
use crate::tests::fake_d3d::STILL_DRAWING;
use crate::tests::fake_d3d::STORY;
use crate::tests::fake_d3d::X8R8G8B8;
use crate::tests::fake_d3d::describe;
use crate::tests::fake_d3d::lock;
use crate::tests::fake_d3d::viewport;
use crate::tests::helpers::GameWindow;
use crate::tests::helpers::edges;
use crate::tests::helpers::exclusive;
use crate::tests::helpers::primary_monitor;
use crate::tests::helpers::set_clock;
use crate::tests::helpers::set_overlay_of_steam;
use crate::tests::helpers::window_rect;
use crate::tests::screen::sizes_of_the_screen;
use crate::window;
use crate::window::Role;
use crate::window::pack;
use std::ptr::null;
use std::ptr::null_mut;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::DEVMODEA;
use windows_sys::Win32::Graphics::Gdi::DM_DISPLAYFREQUENCY;
use windows_sys::Win32::Graphics::Gdi::DM_PELSHEIGHT;
use windows_sys::Win32::Graphics::Gdi::DM_PELSWIDTH;
use windows_sys::Win32::Graphics::Gdi::FillRect;
use windows_sys::Win32::Graphics::Gdi::GetDC;
use windows_sys::Win32::Graphics::Gdi::GetPixel;
use windows_sys::Win32::Graphics::Gdi::GetStockObject;
use windows_sys::Win32::Graphics::Gdi::ReleaseDC;
use windows_sys::Win32::Graphics::Gdi::WHITE_BRUSH;
use windows_sys::Win32::UI::WindowsAndMessaging::GWL_STYLE;
use windows_sys::Win32::UI::WindowsAndMessaging::GetClipCursor;
use windows_sys::Win32::UI::WindowsAndMessaging::GetDesktopWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowLongW;
use windows_sys::Win32::UI::WindowsAndMessaging::HWND_TOP;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows_sys::Win32::UI::WindowsAndMessaging::SWP_NOZORDER;
use windows_sys::Win32::UI::WindowsAndMessaging::SWP_SHOWWINDOW;
use windows_sys::Win32::UI::WindowsAndMessaging::SetWindowPos;
use windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_DISPLAYCHANGE;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_SIZE;
use windows_sys::Win32::UI::WindowsAndMessaging::WS_VISIBLE;

const R5G6B5: u32 = 23;
const D24S8: u32 = 75;
const SWAP_EFFECT_COPY: u32 = 3;

/// A frame of a device that is left alone
const AS_IT_IS: Frame = Frame {
    window: null_mut(),
    place: None,
};

/// A frame of a device that covers the monitor, while another one has the screen. Direct3D stretches the
/// whole back buffer over the window.
fn in_its_window() -> Frame {
    let (width, height) = desktop();
    Frame {
        window: null_mut(),
        place: Some((0, 0, width, height)),
    }
}

/// A frame that gets into its place in the borderless window. A game in the resolution of the monitor
/// does not need another back buffer, and tests do not know how large the monitor is.
fn borderless() -> Frame {
    let view = window::current().expect("no borderless window");
    if view.stretched {
        return Frame {
            window: view.window(),
            place: None,
        };
    }
    Frame {
        window: null_mut(),
        place: Some(edges(view.picture_in_window())),
    }
}

pub fn windowed(width: u32, height: u32, window: HWND) -> PresentParams {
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
        depth_stencil_format: D24S8,
        flags: 0,
        refresh_rate: 0,
        interval: INTERVAL_ONE,
    }
}

pub fn fullscreen(width: u32, height: u32, window: HWND) -> PresentParams {
    PresentParams {
        windowed: 0,
        refresh_rate: RATE,
        ..windowed(width, height, window)
    }
}

/// The game calls ChangeDisplaySettings
pub fn request_mode(width: u32, height: u32) {
    request_mode_at(width, height, 0);
}

/// The same with a refresh rate. Zero stands for whatever Windows likes best.
pub fn request_mode_at(width: u32, height: u32, rate: u32) {
    let mode = DEVMODEA {
        dmFields: DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY,
        dmPelsWidth: width,
        dmPelsHeight: height,
        dmDisplayFrequency: rate,
        ..Default::default()
    };
    unsafe { screen::change_display_settings_a(&mode, 0) };
}

/// Whatever the game asks Windows or Direct3D about its screen, the answer is this one
#[track_caller]
fn expect_screen(d3d: &Direct3D, device: Option<&Device>, expected: (i32, i32)) {
    for (function, size) in sizes_of_the_screen() {
        assert_eq!(size, expected, "{function}");
    }
    let expected = (expected.0 as u32, expected.1 as u32);
    assert_eq!(d3d.display_mode(), expected, "GetAdapterDisplayMode");
    if let Some(device) = device {
        assert_eq!(device.display_modes(), [expected; 2], "GetDisplayMode");
    }
}

/// The size of the monitor that all of this happens on
fn desktop() -> (i32, i32) {
    let monitor = primary_monitor().1;
    (monitor.right, monitor.bottom)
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
        (fullscreen(1024, 0, no_window), mode, None),
        (fullscreen(0, 768, no_window), mode, None),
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
    let mut params = fullscreen(800, 600, game.0);
    params.interval = INTERVAL_TWO;
    let device = d3d.create_device(game.0, &mut params).unwrap();
    let view = window::current().expect("no borderless window");

    let [got] = d3d.requests()[..] else {
        panic!("one device was needed")
    };
    let (width, height) = view.monitor_size();
    assert_eq!((got.width, got.height), (width as u32, height as u32));
    assert_eq!((got.windowed, got.window), (1, game.0));
    // Neither of the two works in a window
    assert_eq!((got.refresh_rate, got.interval), (0, INTERVAL_ONE));

    // The game keeps the structure for the next Reset, so it must find its own values there, next
    // to those that Direct3D has filled in
    assert_eq!((params.width, params.height), (800, 600));
    assert_eq!((params.windowed, params.window), (0, game.0));
    let kept = (params.refresh_rate, params.interval);
    assert_eq!(kept, (RATE, INTERVAL_TWO));
    assert_eq!((params.format, params.auto_depth_stencil), (X8R8G8B8, 1));
    assert_eq!(params.back_buffers, 1);
    assert_eq!(device.present(), borderless());
}

/// A frame that has to wait for the monitor is late. So the frame goes first, and the game waits.
#[test]
fn game_waits_after_the_frame() {
    let _guard = exclusive();
    let game = GameWindow::new();
    // It goes on all the time, so the game has to wait for every single one
    let clock = Clock {
        period: Duration::ZERO,
        ..clock(fake_d3d::wait)
    };
    let order = |d3d: &Direct3D| {
        d3d.calls(|_, call| match call {
            Call::Present(_) => Some("frame"),
            Call::Wait => Some("wait"),
            _ => None,
        })
    };
    for (known, interval, expected, pictures) in [
        (clock, INTERVAL_DEFAULT, INTERVAL_IMMEDIATE, 1),
        (clock, INTERVAL_ONE, INTERVAL_IMMEDIATE, 1),
        (clock, INTERVAL_TWO, INTERVAL_IMMEDIATE, 2),
        // It does not want to wait
        (clock, INTERVAL_IMMEDIATE, INTERVAL_IMMEDIATE, 0),
        // Direct3D has to do it as well as it can
        (WITHOUT_TICK, INTERVAL_DEFAULT, INTERVAL_DEFAULT, 0),
        (WITHOUT_TICK, INTERVAL_ONE, INTERVAL_ONE, 0),
    ] {
        let case = (known.tick.is_some(), interval);
        let expected_order = |frames| {
            let mut frame = vec!["frame"];
            frame.resize(1 + pictures, "wait");
            frame.repeat(frames)
        };
        set_clock(known);
        let d3d = Direct3D::new();
        let mut params = fullscreen(800, 600, game.0);
        (params.interval, params.refresh_rate) = (interval, 0);
        let device = d3d.create_device(game.0, &mut params).unwrap();
        device.present();
        device.present_by_chain();
        assert_eq!(order(&d3d), expected_order(2), "{case:?}");

        params.width = 640;
        assert_eq!(device.reset(&mut params), 0);
        device.present();
        assert_eq!(order(&d3d), expected_order(3), "{case:?} after a reset");
        assert_eq!(params.interval, interval);
        let intervals = d3d
            .requests()
            .iter()
            .map(|got| got.interval)
            .collect::<Vec<_>>();
        assert_eq!(intervals, [expected; 2], "{case:?}");
    }

    // A window that is left alone waits as it wants
    set_clock(clock);
    let d3d = Direct3D::new();
    let device = d3d.create_device(game.0, &mut windowed(300, 200, game.0));
    device.unwrap().present();
    assert_eq!(d3d.requests()[0].interval, INTERVAL_ONE);
    assert_eq!(order(&d3d), ["frame"]);
}

/// There is nothing to stretch, and the game draws right into the real back buffer
#[test]
fn game_in_the_resolution_of_the_monitor_has_the_real_back_buffer() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let (_, monitor) = primary_monitor();
    let (w, h) = (monitor.right as u32, monitor.bottom as u32);
    let device = d3d.create_device(game.0, &mut fullscreen(w, h, game.0));
    let device = device.unwrap();
    let got = d3d.requests()[0];
    assert_eq!((got.width, got.height, got.format), (w, h, X8R8G8B8));
    assert_eq!(targets_created(&d3d), []);
    let shown = Frame {
        window: game.0,
        place: None,
    };
    assert_eq!(device.present(), shown);

    // The next mode may be another one
    device.reset(&mut fullscreen(600, 600, game.0));
    assert_eq!(targets_created(&d3d), [(0, 0)]);
    assert_eq!(device.present(), borderless());
    assert_eq!(device.release(), (0, 0));
}

fn devices_released(d3d: &Direct3D) -> usize {
    let released = |call| matches!(call, Call::ReleaseDevice(0)).then_some(());
    d3d.calls(|_, call| released(call)).len()
}

/// The render targets that the DLL has created, with the number of samples and whether they can be
/// locked
fn targets_created(d3d: &Direct3D) -> Vec<(u32, i32)> {
    d3d.calls(|_, call| match call {
        Call::CreateRenderTarget(samples, lockable) => Some((samples, lockable)),
        _ => None,
    })
}

/// What has been copied from one surface to another, as (from, to)
fn copies(d3d: &Direct3D) -> Vec<(Object, Object)> {
    d3d.calls(|_, call| match call {
        Call::StretchRect(from, to, _) => Some((from, to)),
        _ => None,
    })
}

#[test]
fn game_finds_the_back_buffer_that_it_has_asked_for() {
    for windows in [false, true] {
        let _guard = exclusive();
        let (game, d3d) = (GameWindow::new(), Direct3D::new());
        if windows {
            d3d.is_that_of_windows();
        }
        let mut params = fullscreen(800, 600, game.0);
        params.format = R5G6B5;
        params.flags = LOCKABLE_BACK_BUFFER;
        params.back_buffers = 2;
        (params.multisample_quality, params.swap_effect) = (1, SWAP_EFFECT_COPY);
        let device = d3d.create_device(game.0, &mut params).unwrap();

        let back_buffer = device.back_buffer(0).unwrap();
        assert_eq!(describe(back_buffer), ((800, 600), R5G6B5, 0));
        assert_eq!(targets_created(&d3d), [(0, 1)]);
        assert_eq!(device.back_buffer(1), Ok(back_buffer));
        assert_eq!(device.back_buffer(2), Err(INVALID_CALL));
        assert_eq!(device.back_buffer_of_chain(), back_buffer);

        // As after a real CreateDevice, the game can begin to draw right away
        let ([target, ..], depth, viewport, scissor) = device.state();
        assert_eq!(target, back_buffer);
        assert_eq!(describe(depth), ((800, 600), D24S8, 0));
        assert_eq!((viewport, scissor), ([0, 0, 800, 600], (0, 0, 800, 600)));
        assert!(device.has_depth_test());
        // There may be anything in the memory of a new surface
        let cleared = d3d.calls(|_, call| match call {
            Call::Clear(target) => Some(target),
            _ => None,
        });
        assert_eq!(cleared, [back_buffer]);

        // The real one does not need any of this
        let got = d3d.requests()[0];
        assert_eq!((got.format, got.auto_depth_stencil, got.flags), (0, 0, 0));
        let expected = (0, SWAP_EFFECT_DISCARD);
        assert_eq!((got.multisample_quality, got.swap_effect), expected);

        // Another one after a reset. A windowed device may leave the format to Direct3D.
        request_mode(640, 480);
        params = windowed(640, 480, game.0);
        params.format = 0;
        assert_eq!(device.reset(&mut params), 0);
        let back_buffer = device.back_buffer(0).unwrap();
        assert_eq!(describe(back_buffer), ((640, 480), X8R8G8B8, 0));
        assert_eq!(targets_created(&d3d), [(0, 1), (0, 0)]);
        assert_eq!(device.back_buffer_of_chain(), back_buffer);
    }
}

/// The swap chain knows even more than the structure that the game has passed: the window, for one
#[test]
fn swap_chain_tells_what_the_game_has_asked_for() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let mut params = fullscreen(800, 600, null_mut());
    params.multisample = 4;
    let device = d3d.create_device(game.0, &mut params).unwrap();
    let (w, h) = desktop();
    for (width, height) in [(800, 600), (w as u32, h as u32)] {
        // A game in the resolution of the monitor has the real back buffer
        params = fullscreen(width, height, null_mut());
        params.back_buffers = 2;
        params.multisample = 4;
        assert_eq!(device.reset(&mut params), 0);
        let got = device.parameters_of_chain();
        assert_eq!((got.width, got.height), (width, height));
        assert_eq!((got.windowed, got.window), (0, game.0));
        assert_eq!((got.format, got.multisample), (X8R8G8B8, 4));
        assert_eq!((got.back_buffers, got.refresh_rate), (2, RATE));
        assert_eq!((got.auto_depth_stencil, got.swap_effect), (1, 1));
    }

    // Direct3D fills in what a windowed device has left out
    request_mode(640, 480);
    params = windowed(640, 480, null_mut());
    params.format = 0;
    assert_eq!(device.reset(&mut params), 0);
    assert_eq!((params.format, params.back_buffers), (X8R8G8B8, 1));
    let got = device.parameters_of_chain();
    assert_eq!((got.width, got.height), (640, 480));
    assert_eq!((got.windowed, got.window), (1, game.0));
    assert_eq!((got.format, got.back_buffers), (X8R8G8B8, 1));
}

/// Direct3D changes the display mode for a fullscreen device. Many games ask for the mode afterwards,
/// to know where the middle of the screen is or how fast the mouse should be.
#[test]
fn fullscreen_device_brings_its_display_mode_along() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let told = || {
        let messages = game.received(WM_DISPLAYCHANGE);
        messages.iter().rev().map(|m| m.1).collect::<Vec<_>>()
    };
    let desktop = desktop();
    expect_screen(&d3d, None, desktop);

    let mut params = fullscreen(800, 600, game.0);
    let device = d3d.create_device(game.0, &mut params).unwrap();
    expect_screen(&d3d, Some(&device), (800, 600));
    // The second time nothing changes, and nobody hears of it
    for _ in 0..2 {
        device.reset(&mut fullscreen(640, 480, game.0));
        expect_screen(&d3d, Some(&device), (640, 480));
    }
    // In a window, and then fullscreen again
    device.reset(&mut windowed(300, 200, game.0));
    expect_screen(&d3d, Some(&device), desktop);
    device.reset(&mut params);
    expect_screen(&d3d, Some(&device), (800, 600));

    // Another device next to it has nothing to do with the screen
    let tiny = d3d.create_device(game.0, &mut windowed(8, 8, null_mut()));
    expect_screen(&d3d, Some(&device), (800, 600));
    drop(tiny);
    expect_screen(&d3d, Some(&device), (800, 600));

    // The mode ends together with the device
    drop(device);
    expect_screen(&d3d, None, desktop);
    let modes = [(800, 600), (640, 480), desktop, (800, 600), desktop];
    assert_eq!(told(), modes.map(|(w, h)| pack(w, h)));
}

/// The mode belongs to a fullscreen device, and there is none any more
#[test]
fn display_mode_does_not_outlive_the_device() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let create = || {
        let device = d3d.create_device(game.0, &mut fullscreen(800, 600, game.0));
        expect_screen(&d3d, device.as_ref().ok(), (800, 600));
        device.unwrap()
    };
    // The window has become a regular one before Direct3D has refused the rest
    for (mut params, refusals) in [
        (windowed(300, 200, game.0), 1),
        (fullscreen(640, 480, game.0), 4),
    ] {
        let device = create();
        d3d.will_return(&vec![INVALID_CALL; refusals]);
        assert_eq!(device.reset(&mut params), INVALID_CALL);
        expect_screen(&d3d, None, desktop());
    }

    // An overlay holds the device, too, until it sees that the game is done
    d3d.will_refuse(methods::create_render_target::INDEX);
    d3d.will_meet_an_overlay(Habit::LooksAfter);
    let device = create();
    device.present();
    assert_eq!(device.release(), (0, 0));
    expect_screen(&d3d, None, desktop());
}

/// A device in the resolution of the monitor has nothing to change
#[test]
fn mode_of_the_monitor_is_not_worth_a_message() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let (w, h) = desktop();
    let mut params = fullscreen(w as u32, h as u32, game.0);
    let device = d3d.create_device(game.0, &mut params).unwrap();
    expect_screen(&d3d, Some(&device), (w, h));
    drop(device);
    assert_eq!(game.received(WM_DISPLAYCHANGE), []);
}

/// Games take a picture of their screen for a saved game, for example. The surface for it is as large
/// as the display mode.
#[test]
fn game_can_take_a_picture_of_its_screen() {
    let _guard = exclusive();
    let game = GameWindow::new();
    let (w, h) = desktop();
    for (windows, samples, format) in [
        (true, 0, X8R8G8B8),
        (false, 0, X8R8G8B8),
        (false, 4, X8R8G8B8),
        (false, 0, R5G6B5),
    ] {
        let d3d = Direct3D::new();
        if windows {
            d3d.is_that_of_windows();
        }
        let mut params = fullscreen(800, 600, game.0);
        (params.multisample, params.format) = (samples, format);
        let device = d3d.create_device(game.0, &mut params).unwrap();
        device.present();
        for by_chain in [false, true] {
            let copied = copies(&d3d).len();
            let pictures = || {
                d3d.calls(|_, call| match call {
                    Call::GetRenderTargetData(from) => Some(from),
                    _ => None,
                })
            };
            let before = pictures().len();
            assert_eq!(device.take_a_picture((800, 600), by_chain), 0);
            let [(frame, converted)] = copies(&d3d)[copied..] else {
                panic!("one copy was expected")
            };
            assert_eq!(describe(frame), ((800, 600), format, 0));
            assert_eq!(pictures()[before..], [converted]);

            // Neither the size of the game nor that of the monitor
            let result = device.take_a_picture((640, 480), by_chain);
            assert_eq!(result, INVALID_CALL);
            // The whole monitor is something for Direct3D itself
            assert_eq!(device.take_a_picture((w as u32, h as u32), by_chain), 0);
            assert_eq!(pictures().len(), before + 1);
        }
        assert_eq!(device.release(), (0, 0));
    }
}

/// Most games go on from where they were before `Present`
#[test]
fn frame_is_copied_and_the_game_does_not_notice() {
    let _guard = exclusive();
    for auto_depth_stencil in [1, 0] {
        let (game, d3d) = (GameWindow::new(), Direct3D::new());
        let mut params = PresentParams {
            auto_depth_stencil,
            ..fullscreen(600, 600, game.0)
        };
        let device = d3d.create_device(game.0, &mut params).unwrap();
        assert_eq!(device.has_depth_test(), auto_depth_stencil == 1);
        for _ in 0..2 {
            device.set_viewport((10, 20, 30, 40));
            device.set_scissor((5, 6, 70, 80));
            let before = device.state();
            assert_eq!((before.2, before.3), ([10, 20, 30, 40], (5, 6, 70, 80)));
            assert_eq!(before.1.is_null(), auto_depth_stencil == 0);

            let copied = copies(&d3d).len();
            assert_eq!(device.present(), borderless());
            assert_eq!(device.state(), before);
            let [(from, _)] = copies(&d3d)[copied..] else {
                panic!("one copy was expected")
            };
            assert_eq!(Ok(from), device.back_buffer(0));

            assert_eq!(device.present_by_chain(), borderless());
            assert_eq!(device.state(), before);
            // Next time there is one more target. It is not for overlays, either.
            device.add_render_target();
        }
    }
}

#[test]
fn multisampled_frame_is_copied_in_two_steps() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let mut params = fullscreen(800, 600, game.0);
    params.multisample = 4;
    let device = d3d.create_device(game.0, &mut params).unwrap();
    let back_buffer = device.back_buffer(0).unwrap();
    assert_eq!(describe(back_buffer), ((800, 600), X8R8G8B8, 4));
    assert_eq!(describe(device.state().1), ((800, 600), D24S8, 4));
    assert_eq!(targets_created(&d3d), [(4, 0), (0, 0)]);
    assert_eq!(d3d.requests()[0].multisample, 0);

    let copied = copies(&d3d).len();
    assert_eq!(device.present(), borderless());
    let [(first, between), (second, real)] = copies(&d3d)[copied..] else {
        panic!("two copies were expected")
    };
    assert_eq!((first, second), (back_buffer, between));
    assert_eq!(describe(between), ((800, 600), X8R8G8B8, 0));
    assert_eq!(describe(real).2, 0);
}

/// Our own surfaces hold the device, too, but the game must not notice that either
#[test]
fn device_ends_when_the_game_gives_it_back() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let mut params = fullscreen(800, 600, game.0);
    params.multisample = 4;
    let device = d3d.create_device(game.0, &mut params).unwrap();
    device.present();
    assert_eq!(device.reset(&mut params), 0);
    device.present();
    assert_eq!(device.release(), (0, 0));

    // The same after a change to a regular window
    let device = d3d.create_device(game.0, &mut params).unwrap();
    assert_eq!(device.reset(&mut windowed(300, 200, game.0)), 0);
    assert_eq!(device.present(), AS_IT_IS);
    assert_eq!(device.release(), (0, 0));
}

/// Runs a test with everybody who may count the references to a device: Direct3D of Windows and that
/// of Wine, each of them without an overlay and with one of every kind
fn in_any_company(test: impl Fn(&Direct3D, Option<Habit>)) {
    let _guard = exclusive();
    for windows in [false, true] {
        for overlay in [
            None,
            Some(Habit::CountsBefore),
            Some(Habit::LooksAfter),
            Some(Habit::CountsAfter),
        ] {
            let d3d = Direct3D::new();
            if windows {
                d3d.is_that_of_windows();
            }
            if let Some(habit) = overlay {
                d3d.will_meet_an_overlay(habit);
            }
            *lock(&STORY) = format!("the overlay {overlay:?}, windows: {windows}");
            test(&d3d, overlay);
        }
    }
    lock(&STORY).clear();
}

/// The game gets many things from the device and gives them back, and the DLL must not mistake that
/// for the end of the device. It once kept an account of the references that did not belong to the
/// game, and the overlay of Steam made it wrong: it takes one by way of the vtable, to see how many
/// there are, but gives it back in another way.
#[test]
fn device_stays_until_the_game_is_done() {
    in_any_company(|d3d, overlay| {
        let game = GameWindow::new();
        let mut params = fullscreen(800, 600, game.0);
        let device = d3d.create_device(game.0, &mut params).unwrap();
        for _ in 0..3 {
            for _ in 0..10 {
                device.look_at_surfaces();
            }
            let back_buffer = device.back_buffer(0).unwrap();
            assert_eq!(describe(back_buffer).0, (800, 600), "{overlay:?}");
            assert_eq!(device.present(), borderless());
            assert_eq!(device.reset(&mut params), 0);
            let got = *d3d.requests().last().unwrap();
            assert_eq!((got.width as i32, got.height as i32), desktop());
        }
        assert_eq!(device.release(), (0, 0));
    });
}

/// Overlays create objects, too, and give them back as soon as nobody else holds the device. Our own
/// surfaces must not be in the way of that, but have to go before the device does. The stand-in for
/// Direct3D looks after that.
#[test]
fn overlay_can_see_that_the_game_is_done() {
    // From a regular window to a borderless one and back, and the end can come at any time
    let sizes: &[&[(u32, u32)]] = &[&[(800, 600)], &[(300, 200), (800, 600)], &[(800, 600); 2]];
    in_any_company(|d3d, overlay| {
        let game = GameWindow::new();
        for sizes in sizes {
            if let Some(habit) = overlay {
                d3d.will_meet_an_overlay(habit);
            }
            let device = d3d.create_device(game.0, &mut windowed(300, 200, game.0));
            let device = device.unwrap();
            device.present();
            for &(w, h) in *sizes {
                assert_eq!(device.reset(&mut fullscreen(w, h, game.0)), 0);
                device.present();
                device.present();
            }
            assert_eq!(device.release(), (0, 0), "{overlay:?}");
            expect_screen(d3d, None, desktop());
        }
    });
}

/// Nobody has seen a device without a swap chain yet, but that is no reason to crash
#[test]
fn device_can_do_without_a_swap_chain() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    d3d.will_refuse(methods::get_swap_chain::INDEX);
    let mut params = fullscreen(800, 600, game.0);
    let device = d3d.create_device(game.0, &mut params).unwrap();
    assert_eq!(device.reset(&mut params), 0);
    assert_eq!(device.present(), borderless());
    assert_eq!(device.release(), (0, 0));
}

/// Some overlays never give anything back, and the device does not end. The next one has to get along
/// with that.
#[test]
fn next_device_takes_over_from_one_that_stays() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let mut params = fullscreen(800, 600, game.0);
    for _ in 0..3 {
        d3d.will_meet_an_overlay(Habit::Careless);
        let device = d3d.create_device(game.0, &mut params).unwrap();
        assert_eq!(device.present(), borderless());
        assert_eq!(device.reset(&mut params), 0);
        assert_eq!(device.present(), borderless());
        let left = Habit::Careless.references();
        assert_eq!(device.release(), (left, left));
    }
}

/// Many games load textures on another thread while a frame is on its way to the monitor. These belong
/// to the game, and must not be mistaken for something of an overlay: the device would end too early.
#[test]
fn objects_of_other_threads_belong_to_the_game() {
    in_any_company(|d3d, overlay| {
        let game = GameWindow::new();
        d3d.will_load_on_another_thread();
        let mut params = fullscreen(800, 600, game.0);
        let device = d3d.create_device(game.0, &mut params).unwrap();
        assert_eq!(device.count_references(), (2, 1));
        // The game sees the overlay as well, as it would without this DLL
        let others = 1 + overlay.map_or(0, Habit::references);
        for frame in 1..=5 {
            device.present();
            let all = others + frame;
            assert_eq!(device.count_references(), (all + 1, all));
        }
        assert_eq!(d3d.unload(), 5);
        assert_eq!(device.count_references(), (others + 1, others));
        let back_buffer = device.back_buffer(0).unwrap();
        assert_eq!(describe(back_buffer).0, (800, 600));

        // The last object of the game may go after the device
        d3d.will_load_on_another_thread();
        device.present();
        assert_eq!(device.release(), (others, others));
        assert_eq!((devices_released(d3d), d3d.unload()), (0, 1));
        assert_eq!(devices_released(d3d), 1);
    });
}

/// Direct3D of Windows brings back its own methods whenever a state block is recorded
#[test]
fn state_blocks_do_not_undo_anything() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let mut params = fullscreen(800, 600, game.0);
    let device = d3d.create_device(game.0, &mut params).unwrap();
    let back_buffer = device.back_buffer(0);
    device.record_state_block();
    assert_eq!(device.back_buffer(0), back_buffer);
    assert_eq!(device.present(), borderless());
    assert_eq!(device.reset(&mut params), 0);
    assert_eq!(device.release(), (0, 0));
}

/// Not every device can do that. Then Direct3D itself stretches the frames, as large as they are.
#[test]
fn canvas_is_there_if_the_game_cannot_have_its_own_back_buffer() {
    let _guard = exclusive();
    for refused in [
        methods::create_render_target::INDEX,
        methods::stretch_rect::INDEX,
    ] {
        let (game, d3d) = (GameWindow::new(), Direct3D::new());
        d3d.will_refuse(refused);
        let mut params = fullscreen(600, 600, game.0);
        let device = d3d.create_device(game.0, &mut params).unwrap();
        let canvas = window::current().unwrap().canvas;
        assert!(!canvas.is_null());

        let [_, got] = d3d.requests()[..] else {
            panic!("the second attempt was expected to work")
        };
        assert_eq!(devices_released(&d3d), 1, "the first attempt");
        assert_eq!((got.width, got.format), (600, X8R8G8B8));
        assert_eq!((got.window, got.auto_depth_stencil), (canvas, 1));
        assert_eq!(params.window, game.0);
        let shown = Frame {
            window: canvas,
            place: None,
        };
        assert_eq!(device.present(), shown);
        assert_eq!(device.reset(&mut params), 0);
        assert_eq!(device.present(), shown);
        assert_eq!(device.release(), (0, 0));
    }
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
    for _ in 0..CHECK_EVERY {
        assert_eq!(device.present(), AS_IT_IS);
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
    assert_eq!(d3d.requests()[0].window, view.window());
    assert_eq!((params.window, device.present()), (game.0, borderless()));

    // Another size, and then the size of the window in the eyes of the game
    for size in [(1280, 720), (0, 0)] {
        device.reset(&mut windowed(size.0, size.1, game.0));
        assert_eq!(window::current().unwrap().game, (1280, 720));
        assert_eq!(device.present(), borderless());
    }

    // The game goes fullscreen and comes back
    device.reset(&mut fullscreen(800, 600, game.0));
    assert_eq!(window::current().unwrap().role, Role::Fullscreen);
    device.reset(&mut params);
    let now = window::current().unwrap();
    assert_eq!((now.game, now.role), ((1024, 768), Role::Window));
}

/// What a game or a library needs for itself is hardly ever as large as a picture
#[test]
fn tiny_window_does_not_get_the_whole_screen() {
    let _guard = exclusive();
    EXPAND_WINDOWS.store(true, Relaxed);
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    for (w, h, expected) in [(319, 600, false), (600, 199, false), (320, 200, true)] {
        let device = d3d.create_device(game.0, &mut windowed(w, h, game.0));
        assert_eq!(window::current().is_some(), expected, "{w}x{h}");
        drop(device);
    }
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
    assert_eq!(view.expect("no borderless window").root, game.0);
    let (_tiny, _) = create(&other, 8);
    let (second, view) = create(&other, 600);
    assert_eq!(view.unwrap().root, game.0);
    assert_eq!(main.present(), borderless());
    for _ in 0..CHECK_EVERY {
        assert_eq!(second.present(), AS_IT_IS);
    }

    // The screen is free again
    drop(main);
    for _ in 0..CHECK_EVERY {
        second.present();
    }
    let view = window::current().unwrap();
    assert_eq!((view.root, view.game), (other.0, (600, 600)));
    assert_eq!(second.present(), borderless());
}

/// A library that plays a video does that with a device of its own, which can look just like the main
/// one. When the video is over, the game goes on with its first device.
#[test]
fn device_gets_the_screen_back() {
    let _guard = exclusive();
    // The main device covers the monitor because of the display mode, or because it is a fullscreen one.
    // The other one is as large as the mode, or it brings its own along.
    for (by_mode, size) in [(true, (800, 600)), (false, (640, 480))] {
        let kind = if by_mode { windowed } else { fullscreen };
        let (game, d3d) = (GameWindow::new(), Direct3D::new());
        game.show();
        if by_mode {
            request_mode(800, 600);
        }
        let mut params = kind(800, 600, game.0);
        let main = d3d.create_device(game.0, &mut params).unwrap();
        let expected = borderless();
        for is_child in [true, false] {
            for end in [End::OfDevice, End::OfWindow, End::Hidden] {
                let case = format!("{by_mode} {is_child} {end:?}");
                let screen = if is_child {
                    GameWindow::child_of(&game)
                } else {
                    GameWindow::new()
                };
                screen.show();
                let mut params = kind(size.0, size.1, screen.0);
                let video = d3d.create_device(game.0, &mut params).unwrap();
                assert_eq!(video.present(), borderless(), "{case}");
                // Nobody can see it, but the game may go on with its main device
                assert_eq!(main.present(), in_its_window(), "{case}");
                let view = window::current().unwrap();
                assert_eq!((view.target, view.game), (screen.0, signed(size)), "{case}");

                match end {
                    End::OfDevice => drop(video),
                    End::OfWindow => drop(screen),
                    End::Hidden => _ = unsafe { ShowWindow(screen.0, SW_HIDE) },
                }
                // From the next frame on, or earlier
                assert_eq!(main.present(), expected, "{case}");
                let view = window::current().unwrap();
                assert_eq!((view.target, view.game), (game.0, (800, 600)), "{case}");
                expect_screen(&d3d, Some(&main), (800, 600));
            }
        }
        assert_eq!(main.release(), (0, 0));
    }
}

fn signed((width, height): (u32, u32)) -> (i32, i32) {
    (width as i32, height as i32)
}

/// What happens to a device that plays a video, or to its window
#[derive(Debug)]
enum End {
    OfDevice,
    OfWindow,
    Hidden,
}

/// The library keeps everything for the next video, and only hides its window
#[test]
fn screen_goes_to_the_window_in_front() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    game.show();
    let mut params = fullscreen(800, 600, game.0);
    let main = d3d.create_device(game.0, &mut params).unwrap();
    for screen in [GameWindow::child_of(&game), GameWindow::new()] {
        let mut params = fullscreen(800, 600, screen.0);
        let video = d3d.create_device(game.0, &mut params).unwrap();
        for _ in 0..3 {
            unsafe { ShowWindow(screen.0, SW_HIDE) };
            assert_eq!(main.present(), borderless());
            assert_eq!(video.present(), in_its_window());
            unsafe { SetWindowPos(screen.0, HWND_TOP, 0, 0, 0, 0, SWP_SHOWWINDOW) };
            assert_eq!(video.present(), borderless());
            assert_eq!(main.present(), in_its_window());
            assert_eq!(window::current().unwrap().target, screen.0);
        }
        // The display mode has been the same all the time
        assert_eq!(game.received(WM_DISPLAYCHANGE).len(), 1);
    }
}

/// The library of the video still has its device, but it is not going to show anything
#[test]
fn display_mode_of_a_hidden_window_does_not_count() {
    let _guard = exclusive();
    let (game, screen, d3d) = (GameWindow::new(), GameWindow::new(), Direct3D::new());
    let mut params = fullscreen(800, 600, screen.0);
    let video = d3d.create_device(screen.0, &mut params).unwrap();
    unsafe { ShowWindow(screen.0, SW_HIDE) };
    let mut params = fullscreen(640, 480, game.0);
    let main = d3d.create_device(game.0, &mut params).unwrap();
    expect_screen(&d3d, Some(&main), (640, 480));
    assert_eq!(main.reset(&mut windowed(640, 480, game.0)), 0);
    expect_screen(&d3d, Some(&main), desktop());
    assert_eq!(video.release(), (0, 0));
}

/// The two of them take turns, so it is always the same one that shows an even frame
#[test]
fn every_device_is_looked_after_from_time_to_time() {
    let _guard = exclusive();
    let (game, other, d3d) = (GameWindow::new(), GameWindow::new(), Direct3D::new());
    let mut params = windowed(300, 200, other.0);
    let second = d3d.create_device(other.0, &mut params).unwrap();
    for (width, height) in [(800, 600), (640, 480)] {
        let mut params = windowed(width, height, game.0);
        let main = d3d.create_device(game.0, &mut params).unwrap();
        request_mode(width, height);
        for _ in 0..CHECK_EVERY {
            main.present();
            second.present();
        }
        assert_eq!(main.present(), borderless());
        // The next time they do it the other way around
    }
}

/// A fullscreen device shows its window when it gets the screen for the first time. Later the game may
/// have reasons to hide it.
#[test]
fn hidden_window_does_not_get_the_screen_back() {
    let _guard = exclusive();
    let (game, screen, d3d) = (GameWindow::new(), GameWindow::new(), Direct3D::new());
    let mut params = fullscreen(800, 600, game.0);
    let main = d3d.create_device(game.0, &mut params).unwrap();
    let mut params = fullscreen(800, 600, screen.0);
    let video = d3d.create_device(screen.0, &mut params).unwrap();
    unsafe { ShowWindow(game.0, SW_HIDE) };
    drop(video);
    assert_eq!(main.present(), in_its_window());
    assert!(!window::is_visible(game.0));
    game.show();
    assert_eq!(main.present(), borderless());
}

/// The window of the new device was already prepared when Direct3D refused
#[test]
fn device_that_never_comes_does_not_take_the_screen() {
    let _guard = exclusive();
    let (game, other, d3d) = (GameWindow::new(), GameWindow::new(), Direct3D::new());
    let mut params = fullscreen(800, 600, game.0);
    let main = d3d.create_device(game.0, &mut params).unwrap();
    let expected = borderless();
    for results in [&[DEVICE_LOST][..], &[INVALID_CALL; 4]] {
        d3d.will_return(results);
        let result = d3d.create_device(other.0, &mut fullscreen(640, 480, other.0));
        assert!(result.is_err());
        expect_screen(&d3d, Some(&main), (800, 600));
        assert_eq!(main.present(), expected);
        assert_eq!(window::current().unwrap().target, game.0);
    }

    // It has nothing to do with the screen, so nothing happens to the window
    d3d.will_return(&[INVALID_CALL]);
    let result = d3d.create_device(other.0, &mut windowed(8, 8, other.0));
    assert!(result.is_err());
    assert_eq!(window::current().unwrap().target, game.0);
    assert_eq!(main.present(), expected);
}

/// While the screen belongs to another one, its frames go to its own window, and the game still relies
/// on the monitor for its speed
#[test]
fn device_without_the_screen_waits_as_well() {
    let _guard = exclusive();
    set_clock(clock(every_picture));
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let screen = GameWindow::new();
    screen.show();
    let create = |window: &GameWindow| {
        let mut params = fullscreen(800, 600, window.0);
        d3d.create_device(window.0, &mut params).unwrap()
    };
    let (main, _video) = (create(&game), create(&screen));
    let time = time_of(4, || assert_eq!(main.present(), in_its_window()));
    assert_eq!(time, PICTURE);
}

/// Some libraries look at Direct3D with a device that has the desktop for a window
#[test]
fn window_of_another_program_does_not_get_the_screen() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    request_mode(800, 600);
    let mut params = windowed(800, 600, game.0);
    let main = d3d.create_device(game.0, &mut params).unwrap();
    let expected = borderless();
    let desktop = unsafe { GetDesktopWindow() };
    let mut params = windowed(800, 600, null_mut());
    let other = d3d.create_device(desktop, &mut params).unwrap();
    assert_eq!(other.present(), AS_IT_IS);
    assert_eq!(window::current().unwrap().target, game.0);
    assert_eq!(main.present(), expected);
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
    assert_eq!(d3d.requests()[0].window, view.window());
    assert_eq!(device.present(), borderless());

    // The same size again, then another mode
    device.reset(&mut params);
    assert_eq!(device.present(), borderless());
    request_mode(1280, 720);
    let mut params = windowed(1280, 720, game.0);
    device.reset(&mut params);
    assert_eq!(window::current().unwrap().game, (1280, 720));
    assert_eq!(device.present(), borderless());
}

/// The window is already as large as the monitor by the time of Reset, but the game does not know
#[test]
fn device_without_a_size_follows_the_requested_mode() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let (w, h) = window::client_size(game.0);
    request_mode(w as u32, h as u32);
    let mut params = windowed(0, 0, game.0);
    let device = d3d.create_device(game.0, &mut params).unwrap();
    assert_eq!(window::current().unwrap().game, (w, h));
    // Direct3D tells the game what has become of it
    assert_eq!((params.width, params.height), (w as u32, h as u32));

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
    let expected = borderless();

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
        assert_eq!((now.root, now.game), (game.0, (1024, 768)));
        assert_eq!(main.present(), expected);
        // The tiny device goes on by itself
        assert_eq!(tiny.present(), AS_IT_IS);
        assert_eq!(tiny.set_cursor_position(5, 5), (5, 5));
        tiny.reset(&mut params);
        drop(tiny);
        assert_eq!(main.present(), expected);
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
    assert_eq!(device.present(), AS_IT_IS);

    device.reset(&mut params);
    assert!(window::current().is_some());
}

/// Direct3D resizes the window of a fullscreen device without a WM_SIZE. There are games that answer
/// this message with `Reset`.
#[test]
fn device_resizes_the_window_without_a_message() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let mut params = fullscreen(1024, 768, game.0);
    let device = d3d.create_device(game.0, &mut params).unwrap();
    device.reset(&mut fullscreen(1280, 720, game.0));
    request_mode(800, 600);
    device.reset(&mut windowed(800, 600, game.0));
    device.reset(&mut windowed(300, 200, game.0));
    device.reset(&mut params);
    drop(device);
    assert_eq!(game.received(WM_SIZE), []);

    // The game does the same itself, so nothing is new for the window
    unsafe { SetWindowPos(game.0, null_mut(), 0, 0, 1024, 768, SWP_NOZORDER) };
    assert_eq!(game.received(WM_SIZE), []);
}

/// Direct3D gives the window its frame back, and the window is as large as the screen has been
#[test]
fn window_is_a_regular_one_after_fullscreen() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let style = || unsafe { GetWindowLongW(game.0, GWL_STYLE) } as u32;
    let before = style();
    let mut params = fullscreen(800, 600, game.0);
    let device = d3d.create_device(game.0, &mut params).unwrap();
    assert_ne!(style(), before);
    device.reset(&mut windowed(300, 200, game.0));
    assert_eq!(style(), before | WS_VISIBLE);
    assert_eq!(window_rect(game.0), (0, 0, 800, 600));

    // The same if nothing but real fullscreen works
    device.reset(&mut params);
    d3d.will_return(&[INVALID_CALL; 4]);
    assert_eq!(device.reset(&mut params), INVALID_CALL);
    assert_eq!(style(), before | WS_VISIBLE);
}

/// Many games change the resolution by creating the device anew
#[test]
fn next_device_decides_what_becomes_of_the_window() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let mut params = fullscreen(1024, 768, game.0);
    let first = d3d.create_device(game.0, &mut params).unwrap();
    drop(first);
    assert!(window::current().is_some(), "too early to give up");

    let mut params = fullscreen(1280, 720, game.0);
    let second = d3d.create_device(game.0, &mut params).unwrap();
    assert_eq!(window::current().unwrap().game, (1280, 720));
    assert_eq!(second.present(), borderless());
    drop(second);

    let mut params = windowed(800, 600, game.0);
    let third = d3d.create_device(game.0, &mut params).unwrap();
    assert!(window::current().is_none());
    assert_eq!(third.present(), AS_IT_IS);
}

/// Windowed mode does not take every format of the back buffer
#[test]
fn refused_format_is_replaced_with_that_of_the_desktop() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    d3d.will_return(&[INVALID_CALL; 2]);
    let mut params = fullscreen(800, 600, game.0);
    params.format = R5G6B5;
    let _device = d3d.create_device(game.0, &mut params).unwrap();

    let formats = d3d.requests().iter().map(|p| p.format).collect::<Vec<_>>();
    assert_eq!(formats, [0, R5G6B5, 0]);
    assert_eq!(params.format, R5G6B5);
    assert!(window::current().is_some());
}

/// A game in ugly fullscreen is better than a game that does not start
#[test]
fn real_fullscreen_is_the_last_resort() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    d3d.will_return(&[INVALID_CALL; 3]);
    let mut params = fullscreen(800, 600, game.0);
    let device = d3d.create_device(game.0, &mut params).unwrap();
    let got = d3d.requests()[3];
    assert_eq!((got.windowed, got.window), (0, game.0));
    assert_eq!((got.refresh_rate, got.format), (RATE, X8R8G8B8));
    // Now and then a device gets another chance, but only if it is a windowed one
    for _ in 0..CHECK_EVERY {
        assert_eq!(device.present(), AS_IT_IS);
    }
    assert!(window::current().is_none());

    // The answer to the last attempt is the answer to the game
    d3d.will_return(&[INVALID_CALL; 4]);
    assert_eq!(device.reset(&mut params), INVALID_CALL);
}

/// Direct3D cannot do it now, whatever the parameters are. The game knows that it has to try again.
#[test]
fn lost_device_is_no_reason_for_real_fullscreen() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let mut params = fullscreen(800, 600, game.0);
    for results in [&[DEVICE_LOST][..], &[INVALID_CALL, DEVICE_LOST]] {
        let before = d3d.requests().len();
        d3d.will_return(results);
        let result = d3d.create_device(game.0, &mut params);
        assert_eq!(result.err(), Some(DEVICE_LOST));
        assert_eq!(d3d.requests().len(), before + results.len());
    }

    let device = d3d.create_device(game.0, &mut params).unwrap();
    d3d.will_return(&[DEVICE_LOST; 2]);
    let before = d3d.requests().len();
    for _ in 0..2 {
        assert_eq!(device.reset(&mut params), DEVICE_LOST);
    }
    assert_eq!(d3d.requests().len(), before + 2);
    assert_eq!(device.reset(&mut params), 0);
    assert_eq!(device.present(), borderless());
    assert_eq!(device.release(), (0, 0));
}

/// Windows has given another handle to the monitor since the device was created
#[test]
fn monitor_may_come_back_under_another_handle() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    d3d.will_lose_the_monitor();
    let mut params = fullscreen(800, 600, game.0);
    let device = d3d.create_device(game.0, &mut params).unwrap();
    assert_eq!(device.present(), borderless());
    assert_eq!(device.display_modes(), [(800, 600); 2]);
}

/// Each of its frames has to stay on the monitor for this many pictures
#[test]
fn slow_game_does_not_get_faster() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    for (interval, pictures) in [
        (INTERVAL_DEFAULT, 1),
        (INTERVAL_ONE, 1),
        (INTERVAL_TWO, 2),
        (INTERVAL_THREE, 3),
        (INTERVAL_FOUR, 4),
    ] {
        set_clock(clock(every_picture));
        let mut params = fullscreen(800, 600, game.0);
        params.interval = interval;
        let device = d3d.create_device(game.0, &mut params).unwrap();
        let time = time_of(4, || _ = device.present());
        assert_eq!(time, PICTURE * pictures);
    }
}

/// It would come back with the same frame, and wait for the monitor each time
#[test]
fn game_that_does_not_want_to_wait_gets_rid_of_its_frame() {
    let _guard = exclusive();
    set_clock(clock(every_picture));
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let mut params = fullscreen(800, 600, game.0);
    let device = d3d.create_device(game.0, &mut params).unwrap();
    let time = time_of(4, || {
        assert_eq!(device.present_by_chain_if_not_busy(), borderless());
    });
    assert_eq!(time, PICTURE);

    // In a regular window it is up to the game
    device.reset(&mut windowed(300, 200, game.0));
    assert_eq!(device.try_to_present(DO_NOT_WAIT), STILL_DRAWING);
}

/// Without the DLL, the monitor would get slower, and the game together with it
#[test]
fn game_is_as_fast_as_the_mode_that_it_has_asked_for() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let expect_rate = |device: &Device, rate| {
        assert_eq!(device.refresh_rates(), [rate; 2]);
        assert_eq!(d3d.refresh_rate(), rate);
        let time = time_of(4, || _ = device.present());
        assert_eq!(time, PICTURE * RATE / rate);
    };
    for clock in [clock(every_picture), WITHOUT_TICK] {
        set_clock(clock);
        let mut params = fullscreen(800, 600, game.0);
        params.refresh_rate = RATE / 2;
        let device = d3d.create_device(game.0, &mut params).unwrap();
        assert_eq!(params.refresh_rate, RATE / 2);
        expect_rate(&device, RATE / 2);
        // The mode of the device ends with a `Reset` to a window, and this one is as large as the screen
        request_mode_at(800, 600, RATE * 4 / 5);
        device.reset(&mut windowed(800, 600, game.0));
        expect_rate(&device, RATE * 4 / 5);
        drop(device);
        unsafe { screen::change_display_settings_a(null(), 0) };
        assert_eq!(d3d.refresh_rate(), RATE);
    }
}

#[test]
fn display_mode_can_be_requested_after_the_device() {
    for present in [Device::present, Device::present_by_chain] {
        let _guard = exclusive();
        let (game, d3d) = (GameWindow::new(), Direct3D::new());
        let mut params = windowed(1024, 768, game.0);
        let device = d3d.create_device(game.0, &mut params).unwrap();
        assert!(window::current().is_none());

        request_mode(1024, 768);
        expect_screen(&d3d, Some(&device), (1024, 768));
        // Noticed within half a second
        for _ in 0..CHECK_EVERY {
            present(&device);
        }
        // The back buffer remains what it is until the next Reset
        let view = window::current().expect("no borderless window");
        assert!(view.stretched);
        assert_eq!(present(&device), borderless());
        let back_buffer = device.back_buffer(0).unwrap();
        assert_eq!(describe(back_buffer).0, (1024, 768));
        assert_eq!(device.parameters_of_chain().windowed, 1);
    }
}

/// A frame that was on its way to the window can land on the bars after they have been painted. This
/// matters only if the bars are not a part of the frames.
#[test]
fn bars_are_black_even_if_a_frame_comes_late() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    d3d.will_refuse(methods::create_render_target::INDEX);
    // A square picture leaves bars on every monitor
    let mut params = fullscreen(600, 600, game.0);
    let device = d3d.create_device(game.0, &mut params).unwrap();
    let on_the_bar_after_a_second = || unsafe {
        let dc = GetDC(game.0);
        let whole = RECT {
            right: 400,
            bottom: 400,
            ..Default::default()
        };
        FillRect(dc, &whole, GetStockObject(WHITE_BRUSH));
        assert_eq!(GetPixel(dc, 5, 5), 0xffffff);
        for _ in 0..2 * CHECK_EVERY {
            device.present();
        }
        let color = GetPixel(dc, 5, 5);
        ReleaseDC(game.0, dc);
        color
    };
    assert_eq!(on_the_bar_after_a_second(), 0);
    // Later on there are no such frames any more, and nobody has to paint
    assert_eq!(on_the_bar_after_a_second(), 0xffffff);
}

#[test]
fn bars_that_the_game_draws_are_recognized() {
    let (hd, full_hd) = ((1280, 720), (1920, 1080));
    for ((x, y, w, h), game, expected) in [
        ((160, 0, 960, 720), hd, true),
        ((240, 0, 1440, 1080), full_hd, true),
        // 5:4, and the same without the last pixel
        ((285, 0, 1350, 1080), full_hd, true),
        ((285, 0, 1349, 1080), full_hd, true),
        ((286, 0, 1348, 1080), full_hd, false),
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
        for _ in 0..CHECK_EVERY {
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

/// Half a second would be too long for a player who wants to click
#[test]
fn cursor_is_free_with_the_next_frame_after_the_overlay_has_opened() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    game.show();
    let device = d3d.create_device(game.0, &mut fullscreen(600, 600, game.0));
    let device = device.unwrap();
    if unsafe { GetForegroundWindow() } != game.0 {
        // Windows does not let every test have the foreground
        return;
    }
    let limits = edges(window::current().unwrap().cursor_rect());
    // Now and then a frame is a special one
    for frame in 0..CHECK_EVERY + 10 {
        let is_open = frame % 2 == 1;
        set_overlay_of_steam(is_open);
        device.present();
        let mut clip = RECT::default();
        unsafe { GetClipCursor(&mut clip) };
        assert_eq!(edges(clip) != limits, is_open);
    }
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
