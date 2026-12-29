//! What the game gets to hear about its windows.

use crate::screen;
use crate::screen::Mode;
use crate::subclass;
use crate::tests::helpers::GameWindow;
use crate::tests::helpers::edges;
use crate::tests::helpers::exclusive;
use crate::tests::helpers::primary_monitor;
use crate::tests::helpers::rect;
use crate::tests::helpers::set_overlay_of_steam;
use crate::tests::helpers::window_rect;
use crate::tests::window::SQUARE;
use crate::tests::window::frame_size;
use crate::view::Role;
use crate::view::fit;
use crate::view::pack;
use crate::window;
use std::mem::take;
use std::ptr::null_mut;
use std::sync::Mutex;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::LPARAM;
use windows_sys::Win32::Foundation::LRESULT;
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Foundation::WPARAM;
use windows_sys::Win32::Graphics::Gdi::DEVMODEA;
use windows_sys::Win32::Graphics::Gdi::DM_PELSHEIGHT;
use windows_sys::Win32::Graphics::Gdi::DM_PELSWIDTH;
use windows_sys::Win32::Graphics::Gdi::FillRect;
use windows_sys::Win32::Graphics::Gdi::GetDC;
use windows_sys::Win32::Graphics::Gdi::GetPixel;
use windows_sys::Win32::Graphics::Gdi::GetStockObject;
use windows_sys::Win32::Graphics::Gdi::ReleaseDC;
use windows_sys::Win32::Graphics::Gdi::WHITE_BRUSH;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Direct3D shows its frames right there, and nothing should come between them
#[test]
fn background_does_not_cover_the_picture() {
    let _guard = exclusive();
    let game = GameWindow::new();
    game.show();
    let color_after_erasing = || unsafe {
        let dc = GetDC(game.0);
        let whole = rect(0, 0, 400, 400);
        FillRect(dc, &whole, GetStockObject(WHITE_BRUSH));
        SendMessageA(game.0, WM_ERASEBKGND, dc as usize, 0);
        let color = GetPixel(dc, 5, 5);
        ReleaseDC(game.0, dc);
        color
    };
    game.enter(SQUARE);
    assert_eq!(color_after_erasing(), 0, "no frame yet");
    window::picture_shown();
    assert_eq!(color_after_erasing(), 0xffffff, "a frame is there");
    let color = subclass::unnoticed(color_after_erasing);
    assert_eq!(color, 0, "the window is just being rearranged");
    game.enter_stretched(SQUARE);
    window::picture_shown();
    assert_eq!(color_after_erasing(), 0, "the frame is in the canvas");
}

#[test]
fn mouse_messages_carry_game_coordinates() {
    let _guard = exclusive();
    let game = GameWindow::new();
    let view = game.enter((1024, 768));
    let (x, y) = (200, 100);
    let there = view.to_screen(POINT { x, y });
    let client = pack(there.x - view.monitor.left, there.y - view.monitor.top);

    // Client coordinates in ordinary messages, but screen coordinates in those of the wheel
    let screen = pack(there.x, there.y);
    for (msg, lp) in [
        (WM_MOUSEMOVE, client),
        (WM_LBUTTONDOWN, client),
        (WM_RBUTTONUP, client),
        (WM_MOUSEWHEEL, screen),
    ] {
        unsafe { SendMessageA(game.0, msg, 0, lp) };
        assert_eq!(game.received(msg)[0].1, pack(x, y), "message {msg:#x}");
    }

    // The overlay of Steam may be behind our procedure, and it covers the whole monitor
    set_overlay_of_steam(true);
    unsafe { SendMessageA(game.0, WM_MOUSEMOVE, 0, client) };
    assert_eq!(game.received(WM_MOUSEMOVE)[0].1, client);
}

/// What a second window procedure has found in the messages of the mouse
static SEEN: Mutex<Vec<LPARAM>> = Mutex::new(Vec::new());

