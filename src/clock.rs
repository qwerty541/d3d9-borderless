//! The monitor as a clock: it ticks whenever it is done with a picture.
//!
//! A game that draws in step with the monitor leaves the waiting to `Present`. In a window, Direct3D
//! waits first and hands the frame over afterwards. This is the very moment when Windows puts the
//! desktop together, so the frame comes too late for that and has to wait once more. By the time the
//! player sees it, the mouse is somewhere else.
//!
//! So the frame goes to the window at once, and the game waits here before it begins the next one.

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
    pub tick: Tick,
    /// The graphics card, and which of its outputs it is
    pub adapter: u32,
    pub source: u32,
    /// The time from one tick to the next
    pub period: Duration,
}

/// The last monitor that somebody has asked for. It takes a few pictures to try one.
pub static KNOWN: Mutex<Option<(usize, Option<Clock>)>> = Mutex::new(None);

/// A function that Wine may not have
unsafe fn find(name: &CStr) -> Option<usize> {
    let gdi = GetModuleHandleW(w!("gdi32.dll"));
    GetProcAddress(gdi, name.as_ptr().cast()).map(|f| f as usize)
}

impl Clock {
    /// `None` if one cannot wait for this monitor
    pub unsafe fn of(monitor: HMONITOR) -> Option<Self> {
        let mut known = KNOWN.lock().unwrap();
        match *known {
            Some((same, clock)) if same == monitor as usize => clock,
            _ => {
                let clock = Self::open(monitor);
                match clock {
                    Some(clock) => crate::log!(
                        "the monitor shows {:.0} pictures per second, the game waits for them",
                        1.0 / clock.period.as_secs_f64()
                    ),
                    None => crate::log!("Direct3D has to wait for the monitor"),
                }
                *known = Some((monitor as usize, clock));
                clock
            }
        }
    }

    unsafe fn open(monitor: HMONITOR) -> Option<Self> {
        let open = transmute::<usize, Open>(find(c"D3DKMTOpenAdapterFromHdc")?);
        let tick = transmute::<usize, Tick>(find(c"D3DKMTWaitForVerticalBlankEvent")?);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(monitor, (&raw mut info).cast()) == 0 {
            return None;
        }
        let mut output = D3DKMT_OPENADAPTERFROMHDC {
            hDc: CreateDCW(info.szDevice.as_ptr(), null(), null(), null()),
            ..Default::default()
        };
        let result = open(&mut output);
        DeleteDC(output.hDc);
        let mut mode = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        EnumDisplaySettingsW(info.szDevice.as_ptr(), ENUM_CURRENT_SETTINGS, &mut mode);
        // Windows may say 0 or 1, which stands for whatever the monitor likes best
        let rate = Some(mode.dmDisplayFrequency).filter(|&rate| rate > 1);
        let clock = Self {
            tick,
            adapter: output.hAdapter,
            source: output.VidPnSourceId,
            period: Duration::from_secs(1) / rate.unwrap_or(60),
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

    unsafe fn next_tick(&self) -> NTSTATUS {
        let output = D3DKMT_WAITFORVERTICALBLANKEVENT {
            hAdapter: self.adapter,
            hDevice: 0,
            VidPnSourceId: self.source,
        };
        (self.tick)(&output)
    }

    /// Lets the game wait until the monitor has shown its frame in so many pictures
    pub unsafe fn wait(&self, pictures: u32) {
        static LOGGED: Once = Once::new();
        let mut pace = PACE.lock().unwrap();
        let period = pace.by_time.unwrap_or(self.period);
        let ready = Instant::now();
        let frame = period * pictures;
        let last = pace.last.or(ready.checked_sub(frame)).unwrap_or(ready);
        let next = last + frame;
        // Some of the pictures may have come and gone while the game was busy
        let busy = ready - last;
        let gone = busy.as_nanos().checked_div(period.as_nanos());
        let mut left = u128::from(pictures).saturating_sub(gone.unwrap_or(0));
        let mut before = last;
        while pace.by_time.is_none() {
            let status = self.next_tick();
            let now = Instant::now();
            if status == 0 && now > before + period / 4 {
                if left > 1 {
                    (left, before) = (left - 1, now);
                    continue;
                }
                pace.last = Some(now);
                if ready < next && pictures == 1 {
                    pace.count(now - last, period);
                }
                return;
            }
            // The monitor is off, or it is not there any more
            let ms = (now - last).as_secs_f64() * 1000.0;
            LOGGED.call_once(|| {
                crate::log!("the monitor does not keep time: {status:#010x} after {ms:.1} ms")
            });
            if status != 0 {
                // The next `Reset` may find another one
                *KNOWN.lock().unwrap() = None;
            }
            break;
        }
        // Many games rely on the monitor for their speed, so they must not run as fast as they can
        sleep(next.saturating_duration_since(Instant::now()));
        pace.last = Some(next.max(ready));
    }
}

/// How the game has waited so far
pub struct Pace {
    /// When it went on the last time
    last: Option<Instant>,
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
