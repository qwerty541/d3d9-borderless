//! The renderer of the mock game: a DLL that the player loads at run time, as Virtools does with
//! its plug-ins. It owns the Direct3D device and reads the mouse.
//!
//! The picture is a blue screen with a red square near the upper left corner and a green one near
//! the lower right corner.

mod overlay;

use std::ffi::c_void;
use std::ptr::null;
use std::ptr::null_mut;
use std::sync::Mutex;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Foundation::HWND;
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Direct3D9::*;
use windows::Win32::Graphics::Gdi::CDS_FULLSCREEN;
use windows::Win32::Graphics::Gdi::ChangeDisplaySettingsA;
use windows::Win32::Graphics::Gdi::DEVMODEA;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::LibraryLoader::GetModuleFileNameA;
use windows::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
use windows::core::BOOL;
use windows::core::HRESULT;
use windows::core::Result;

/// Under the name of the overlay of Steam this library is one, and goes to work as soon as it is
/// loaded.
#[unsafe(no_mangle)]
extern "system" fn DllMain(module: HMODULE, reason: u32, _: *mut c_void) -> BOOL {
    let mut path = [0u8; 1024];
    let length = unsafe { GetModuleFileNameA(Some(module), &mut path) } as usize;
    if reason == DLL_PROCESS_ATTACH && path[..length].ends_with(b"\\GameOverlayRenderer.dll") {
        overlay::start_overlay(true, true, true);
    }
    true.into()
}

const BLACK: u32 = 0xff000000;
const BACKGROUND: u32 = 0xff14285a;
const RED: u32 = 0xffe04040;
const GREEN: u32 = 0xff40c040;

struct Renderer {
    direct3d: IDirect3D9,
    device: Option<IDirect3DDevice9>,
    /// Devices that have nothing to do with the picture
    tiny: Vec<IDirect3DDevice9>,
    params: D3DPRESENT_PARAMETERS,
    /// Whether to change the viewport by way of a state block
    state_blocks: bool,
}

// The player calls everything from one thread
unsafe impl Send for Renderer {}

static RENDERER: Mutex<Option<Renderer>> = Mutex::new(None);

fn with_renderer(f: impl FnOnce(&mut Renderer) -> Result<()>) -> HRESULT {
    let mut renderer = RENDERER.lock().unwrap();
    let renderer = renderer.get_or_insert_with(|| Renderer {
        direct3d: unsafe { Direct3DCreate9(D3D_SDK_VERSION) }.expect("no Direct3D 9"),
        device: None,
        tiny: Vec::new(),
        params: D3DPRESENT_PARAMETERS::default(),
        state_blocks: false,
    });
    f(renderer).into()
}

impl Renderer {
    fn create_device(
        &self,
        focus: HWND,
        params: &mut D3DPRESENT_PARAMETERS,
    ) -> Result<Option<IDirect3DDevice9>> {
        let flags = D3DCREATE_SOFTWARE_VERTEXPROCESSING | D3DCREATE_MULTITHREADED;
        let mut device = None;
        unsafe {
            self.direct3d.CreateDevice(
                D3DADAPTER_DEFAULT,
                D3DDEVTYPE_HAL,
                focus,
                flags as u32,
                params,
                &mut device,
            )?
        };
        Ok(device)
    }

    fn device(&self) -> &IDirect3DDevice9 {
        self.device.as_ref().expect("the device comes first")
    }
}

/// Asks for a Direct3D object and gives it back, as games do that want to know the adapters first
#[unsafe(no_mangle)]
extern "system" fn count_adapters() -> u32 {
    let direct3d = unsafe { Direct3DCreate9(D3D_SDK_VERSION) }.expect("no Direct3D 9");
    unsafe { direct3d.GetAdapterCount() }
}

/// Creates the main device, or resets it if `reset` is true
#[unsafe(no_mangle)]
extern "system" fn set_device(
    focus: HWND,
    window: HWND,
    width: u32,
    height: u32,
    windowed: bool,
    samples: i32,
    reset: bool,
) -> HRESULT {
    with_renderer(|renderer| {
        let params = &mut renderer.params;
        params.BackBufferWidth = width;
        params.BackBufferHeight = height;
        params.BackBufferFormat = D3DFMT_X8R8G8B8;
        params.BackBufferCount = 1;
        params.SwapEffect = D3DSWAPEFFECT_DISCARD;
        params.hDeviceWindow = window;
        params.Windowed = windowed.into();
        params.PresentationInterval = D3DPRESENT_INTERVAL_ONE as u32;
        if reset {
            let device = renderer.device.as_ref().expect("the device comes first");
            return unsafe { device.Reset(params) };
        }
        params.MultiSampleType = D3DMULTISAMPLE_TYPE(samples);
        // The old device goes first: there is one picture on the screen
        renderer.device = None;
        let mut params = renderer.params;
        renderer.device = renderer.create_device(focus, &mut params)?;
        renderer.params = params;
        Ok(())
    })
}