unsafe extern "system" fn look_at_mouse(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_MOUSEMOVE {
        SEEN.lock().unwrap().push(lp);
    }
    DefWindowProcA(hwnd, msg, wp, lp)
}

type GetLong = unsafe extern "system" fn(HWND, WINDOW_LONG_PTR_INDEX) -> i32;
type SetLong = unsafe extern "system" fn(HWND, WINDOW_LONG_PTR_INDEX, i32) -> i32;
/// What the game calls: for ANSI, and for Unicode
const LONGS: [(GetLong, SetLong); 2] = [
    (screen::get_window_long_a, screen::set_window_long_a),
    (screen::get_window_long_w, screen::set_window_long_w),
];

/// A library may do that when there is a device already. It must not find the real monitor, and the
/// window has to stay a borderless one even if the game brings its first procedure back.
#[test]
fn game_can_change_its_window_procedure() {
    let _guard = exclusive();
    let games = [GameWindow::new(), GameWindow::unicode()];
    for (game, (get, set)) in games.into_iter().zip(LONGS) {
        let get = || unsafe { get(game.0, GWL_WNDPROC) };
        let set = |procedure| unsafe { set(game.0, GWL_WNDPROC, procedure) };
        let first = get();
        let view = game.enter((1024, 768));
        // It is nobody's business that there is one more
        assert_eq!(get(), first);
        let there = view.to_screen(POINT { x: 200, y: 100 });
        let there = pack(there.x - view.monitor.left, there.y - view.monitor.top);

        let new = look_at_mouse as *const () as i32;
        assert_eq!((set(new), get()), (first, new));
        unsafe { SendMessageA(game.0, WM_MOUSEMOVE, 0, there) };
        assert_eq!(take(&mut *SEEN.lock().unwrap()), [pack(200, 100)]);
        assert_eq!(game.received(WM_MOUSEMOVE), []);

        assert_eq!((set(first), get()), (new, first));
        unsafe { SendMessageA(game.0, WM_MOUSEMOVE, 0, there) };
        assert_eq!(game.received(WM_MOUSEMOVE)[0].1, pack(200, 100));
        unsafe { SetWindowPos(game.0, null_mut(), 5, 6, 700, 500, SWP_NOZORDER) };
        assert_eq!(window_rect(game.0), edges(view.monitor));
    }
}

/// Windows has to convert the messages for a procedure of the other kind, so this one gets in front of
/// everything
#[test]
fn window_procedure_of_the_other_kind_is_up_to_windows() {
    let _guard = exclusive();
    let game = GameWindow::new();
    game.enter((1024, 768));
    let (_, (get, set)) = (LONGS[0], LONGS[1]);
    let new = look_at_mouse as *const () as i32;
    unsafe {
        let before = set(game.0, GWL_WNDPROC, new);
        assert_eq!(get(game.0, GWL_WNDPROC), new);
        SendMessageW(game.0, WM_MOUSEMOVE, 0, pack(5, 6));
        assert_eq!(take(&mut *SEEN.lock().unwrap()), [pack(5, 6)]);
        assert_eq!(set(game.0, GWL_WNDPROC, before), new);
        SendMessageW(game.0, WM_MOUSEMOVE, 0, pack(5, 6));
    }
    assert_eq!(game.received(WM_MOUSEMOVE).len(), 1);
}

/// Many games keep the style of their window while they are in fullscreen, and bring it back later
#[test]
fn game_gets_the_style_from_before() {
    let _guard = exclusive();
    let game = GameWindow::new();
    game.enter_as(Role::Window, (640, 480));
    for (get, set) in LONGS {
        for (index, new) in [
            (GWL_STYLE, WS_POPUP),
            (GWL_EXSTYLE, WS_EX_DLGMODALFRAME),
            (GWL_USERDATA, 5),
        ] {
            let get = || unsafe { get(game.0, index) };
            let set = |value| unsafe { set(game.0, index, value) };
            let before = get();
            assert_eq!(set(new as i32), before);
            let now = get();
            assert_ne!(now, before);
            assert_eq!(set(before), now);
            assert_eq!(get(), before);
        }
        // Windows does not let anybody change the desktop, and zero is the sign for that
        let desktop = unsafe { GetDesktopWindow() };
        let style = unsafe { get(desktop, GWL_STYLE) };
        assert_ne!(style, 0);
        assert_eq!(unsafe { set(desktop, GWL_STYLE, style) }, 0);
    }
}

