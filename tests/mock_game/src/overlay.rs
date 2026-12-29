//! A stand-in for the overlays that Steam, Discord and others put into a game to draw over its
//! picture. It gets between the game and Direct3D, as this project does, and the two must not
//! lead to each other in a circle.
//!
//! It begins with `Direct3DCreate9`, finds `CreateDevice` in the object that comes out, and
//! `Reset`, `Present` and `Release` in the device. For each of them it has one replacement and one
//! pointer to the original, and looks at the methods again whenever a new object appears.
//!
//! Like the counter of frames of a real one, a small white rectangle is always there, near the upper
//! right corner of the back buffer. Shift+Tab opens and closes the overlay: a white line at the left
//! edge is all that there is to see.
//!
//! What it creates for that holds the device, so it has to notice when nobody else does any more. An
//! overlay with jumps counts the references whenever somebody gives one back. It holds the device
//! itself, too, and not only by its pictures. Another one just looks at what is left.

use std::ffi::c_void;
use std::mem::forget;
use std::mem::transmute;
use std::ptr::copy_nonoverlapping;
use std::ptr::null;
use std::ptr::null_mut;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering::Relaxed;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Foundation::HWND;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D9::D3DBACKBUFFER_TYPE_MONO;
use windows::Win32::Graphics::Direct3D9::D3DFMT_X8R8G8B8;
use windows::Win32::Graphics::Direct3D9::D3DPOOL_DEFAULT;
use windows::Win32::Graphics::Direct3D9::IDirect3DDevice9;
use windows::Win32::Graphics::Direct3D9::IDirect3DSurface9;
use windows::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows::Win32::System::LibraryLoader::GetModuleHandleA;
use windows::Win32::System::LibraryLoader::GetProcAddress;
use windows::Win32::System::LibraryLoader::LoadLibraryA;
use windows::Win32::System::Memory::PAGE_EXECUTE_READWRITE;
use windows::Win32::System::Memory::VirtualProtect;
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_TAB;
use windows::Win32::UI::WindowsAndMessaging::GCL_HCURSOR;
use windows::Win32::UI::WindowsAndMessaging::HCURSOR;
use windows::Win32::UI::WindowsAndMessaging::IDC_ARROW;
use windows::Win32::UI::WindowsAndMessaging::LoadCursorW;
use windows::Win32::UI::WindowsAndMessaging::SetClassLongA;
use windows::Win32::UI::WindowsAndMessaging::SetCursor;
use windows::Win32::UI::WindowsAndMessaging::ShowCursor;
use windows::core::Interface;
use windows::core::Result;
use windows::core::s;

type Object = *mut *mut usize;
type Handle = *mut c_void;
type Params = *mut c_void;

/// Whether the overlay puts jumps at the beginning of the methods. Otherwise it changes the
/// addresses in the vtables.
static JUMPS: AtomicBool = AtomicBool::new(true);
/// Whether the overlay is still waiting for the library of Windows to come
static WAITING: AtomicBool = AtomicBool::new(false);
static FRAMES: AtomicU32 = AtomicU32::new(0);
static OPEN: AtomicBool = AtomicBool::new(false);

const WHITE: u32 = 0xffffffff;

/// Pictures for the overlay, with the device that they belong to. Each holds a reference to the device.
struct Pictures {
    device: usize,
    surfaces: Vec<IDirect3DSurface9>,
}

/// How many there are
const COUNT: usize = 2;

// Everything is called from the thread that draws
unsafe impl Send for Pictures {}

static PICTURES: Mutex<Option<Pictures>> = Mutex::new(None);

/// Forgets the pictures, if they belong to this device
unsafe fn give_back(device: Object) {
    let pictures = PICTURES
        .lock()
        .unwrap()
        .take_if(|pictures| pictures.device == device as usize);
    let holds_device = pictures.is_some() && JUMPS.load(Relaxed);
    // Not while the lock is held: this leads to `release`
    drop(pictures);
    if holds_device {
        unsafe { original_release(device) };
    }
}

