//! The loader of Windows, which brings libraries into the process and takes them out again.

use std::arch::asm;
use windows_sys::Win32::System::Threading::CRITICAL_SECTION;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;

/// Whether Windows is loading or unloading a library on this thread, which means that somebody calls us
/// from a `DllMain`.
///
/// The thread holds a lock then, and no other thread can begin or end before it is free again. So
/// whoever waits for a thread in there waits forever. No function tells who has the lock, but it has
/// been in the same place in every 32-bit process of Windows for decades, and Wine has it there, too.
pub unsafe fn is_at_work() -> bool {
    let process: *const u8;
    asm!("mov {}, fs:[0x30]", out(reg) process, options(nostack, preserves_flags, readonly));
    let lock = *process.add(0xa0).cast::<*const CRITICAL_SECTION>();
    lock.as_ref()
        .is_some_and(|lock| lock.OwningThread as usize == GetCurrentThreadId() as usize)
}