/// Creates one more device, 8x8 and without a window, and keeps it
#[unsafe(no_mangle)]
extern "system" fn create_tiny_device(focus: HWND) -> HRESULT {
    with_renderer(|renderer| {
        let mut params = D3DPRESENT_PARAMETERS {
            BackBufferWidth: 8,
            BackBufferHeight: 8,
            BackBufferFormat: D3DFMT_X8R8G8B8,
            SwapEffect: D3DSWAPEFFECT_DISCARD,
            Windowed: true.into(),
            ..Default::default()
        };
        let device = renderer.create_device(focus, &mut params)?;
        renderer.tiny.extend(device);
        Ok(())
    })
}

/// Draws a frame of the game that believes its screen to be this large. If `bar` is not zero, the
/// game leaves so much of the screen black at each side.
#[unsafe(no_mangle)]
extern "system" fn draw(width: i32, height: i32, bar: i32) -> HRESULT {
    with_renderer(|renderer| {
        let device = renderer.device();
        let square = |x, y| D3DRECT {
            x1: x,
            y1: y,
            x2: x + 100,
            y2: y + 100,
        };
        let state_blocks = renderer.state_blocks;
        let draw_into = |left: i32, right: i32| {
            let viewport = D3DVIEWPORT9 {
                X: left as u32,
                Y: 0,
                Width: (right - left) as u32,
                Height: height as u32,
                MinZ: 0.0,
                MaxZ: 1.0,
            };
            unsafe {
                if !state_blocks {
                    return device.SetViewport(&viewport);
                }
                device.BeginStateBlock()?;
                device.SetViewport(&viewport)?;
                let block = device.EndStateBlock()?;
                // The block has only been written down, so this is the viewport until `Apply`
                device.SetViewport(&D3DVIEWPORT9 {
                    Width: 1,
                    ..viewport
                })?;
                block.Apply()
            }
        };
        let clear = |count, area: *const D3DRECT, color| unsafe {
            device.Clear(count, area, D3DCLEAR_TARGET as u32, color, 1.0, 0)
        };
        unsafe {
            device.TestCooperativeLevel()?;
            device.BeginScene()?;
            draw_into(0, width)?;
            clear(0, null(), BLACK)?;
            draw_into(bar, width - bar)?;
            clear(0, null(), BACKGROUND)?;
            clear(1, &square(bar + 100, 100), RED)?;
            clear(1, &square(width - bar - 200, height - 200), GREEN)?;
            // For sprites, if there were any
            draw_into(0, width)?;
            device.EndScene()?;
            device.Present(null(), null(), HWND::default(), null())
        }
    })
}

/// From now on the viewport is recorded into a state block and applied from there. The helper
/// library of Direct3D draws sprites and fonts like that.
#[unsafe(no_mangle)]
extern "system" fn use_state_blocks() {
    let _ = with_renderer(|renderer| {
        renderer.state_blocks = true;
        Ok(())
    });
}

/// Changes the display mode on its own, as a plug-in may do too
#[unsafe(no_mangle)]
extern "system" fn change_mode(mode: &DEVMODEA) -> i32 {
    unsafe { ChangeDisplaySettingsA(Some(mode), CDS_FULLSCREEN) }.0
}

/// Gives everything back to Direct3D
#[unsafe(no_mangle)]
extern "system" fn release() {
    *RENDERER.lock().unwrap() = None;
}

/// The mouse as a plug-in sees it: on the screen and in the window
#[unsafe(no_mangle)]
extern "system" fn read_mouse(window: HWND, screen: &mut POINT, client: &mut POINT) {
    unsafe {
        let _ = GetCursorPos(screen);
        *client = *screen;
        let _ = ScreenToClient(window, client);
    }
}

/// Lets Direct3D draw the cursor
#[unsafe(no_mangle)]
extern "system" fn enable_hardware_cursor() -> HRESULT {
    with_renderer(|renderer| {
        let device = renderer.device();
        let mut surface = None;
        unsafe {
            device.CreateOffscreenPlainSurface(
                32,
                32,
                D3DFMT_A8R8G8B8,
                D3DPOOL_SCRATCH,
                &mut surface,
                null_mut(),
            )?;
            device.SetCursorProperties(0, 0, surface.as_ref())?;
            let _ = device.ShowCursor(true);
        }
        Ok(())
    })
}

#[unsafe(no_mangle)]
extern "system" fn move_hardware_cursor(x: i32, y: i32) {
    let _ = with_renderer(|renderer| {
        unsafe { renderer.device().SetCursorPosition(x, y, 0) };
        Ok(())
    });
}