/// How many references to this device belong to the overlay
fn own_references(device: Object) -> u32 {
    // The lock is taken while the pictures are being created
    match PICTURES.try_lock().as_deref() {
        Ok(Some(pictures)) if pictures.device == device as usize => {
            pictures.surfaces.len() as u32 + u32::from(JUMPS.load(Relaxed))
        }
        _ => 0,
    }
}

/// `jmp` and a distance
type Jump = [u8; 5];

unsafe fn write<const N: usize>(address: usize, bytes: [u8; N]) {
    let (page, mut old) = (address as *const c_void, Default::default());
    unsafe {
        VirtualProtect(page, N, PAGE_EXECUTE_READWRITE, &mut old).unwrap();
        copy_nonoverlapping(bytes.as_ptr(), address as *mut u8, N);
        VirtualProtect(page, N, old, &mut old).unwrap();
        let _ = FlushInstructionCache(GetCurrentProcess(), Some(page), N);
    }
}

/// One function that the overlay replaces, wherever it finds it
struct Hook {
    /// The last function that was found
    original: AtomicUsize,
    /// Functions that begin with a jump to the overlay now, with what they began with
    jumps: Mutex<Vec<(usize, Jump)>>,
}

impl Hook {
    const fn new() -> Self {
        Self {
            original: AtomicUsize::new(0),
            jumps: Mutex::new(Vec::new()),
        }
    }

    unsafe fn put_jump(&self, function: usize, replacement: usize) {
        let mut jumps = self.jumps.lock().unwrap();
        if jumps.iter().any(|(known, _)| *known == function) {
            return;
        }
        jumps.push((function, unsafe { *(function as *const Jump) }));
        drop(jumps);
        self.original.store(function, Relaxed);
        unsafe { write(function, jump(function, replacement)) };
    }

    unsafe fn replace_method(&self, object: Object, index: usize, replacement: usize) {
        unsafe {
            let slot = (*object).add(index);
            if JUMPS.load(Relaxed) {
                self.put_jump(*slot, replacement);
            } else if *slot != replacement {
                self.original.store(*slot, Relaxed);
                write(slot as usize, replacement.to_ne_bytes());
            }
        }
    }

    /// Lets the original run. While it does, the jump at its beginning is not there.
    unsafe fn with_original<R>(&self, replacement: usize, call: impl FnOnce(usize) -> R) -> R {
        let original = self.original.load(Relaxed);
        let beginning = self
            .jumps
            .lock()
            .unwrap()
            .iter()
            .find(|(function, _)| *function == original)
            .map(|(_, beginning)| *beginning);
        let Some(beginning) = beginning else {
            return call(original);
        };
        unsafe { write(original, beginning) };
        let result = call(original);
        unsafe { write(original, jump(original, replacement)) };
        result
    }
}

fn jump(from: usize, to: usize) -> Jump {
    let [a, b, c, d] = to.wrapping_sub(from + 5).to_le_bytes();
    [0xe9, a, b, c, d]
}

static CREATE9: Hook = Hook::new();
static CREATE_DEVICE: Hook = Hook::new();
static RESET: Hook = Hook::new();
static PRESENT: Hook = Hook::new();
static RELEASE: Hook = Hook::new();

unsafe extern "system" fn direct3d_create9(version: u32) -> Object {
    type Function = unsafe extern "system" fn(u32) -> Object;
    let ours = direct3d_create9 as *const () as usize;
    unsafe {
        let object = CREATE9.with_original(ours, |f| {
            // The library of the game is going to load that of Windows
            if WAITING.swap(false, Relaxed) {
                hook_library(windows_library());
            }
            transmute::<usize, Function>(f)(version)
        });
        if !object.is_null() {
            CREATE_DEVICE.replace_method(object, 16, create_device as *const () as usize);
        }
        object
    }
}

unsafe extern "system" fn create_device(
    this: Object,
    adapter: u32,
    kind: i32,
    focus: Handle,
    flags: u32,
    params: Params,
    out: *mut Object,
) -> i32 {
    type Method =
        unsafe extern "system" fn(Object, u32, i32, Handle, u32, Params, *mut Object) -> i32;
    let ours = create_device as *const () as usize;
    unsafe {
        let result = CREATE_DEVICE.with_original(ours, |f| {
            transmute::<usize, Method>(f)(this, adapter, kind, focus, flags, params, out)
        });
        if result >= 0 {
            RESET.replace_method(*out, 16, reset as *const () as usize);
            PRESENT.replace_method(*out, 17, present as *const () as usize);
            RELEASE.replace_method(*out, 2, release as *const () as usize);
        }
        result
    }
}

