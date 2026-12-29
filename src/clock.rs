//! The monitor as a clock: it ticks whenever it is done with a picture.
//!
//! A game that draws in step with the monitor leaves the waiting to `Present`. In a window, Direct3D
//! waits first and hands the frame over afterwards. This is the very moment when Windows puts the
//! desktop together, so the frame comes too late for that and has to wait once more. By the time the
//! player sees it, the mouse is somewhere else.
//!
//! So the frame goes to the window at once, and the game waits here before it begins the next one.
//!
//! The monitor may also be faster than the one that the game believes in, because its display mode
//! has never been set. Such a game waits here for the time that it expects.

#[cfg(test)]
use crate::tests::time::Instant;
#[cfg(test)]
use crate::tests::time::sleep;
use std::ffi::CStr;
use std::mem::transmute;
use std::ptr::null;
use std::sync::Mutex;
use std::sync::Once;
#[cfg(not(test))]
use std::thread::sleep;
use std::time::Duration;
#[cfg(not(test))]
use std::time::Instant;
use windows_sys::Wdk::Graphics::Direct3D::D3DKMT_OPENADAPTERFROMHDC;
use windows_sys::Wdk::Graphics::Direct3D::D3DKMT_WAITFORVERTICALBLANKEVENT;
use windows_sys::Win32::Foundation::NTSTATUS;
use windows_sys::Win32::Graphics::Gdi::CreateDCW;
use windows_sys::Win32::Graphics::Gdi::DEVMODEW;
use windows_sys::Win32::Graphics::Gdi::DeleteDC;
use windows_sys::Win32::Graphics::Gdi::ENUM_CURRENT_SETTINGS;
use windows_sys::Win32::Graphics::Gdi::EnumDisplaySettingsW;
use windows_sys::Win32::Graphics::Gdi::GetMonitorInfoW;
use windows_sys::Win32::Graphics::Gdi::HMONITOR;
use windows_sys::Win32::Graphics::Gdi::MONITORINFOEXW;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
use windows_sys::core::w;

type Open = unsafe extern "system" fn(*mut D3DKMT_OPENADAPTERFROMHDC) -> NTSTATUS;
/// Waits until the monitor is done with its picture
pub type Tick = unsafe extern "system" fn(*const D3DKMT_WAITFORVERTICALBLANKEVENT) -> NTSTATUS;

#[derive(Clone, Copy)]
pub struct Clock {
    /// Nothing if one cannot wait for this monitor. Then Direct3D has to do it as well as it can.
    pub tick: Option<Tick>,
    /// The graphics card, and which of its outputs it is
    pub adapter: u32,
    pub source: u32,
    /// The time from one tick to the next
    pub period: Duration,
}

/// The last monitor that somebody has asked for. It takes a few pictures to try one.
pub static KNOWN: Mutex<Option<(usize, Clock)>> = Mutex::new(None);

/// A function that Wine may not have
unsafe fn find(name: &CStr) -> Option<usize> {
    let gdi = GetModuleHandleW(w!("gdi32.dll"));
    GetProcAddress(gdi, name.as_ptr().cast()).map(|f| f as usize)
}

impl Clock {
    pub unsafe fn of(monitor: HMONITOR) -> Self {
        let mut known = KNOWN.lock().unwrap();
        if let Some((_, clock)) = known.filter(|&(same, _)| same == monitor as usize) {
            return clock;
        }
        let clock = Self::open(monitor);
        let who = match clock.tick {
            Some(_) => "the game waits",
            None => "Direct3D has to wait",
        };
        let rate = 1.0 / clock.period.as_secs_f64();
        crate::log!("the monitor shows {rate:.0} pictures per second, {who} for them");
        *known = Some((monitor as usize, clock));
        clock
    }

    unsafe fn open(monitor: HMONITOR) -> Self {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        GetMonitorInfoW(monitor, (&raw mut info).cast());
        let mut mode = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        EnumDisplaySettingsW(info.szDevice.as_ptr(), ENUM_CURRENT_SETTINGS, &mut mode);
        // Windows may say 0 or 1, which stands for whatever the monitor likes best
        let rate = Some(mode.dmDisplayFrequency).filter(|&rate| rate > 1);
        let clock = Self {
            tick: None,
            adapter: 0,
            source: 0,
            period: Duration::from_secs(1) / rate.unwrap_or(60),
        };
        clock.with_tick(info.szDevice.as_ptr()).unwrap_or(clock)
    }

    /// The same with something that ticks, if there is anything
    unsafe fn with_tick(self, monitor: *const u16) -> Option<Self> {
        let open = transmute::<usize, Open>(find(c"D3DKMTOpenAdapterFromHdc")?);
        let tick = transmute::<usize, Tick>(find(c"D3DKMTWaitForVerticalBlankEvent")?);
        let mut output = D3DKMT_OPENADAPTERFROMHDC {
            hDc: CreateDCW(monitor, null(), null(), null()),
            ..Default::default()
        };
        let result = open(&mut output);
        DeleteDC(output.hDc);
        let clock = Self {
            tick: Some(tick),
            adapter: output.hAdapter,
            source: output.VidPnSourceId,
            ..self
        };
        (result >= 0 && clock.works()).then_some(clock)
    }

