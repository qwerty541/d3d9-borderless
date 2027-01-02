//! What is left of the state of a device after somebody else has drawn with it.

use crate::com::Object;
use crate::d3d9::device;
use crate::d3d9::device::get_render_state;
use crate::d3d9::device::get_stream_source_frequency;
use crate::state::Settings;
use crate::tests::device::windowed;
use crate::tests::fake_d3d::Direct3D;
use crate::tests::fake_d3d::Everything;
use crate::tests::helpers::GameWindow;
use crate::tests::helpers::exclusive;
use std::ptr::null_mut;

/// Gives a device to the test that no window of ours has anything to do with, and returns its state before
/// and after
fn with_device(d3d: &Direct3D, test: impl FnOnce(Object)) -> [Everything; 2] {
    let game = GameWindow::new();
    let device = d3d.create_device(game.0, &mut windowed(64, 64, game.0));
    let device = device.unwrap();
    device.change_settings(5);
    let before = device.state();
    test(device.object());
    let after = device.state();
    assert_eq!(device.release(), (0, 0));
    [before, after]
}

#[test]
fn everything_comes_back() {
    let _guard = exclusive();
    let [before, after] = with_device(&Direct3D::new(), |device| unsafe {
        let settings = Settings::replace(device).unwrap();
        // Whoever draws something may do all of this
        device::set_texture(device, 0, null_mut());
        device::set_vertex_shader(device, null_mut());
        device::set_pixel_shader(device, null_mut());
        device::set_pixel_shader_constants(device, 0, &[9.0; 4], 1);
        device::set_vertex_declaration(device, null_mut());
        device::set_stream_source(device, 0, null_mut(), 0, 0);
        settings.restore(device);
    });
    assert_eq!(before, after);
}

/// A device that has not been told anything yet has neither shaders nor textures
#[test]
fn nothing_comes_back_as_nothing() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let device = d3d.create_device(game.0, &mut windowed(64, 64, game.0));
    let device = device.unwrap();
    let before = device.state();
    unsafe {
        let settings = Settings::replace(device.object()).unwrap();
        assert_ne!(device.state(), before);
        settings.restore(device.object());
    }
    assert_eq!(device.state(), before);
}

/// A pure device does not have to. It could not get its state back, so nobody may change it.
#[test]
fn device_that_does_not_tell_its_state_keeps_it() {
    let _guard = exclusive();
    // The first question, and the last one, when there is already something to give back
    for refused in [get_render_state::INDEX, get_stream_source_frequency::INDEX] {
        let d3d = Direct3D::new();
        d3d.will_refuse(refused);
        let [before, after] = with_device(&d3d, |device| unsafe {
            assert!(Settings::replace(device).is_err());
        });
        assert_eq!(before, after);
    }
}