unsafe extern "system" fn reset(this: Object, params: Params) -> i32 {
    type Method = unsafe extern "system" fn(Object, Params) -> i32;
    let ours = reset as *const () as usize;
    unsafe {
        // Otherwise there would be no reset
        give_back(this);
        RESET.with_original(ours, |f| transmute::<usize, Method>(f)(this, params))
    }
}

type CountMethod = unsafe extern "system" fn(Object) -> u32;

/// Past the overlay itself
unsafe fn original_release(this: Object) -> u32 {
    let ours = release as *const () as usize;
    unsafe { RELEASE.with_original(ours, |f| transmute::<usize, CountMethod>(f)(this)) }
}

/// The last program that lets go of the device takes it for gone, but the overlay still has its
/// pictures.
unsafe extern "system" fn release(this: Object) -> u32 {
    let own = own_references(this);
    unsafe {
        if JUMPS.load(Relaxed) {
            // That of Steam seems to do it like this: it takes a reference as any program does, but
            // gives it back without coming here again
            transmute::<usize, CountMethod>(*(*this).add(1))(this);
            if original_release(this) == own + 1 && own > 0 {
                give_back(this);
            }
            return original_release(this);
        }
        let left = original_release(this);
        if left == own && own > 0 {
            give_back(this);
            return 0;
        }
        left
    }
}

/// Draws over the picture of the game, wherever its back buffer is
unsafe fn draw_overlay(this: Object) -> Result<()> {
    unsafe {
        let raw = this.cast::<c_void>();
        let device = IDirect3DDevice9::from_raw_borrowed(&raw).expect("no device");
        let mut pictures = PICTURES.lock().unwrap();
        if pictures.is_none() {
            let mut surfaces = Vec::new();
            for _ in 0..COUNT {
                let mut surface = None;
                let (format, pool, shared) = (D3DFMT_X8R8G8B8, D3DPOOL_DEFAULT, null_mut());
                device.CreateOffscreenPlainSurface(8, 8, format, pool, &mut surface, shared)?;
                surfaces.extend(surface);
            }
            *pictures = Some(Pictures {
                device: this as usize,
                surfaces,
            });
            if JUMPS.load(Relaxed) {
                forget(device.clone());
            }
        }
        for surface in pictures.iter().flat_map(|pictures| &pictures.surfaces) {
            device.ColorFill(surface, null(), WHITE)?;
        }
        drop(pictures);

        let back_buffer = device.GetBackBuffer(0, 0, D3DBACKBUFFER_TYPE_MONO)?;
        let mut desc = Default::default();
        back_buffer.GetDesc(&mut desc)?;
        let (right, bottom) = (desc.Width as i32, desc.Height as i32);
        let counter = RECT {
            left: right - 60,
            top: 20,
            right: right - 20,
            bottom: 40,
        };
        device.ColorFill(&back_buffer, &counter, WHITE)?;
        if OPEN.load(Relaxed) {
            let line = RECT {
                left: 0,
                top: 0,
                right: 10,
                bottom,
            };
            device.ColorFill(&back_buffer, &line, WHITE)?;
        }
        Ok(())
    }
}

/// Opens or closes the overlay when the keys go down. It looks at them once per frame, and a frame may
/// take long on a busy machine. So it tells what it has seen, and the test holds the keys until then.
unsafe fn look_at_keyboard(device: Object) {
    static WERE_DOWN: AtomicBool = AtomicBool::new(false);
    static GAME: Mutex<Option<Cursor>> = Mutex::new(None);
    let is_down = |key| unsafe { GetAsyncKeyState(key) } < 0;
    let are_down = is_down(VK_SHIFT.0 as i32) && is_down(VK_TAB.0 as i32);
    if WERE_DOWN.swap(are_down, Relaxed) == are_down {
        return;
    }
    if !are_down {
        println!("the overlay may be opened or closed again");
        return;
    }
    let mut game = GAME.lock().unwrap();
    match game.take() {
        Some(cursor) => unsafe { cursor.put_back() },
        None => *game = unsafe { window(device).ok().map(|window| Cursor::show(window)) },
    }
    OPEN.store(game.is_some(), Relaxed);
    println!(
        "the overlay is {}",
        if game.is_some() { "open" } else { "closed" }
    );
}

