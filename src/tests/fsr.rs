//! How the picture is enlarged by FSR, and when it is not.
//!
//! No graphics card runs the shaders here. What comes out of them is up to `scripts/integration_test.py`.

use crate::d3d9::PresentParams;
use crate::d3d9::device as methods;
use crate::d3d9::query;
use crate::d3d9::texture;
use crate::fsr::AT_ONCE;
use crate::fsr::LIMIT;
use crate::fsr::OFF;
use crate::fsr::ON;
use crate::fsr::corners;
use crate::tests::device::borderless;
use crate::tests::device::copies;
use crate::tests::device::fullscreen;
use crate::tests::device::request_mode;
use crate::tests::fake_d3d::Call;
use crate::tests::fake_d3d::Device;
use crate::tests::fake_d3d::Direct3D;
use crate::tests::fake_d3d::Draw;
use crate::tests::fake_d3d::X8R8G8B8;
use crate::tests::fake_d3d::describe;
use crate::tests::helpers::GameWindow;
use crate::tests::helpers::desktop;
use crate::tests::helpers::edges;
use crate::tests::helpers::exclusive;
use crate::tests::helpers::for_any;
use crate::tests::helpers::rect;
use crate::tests::helpers::start_over;
use crate::window;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

const R5G6B5: u32 = 23;

fn draws(d3d: &Direct3D) -> Vec<Draw> {
    d3d.calls(|_, call| match call {
        Call::Draw(draw) => Some(draw),
        _ => None,
    })
}

fn create(d3d: &Direct3D, game: &GameWindow) -> Device {
    let mut params = fullscreen(800, 600, game.0);
    d3d.create_device(game.0, &mut params).unwrap()
}

/// Shows a frame and returns how it has been drawn. It has to get into its place in any case, and the game
/// must not notice anything.
fn present(d3d: &Direct3D, device: &Device) -> Vec<Draw> {
    device.change_settings(3);
    let (before, drawn) = (device.state(), draws(d3d).len());
    assert_eq!(device.present(), borderless());
    assert_eq!(device.state(), before);
    draws(d3d)[drawn..].to_vec()
}

#[test]
fn picture_is_enlarged_and_then_sharpened() {
    let _guard = exclusive();
    // With bars at the sides, and above and below, whatever the shape of the monitor is
    for (size, samples, format) in [
        ((800, 600), 0, X8R8G8B8),
        ((600, 600), 4, X8R8G8B8),
        ((640, 200), 0, R5G6B5),
    ] {
        let (game, d3d) = (GameWindow::new(), Direct3D::new());
        let mut params = PresentParams {
            multisample: samples,
            format,
            ..fullscreen(size.0, size.1, game.0)
        };
        let device = d3d.create_device(game.0, &mut params).unwrap();
        for _ in 0..2 {
            let copied = copies(&d3d).len();
            let [first, second] = present(&d3d, &device)[..] else {
                panic!("two steps were expected")
            };
            let [(frame, copy)] = copies(&d3d)[copied..] else {
                panic!("one copy was expected")
            };
            assert_eq!(Ok(frame), device.back_buffer(0));

            let view = window::current().unwrap();
            let (left, top, right, bottom) = edges(view.picture_in_window());
            let (width, height) = (right - left, bottom - top);
            let (w, h) = (width as f32, height as f32);
            let (game_w, game_h) = (size.0 as f32, size.1 as f32);
            assert_eq!(first.from, copy);
            assert_eq!(describe(first.from), (size, format, 0));
            let large = (width as u32, height as u32);
            assert_eq!(describe(first.to), (large, X8R8G8B8, 0));
            assert_eq!(first.area, (0, 0, width, height));
            let expected = [1.0 / game_w, 1.0 / game_h, game_w / w, game_h / h];
            assert_eq!(first.constant, expected);

            assert_eq!(second.from, first.to);
            let ((w_all, h_all), _, _) = describe(second.to);
            assert_eq!((w_all as i32, h_all as i32), desktop());
            assert_eq!(second.area, (left, top, right, bottom));
            let expected = [1.0 / w, 1.0 / h, left as f32, top as f32];
            assert_eq!(second.constant, expected);

            let words = [
                include_bytes!("../shaders/enlarge.cso").len() / 4,
                include_bytes!("../shaders/sharpen.cso").len() / 4,
            ];
            assert_eq!([first.shader, second.shader], words);
        }
        assert_eq!(device.reset(&mut params), 0);
        assert_eq!(present(&d3d, &device).len(), 2);
        assert_eq!(device.release(), (0, 0));
    }
}

