//! The Direct3D object that the game gets, and the real one behind it.

use crate::d3d9::FOR_ALL_MONITORS;
use crate::d3d9::INVALID_CALL;
use crate::tests::device::fullscreen;
use crate::tests::fake_d3d::Direct3D;
use crate::tests::helpers::GameWindow;
use crate::tests::helpers::exclusive;
use crate::tests::helpers::in_dll_main;
use crate::tests::helpers::method;
use crate::window;

#[test]
fn calls_go_on_to_the_real_object() {
    let _guard = exclusive();
    let d3d = Direct3D::new();
    // If the stack were not in order after the first call, the second one would fail
    let calls = [[1, 2, 3, 4, 5, 6], [7, 8, 9, 10, 11, 12]];
    for arguments in calls {
        assert_eq!(d3d.check_device_format(arguments), INVALID_CALL);
    }
    assert_eq!(d3d.checked_formats(), calls);
}

/// An overlay looks for methods to replace there. It must not find ours.
#[test]
fn real_object_stays_as_it_is() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let methods = |object| [0, 2, 10, 15, 16].map(|index| unsafe { method(object, index) });
    let before = methods(d3d.real);
    let device = d3d.create_device(game.0, &mut fullscreen(1024, 768, game.0));
    assert!(device.is_ok());
    assert_eq!(methods(d3d.real), before);
    assert!(methods(d3d.object).iter().all(|m| !before.contains(m)));
}

/// Such a device has parameters for each of the monitors, and only Direct3D knows how many there are
#[test]
fn device_for_a_group_of_monitors_is_left_alone() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let mut params = [800, 640].map(|width| fullscreen(width, 480, game.0));
    let device = d3d.create_device_with(FOR_ALL_MONITORS, game.0, params.as_mut_ptr());
    let got = d3d.requests()[0];
    assert_eq!((got.width, got.windowed), (800, 0));
    assert!(window::current().is_none());
    assert_eq!(device.unwrap().release(), (0, 0));
}

/// The plug-in of Art of Murder that loads textures gets the object in its `DllMain`, and gives it back
/// there
#[test]
fn real_object_stays_if_a_library_gives_it_back_while_it_is_being_unloaded() {
    let _guard = exclusive();
    let d3d = Direct3D::new();
    d3d.query_interface();
    let release_twice = || [d3d.release(), d3d.release()];
    assert_eq!(in_dll_main(release_twice), [1, 0]);
    assert_eq!(d3d.references(), 1);
}

#[test]
fn game_gets_the_same_object_everywhere() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let device = d3d.create_device(game.0, &mut fullscreen(1024, 768, game.0));
    assert_eq!(d3d.query_interface(), d3d.object);
    assert_eq!(device.unwrap().direct3d(), d3d.object);

    // The game has got it three times, and it is the real object that counts
    assert_eq!(d3d.references(), 3);
    assert_eq!([d3d.release(), d3d.release(), d3d.release()], [2, 1, 0]);
    assert_eq!(d3d.references(), 0);
}
