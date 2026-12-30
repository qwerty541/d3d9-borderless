//! The end of a device.

use crate::back_buffer::references;
use crate::com::Object;
use crate::d3d9::unknown;
use crate::loader;
use crate::owner::find;
use crate::owner::forget;
use crate::owner::leave_the_screen;
use crate::owner::update;
use std::cell::Cell;

/// A `Release` of a device that has not come back yet
#[derive(Clone, Copy)]
struct Releasing {
    device: usize,
    /// Nobody else holds the device any more
    is_last: bool,
    hold: Hold,
}

/// Whether we hold the device ourselves until a `Release` has come back
#[derive(Clone, Copy, PartialEq)]
enum Hold {
    NotYet,
    Now,
    /// This is the call that gives our own reference back
    NotAgain,
}

thread_local! {
    /// What this thread is in the middle of
    // It is `const` already, but clippy does not see that on this target
    #[allow(clippy::missing_const_for_thread_local)]
    static RELEASING: Cell<Option<Releasing>> = const { Cell::new(None) };
}

/// Direct3D ends a device with its last reference, and the surfaces of ours have to go before that.
/// Nobody else knows about them, see `BackBuffer`, so this is not about who the others are and how
/// they count: the last reference is the last one.
///
/// Everything that belongs to a device holds a reference to it, and Direct3D gives that one back by
/// way of the vtable, so it comes through here as well.
///
/// The last reference of the game may not be the last one of all. An overlay notices it, though, and
/// gives back what it has in the middle of this call. That comes through here, too, and from then on
/// we hold the device ourselves. Otherwise it could end before we know.
pub unsafe extern "system" fn release(this: Object) -> u32 {
    let outer = RELEASING.get().filter(|call| call.device == this as usize);
    if outer.is_some_and(|outer| outer.is_last) {
        return unknown::release(this);
    }
    let (mut left, hold) = give_back(this, Hold::NotYet);
    if hold == Hold::Now {
        (left, _) = give_back(this, Hold::NotAgain);
    }
    match outer {
        _ if left == 0 => end(this),
        Some(outer) if outer.hold == Hold::NotYet => {
            unknown::add_ref(this);
            let hold = Hold::Now;
            RELEASING.set(Some(Releasing { hold, ..outer }));
        }
        // Our reference is nobody's business
        Some(outer) if outer.hold == Hold::Now => left -= 1,
        _ => {}
    }
    left
}

/// Gives back one reference. Returns how many are left, and whether we hold the device by now.
///
/// Nothing ends in a `DllMain`. The plug-in of Art of Murder that loads textures gives its device back
/// there, when the game unloads it, although Microsoft advises against that. No thread can end while
/// Windows is busy with a library, and at the end of the process they are all gone already, so a driver
/// that waits for one of its own waits forever. This is most likely what happened on the laptop of a
/// player: the window was gone, but for Steam the game was still running. So the last reference stays,
/// and the device with it. The game will not touch it any more.
unsafe fn give_back(device: Object, hold: Hold) -> (u32, Hold) {
    let is_last = references(device) == 1;
    if is_last && loader::is_at_work() {
        return (0, hold);
    }
    if is_last {
        free_back_buffer(device);
    }
    let outer = RELEASING.replace(Some(Releasing {
        device: device as usize,
        is_last,
        hold,
    }));
    let left = unknown::release(device);
    let call = RELEASING.replace(outer);
    (left, call.map_or(hold, |call| call.hold))
}

/// Nobody is going to use the back buffer any more
unsafe fn free_back_buffer(device: Object) {
    let mut back_buffer = None;
    update(device, |d| back_buffer = d.back_buffer.take());
    if let Some(back_buffer) = back_buffer {
        back_buffer.release(device);
    }
}

/// The device is gone
unsafe fn end(device: Object) {
    if let Some(known) = find(device) {
        crate::log!(
            "the device is gone{}",
            if loader::is_at_work() {
                ", but it stays in memory, because Windows is busy with a library of the game"
            } else if known.back_buffer.is_some() {
                // They must not be touched any more: they would look for the device
                ", but not the surfaces that the game has had for a back buffer"
            } else {
                ""
            }
        );
        if forget(device) {
            leave_the_screen();
        }
    }
}