/// Where there is nothing to enlarge, nothing may become of the picture. A game can also ask for more than
/// the monitor has.
#[test]
fn picture_that_is_not_enlarged_stays_as_it_is() {
    let _guard = exclusive();
    let (w, h) = desktop();
    for (width, height) in [(w, h), (w, h / 2), (w * 2, h * 2), (w + 2, h / 2)] {
        let (game, d3d) = (GameWindow::new(), Direct3D::new());
        let mut params = fullscreen(width as u32, height as u32, game.0);
        let device = d3d.create_device(game.0, &mut params).unwrap();
        assert_eq!(present(&d3d, &device), []);
        assert_eq!(draws(&d3d), []);
    }
}

#[test]
fn player_can_do_without_it() {
    let _guard = exclusive();
    OFF.store(true, Relaxed);
    // Whoever says both wants none
    ON.store(true, Relaxed);
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let device = create(&d3d, &game);
    assert_eq!(present(&d3d, &device), []);
    assert_eq!(draws(&d3d), []);
}

/// Frames that come too late are worse than frames that are not sharp
#[test]
fn slow_graphics_card_does_without_it() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    d3d.will_take(LIMIT + Duration::from_millis(1), 0);
    let device = create(&d3d, &game);
    let tried = draws(&d3d).len();
    assert!(tried > 2 * AT_ONCE as usize, "{tried}");
    assert_eq!(present(&d3d, &device), []);

    // It is not going to get faster
    assert_eq!(device.reset(&mut fullscreen(640, 480, game.0)), 0);
    assert_eq!(present(&d3d, &device), []);
    assert_eq!(draws(&d3d).len(), tried);
    drop(device);

    // Unless the player wants that
    ON.store(true, Relaxed);
    start_over_with(&d3d, LIMIT * 5);
    let device = create(&d3d, &game);
    // One attempt is enough, just to know the time. The device begins with a black frame.
    assert_eq!(draws(&d3d).len(), tried + 2 * (AT_ONCE as usize + 1));
    assert_eq!(present(&d3d, &device).len(), 2);
}

/// Another run of the game on the same graphics card
fn start_over_with(d3d: &Direct3D, time: Duration) {
    let on = ON.load(Relaxed);
    start_over();
    ON.store(on, Relaxed);
    d3d.will_take(time, 0);
}

#[test]
fn graphics_card_gets_time_to_wake_up() {
    let _guard = exclusive();
    for (time, slow, attempts) in [
        (LIMIT, 0, Some(1)),
        (Duration::from_millis(2), 2 * AT_ONCE, Some(3)),
        (Duration::from_millis(2), 1000, None),
    ] {
        start_over();
        let (game, d3d) = (GameWindow::new(), Direct3D::new());
        d3d.will_take(time, slow);
        let device = create(&d3d, &game);
        if let Some(attempts) = attempts {
            // And the black frame in the end
            let frames = attempts * AT_ONCE + 1;
            assert_eq!(draws(&d3d).len() as u32, 2 * frames, "{time:?} {slow}");
        }
        let drawn = present(&d3d, &device).len();
        assert_eq!(drawn > 0, attempts.is_some(), "{time:?} {slow}");
    }
}

/// The game has to begin some time, even if nobody hears from the graphics card any more
#[test]
fn graphics_card_that_hangs_is_given_up() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    d3d.will_hang();
    let device = create(&d3d, &game);
    let tried = draws(&d3d).len();
    assert_eq!(present(&d3d, &device), []);
    assert_eq!(device.reset(&mut fullscreen(640, 480, game.0)), 0);
    assert_eq!(draws(&d3d).len(), tried);
}

