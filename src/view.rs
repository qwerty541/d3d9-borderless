//! The mapping between the monitor and the screen of the game.
//!
//! The game believes that it runs on, say, a 1024x768 screen with the origin at (0, 0). Its picture is
//! somewhere on the monitor, stretched, and most likely with black bars around.

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::LPARAM;
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;

/// What the borderless window is in the eyes of the game
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Role {
    /// The window of a fullscreen device: Direct3D makes it as large as the screen
    Fullscreen,
    /// A window that the game itself has made as large as the screen
    Screen,
    /// A regular window with its client area at (0, 0). It is as large as the game wants it to be.
    Window,
}

#[derive(Clone, Copy)]
pub struct View {
    pub root: HWND,
    pub target: HWND,
    /// Null if there is no need for one
    pub canvas: HWND,
    /// Whether Direct3D stretches the frames by itself
    pub stretched: bool,
    /// Whether the windows have been in their places at least once
    pub arranged: bool,
    pub role: Role,
    /// The resolution that the game asked for
    pub game: (i32, i32),
    pub monitor: RECT,
    /// Where the picture is on the monitor
    pub picture: RECT,
    /// The part of the game screen that the cursor cannot leave: the whole of it, or what is
    /// between the black bars if the game draws them by itself
    pub area: RECT,
}

// An HWND is just an identifier, so it can be shared between threads
unsafe impl Send for View {}
unsafe impl Sync for View {}

/// The whole game screen in its own coordinates
pub fn whole(game: (i32, i32)) -> RECT {
    RECT {
        left: 0,
        top: 0,
        right: game.0,
        bottom: game.1,
    }
}

/// `v * a / b`, rounded down. Games may ask for points that are far away from any screen.
pub fn scale(v: i32, a: i32, b: i32) -> i32 {
    let exact = (i64::from(v) * i64::from(a)).div_euclid(i64::from(b.max(1)));
    exact.clamp(i32::MIN.into(), i32::MAX.into()) as i32
}

/// The first pixel of the monitor that belongs to pixel `v` of the game, along one axis. The
/// picture goes from `from` to `to` on the monitor and is `size` pixels large for the game.
fn first_pixel(v: i32, from: i32, to: i32, size: i32) -> i32 {
    // The division is rounded up
    from.saturating_sub(scale(v.saturating_neg(), to - from, size))
}

impl View {
    pub fn manages(&self, hwnd: HWND) -> bool {
        hwnd == self.root || hwnd == self.target
    }

    /// The window that the frames go to
    pub fn window(&self) -> HWND {
        if self.canvas.is_null() {
            self.target
        } else {
            self.canvas
        }
    }

    pub fn monitor_size(&self) -> (i32, i32) {
        let m = self.monitor;
        (m.right - m.left, m.bottom - m.top)
    }

    /// Where the picture is in `target`
    pub fn picture_in_window(&self) -> RECT {
        let (m, p) = (self.monitor, self.picture);
        RECT {
            left: p.left - m.left,
            top: p.top - m.top,
            right: p.right - m.left,
            bottom: p.bottom - m.top,
        }
    }

    pub fn has_bars(&self) -> bool {
        edges(&self.picture) != edges(&self.monitor)
    }

    /// A point on the monitor -> a point on the game screen
    pub fn to_game(self, p: POINT) -> POINT {
        let (picture, area) = (self.picture, self.area);
        let axis =
            |v: i32, from: i32, to: i32, size| scale(v.saturating_sub(from), size, to - from);
        let x = axis(p.x, picture.left, picture.right, self.game.0);
        let y = axis(p.y, picture.top, picture.bottom, self.game.1);
        POINT {
            x: x.clamp(area.left, area.right - 1),
            y: y.clamp(area.top, area.bottom - 1),
        }
    }

    /// Where the cursor can move on the monitor
    pub fn cursor_rect(&self) -> RECT {
        let (picture, area) = (self.picture, self.area);
        let x = |v| first_pixel(v, picture.left, picture.right, self.game.0);
        let y = |v| first_pixel(v, picture.top, picture.bottom, self.game.1);
        RECT {
            left: x(area.left),
            top: y(area.top),
            right: x(area.right),
            bottom: y(area.bottom),
        }
    }

    /// A point on the game screen -> the middle of the matching area on the monitor. `to_game`
    /// leads back to exactly the same point, unless the monitor is smaller than the game screen.
    pub fn to_screen(self, p: POINT) -> POINT {
        let axis = |v: i32, from: i32, to: i32, size: i32| {
            let first = first_pixel(v, from, to, size);
            let next = first_pixel(v.saturating_add(1), from, to, size);
            first + (next.saturating_sub(first) - 1).max(0) / 2
        };
        POINT {
            x: axis(p.x, self.picture.left, self.picture.right, self.game.0),
            y: axis(p.y, self.picture.top, self.picture.bottom, self.game.1),
        }
    }

    /// Where to put the cursor when the game asks for point `p` on its screen. A cursor that is
    /// already there stays where it is: a game pixel is larger than a monitor pixel, and slow
    /// mouse movements would get lost.
    pub fn cursor_target(self, p: POINT) -> POINT {
        let mut now = POINT::default();
        unsafe { GetCursorPos(&mut now) };
        self.cursor_target_from(now, p)
    }

    pub fn cursor_target_from(self, now: POINT, p: POINT) -> POINT {
        let game = self.to_game(now);
        if (game.x, game.y) == (p.x, p.y) {
            now
        } else {
            self.to_screen(p)
        }
    }
}

/// The largest rectangle with the aspect ratio of the game that fits the monitor
pub fn fit(monitor: RECT, game: (i32, i32)) -> RECT {
    let (mw, mh) = (monitor.right - monitor.left, monitor.bottom - monitor.top);
    let (w, h) = if mw * game.1 > mh * game.0 {
        (mh * game.0 / game.1, mh)
    } else {
        (mw, mw * game.1 / game.0)
    };
    let left = monitor.left + (mw - w) / 2;
    let top = monitor.top + (mh - h) / 2;
    RECT {
        left,
        top,
        right: left + w,
        bottom: top + h,
    }
}

/// (left, top, right, bottom), because `RECT` cannot be compared
pub fn edges(r: &RECT) -> (i32, i32, i32, i32) {
    (r.left, r.top, r.right, r.bottom)
}

/// Two coordinates in one message parameter
pub fn pack(x: i32, y: i32) -> LPARAM {
    (((y as u16 as u32) << 16) | x as u16 as u32) as LPARAM
}

pub fn unpack(packed: LPARAM) -> POINT {
    POINT {
        x: packed as i16 as i32,
        y: (packed >> 16) as i16 as i32,
    }
}
