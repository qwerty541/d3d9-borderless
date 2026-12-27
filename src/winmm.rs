//! The functions of `winmm.dll`, for the second name of this DLL.
//!
//! Some games switch the monitor before they load Direct3D, and this DLL together with it. Under the
//! name of `winmm.dll` it is there earlier. Many old games need that library themselves. The overlay
//! of Steam needs it too, and gets into every game before the first instruction. Windows looks for it
//! in the folder of the game first.
//!
//! Whoever wants the real one gets it: all these functions jump there.

use crate::iat;
use crate::system_library;
use std::arch::naked_asm;
use std::ffi::CStr;
use std::path::Path;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::core::w;

/// The file name of the library
pub const NAME: &str = "winmm.dll";

const fn c_str(name: &str) -> &CStr {
    match CStr::from_bytes_with_nul(name.as_bytes()) {
        Ok(name) => name,
        Err(_) => panic!("a NUL has to be at the end"),
    }
}

/// A jump leaves the arguments on the stack as they are, so nobody has to know them
macro_rules! forward {
    ($($name:ident)+) => {
        $(
            #[unsafe(naked)]
            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn $name() {
                naked_asm!("jmp dword ptr [{}]", sym addresses::$name)
            }
        )+

        #[allow(non_upper_case_globals)]
        mod addresses {
            use super::AtomicUsize;
            $(pub static $name: AtomicUsize = AtomicUsize::new(0);)+
        }

        pub const FUNCTIONS: &[(&CStr, &AtomicUsize)] =
            &[$((c_str(concat!(stringify!($name), "\0")), &addresses::$name)),+];
    };
}

/// Looks for the real functions. One that this version of Windows does not have stays zero: a program
/// that calls it would not run with the real library either.
pub unsafe fn load() {
    let real = system_library(NAME);
    for (name, address) in FUNCTIONS {
        address.store(iat::exported(real.cast(), name), Relaxed);
    }
}

/// The player has put a file with the second name into the folder. Why has it not been loaded before
/// the one with the first name?
pub fn why_not_first(dir: &Path) -> Option<&'static str> {
    if !dir.join(NAME).is_file() {
        return None;
    }
    let module = unsafe { GetModuleHandleW(w!("winmm.dll")) };
    if module.is_null() {
        return Some("nobody has needed it yet");
    }
    let is_ours = iat::is_inside(&iat::module_path(module), dir);
    (!is_ours).then_some("too late, that of Windows is already loaded")
}

forward! {
    CloseDriver DefDriverProc DriverCallback DrvClose DrvDefDriverProc DrvGetModuleHandle
    DrvOpen DrvOpenA DrvSendMessage GetDriverFlags GetDriverModuleHandle NotifyCallbackData
    OpenDriver OpenDriverA PlaySound PlaySoundA PlaySoundW SendDriverMessage WOW32DriverCallback
    WOW32ResolveMultiMediaHandle WOWAppExit aux32Message auxGetDevCapsA auxGetDevCapsW
    auxGetNumDevs auxGetVolume auxOutMessage auxSetVolume joy32Message joyConfigChanged
    joyGetDevCapsA joyGetDevCapsW joyGetNumDevs joyGetPos joyGetPosEx joyGetThreshold
    joyReleaseCapture joySetCapture joySetThreshold mci32Message mciDriverNotify mciDriverYield
    mciExecute mciFreeCommandResource mciGetCreatorTask mciGetDeviceIDA
    mciGetDeviceIDFromElementIDA mciGetDeviceIDFromElementIDW mciGetDeviceIDW mciGetDriverData
    mciGetErrorStringA mciGetErrorStringW mciGetYieldProc mciLoadCommandResource mciSendCommandA
    mciSendCommandW mciSendStringA mciSendStringW mciSetDriverData mciSetYieldProc mid32Message
    midiConnect midiDisconnect midiInAddBuffer midiInClose midiInGetDevCapsA midiInGetDevCapsW
    midiInGetErrorTextA midiInGetErrorTextW midiInGetID midiInGetNumDevs midiInMessage
    midiInOpen midiInPrepareHeader midiInReset midiInStart midiInStop midiInUnprepareHeader
    midiOutCacheDrumPatches midiOutCachePatches midiOutClose midiOutGetDevCapsA
    midiOutGetDevCapsW midiOutGetErrorTextA midiOutGetErrorTextW midiOutGetID midiOutGetNumDevs
    midiOutGetVolume midiOutLongMsg midiOutMessage midiOutOpen midiOutPrepareHeader midiOutReset
    midiOutSetVolume midiOutShortMsg midiOutUnprepareHeader midiStreamClose midiStreamOpen
    midiStreamOut midiStreamPause midiStreamPosition midiStreamProperty midiStreamRestart
    midiStreamStop mixerClose mixerGetControlDetailsA mixerGetControlDetailsW mixerGetDevCapsA
    mixerGetDevCapsW mixerGetID mixerGetLineControlsA mixerGetLineControlsW mixerGetLineInfoA
    mixerGetLineInfoW mixerGetNumDevs mixerMessage mixerOpen mixerSetControlDetails mmDrvInstall
    mmGetCurrentTask mmTaskBlock mmTaskCreate mmTaskSignal mmTaskYield mmioAdvance mmioAscend
    mmioClose mmioCreateChunk mmioDescend mmioFlush mmioGetInfo mmioInstallIOProc16
    mmioInstallIOProcA mmioInstallIOProcW mmioOpenA mmioOpenW mmioRead mmioRenameA mmioRenameW
    mmioSeek mmioSendMessage mmioSetBuffer mmioSetInfo mmioStringToFOURCCA mmioStringToFOURCCW
    mmioWrite mmsystemGetVersion mod32Message mxd32Message sndPlaySoundA sndPlaySoundW
    tid32Message timeBeginPeriod timeEndPeriod timeGetDevCaps timeGetSystemTime timeGetTime
    timeKillEvent timeSetEvent waveInAddBuffer waveInClose waveInGetDevCapsA waveInGetDevCapsW
    waveInGetErrorTextA waveInGetErrorTextW waveInGetID waveInGetNumDevs waveInGetPosition
    waveInMessage waveInOpen waveInPrepareHeader waveInReset waveInStart waveInStop
    waveInUnprepareHeader waveOutBreakLoop waveOutClose waveOutGetDevCapsA waveOutGetDevCapsW
    waveOutGetErrorTextA waveOutGetErrorTextW waveOutGetID waveOutGetNumDevs waveOutGetPitch
    waveOutGetPlaybackRate waveOutGetPosition waveOutGetVolume waveOutMessage waveOutOpen
    waveOutPause waveOutPrepareHeader waveOutReset waveOutRestart waveOutSetPitch
    waveOutSetPlaybackRate waveOutSetVolume waveOutUnprepareHeader waveOutWrite wid32Message
    wod32Message
}