/// An old graphics card may not know such shaders, and a driver may have a bug
#[test]
fn picture_is_enlarged_in_the_old_way_if_something_does_not_work() {
    let _guard = exclusive();
    for refused in [
        methods::create_texture::INDEX,
        methods::create_vertex_shader::INDEX,
        methods::create_vertex_declaration::INDEX,
        methods::create_pixel_shader::INDEX,
        methods::create_query::INDEX,
        methods::begin_scene::INDEX,
        methods::draw_primitive_up::INDEX,
        methods::get_render_state::INDEX,
        query::get_data::INDEX,
        texture::get_surface_level::INDEX,
    ] {
        let (game, d3d) = (GameWindow::new(), Direct3D::new());
        d3d.will_refuse(refused);
        let device = create(&d3d, &game);
        assert_eq!(present(&d3d, &device), [], "{refused}");
        assert_eq!(device.reset(&mut fullscreen(640, 480, game.0)), 0);
        assert_eq!(present(&d3d, &device), [], "{refused}");
        assert_eq!(device.release(), (0, 0), "{refused}");
    }
}

#[test]
fn frame_gets_there_even_if_it_cannot_be_drawn_any_more() {
    let _guard = exclusive();
    for refused in [
        methods::begin_scene::INDEX,
        methods::draw_primitive_up::INDEX,
        methods::get_render_state::INDEX,
    ] {
        let (game, d3d) = (GameWindow::new(), Direct3D::new());
        let device = create(&d3d, &game);
        assert_eq!(present(&d3d, &device).len(), 2);
        d3d.will_refuse(refused);
        assert_eq!(present(&d3d, &device), [], "{refused}");
    }
}

/// The game may change the display mode before it resets the device. The textures have the wrong size then.
#[test]
fn picture_of_another_size_has_to_wait_for_a_reset() {
    let _guard = exclusive();
    let (game, d3d) = (GameWindow::new(), Direct3D::new());
    let device = create(&d3d, &game);
    // Another shape, and small enough for any monitor
    request_mode(640, 360);
    assert_eq!(present(&d3d, &device), []);
    assert_eq!(device.reset(&mut fullscreen(640, 360, game.0)), 0);
    assert_eq!(present(&d3d, &device).len(), 2);
}

/// The edges of a rectangle are between two pixels, wherever it is, and not too close to one of them
#[test]
fn rectangle_covers_its_pixels_and_no_others() {
    let sides = (1..4000i32, 1..4000i32, 0..4000i32, 0..4000i32);
    for_any(sides, |(width, height, left, top)| {
        let (w, h) = (left + width + 7, top + height + 9);
        let place = rect(left, top, left + width, top + height);
        let [left_top, right_top, left_bottom, right_bottom] =
            corners(&place, (w as u32, h as u32));
        assert_eq!([left_top[0], right_top[1]], [left_bottom[0], left_top[1]]);
        assert_eq!(
            [right_bottom[0], left_bottom[1]],
            [right_top[0], right_bottom[1]]
        );
        let pixel = |v: f32, size: i32| (f64::from(v) + 1.0) / 2.0 * f64::from(size);
        for (v, size, edge) in [
            (left_top[0], w, left),
            (right_bottom[0], w, left + width),
            (-left_top[1], h, top),
            (-right_bottom[1], h, top + height),
        ] {
            let difference = pixel(v, size) - (f64::from(edge) - 0.5);
            assert!(difference.abs() < 0.01, "{difference}");
        }
    });
}

/// The count of references is that of the game, whatever there is besides
#[test]
fn nobody_notices_what_it_needs() {
    let _guard = exclusive();
    let counts = [false, true].map(|off| {
        OFF.store(off, Relaxed);
        let (game, d3d) = (GameWindow::new(), Direct3D::new());
        let device = create(&d3d, &game);
        assert_eq!(present(&d3d, &device).is_empty(), off);
        device.count_references()
    });
    assert_eq!(counts, [(2, 1); 2]);
}