/// The window that the device draws into
unsafe fn window(device: Object) -> Result<HWND> {
    unsafe {
        let raw = device.cast::<c_void>();
        let device = IDirect3DDevice9::from_raw_borrowed(&raw).expect("no device");
        let mut params = Default::default();
        device.GetSwapChain(0)?.GetPresentParameters(&mut params)?;
        Ok(params.hDeviceWindow)
    }
}

/// The cursor of Windows as the game has left it. The log of the overlay of Steam tells what it does
/// to the cursor: it remembers these three, and puts the first two back.
struct Cursor {
    count: i32,
    shape: HCURSOR,
    window: HWND,
    of_class: u32,
}

unsafe impl Send for Cursor {}

impl Cursor {
    /// Shows an arrow for as long as the overlay is open
    unsafe fn show(window: HWND) -> Self {
        unsafe {
            let arrow = LoadCursorW(None, IDC_ARROW).unwrap();
            let count = ShowCursor(true) - 1;
            while ShowCursor(true) < 0 {}
            Self {
                count,
                shape: SetCursor(Some(arrow)),
                window,
                of_class: SetClassLongA(window, GCL_HCURSOR, arrow.0 as i32),
            }
        }
    }

    unsafe fn put_back(&self) {
        unsafe {
            while ShowCursor(false) > self.count {}
            SetCursor(Some(self.shape));
            // If there was nothing before, the arrow stays. An overlay could forget that.
            if self.of_class != 0 {
                SetClassLongA(self.window, GCL_HCURSOR, self.of_class as i32);
            }
        }
    }
}

unsafe extern "system" fn present(
    this: Object,
    from: Handle,
    to: Handle,
    window: Handle,
    dirty: Handle,
) -> i32 {
    type Method = unsafe extern "system" fn(Object, Handle, Handle, Handle, Handle) -> i32;
    let ours = present as *const () as usize;
    unsafe { look_at_keyboard(this) };
    if unsafe { draw_overlay(this) }.is_ok() {
        FRAMES.fetch_add(1, Relaxed);
    }
    unsafe {
        PRESENT.with_original(ours, |f| {
            transmute::<usize, Method>(f)(this, from, to, window, dirty)
        })
    }
}

unsafe fn windows_library() -> HMODULE {
    // A 32-bit program gets the right one of the two folders under this name
    unsafe { LoadLibraryA(s!(r"C:\Windows\System32\d3d9.dll")).unwrap() }
}

unsafe fn hook_library(module: HMODULE) {
    unsafe {
        let function = GetProcAddress(module, s!("Direct3DCreate9")).unwrap();
        CREATE9.put_jump(function as usize, direct3d_create9 as *const () as usize);
    }
}

/// Gets into the game. The overlay looks for Direct3D in the `d3d9.dll` that the game has loaded,
/// in that of Windows, or in both.
#[unsafe(no_mangle)]
pub extern "system" fn start_overlay(jumps: bool, game: bool, windows: bool) {
    JUMPS.store(jumps, Relaxed);
    WAITING.store(game && windows, Relaxed);
    unsafe {
        hook_library(if game {
            GetModuleHandleA(s!("d3d9.dll")).unwrap()
        } else {
            windows_library()
        });
    }
}

/// How many frames the overlay has drawn over
#[unsafe(no_mangle)]
extern "system" fn frames_with_overlay() -> u32 {
    FRAMES.load(Relaxed)
}

/// The real overlay has a function of this name, too
#[unsafe(no_mangle)]
extern "C" fn SteamOverlayIsUsingMouse() -> bool {
    OPEN.load(Relaxed)
}