#[test]
fn game_is_told_its_own_resolution() {
    let _guard = exclusive();
    let game = GameWindow::new();
    game.enter((1024, 768));
    let told = |msg| game.received(msg)[0];

    let monitor = pack(1920, 1080);
    unsafe { SendMessageA(game.0, WM_SIZE, SIZE_RESTORED as usize, monitor) };
    assert_eq!(told(WM_SIZE), (SIZE_RESTORED as usize, pack(1024, 768)));
    unsafe { SendMessageA(game.0, WM_MOVE, 0, pack(5, 6)) };
    assert_eq!(told(WM_MOVE), (0, 0));
    // A minimised window has no size, and the game should know that it is minimised
    unsafe { SendMessageA(game.0, WM_SIZE, SIZE_MINIMIZED as usize, 0) };
    assert_eq!(told(WM_SIZE), (SIZE_MINIMIZED as usize, 0));
}

/// The desktop may get its own mode back while the game believes in another one, and Windows tells the
/// truth to everybody
#[test]
fn game_does_not_hear_about_the_mode_of_the_desktop() {
    let _guard = exclusive();
    let game = GameWindow::new();
    let truth = (32, pack(1920, 1080));
    let tell = || unsafe { SendMessageA(game.0, WM_DISPLAYCHANGE, truth.0, truth.1) };
    game.enter((800, 600));
    unsafe { screen::set_device_mode(Some(Mode::new((800, 600), 0))) };
    tell();
    assert_eq!(game.received(WM_DISPLAYCHANGE), [(32, pack(800, 600))]);

    unsafe { window::leave() };
    unsafe { screen::set_device_mode(None) };
    let before = game.received(WM_DISPLAYCHANGE).len();
    tell();
    assert_eq!(game.received(WM_DISPLAYCHANGE).len(), before + 1);
}

/// The real window is always as large as the monitor, so Windows has nothing to report when the
/// game goes from one resolution to another. The game still waits for the usual messages.
#[test]
fn new_mode_and_size_are_reported_as_windows_would() {
    let _guard = exclusive();
    let game = GameWindow::new();
    game.enter((1024, 768));
    let sizes = || game.received(WM_SIZE).len();
    let before = sizes();

    let mode = DEVMODEA {
        dmFields: DM_PELSWIDTH | DM_PELSHEIGHT,
        dmPelsWidth: 1280,
        dmPelsHeight: 720,
        ..Default::default()
    };
    unsafe { screen::change_display_settings_a(&mode, 0) };
    assert_eq!(game.received(WM_DISPLAYCHANGE)[0].1, pack(1280, 720));
    assert_eq!(window::current().unwrap().game, (1280, 720));
    assert_eq!(sizes(), before, "the window has not been resized yet");

    let resize = || unsafe { SetWindowPos(game.0, null_mut(), 0, 0, 1280, 720, SWP_NOZORDER) };
    resize();
    let restored = (SIZE_RESTORED as usize, pack(1280, 720));
    assert_eq!(game.received(WM_SIZE)[0], restored);
    resize();
    assert_eq!(sizes(), before + 1, "the second time the size is the same");
}

