//! What the DLL exports.

use crate::D3DPERF_GetStatus;
use crate::FORWARDED;
use crate::real;

/// A name with a typo would crash the game at the first call, and nothing else would notice it
#[test]
fn forwarded_functions_exist_in_the_system_library() {
    for name in FORWARDED {
        assert_ne!(unsafe { real(name) }, 0, "{name:?}");
    }
    assert_ne!(unsafe { real(c"Direct3DCreate9") }, 0);
    assert_eq!(unsafe { real(c"NoSuchFunction") }, 0);
}

#[test]
fn forwarded_call_comes_back() {
    // Not zero only under a graphics debugger
    assert_eq!(unsafe { D3DPERF_GetStatus() }, 0);
}
