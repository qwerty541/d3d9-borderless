//! Waiting for the monitor.

use crate::clock::Clock;
use crate::clock::KNOWN;
use crate::clock::PACE;
use crate::clock::Pace;
use crate::clock::Tick;
use crate::tests::helpers::exclusive;
use crate::tests::helpers::primary_monitor;
use crate::tests::helpers::set_clock;
use crate::tests::time::Instant;
use crate::tests::time::sleep;
use crate::tests::time::wait_for_real;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;
use windows_sys::Wdk::Graphics::Direct3D::D3DKMT_WAITFORVERTICALBLANKEVENT;
use windows_sys::Win32::Foundation::NTSTATUS;
use windows_sys::Win32::Graphics::Gdi::HMONITOR;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
use windows_sys::core::w;

type Output = *const D3DKMT_WAITFORVERTICALBLANKEVENT;

/// So long takes a picture of the monitor in `every_picture`, and it shows so many of them per second
pub const PICTURE: Duration = Duration::from_millis(10);
pub const RATE: u32 = 100;

/// A monitor goes on with its pictures, whether somebody waits for them or not
pub unsafe extern "system" fn every_picture(_: Output) -> NTSTATUS {
    sleep(PICTURE - Instant::now().since_last(PICTURE));
    0
}

/// Every fourth picture gets lost
unsafe extern "system" fn almost_every_picture(output: Output) -> NTSTATUS {
    every_picture(output);
    if Instant::now().since_last(PICTURE * 4).is_zero() {
        every_picture(output);
    }
    0
}

/// The machine is busy with something else most of the time
unsafe extern "system" fn a_picture_now_and_then(output: Output) -> NTSTATUS {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    if !COUNT.fetch_add(1, Relaxed).is_multiple_of(4) {
        sleep(PICTURE * 5);
    }
    every_picture(output)
}

unsafe extern "system" fn at_once(_: Output) -> NTSTATUS {
    0
}

unsafe extern "system" fn very_late(_: Output) -> NTSTATUS {
    sleep(PICTURE * 15);
    0
}

unsafe extern "system" fn never(_: Output) -> NTSTATUS {
    -1
}

/// A monitor that one cannot wait for, so Direct3D has to do it
pub const WITHOUT_TICK: Clock = Clock {
    tick: None,
    adapter: 1,
    source: 0,
    period: PICTURE,
};

pub fn clock(tick: Tick) -> Clock {
    Clock {
        tick: Some(tick),
        ..WITHOUT_TICK
    }
}

/// How long it takes on average from one time to the next
pub fn time_of(count: u32, wait: impl Fn()) -> Duration {
    wait();
    let start = Instant::now();
    (0..count).for_each(|_| wait());
    start.elapsed() / count
}

#[test]
fn clock_has_to_be_as_fast_as_a_monitor() {
    for (name, tick, is_one) in [
        ("every picture", every_picture as Tick, true),
        ("almost every picture", almost_every_picture, true),
        ("a picture now and then", a_picture_now_and_then, true),
        ("at once", at_once, false),
        ("very late", very_late, false),
        ("never", never, false),
    ] {
        let start = Instant::now();
        assert_eq!(unsafe { clock(tick).works() }, is_one, "{name}");
        // The game cannot begin before that
        assert!(start.elapsed() < Duration::from_secs(2), "{name}");
    }
}

#[test]
fn game_waits_for_one_picture() {
    let _guard = exclusive();
    let clock = clock(every_picture);
    assert_eq!(time_of(5, || unsafe { clock.wait(1, None) }), PICTURE);
}

/// A game may want each frame to stay for more than one picture. Some of them rely on that for their
/// speed.
#[test]
fn game_waits_for_as_many_pictures_as_it_wants() {
    let _guard = exclusive();
    for tick in [every_picture as Tick, never] {
        let clock = clock(tick);
        for pictures in 1..=4 {
            let time = time_of(4, || unsafe { clock.wait(pictures, None) });
            assert_eq!(time, PICTURE * pictures);
        }
    }
}

/// Without the DLL, the game would have switched the monitor to that rate
#[test]
fn game_waits_for_the_monitor_that_it_believes_in() {
    let _guard = exclusive();
    // This one shows a hundred pictures per second
    for (rate, pictures, expected) in [
        (1000, 1, PICTURE),
        (100, 1, PICTURE),
        (50, 1, PICTURE * 2),
        (50, 3, PICTURE * 6),
        (25, 1, PICTURE * 4),
        // Nearly the same rate, and nearly the half of it
        (98, 1, PICTURE),
        (49, 1, PICTURE * 2),
        (51, 1, PICTURE * 2),
        // It does not come out even
        (80, 1, PICTURE * 5 / 4),
        (80, 2, PICTURE * 5 / 2),
        (40, 1, PICTURE * 5 / 2),
        (96, 1, Duration::from_secs(1) / 96),
        (47, 1, Duration::from_secs(1) / 47),
    ] {
        for clock in [clock(every_picture), clock(never), WITHOUT_TICK] {
            // Direct3D would have waited before that
            let by_direct3d = clock.tick.is_none() && expected == PICTURE;
            let expected = if by_direct3d {
                Duration::ZERO
            } else {
                expected
            };
            let time = time_of(4, || unsafe { clock.wait(pictures, Some(rate)) });
            assert_eq!(time, expected, "{pictures} at {rate} Hz");
        }
    }
}