#[test]
fn game_cannot_move_resize_or_frame_the_window() {
    let _guard = exclusive();
    let game = GameWindow::new();
    let (_, monitor) = primary_monitor();
    game.enter((1024, 768));

    unsafe {
        SetWindowPos(game.0, HWND_TOPMOST, 10, 20, 300, 200, 0);
        assert_eq!(window_rect(game.0), edges(monitor));
        MoveWindow(game.0, 0, 0, 1024, 768, 1);
        assert_eq!(window_rect(game.0), edges(monitor));
        let topmost = GetWindowLongW(game.0, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST;
        assert_eq!(topmost, 0);

        SetWindowLongA(game.0, GWL_STYLE, (WS_OVERLAPPEDWINDOW | WS_VISIBLE) as i32);
        let style = GetWindowLongW(game.0, GWL_STYLE) as u32;
        assert_eq!(style & (WS_THICKFRAME | WS_SYSMENU), 0);
        assert_ne!(style & WS_CLIPCHILDREN, 0);
    }
}

/// Every message about the look of the window that has come so far, with the number of times
fn heard(game: &GameWindow) -> Vec<(u32, usize)> {
    [
        WM_STYLECHANGING,
        WM_STYLECHANGED,
        WM_WINDOWPOSCHANGING,
        WM_WINDOWPOSCHANGED,
        WM_NCCALCSIZE,
        WM_ERASEBKGND,
        WM_MOVE,
        WM_SIZE,
    ]
    .map(|msg| (msg, game.received(msg).len()))
    .to_vec()
}

/// A windowed device does nothing to the window, so there is nothing for the game to hear
#[test]
fn game_does_not_hear_of_our_changes() {
    let _guard = exclusive();
    let game = GameWindow::new();
    let child = GameWindow::child_of(&game);
    let before = [heard(&game), heard(&child)];
    for role in [Role::Screen, Role::Window] {
        child.enter_as(role, (1024, 768));
        child.enter_as(role, (800, 600));
        unsafe { window::leave() };
    }
    assert_eq!([heard(&game), heard(&child)], before);

    // What the game does itself is another matter
    unsafe { SetWindowPos(game.0, null_mut(), 0, 0, 300, 200, SWP_NOZORDER) };
    assert_ne!(heard(&game), before[0]);
}

/// Other threads of the game can send messages at any time. Windows itself sends an empty one to see
/// whether a window still responds.
#[test]
fn messages_about_something_else_get_through() {
    let _guard = exclusive();
    let game = GameWindow::new();
    game.enter((1024, 768));
    for msg in [WM_NULL, WM_APP] {
        subclass::unnoticed(|| unsafe { SendMessageA(game.0, msg, 1, 2) });
        unsafe { SendMessageA(game.0, msg, 3, 4) };
        assert_eq!(game.received(msg), [(3, 4), (1, 2)], "{msg:#x}");
    }
}

/// A game in a regular window knows how large its picture should be, but Windows wants to know the
/// size together with the frame. There are several ways to find that out.
#[test]
fn game_can_resize_its_regular_window() {
    let _guard = exclusive();
    let game = GameWindow::new();
    let (_, monitor) = primary_monitor();
    game.enter_as(Role::Window, (1024, 768));

    let by_its_own_style = || frame_size(WS_OVERLAPPEDWINDOW as i32);
    let by_the_style_of_the_window =
        || frame_size(unsafe { screen::get_window_long_a(game.0, GWL_STYLE) });
    let by_the_rectangles = || unsafe {
        let (mut outer, mut inner) = (RECT::default(), RECT::default());
        screen::get_window_rect(game.0, &mut outer);
        screen::get_client_rect(game.0, &mut inner);
        (
            outer.right - outer.left - inner.right,
            outer.bottom - outer.top - inner.bottom,
        )
    };
    type Way<'a> = &'a dyn Fn() -> (i32, i32);
    for (frame, (w, h)) in [
        (&by_its_own_style as Way, (1280, 720)),
        (&by_the_style_of_the_window, (800, 600)),
        (&by_the_rectangles, (1280, 960)),
    ] {
        let (dx, dy) = frame();
        assert!(dy > 0, "the game has a frame");
        unsafe { SetWindowPos(game.0, null_mut(), 9, 9, w + dx, h + dy, SWP_NOZORDER) };

        let view = window::current().unwrap();
        assert_eq!(view.game, (w, h));
        assert_eq!(edges(view.picture), edges(fit(monitor, (w, h))));
        assert_eq!(
            game.received(WM_SIZE)[0],
            (SIZE_RESTORED as usize, pack(w, h))
        );
        assert_eq!(window_rect(game.0), edges(monitor));
    }

    // Without a place for a picture, or without a new size
    let (dx, dy) = by_its_own_style();
    for (w, h, flags) in [
        (0, 300, 0),
        (300, 0, 0),
        (-1, 300, 0),
        (300, -1, 0),
        (300, 300, SWP_NOSIZE),
    ] {
        let flags = flags | SWP_NOZORDER;
        unsafe { SetWindowPos(game.0, null_mut(), 9, 9, w + dx, h + dy, flags) };
        assert_eq!(window::current().unwrap().game, (1280, 960), "{w}x{h}");
    }
}

#[test]
fn game_can_take_the_frame_from_its_regular_window() {
    let _guard = exclusive();
    let game = GameWindow::new();
    game.enter_as(Role::Window, (1024, 768));
    unsafe {
        SetWindowLongA(game.0, GWL_STYLE, (WS_POPUP | WS_VISIBLE) as i32);
        SetWindowPos(game.0, null_mut(), 0, 0, 1280, 720, SWP_NOZORDER);
    }
    assert_eq!(window::current().unwrap().game, (1280, 720));
}

/// Subclassing with the wrong family of functions would turn the window into one of the other kind
/// and garble its text.
#[test]
fn window_stays_ansi_or_unicode() {
    let _guard = exclusive();
    for (game, unicode) in [(GameWindow::new(), 0), (GameWindow::unicode(), 1)] {
        assert_eq!(unsafe { IsWindowUnicode(game.0) }, unicode);
        game.enter((1024, 768));
        assert!(subclass::find(game.0).is_some());
        assert_eq!(unsafe { IsWindowUnicode(game.0) }, unicode);
        unsafe { window::leave() };
    }
}

/// Windows hands out the handles of destroyed windows again
#[test]
fn destroyed_window_is_forgotten() {
    let _guard = exclusive();
    let game = GameWindow::new();
    game.enter((1024, 768));
    let hwnd = game.0;
    assert!(subclass::find(hwnd).is_some());
    drop(game);
    assert!(subclass::find(hwnd).is_none());
    // The cursor of the next window would be in the wrong place
    assert!(window::current().is_none());
}

/// A game may look whether its window is still topmost, and put it there again if it is not
#[test]
fn game_that_insists_on_a_topmost_window_does_not_hang() {
    let _guard = exclusive();
    let game = GameWindow::new();
    game.enter((1024, 768));
    let hwnd = game.0 as usize;
    let insist = move || unsafe {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let ex_style = GetWindowLongW(hwnd as HWND, GWL_EXSTYLE) as u32;
        // Without the limit it would never come back
        if ex_style & WS_EX_TOPMOST == 0 && COUNT.fetch_add(1, Relaxed) < 50 {
            let flags = SWP_NOMOVE | SWP_NOSIZE;
            SetWindowPos(hwnd as HWND, HWND_TOPMOST, 0, 0, 0, 0, flags);
        }
    };
    game.will_react_to(WM_WINDOWPOSCHANGED, insist);
    insist();
    let changes = game.received(WM_WINDOWPOSCHANGED).len();
    assert!(changes < 5, "{changes} changes instead of one");
    let ex_style = unsafe { GetWindowLongW(game.0, GWL_EXSTYLE) } as u32;
    assert_eq!(ex_style & WS_EX_TOPMOST, 0);
}
