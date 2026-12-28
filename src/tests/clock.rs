//! Waiting for the monitor.

use crate::clock::Clock;
use crate::clock::KNOWN;
use crate::clock::PACE;
use crate::clock::Pace;
use crate::clock::Tick;
use crate::tests::helpers::exclusive;
use crate::tests::helpers::primary_monitor;
use crate::tests::helpers::set_clock;
use std::hint::spin_loop;
use std::ptr::null;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering::Relaxed;
use std::thread::sleep;
use std::time::Duration;
use std::time::Instant;
use windows_sys::Wdk::Graphics::Direct3D::D3DKMT_WAITFORVERTICALBLANKEVENT;
use windows_sys::Win32::Foundation::NTSTATUS;
use windows_sys::Win32::Graphics::Gdi::HMONITOR;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
use windows_sys::core::w;

type Output = *const D3DKMT_WAITFORVERTICALBLANKEVENT;

/// So long takes a picture of the monitor in `every_picture`
pub const PICTURE: Duration = Duration::from_millis(10);

pub unsafe extern "system" fn every_picture(_: Output) -> NTSTATUS {
    sleep(PICTURE);
    0
}

/// Every third picture gets lost
unsafe extern "system" fn almost_every_picture(_: Output) -> NTSTATUS {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let is_lost = COUNT.fetch_add(1, Relaxed) % 3 == 1;
    sleep(PICTURE * if is_lost { 2 } else { 1 });
    0
}

unsafe extern "system" fn at_once(_: Output) -> NTSTATUS {
    0
}

unsafe extern "system" fn very_late(_: Output) -> NTSTATUS {
    sleep(Duration::from_millis(150));
    0
}

unsafe extern "system" fn never(_: Output) -> NTSTATUS {
    -1
}

pub fn clock(tick: Tick) -> Clock {
    Clock {
        tick,
        adapter: 1,
        source: 0,
        period: PICTURE,
    }
}

/// How long it takes on average
pub fn time_of(count: u32, wait: impl Fn()) -> Duration {
    let start = Instant::now();
    (0..count).for_each(|_| wait());
    start.elapsed() / count
}

/// Whether something has taken as long as so many pictures. A picture takes a little longer than it
/// should, because the system does not wake up a thread at once.
#[track_caller]
pub fn expect_pictures(count: u32, time: Duration) {
    let picture = time_of(10, || assert_eq!(unsafe { every_picture(null()) }, 0));
    let expected = PICTURE * count - PICTURE / 2..picture * count + picture / 2;
    assert!(
        expected.contains(&time),
        "{time:?} instead of {count} pictures of {picture:?}"
    );
}

#[test]
fn clock_has_to_be_as_fast_as_a_monitor() {
    for (name, tick, is_one) in [
        ("every picture", every_picture as Tick, true),
        ("almost every picture", almost_every_picture, true),
        ("at once", at_once, false),
        ("very late", very_late, false),
        ("never", never, false),
    ] {
        assert_eq!(unsafe { clock(tick).works() }, is_one, "{name}");
    }
}

#[test]
fn game_waits_for_one_picture() {
    let _guard = exclusive();
    let clock = clock(every_picture);
    let time = time_of(5, || unsafe { clock.wait(1) });
    assert!((PICTURE..2 * PICTURE).contains(&time), "{time:?}");
}

/// A game may want each frame to stay for more than one picture. Some of them rely on that for their
/// speed.
#[test]
fn game_waits_for_as_many_pictures_as_it_wants() {
    let _guard = exclusive();
    for tick in [every_picture as Tick, never] {
        let clock = clock(tick);
        for pictures in 1..=4 {
            unsafe { clock.wait(pictures) };
            let time = time_of(4, || unsafe { clock.wait(pictures) });
            expect_pictures(pictures, time);
        }
    }
}

/// While the game was busy with its frame, the monitor has gone on
#[test]
fn pictures_that_are_gone_count_as_well() {
    let _guard = exclusive();
    let clock = clock(every_picture);
    for (busy, wanted, expected) in [(1, 4, 4), (3, 4, 4), (3, 2, 4), (5, 1, 6)] {
        unsafe { clock.wait(1) };
        let time = time_of(4, || unsafe {
            (0..busy).for_each(|_| _ = every_picture(null()));
            sleep(PICTURE / 10);
            clock.wait(wanted);
        });
        expect_pictures(expected, time);
    }
}

/// It must not stutter because of the clock
#[test]
fn game_goes_by_the_time_if_the_clock_loses_pictures() {
    let _guard = exclusive();
    let clock = clock(almost_every_picture);
    let wait = || unsafe { clock.wait(1) };
    let picture = time_of(20, || assert_eq!(unsafe { every_picture(null()) }, 0));
    let before = time_of(100, wait);
    let after = time_of(30, wait);
    let case = format!("a picture takes {picture:?}, the game {before:?} and later {after:?}");
    assert!(before > picture * 5 / 4, "{case}");
    assert!(
        (picture * 9 / 10..picture * 11 / 10).contains(&after),
        "{case}"
    );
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
    unsafe extern "system" fn every_millisecond(_: Output) -> NTSTATUS {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(1) {
            spin_loop();
        }
        0
    }
    let _guard = exclusive();
    let clock = Clock {
        period: Duration::from_millis(1),
        ..clock(every_millisecond)
    };
    for (busy, pictures) in [(0, 2), (2, 1)] {
        *PACE.lock().unwrap() = Pace::NEW;
        // Without any good picture there would be nothing to go by
        (0..50).for_each(|_| unsafe { clock.wait(1) });
        for _ in 0..60 {
            (0..busy).for_each(|_| _ = unsafe { every_millisecond(null()) });
            unsafe { clock.wait(pictures) };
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
        set_clock(Some(clock(tick)));
        unsafe { clock(tick).wait(1) };
        assert_eq!(KNOWN.lock().unwrap().is_some(), stays);
    }
}

#[test]
fn every_monitor_has_a_clock_of_its_own() {
    let _guard = exclusive();
    let monitor = primary_monitor().0 as usize;
    let clock = clock(every_picture);
    for (of, expected) in [(monitor, true), (monitor + 4, false)] {
        *KNOWN.lock().unwrap() = Some((of, Some(clock)));
        let found = unsafe { Clock::of(monitor as HMONITOR) };
        let is_this_one = found.is_some_and(|found| found.adapter == clock.adapter);
        assert_eq!(is_this_one, expected);
    }
}

/// The monitor may be off, and there are games that rely on it
#[test]
fn game_never_runs_as_fast_as_it_can() {
    let _guard = exclusive();
    for tick in [at_once as Tick, never] {
        let clock = clock(tick);
        let time = time_of(10, || unsafe { clock.wait(1) });
        assert!((PICTURE * 9 / 10..2 * PICTURE).contains(&time), "{time:?}");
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
    *KNOWN.lock().unwrap() = None;
    let clock = unsafe { Clock::of(primary_monitor().0) };
    assert_eq!(clock.is_some(), is_possible);
    if let Some(clock) = clock {
        let time = time_of(30, || unsafe { clock.wait(1) });
        let of_a_monitor = Duration::from_millis(2)..Duration::from_millis(50);
        assert!(of_a_monitor.contains(&time), "{time:?}");
    }
}
