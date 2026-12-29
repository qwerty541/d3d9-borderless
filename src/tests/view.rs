//! Which point of the monitor is which point of the screen of the game.

use crate::tests::helpers::edges;
use crate::tests::helpers::for_any;
use crate::tests::helpers::rect;
use crate::tests::helpers::view;
use crate::view;
use crate::view::View;
use crate::view::fit;
use crate::view::pack;
use proptest::prelude::any;
use proptest::prop_oneof;
use proptest::strategy::Strategy;
use windows_sys::Win32::Foundation::POINT;

fn point(p: POINT) -> (i32, i32) {
    (p.x, p.y)
}

#[test]
fn picture_keeps_the_aspect_ratio_and_stays_in_the_middle() {
    let full_hd = (0, 0, 1920, 1080);
    for (monitor, game, picture) in [
        (full_hd, (1024, 768), (240, 0, 1680, 1080)),
        (full_hd, (1280, 720), full_hd),
        (full_hd, (1920, 1080), full_hd),
        (full_hd, (1280, 1024), (285, 0, 1635, 1080)),
        // wider than the monitor: bars above and below
        (full_hd, (2560, 1080), (0, 135, 1920, 945)),
        // a game that asks for more than the monitor has
        (full_hd, (3840, 2160), full_hd),
        // a monitor to the left of the main one, and one that stands on its side
        ((-1920, 0, 0, 1080), (1024, 768), (-1680, 0, -240, 1080)),
        ((1920, 0, 3000, 1920), (1024, 768), (1920, 555, 3000, 1365)),
    ] {
        let (l, t, r, b) = monitor;
        let got = edges(fit(rect(l, t, r, b), game));
        assert_eq!(got, picture, "{game:?} on {monitor:?}");
    }
}

/// Where the monitor is, how large it is, and the resolution of the game
type Screens = ((i32, i32), (i32, i32), (i32, i32));

/// Any screen of a game on any monitor, which can be anywhere on the desktop and stand on its side
fn any_screens() -> impl Strategy<Value = Screens> {
    let corner = (-8000..8000, -8000..8000);
    (corner, (640..8000, 480..8000), (320..4000, 200..3000))
}

fn view_of(((left, top), (w, h), game): Screens) -> View {
    view(rect(left, top, left + w, top + h), game)
}

#[test]
fn picture_is_as_large_as_it_can_be() {
    for_any(any_screens(), |screens| {
        let view = view_of(screens);
        let (mw, mh) = view.monitor_size();
        let (left, top, right, bottom) = edges(view.picture_in_window());
        let (w, h) = (right - left, bottom - top);
        assert!(left >= 0 && top >= 0 && right <= mw && bottom <= mh);
        assert!(w == mw || h == mh, "{w}x{h} on {mw}x{mh}");
        assert!((mw - right - left).abs() <= 1 && (mh - bottom - top).abs() <= 1);
        // The width or the height is rounded down to the next pixel
        let (gw, gh) = view.game;
        let lost = if w == mw {
            w * gh - h * gw
        } else {
            h * gw - w * gh
        };
        assert!((0..gw.max(gh)).contains(&lost), "{w}x{h} for {gw}x{gh}");
    });
}

/// Unless the monitor has not enough of them
#[test]
fn every_game_pixel_maps_to_the_monitor_and_back() {
    let inputs = (any_screens(), 0.0..1.0, 0.0..1.0);
    for_any(inputs, |(screens, x, y)| {
        let view = view_of(screens);
        let (w, h) = view.game;
        let (left, top, right, bottom) = edges(view.picture);
        let p = ((x * f64::from(w)) as i32, (y * f64::from(h)) as i32);
        if right - left >= w && bottom - top >= h {
            let there = view.to_screen(POINT { x: p.0, y: p.1 });
            assert_eq!(point(view.to_game(there)), p);
        }
    });
}

#[test]
fn whatever_the_point_is_the_game_finds_it_on_its_screen() {
    let anywhere = (any::<i32>(), any::<i32>());
    let nearby = (-10_000..20_000, -10_000..20_000);
    let points = prop_oneof![anywhere, nearby];
    for_any((any_screens(), points), |(screens, (x, y))| {
        let view = view_of(screens);
        let game = view.to_game(POINT { x, y });
        assert!((0..view.game.0).contains(&game.x) && (0..view.game.1).contains(&game.y));
        // Left stays left, and above stays above
        let further = POINT {
            x: x.saturating_add(100),
            y: y.saturating_add(100),
        };
        let (next, here) = (view.to_game(further), view.to_screen(POINT { x, y }));
        assert!(game.x <= next.x && game.y <= next.y);
        let next = view.to_screen(further);
        assert!(here.x <= next.x && here.y <= next.y);
    });
}