/// While the game was busy with its frame, the monitor has gone on
#[test]
fn pictures_that_are_gone_count_as_well() {
    let _guard = exclusive();
    let clock = clock(every_picture);
    for (busy, wanted, expected) in [(1, 4, 4), (3, 4, 4), (3, 2, 4), (5, 1, 6)] {
        let time = time_of(4, || unsafe {
            sleep(PICTURE * busy + PICTURE / 10);
            clock.wait(wanted, None);
        });
        assert_eq!(time, PICTURE * expected, "{busy} {wanted}");
    }
}

/// It must not stutter because of the clock
#[test]
fn game_goes_by_the_time_if_the_clock_loses_pictures() {
    let _guard = exclusive();
    let clock = clock(almost_every_picture);
    let wait = || unsafe { clock.wait(1, None) };
    // Every three of them take as long as four
    assert_eq!(time_of(99, wait), PICTURE * 4 / 3);
    assert_eq!(time_of(30, wait), PICTURE);
}

/// Every monitor loses a picture now and then, and a long one is not a lost one
#[test]
fn clock_is_given_up_only_if_it_loses_too_many_pictures() {
    let long = PICTURE * 3 / 2;
    for (lost, other, expected) in [
        (0, PICTURE, None),
        (5, PICTURE, None),
        (6, PICTURE, Some(PICTURE)),
        (6, long, Some(long)),
        (5, long, None),
        // There is no other picture to go by
        (100, PICTURE, None),
    ] {
        let mut pace = Pace::NEW;
        for i in 0..100 {
            assert_eq!(pace.by_time, None);
            pace.count(if i < lost { PICTURE * 2 } else { other }, PICTURE);
        }
        assert_eq!(pace.by_time, expected, "{lost} of 100");
    }
}

/// Only a game that wants to have every picture, and has its frames ready in time, can tell whether the
/// monitor loses some of them
#[test]
fn slow_game_does_not_blame_the_monitor() {
    let _guard = exclusive();
    let clock = clock(every_picture);
    for (busy, pictures) in [(0, 2), (2, 1)] {
        *PACE.lock().unwrap() = Pace::NEW;
        // Without any good picture there would be nothing to go by
        (0..50).for_each(|_| unsafe { clock.wait(1, None) });
        for _ in 0..60 {
            sleep(PICTURE * busy);
            unsafe { clock.wait(pictures, None) };
        }
        assert_eq!(PACE.lock().unwrap().by_time, None, "{busy} {pictures}");
    }
}

/// The next device may find another one
#[test]
fn clock_that_does_not_work_any_more_is_forgotten() {
    let _guard = exclusive();
    for (tick, stays) in [
        (every_picture as Tick, true),
        (at_once, true),
        (never, false),
    ] {
        set_clock(clock(tick));
        unsafe { clock(tick).wait(1, None) };
        assert_eq!(KNOWN.lock().unwrap().is_some(), stays);
    }
}

#[test]
fn every_monitor_has_a_clock_of_its_own() {
    let _guard = exclusive();
    let monitor = primary_monitor().0 as usize;
    let clock = clock(every_picture);
    for (of, expected) in [(monitor, true), (monitor + 4, false)] {
        *KNOWN.lock().unwrap() = Some((of, clock));
        let found = unsafe { Clock::of(monitor as HMONITOR) };
        assert_eq!(found.period == PICTURE, expected);
    }
}

/// The monitor may be off, and there are games that rely on it
#[test]
fn game_never_runs_as_fast_as_it_can() {
    let _guard = exclusive();
    for tick in [at_once as Tick, never] {
        let clock = clock(tick);
        assert_eq!(time_of(10, || unsafe { clock.wait(1, None) }), PICTURE);
    }
}

/// Wine does not have the function that this takes
#[test]
fn monitor_of_windows_is_a_clock() {
    let is_possible = unsafe {
        let name = c"D3DKMTWaitForVerticalBlankEvent".as_ptr().cast();
        GetProcAddress(GetModuleHandleW(w!("gdi32.dll")), name).is_some()
    };
    let _guard = exclusive();
    wait_for_real();
    // A machine that is very busy may take the monitor for a slow one
    let clock = (0..100).find_map(|_| {
        *KNOWN.lock().unwrap() = None;
        let clock = unsafe { Clock::of(primary_monitor().0) };
        // Wine knows the refresh rate as well
        let of_a_monitor = Duration::from_millis(2)..Duration::from_millis(50);
        assert!(of_a_monitor.contains(&clock.period), "{:?}", clock.period);
        clock.tick.map(|_| clock)
    });
    assert_eq!(clock.is_some(), is_possible);
    if let Some(clock) = clock {
        let one_wait = || time_of(1, || unsafe { clock.wait(1, None) });
        // One wait may come back late and the next one soon after that, but not all of them
        let times = [(); 30].map(|()| one_wait());
        let average = times.iter().sum::<Duration>() / times.len() as u32;
        assert!(average > Duration::from_millis(2), "{times:?}");
        // The monitor of a runner is a program too. If the others keep all processors busy, every wait
        // may take ten times as long for some seconds.
        assert!((0..1000).any(|_| one_wait() < Duration::from_millis(50)));
    }
}