    /// Whether it ticks as a monitor would
    pub unsafe fn works(&self) -> bool {
        // Nobody knows how far the monitor has got with its picture now
        if self.next_tick() != 0 {
            return false;
        }
        // Some monitors lose a picture now and then, and a machine that is busy with the start of a
        // game may miss a lot of them. But the player does not want to wait for long.
        let as_expected = self.period / 2..self.period * 4;
        let start = Instant::now();
        let (mut last, mut good) = (start, 0);
        for _ in 0..60 {
            if self.next_tick() != 0 || start.elapsed() > Duration::from_secs(1) {
                return false;
            }
            let now = Instant::now();
            good += u32::from(as_expected.contains(&(now - last)));
            if good == 3 {
                return true;
            }
            last = now;
        }
        false
    }

    /// Zero if that has worked
    unsafe fn next_tick(&self) -> NTSTATUS {
        let output = D3DKMT_WAITFORVERTICALBLANKEVENT {
            hAdapter: self.adapter,
            hDevice: 0,
            VidPnSourceId: self.source,
        };
        self.tick.map_or(-1, |tick| tick(&output))
    }

    /// Lets the game wait until its frame has been there for so many pictures of the monitor that the game
    /// believes in. This one shows `rate` of them per second, if the game has asked for that.
    pub unsafe fn wait(&self, pictures: u32, rate: Option<u32>) {
        let mut pace = PACE.lock().unwrap();
        let period = pace.by_time.unwrap_or(self.period);
        let (frame, ticks) = time_of_frame(period, pictures, rate);
        if pace.rate != rate {
            pace.rate = rate;
            if let Some(rate) = rate.filter(|_| frame > period * pictures) {
                crate::log!("the game waits longer: it has asked for {rate} pictures per second");
            }
        }
        if self.tick.is_none() && ticks == Some(1) {
            // Direct3D has done it
            return;
        }
        let ready = Instant::now();
        let last = pace.last.or(ready.checked_sub(frame)).unwrap_or(ready);
        let next = last + frame;
        let ticks = ticks.filter(|_| self.tick.is_some() && pace.by_time.is_none());
        let now = match ticks.and_then(|ticks| self.wait_for_ticks(ticks, last, ready)) {
            Some(now) => {
                if ready < next && ticks == Some(1) {
                    pace.count(now - last, period);
                }
                now
            }
            None => {
                // Many games rely on the monitor for their speed, so they must not run as fast as they can
                sleep(next.saturating_duration_since(Instant::now()));
                next.max(ready)
            }
        };
        pace.last = Some(now);
    }

    /// Waits for as many ticks since the last frame, and returns the time of the last one. Returns nothing
    /// if the clock does not work any more.
    unsafe fn wait_for_ticks(&self, count: u32, last: Instant, ready: Instant) -> Option<Instant> {
        // Some of them may have come and gone while the game was busy
        let busy = (ready - last).as_nanos();
        let gone = busy.checked_div(self.period.as_nanos()).unwrap_or(0);
        let left = u128::from(count).saturating_sub(gone).max(1);
        let mut before = last;
        for _ in 0..left {
            let status = self.next_tick();
            let now = Instant::now();
            if status != 0 || now <= before + self.period / 4 {
                // The monitor is off, or it is not there any more
                static LOGGED: Once = Once::new();
                let ms = (now - last).as_secs_f64() * 1000.0;
                LOGGED.call_once(|| {
                    crate::log!("the monitor does not keep time: {status:#010x} after {ms:.1} ms")
                });
                if status != 0 {
                    // The next `Reset` may find another one
                    *KNOWN.lock().unwrap() = None;
                }
                return None;
            }
            before = now;
        }
        Some(before)
    }
}

/// How long a frame has to be there, and for how many pictures of the monitor if that comes out even
fn time_of_frame(period: Duration, pictures: u32, rate: Option<u32>) -> (Duration, Option<u32>) {
    let wanted = rate.map_or(period, |rate| Duration::from_secs(1) / rate);
    // A monitor cannot be faster than it is
    let ratio = wanted.div_duration_f64(period).max(1.0);
    let whole = ratio.round();
    // Nobody can tell 59 pictures per second from 60
    if (ratio / whole - 1.0).abs() < 0.03 {
        let ticks = whole as u32 * pictures;
        (period * ticks, Some(ticks))
    } else {
        (wanted * pictures, None)
    }
}

/// How the game has waited so far
pub struct Pace {
    /// When it went on the last time
    last: Option<Instant>,
    /// The refresh rate that it has asked for lately
    rate: Option<u32>,
    /// How many pictures the clock has shown lately, how long they took, and how many it has lost
    shown: u32,
    time: Duration,
    lost: u32,
    /// The time of a picture, if the game has to do without the clock
    pub by_time: Option<Duration>,
}

pub static PACE: Mutex<Pace> = Mutex::new(Pace::NEW);

impl Pace {
    pub const NEW: Self = Self {
        last: None,
        rate: None,
        shown: 0,
        time: Duration::ZERO,
        lost: 0,
        by_time: None,
    };

    /// The clock of some virtual monitors, such as that of Windows Server 2025, loses pictures now and
    /// then. The game would stutter.
    pub fn count(&mut self, picture: Duration, period: Duration) {
        if picture > period * 3 / 2 {
            self.lost += 1;
        } else {
            self.shown += 1;
            self.time += picture;
        }
        if self.shown + self.lost < 100 {
            return;
        }
        if self.lost > 5 && self.shown > 0 {
            let lost = self.lost;
            crate::log!(
                "the monitor has lost {lost} of 100 pictures, the game goes by the time now"
            );
            self.by_time = Some(self.time / self.shown);
        }
        (self.shown, self.time, self.lost) = (0, Duration::ZERO, 0);
    }
}
