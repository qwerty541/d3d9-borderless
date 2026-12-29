//! What is known about the devices of the game, and which of them has the screen.
//!
//! The frames of one device, the owner, go to the borderless window. Any other device is left alone: the
//! game, or one of its libraries, may create a tiny device for its own needs while the main one is busy
//! with the picture. If another device covers the screen for a while, as that of a video, the first one
//! gets the window back afterwards.

use crate::back_buffer::BackBuffer;
use crate::clock::Clock;
use crate::com::Object;
use crate::d3d9::INTERVAL_FOUR;
use crate::d3d9::INTERVAL_THREE;
use crate::d3d9::INTERVAL_TWO;
use crate::d3d9::PresentParams;
use crate::screen;
use crate::screen::Mode;
use crate::view::Role;
use crate::view::View;
use crate::window;
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::HMONITOR;
use windows_sys::core::HRESULT;

/// What is known about one device
#[derive(Clone, Copy)]
pub struct Device {
    pub object: usize,
    /// The Direct3D object that the game has created it with
    pub factory: usize,
    /// Monitor and focus window from CreateDevice; Reset does not receive them
    pub monitor: usize,
    pub focus: usize,
    /// What the game asked for last time
    pub asked: PresentParams,
    /// `enter_late` gets one attempt per CreateDevice or Reset
    pub late_tried: bool,
    /// What the game has in the place of the real back buffer, if that is not the same
    pub back_buffer: Option<BackBuffer>,
    /// How it covers the monitor. Direct3D has got other parameters then than those that the game has
    /// asked for. Another device may have taken the monitor meanwhile.
    pub cover: Option<Cover>,
    /// The swap chain that has come with the device
    pub chain: usize,
    /// What the game has to wait for after a frame, because `Present` does not do that
    pub clock: Option<Clock>,
}

impl Device {
    /// The window that the frames go to, as far as the game knows
    pub fn window(&self) -> HWND {
        window::target(self.focus as HWND, self.asked.window)
    }

    pub fn monitor(&self) -> HMONITOR {
        window::monitor_of_device(self.monitor as HMONITOR, self.window())
    }

    /// How many pictures of the monitor each frame of the game has to last
    pub fn pictures(&self) -> u32 {
        match self.asked.interval {
            INTERVAL_TWO => 2,
            INTERVAL_THREE => 3,
            INTERVAL_FOUR => 4,
            _ => 1,
        }
    }
}

/// How a device covers the monitor
#[derive(Clone, Copy)]
pub struct Cover {
    /// The screen in the eyes of the game
    pub game: Mode,
    /// What the window is to the game
    pub role: Role,
}

impl Cover {
    /// The display mode that the device has brought along, in the eyes of the game
    pub fn mode(self) -> Option<Mode> {
        (self.role == Role::Fullscreen).then_some(self.game)
    }
}

static DEVICES: Mutex<Vec<Device>> = Mutex::new(Vec::new());

pub fn find(object: Object) -> Option<Device> {
    let devices = DEVICES.lock().unwrap();
    devices
        .iter()
        .copied()
        .find(|d| d.object == object as usize)
}

/// The device that this swap chain has come with
pub fn device_of(chain: Object) -> Option<Device> {
    let devices = DEVICES.lock().unwrap();
    devices.iter().copied().find(|d| d.chain == chain as usize)
}

pub fn remember(device: Device) {
    let mut devices = DEVICES.lock().unwrap();
    devices.retain(|d| d.object != device.object);
    devices.push(device);
}

/// Changes what is known about the device
pub fn update(object: Object, change: impl FnMut(&mut Device)) {
    let mut devices = DEVICES.lock().unwrap();
    devices
        .iter_mut()
        .filter(|d| d.object == object as usize)
        .for_each(change);
}

/// Returns whether the device has drawn into the borderless window
pub fn forget(object: Object) -> bool {
    let object = object as usize;
    DEVICES.lock().unwrap().retain(|d| d.object != object);
    let owner = OWNER.compare_exchange(object, 0, Relaxed, Relaxed);
    owner.is_ok()
}

/// The device whose frames go to the borderless window, or zero
static OWNER: AtomicUsize = AtomicUsize::new(0);

/// The borderless window, if `device` draws into it
pub fn view_of(device: Object) -> Option<View> {
    window::current().filter(|_| OWNER.load(Relaxed) == device as usize)
}

/// Whether this device, or the one that comes after the last one, decides what becomes of the screen
pub fn has_a_say(object: usize) -> bool {
    let owner = OWNER.load(Relaxed);
    owner == 0 || owner == object
}

/// Whether this device may take the screen now. The screen belongs to the last device that has asked for
/// it, until this one is gone or another window lies over its picture.
pub fn may_take_the_screen(device: &Device) -> bool {
    let has_it = |view: &View| OWNER.load(Relaxed) != 0 && window::is_visible(view.target);
    window::current()
        .filter(has_it)
        .is_none_or(|view| window::is_in_front(device.window(), view.target))
}

/// How the last device that is still there covers the monitor, or would do if it had the screen. Without a
/// window to show it does not get the screen.
pub fn last_cover() -> Option<Cover> {
    let devices = DEVICES.lock().unwrap();
    let mut visible = devices
        .iter()
        .rev()
        .filter(|d| window::is_visible(d.window()));
    visible.find_map(|device| device.cover)
}

/// The device is ready. Direct3D would have changed the display mode by now, or changed it back.
pub unsafe fn take_the_screen(device: usize, cover: Option<Cover>) {
    if let Some(cover) = cover {
        OWNER.store(device, Relaxed);
        screen::set_device_mode(cover.mode());
    } else if has_a_say(device) {
        leave_the_screen();
    }
}

/// The display mode ends with its device. If there is another one that covers the monitor, it is going
/// to get the window back with its next frame, so its mode is the current one from now on. Otherwise
/// the window stays as it is: most likely the game is about to create the next device.
pub unsafe fn leave_the_screen() {
    screen::set_device_mode(last_cover().and_then(Cover::mode));
}

/// Direct3D has refused everything. By now the borderless window may be a regular one, or that of a new
/// device that has never come. Then the screen is free.
pub unsafe fn failed(hr: HRESULT) -> HRESULT {
    let owner = find(OWNER.load(Relaxed) as Object);
    let target = window::current().map(|view| view.target);
    if owner.is_none_or(|owner| target != Some(owner.window())) {
        OWNER.store(0, Relaxed);
        leave_the_screen();
    }
    hr
}

/// The game goes on in a regular window, or in real fullscreen
pub unsafe fn give_the_window_back() {
    OWNER.store(0, Relaxed);
    window::leave();
}

/// Some tests leave a device behind, and the next test has nothing to do with it
#[cfg(test)]
pub fn start_over() {
    DEVICES.lock().unwrap().clear();
    OWNER.store(0, Relaxed);
}
