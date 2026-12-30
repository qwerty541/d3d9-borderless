//! Whoever holds a device, it ends when the last of them gives it back.

use crate::tests::device::AS_IT_IS;
use crate::tests::device::borderless;
use crate::tests::device::devices_released;
use crate::tests::device::expect_screen;
use crate::tests::device::fullscreen;
use crate::tests::device::windowed;
use crate::tests::fake_d3d::Direct3D;
use crate::tests::fake_d3d::Habit;
use crate::tests::fake_d3d::STORY;
use crate::tests::fake_d3d::describe;
use crate::tests::fake_d3d::lock;
use crate::tests::helpers::GameWindow;
use crate::tests::helpers::desktop;
use crate::tests::helpers::exclusive;
use crate::tests::helpers::in_dll_main;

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

/// A driver may wait for a thread when the device ends, and that one for Windows, which is busy with the
/// library. The stand-in for Direct3D does not let a device end there.
#[test]
fn device_stays_if_a_library_ends_it_while_it_is_being_unloaded() {
    in_any_company(|d3d, overlay| {
        let game = GameWindow::new();
        let mut params = fullscreen(800, 600, game.0);
        let device = d3d.create_device(game.0, &mut params).unwrap();
        device.present();
        // Only the library believes that it was the last reference
        let left = in_dll_main(|| device.release());
        assert_eq!(left, (0, 1), "{overlay:?}");
        assert_eq!(devices_released(d3d), 0);
        expect_screen(d3d, None, desktop());

        // The game may go on with another device
        if let Some(habit) = overlay {
            d3d.will_meet_an_overlay(habit);
        }
        let device = d3d.create_device(game.0, &mut params).unwrap();
        assert_eq!(device.present(), borderless());
        assert_eq!(device.release(), (0, 0));
    });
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