/// Not to its edge, where a tiny movement of the mouse would lead to the next one
#[test]
fn cursor_gets_into_the_middle_of_a_game_pixel() {
    for (game, pixel, expected) in [
        // 3x3 pixels of the monitor for each of the game, then 2x2 and 4x4
        ((640, 360), (0, 0), (1, 1)),
        ((640, 360), (320, 100), (961, 301)),
        ((960, 540), (1, 2), (2, 4)),
        ((480, 270), (1, 2), (5, 9)),
    ] {
        let view = view(rect(0, 0, 1920, 1080), game);
        let (x, y) = pixel;
        assert_eq!(point(view.to_screen(POINT { x, y })), expected);
    }
}

#[test]
fn points_outside_the_picture_map_to_its_edges() {
    let view = view(rect(0, 0, 1920, 1080), (1024, 768));
    for (monitor, game) in [
        ((0, 0), (0, 0)),
        ((239, 540), (0, 384)),
        ((240, 540), (0, 384)),
        ((960, 540), (512, 384)),
        ((1679, 1079), (1023, 767)),
        ((1919, 1079), (1023, 767)),
        ((-500, 5000), (0, 767)),
    ] {
        let (x, y) = monitor;
        assert_eq!(point(view.to_game(POINT { x, y })), game, "{monitor:?}");
    }
}

/// Windows moves a minimised window to (-32000, -32000), and some games "hide" the cursor or a window at
/// a point that no screen can have
#[test]
fn points_that_are_far_away_stay_far_away() {
    let view = view(rect(0, 0, 1920, 1080), (1024, 768));
    let (min, max) = (i32::MIN, i32::MAX);
    for (x, y) in [(min, max), (max, min), (min, min), (max, max)] {
        let there = view.to_screen(POINT { x, y });
        assert_eq!((there.x < 0, there.y < 0), (x < 0, y < 0), "{x}, {y}");
        assert!(there.x.abs() > 100_000 && there.y.abs() > 100_000);
        let game = point(view.to_game(POINT { x, y }));
        let edge = |v: i32, last: i32| if v < 0 { 0 } else { last };
        assert_eq!(game, (edge(x, 1023), edge(y, 767)), "{x}, {y}");
    }
}

/// A game may put the cursor where it already is, every frame. A game pixel covers more than one
/// pixel of the monitor, so a slow movement would never leave it if the cursor were moved.
#[test]
fn cursor_that_is_already_there_is_not_moved() {
    let view = view(rect(0, 0, 1920, 1080), (640, 480));
    let (now, p) = (POINT { x: 961, y: 541 }, POINT { x: 320, y: 240 });
    assert_eq!(point(view.to_game(now)), (320, 240));
    assert_eq!(point(view.cursor_target_from(now, p)), (961, 541));

    let elsewhere = POINT { x: 10, y: 20 };
    let there = view.to_screen(p);
    assert_eq!(point(view.cursor_target_from(elsewhere, p)), point(there));
}

#[test]
fn coordinates_are_packed_like_windows_does() {
    assert_eq!(pack(1024, 768), (768 << 16) | 1024);
    assert_eq!(pack(0, 0), 0);
    let coordinate = || i32::from(i16::MIN)..=i32::from(i16::MAX);
    for_any((coordinate(), coordinate()), |(x, y)| {
        assert_eq!(point(view::unpack(pack(x, y))), (x, y));
    });
}

/// The game draws a 4:3 picture in the middle of a wide screen, and black bars at its sides
#[test]
fn cursor_does_not_get_into_the_bars_of_the_game() {
    let mut view = view(rect(0, 0, 1920, 1080), (1280, 720));
    assert_eq!(edges(view.cursor_rect()), (0, 0, 1920, 1080));
    view.area = rect(160, 0, 1120, 720);
    assert_eq!(edges(view.cursor_rect()), (240, 0, 1680, 1080));
    for (monitor, game) in [
        ((0, 540), (160, 360)),
        ((239, 540), (160, 360)),
        ((240, 0), (160, 0)),
        ((960, 540), (640, 360)),
        ((1679, 1079), (1119, 719)),
        ((1919, 540), (1119, 360)),
    ] {
        let (x, y) = monitor;
        assert_eq!(point(view.to_game(POINT { x, y })), game, "{monitor:?}");
    }
}

/// Not one pixel more and not one less, whatever the scale is
#[test]
fn cursor_can_reach_every_pixel_between_the_bars() {
    for_any((any_screens(), 0..150), |(screens, bar)| {
        let everywhere = view_of(screens);
        let (w, h) = everywhere.game;
        let area = rect(bar, 0, w - bar, h);
        let limits = View { area, ..everywhere }.cursor_rect();
        let picture = everywhere.picture;
        for x in picture.left..picture.right {
            let there = everywhere.to_game(POINT { x, y: picture.top });
            assert_eq!(
                (limits.left..limits.right).contains(&x),
                (area.left..area.right).contains(&there.x),
                "x = {x}"
            );
        }
    });
}
