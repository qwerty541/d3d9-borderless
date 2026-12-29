//! Which device has the screen if there are several, and what becomes of it when one of them ends.

use crate::d3d9::DEVICE_LOST;
use crate::d3d9::INVALID_CALL;
use crate::d3d9::device as methods;
use crate::device::CHECK_EVERY;
use crate::device::EXPAND_WINDOWS;
use crate::tests::clock::PICTURE;
use crate::tests::clock::clock;
use crate::tests::clock::every_picture;
use crate::tests::clock::time_of;
use crate::tests::device::AS_IT_IS;
use crate::tests::device::borderless;
use crate::tests::device::expect_screen;
use crate::tests::device::fullscreen;
use crate::tests::device::in_its_window;
use crate::tests::device::request_mode;
use crate::tests::device::windowed;
use crate::tests::fake_d3d::Direct3D;
use crate::tests::fake_d3d::Habit;
use crate::tests::helpers::GameWindow;
use crate::tests::helpers::desktop;
use crate::tests::helpers::exclusive;
use crate::tests::helpers::set_clock;
use crate::window;
use std::ptr::null_mut;
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::UI::WindowsAndMessaging::GetDesktopWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::HWND_TOP;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows_sys::Win32::UI::WindowsAndMessaging::SWP_SHOWWINDOW;
use windows_sys::Win32::UI::WindowsAndMessaging::SetWindowPos;
use windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_DISPLAYCHANGE;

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
