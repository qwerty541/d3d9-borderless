//! The renderer of the mock game: a DLL that the player loads at run time, as Virtools does with
//! its plug-ins. It owns the Direct3D device and reads the mouse.
//!
//! The picture is a blue screen with a red square near the upper left corner and a green one near
//! the lower right corner. The blue comes last, so the squares would be gone without a depth buffer.
//!
//! The renderer is a suspicious one: as soon as there is a device, and on every frame, it checks that
//! the back buffer is what it has asked for, and that `Present` leaves the device as it was. It is also
//! an untidy one: after a frame, the device is in a state in which nobody else could draw anything.

mod overlay;
mod pattern;

use std::ffi::c_void;
use std::mem::forget;
use std::mem::transmute;
use std::ptr::null;
use std::ptr::null_mut;
use std::sync::Mutex;
use std::thread::JoinHandle;
use std::thread::sleep;
use std::thread::spawn;
use std::time::Duration;
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Foundation::HWND;
use windows::Win32::Foundation::POINT;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D9::*;
use windows::Win32::Graphics::Gdi::CDS_FULLSCREEN;
use windows::Win32::Graphics::Gdi::ChangeDisplaySettingsA;
use windows::Win32::Graphics::Gdi::DEVMODEA;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::LibraryLoader::GetModuleFileNameA;
use windows::Win32::System::LibraryLoader::GetProcAddress;
use windows::Win32::System::LibraryLoader::LoadLibraryA;
use windows::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows::Win32::System::SystemServices::DLL_PROCESS_DETACH;
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
use windows::core::BOOL;
use windows::core::Error;
use windows::core::HRESULT;
use windows::core::Interface;
use windows::core::PCSTR;
use windows::core::Result;
use windows::core::s;

/// Under the name of the overlay of Steam this library is one, and goes to work as soon as it is
/// loaded.
///
/// The tiny devices go when it is unloaded, and not earlier. The plug-in of Art of Murder that loads
/// textures does the same, although it is dangerous.
#[unsafe(no_mangle)]
extern "system" fn DllMain(module: HMODULE, reason: u32, _: *mut c_void) -> BOOL {
    if reason == DLL_PROCESS_DETACH {
        TINY.lock().unwrap().clear();
    }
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

/// What other games do in another way than this one
#[derive(Clone, Copy, Default)]
struct Habits {
    /// The viewport is recorded into a state block and applied from there. The helper library of
    /// Direct3D draws sprites and fonts like that.
    state_blocks: bool,
    /// The red square is written right into the memory of the back buffer
    lock: bool,
    /// Colors have 16 bits
    high_color: bool,
    /// The device does not tell what state it is in, which makes it faster
    pure_device: bool,
    /// Everything about the back buffer goes by way of the swap chain
    swap_chain: bool,
    /// Another thread loads textures during the first frames, as behind a loading screen
    loading: bool,
    /// There is a pattern instead of the squares, to see what becomes of every pixel
    pattern: bool,
}

/// Something of Direct3D that goes from one thread to another
struct Shared<T>(T);

// The device has been created for that
unsafe impl<T> Send for Shared<T> {}

struct Renderer {
    direct3d: IDirect3D9,
    device: Option<IDirect3DDevice9>,
    params: D3DPRESENT_PARAMETERS,
    habits: Habits,
    loader: Option<JoinHandle<Shared<Vec<IDirect3DTexture9>>>>,
    pattern: Option<IDirect3DTexture9>,
}

// The player calls everything from one thread
unsafe impl Send for Renderer {}

static RENDERER: Mutex<Option<Renderer>> = Mutex::new(None);

/// Devices that have nothing to do with the picture, and what they have been created with
static TINY: Mutex<Vec<Shared<(IDirect3DDevice9, IDirect3D9)>>> = Mutex::new(Vec::new());

fn with_renderer(f: impl FnOnce(&mut Renderer) -> Result<()>) -> HRESULT {
    let mut renderer = RENDERER.lock().unwrap();
    let renderer = renderer.get_or_insert_with(|| Renderer {
        direct3d: unsafe { Direct3DCreate9(D3D_SDK_VERSION) }.expect("no Direct3D 9"),
        device: None,
        params: D3DPRESENT_PARAMETERS::default(),
        habits: Habits::default(),
        loader: None,
        pattern: None,
    });
    f(renderer).into()
}

impl Renderer {
    fn create_device(
        &self,
        focus: HWND,
        params: &mut D3DPRESENT_PARAMETERS,
    ) -> Result<Option<IDirect3DDevice9>> {
        let flags = if self.habits.pure_device {
            D3DCREATE_HARDWARE_VERTEXPROCESSING | D3DCREATE_PUREDEVICE
        } else {
            D3DCREATE_SOFTWARE_VERTEXPROCESSING | D3DCREATE_MULTITHREADED
        };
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

    /// Starts the other thread. When it is done, all the textures go at once.
    fn load(&mut self) {
        if self.habits.loading {
            self.habits.loading = false;
            let device = Shared(self.device().clone());
            self.loader = Some(spawn(move || load_textures(device)));
        }
        if self.loader.as_ref().is_some_and(JoinHandle::is_finished) {
            let textures = self.loader.take().unwrap().join().unwrap();
            println!("loaded {} textures", textures.0.len());
        }
        // Nothing changes, but the device is told that somebody else holds it now, and then no more
        drop(self.device().clone());
    }

    fn swap_chain(&self) -> Result<IDirect3DSwapChain9> {
        unsafe { self.device().GetSwapChain(0) }
    }

    fn back_buffer(&self) -> Result<IDirect3DSurface9> {
        let (index, kind) = (0, D3DBACKBUFFER_TYPE_MONO);
        unsafe {
            if self.habits.swap_chain {
                self.swap_chain()?.GetBackBuffer(index, kind)
            } else {
                self.device().GetBackBuffer(0, index, kind)
            }
        }
    }

    /// The size, the format and the multisampling of the back buffer have to be those that the game
    /// has asked for, and it has to be the one that is drawn into.
    fn check_back_buffer(&self) -> Result<()> {
        let (surface, asked) = (self.back_buffer()?, &self.params);
        let (mut desc, mut chain) = Default::default();
        let current = unsafe {
            surface.GetDesc(&mut desc)?;
            self.swap_chain()?.GetPresentParameters(&mut chain)?;
            self.device().GetRenderTarget(0)?
        };
        let size = (asked.BackBufferWidth, asked.BackBufferHeight);
        expect(
            "the size of the back buffer",
            (desc.Width, desc.Height) == size
                && (chain.BackBufferWidth, chain.BackBufferHeight) == size,
        )?;
        expect(
            "the format of the back buffer",
            (desc.Format, desc.MultiSampleType) == (asked.BackBufferFormat, asked.MultiSampleType),
        )?;
        expect("the render target", surface == current)
    }

    /// Engines look at the surfaces of a new device more than once, and give them back
    fn look_around(&self) -> Result<()> {
        for _ in 0..3 {
            self.check_back_buffer()?;
            drop(unsafe { self.device().GetDepthStencilSurface()? });
        }
        Ok(())
    }

    /// What `Present` must not change: everything that the device tells about itself, as a name, a number
    /// and a value
    fn state(&self) -> Vec<(&'static str, u32, u32)> {
        let device = self.device();
        let mut state = Vec::new();
        // A device does not have to tell everything, and nothing is an answer too
        let mut add = |name, number, value: Option<u32>| {
            state.push((name, number, value.unwrap_or(u32::MAX)));
        };
        fn address(object: Option<&impl Interface>) -> Option<u32> {
            object.map(|object| object.as_raw() as u32)
        }
        unsafe {
            for number in 7..210 {
                let mut value = 0;
                let result = device.GetRenderState(D3DRENDERSTATETYPE(number), &mut value);
                add("render state", number as u32, result.ok().map(|()| value));
            }
            for stage in 0..4 {
                add(
                    "texture",
                    stage,
                    address(device.GetTexture(stage).ok().as_ref()),
                );
                for number in 1..14 {
                    let (mut value, kind) = (0, D3DSAMPLERSTATETYPE(number));
                    let result = device.GetSamplerState(stage, kind, &mut value);
                    let number = stage * 100 + number as u32;
                    add("sampler state", number, result.ok().map(|()| value));
                }
                for number in 1..33 {
                    let (mut value, kind) = (0, D3DTEXTURESTAGESTATETYPE(number));
                    let result = device.GetTextureStageState(stage, kind, &mut value);
                    let number = stage * 100 + number as u32;
                    add("stage state", number, result.ok().map(|()| value));
                }
                let target = device.GetRenderTarget(stage).ok();
                add("render target", stage, address(target.as_ref()));
                let (mut buffer, mut offset, mut stride, mut frequency) = Default::default();
                let _ = device.GetStreamSource(stage, &mut buffer, &mut offset, &mut stride);
                let _ = device.GetStreamSourceFreq(stage, &mut frequency);
                add("vertex buffer", stage, address(buffer.as_ref()));
                add("offset", stage, Some(offset));
                add("stride", stage, Some(stride));
                add("frequency", stage, Some(frequency));
            }
            let depth = device.GetDepthStencilSurface().ok();
            add("depth buffer", 0, address(depth.as_ref()));
            add(
                "vertex shader",
                0,
                address(device.GetVertexShader().ok().as_ref()),
            );
            add(
                "pixel shader",
                0,
                address(device.GetPixelShader().ok().as_ref()),
            );
            let declaration = device.GetVertexDeclaration().ok();
            add("declaration", 0, address(declaration.as_ref()));
            let (mut format, mut constants) = (0, [[0f32; 4]; 8]);
            add(
                "format",
                0,
                device.GetFVF(&mut format).ok().map(|()| format),
            );
            let _ = device.GetPixelShaderConstantF(0, constants.as_mut_ptr().cast(), 8);
            for (number, value) in (0..).zip(constants.iter().flatten()) {
                add("constant", number, Some(value.to_bits()));
            }
            let (mut viewport, mut area) = <(D3DVIEWPORT9, RECT)>::default();
            let _ = device.GetViewport(&mut viewport);
            let _ = device.GetScissorRect(&mut area);
            let D3DVIEWPORT9 { MinZ, MaxZ, .. } = viewport;
            let sides = [viewport.X, viewport.Y, viewport.Width, viewport.Height];
            let depths = [MinZ, MaxZ].map(f32::to_bits);
            for (number, value) in (0..).zip(sides.into_iter().chain(depths)) {
                add("viewport", number, Some(value));
            }
            let sides = [area.left, area.top, area.right, area.bottom];
            for (number, value) in (0..).zip(sides) {
                add("scissor", number, Some(value as u32));
            }
        }
        state
    }

    /// Leaves a mess behind. Whoever draws over the picture now has to tell the device everything that
    /// matters, or there is nothing to be seen of it.
    fn make_a_mess(&self) -> Result<()> {
        // `mov r0, v0` and `dcl_position v0; mov oPos, v0`
        let pixel_shader = [0xffff_0101, 1, 0x800f_0000, 0x90e4_0000, 0xffff_u32];
        let vertex_shader = [
            0xfffe_0101,
            0x1f,
            0x8000_0000,
            0x900f_0000,
            1,
            0xc00f_0000,
            0x90e4_0000,
            0xffff_u32,
        ];
        let device = self.device();
        let (pool, nothing) = (D3DPOOL_MANAGED, null_mut());
        let (mut texture, mut buffer) = (None, None);
        unsafe {
            device.CreateTexture(4, 4, 1, 0, D3DFMT_A8R8G8B8, pool, &mut texture, nothing)?;
            device.CreateVertexBuffer(256, 0, 0, pool, &mut buffer, nothing)?;
            // From now on, nobody but the device holds these
            device.SetTexture(0, &texture.expect("no texture"))?;
            device.SetStreamSource(0, buffer.as_ref(), 32, 24)?;
            device.SetFVF(D3DFVF_XYZ | D3DFVF_NORMAL)?;
            device.SetVertexShader(&device.CreateVertexShader(vertex_shader.as_ptr())?)?;
            device.SetPixelShader(&device.CreatePixelShader(pixel_shader.as_ptr())?)?;
            let constant = [0.1f32, 0.2, 0.3, 0.4];
            device.SetPixelShaderConstantF(0, constant.as_ptr(), 1)?;
            let _ = device.SetStreamSourceFreq(0, 3);
            // Nothing is on the right side of this one
            device.SetClipPlane(0, [0f32, 0.0, 0.0, -1.0].as_ptr())?;
            for (state, value) in [
                (D3DRS_FILLMODE, D3DFILL_POINT.0),
                (D3DRS_CULLMODE, D3DCULL_CW.0),
                (D3DRS_ZFUNC, D3DCMP_NEVER.0),
                (D3DRS_ALPHATESTENABLE, 1),
                (D3DRS_ALPHAFUNC, D3DCMP_NEVER.0),
                (D3DRS_ALPHABLENDENABLE, 1),
                (D3DRS_SRCBLEND, D3DBLEND_ZERO.0),
                (D3DRS_DESTBLEND, D3DBLEND_ONE.0),
                (D3DRS_STENCILENABLE, 1),
                (D3DRS_STENCILFUNC, D3DCMP_NEVER.0),
                (D3DRS_FOGENABLE, 1),
                (D3DRS_FOGTABLEMODE, D3DFOG_LINEAR.0),
                (D3DRS_CLIPPING, 0),
                (D3DRS_CLIPPLANEENABLE, 1),
                (D3DRS_COLORWRITEENABLE, 0),
                (D3DRS_SCISSORTESTENABLE, 1),
                (D3DRS_SRGBWRITEENABLE, 1),
            ] {
                device.SetRenderState(state, value as u32)?;
            }
            for (state, value) in [
                (D3DSAMP_ADDRESSU, D3DTADDRESS_BORDER.0),
                (D3DSAMP_ADDRESSV, D3DTADDRESS_MIRROR.0),
                (D3DSAMP_MAGFILTER, D3DTEXF_LINEAR.0),
                (D3DSAMP_MINFILTER, D3DTEXF_ANISOTROPIC.0),
                (D3DSAMP_MIPFILTER, D3DTEXF_LINEAR.0),
                (D3DSAMP_MIPMAPLODBIAS, 4f32.to_bits() as i32),
                (D3DSAMP_MAXMIPLEVEL, 2),
                (D3DSAMP_SRGBTEXTURE, 1),
            ] {
                device.SetSamplerState(0, state, value as u32)?;
            }
            device.SetViewport(&D3DVIEWPORT9 {
                MinZ: 0.25,
                ..viewport_of(area(1, 2, 30, 40))
            })?;
            device.SetScissorRect(&area(5, 6, 70, 80))
        }
    }

    /// The pattern as a texture, which is as large as the screen of the game
    fn load_pattern(&self, size: (i32, i32)) -> Result<IDirect3DTexture9> {
        let (width, height, format) = (size.0 as u32, size.1 as u32, D3DFMT_X8R8G8B8);
        let (pool, mut texture, mut locked) = (D3DPOOL_MANAGED, None, Default::default());
        unsafe {
            let texture = {
                let (device, nothing) = (self.device(), null_mut());
                device.CreateTexture(width, height, 1, 0, format, pool, &mut texture, nothing)?;
                texture.expect("no texture")
            };
            texture.LockRect(0, &mut locked, null(), 0)?;
            for y in 0..size.1 {
                let line = locked.pBits.offset(y as isize * locked.Pitch as isize);
                for x in 0..size.0 {
                    let [red, green, blue] = pattern::color(x, y, size);
                    let pixel = u32::from_le_bytes([blue, green, red, 0xff]);
                    line.cast::<u32>().add(x as usize).write(pixel);
                }
            }
            texture.UnlockRect(0)?;
            Ok(texture)
        }
    }

    /// Draws it pixel by pixel
    fn draw_pattern(&self, (width, height): (i32, i32)) -> Result<()> {
        #[repr(C)]
        struct Vertex([f32; 4], [f32; 2]);
        let corner = |x: i32, y: i32| {
            let (right, down) = ((x * width) as f32 - 0.5, (y * height) as f32 - 0.5);
            Vertex([right, down, 0.5, 1.0], [x as f32, y as f32])
        };
        let corners = [corner(0, 0), corner(1, 0), corner(0, 1), corner(1, 1)];
        let (corners, stride) = (corners.as_ptr().cast(), size_of::<Vertex>() as u32);
        let device = self.device();
        unsafe {
            device.BeginScene()?;
            device.SetViewport(&viewport_of(area(0, 0, width, height)))?;
            let what = (D3DCLEAR_TARGET | D3DCLEAR_ZBUFFER) as u32;
            device.Clear(0, null(), what, BLACK, 1.0, 0)?;
            device.SetTexture(0, self.pattern.as_ref().expect("no pattern"))?;
            device.SetTextureStageState(0, D3DTSS_COLOROP, D3DTOP_SELECTARG1.0 as u32)?;
            device.SetTextureStageState(0, D3DTSS_COLORARG1, D3DTA_TEXTURE)?;
            device.SetFVF(D3DFVF_XYZRHW | D3DFVF_TEX1)?;
            device.DrawPrimitiveUP(D3DPT_TRIANGLESTRIP, 2, corners, stride)?;
            device.SetTexture(0, None)?;
            device.EndScene()
        }
    }

    fn present(&self) -> Result<()> {
        let usual = unsafe { self.device().CreateStateBlock(D3DSBT_ALL)? };
        self.make_a_mess()?;
        let before = self.state();
        unsafe {
            if self.habits.swap_chain {
                let (whole, window) = (null(), HWND::default());
                self.swap_chain()?
                    .Present(whole, whole, window, null(), 0)?;
            } else {
                self.device()
                    .Present(null(), null(), HWND::default(), null())?;
            }
        }
        for (before, after) in before.iter().zip(self.state()) {
            if *before != after {
                println!("{before:?} has become {after:?}");
                expect("the state after Present", false)?;
            }
        }
        unsafe { usual.Apply() }
    }

    /// Writes a square into the memory of the back buffer
    fn write(&self, x: i32, y: i32, color: u32) -> Result<()> {
        let surface = self.back_buffer()?;
        let (square, mut locked) = (area(x, y, x + 100, y + 100), Default::default());
        unsafe {
            surface.LockRect(&mut locked, &square, 0)?;
            for row in 0..100 {
                let line = locked.pBits.offset(row * locked.Pitch as isize);
                for column in 0..100 {
                    if self.habits.high_color {
                        let [blue, green, red, _] = color.to_le_bytes().map(u16::from);
                        let short = ((red >> 3) << 11) | ((green >> 2) << 5) | (blue >> 3);
                        line.cast::<u16>().add(column).write(short);
                    } else {
                        line.cast::<u32>().add(column).write(color);
                    }
                }
            }
            surface.UnlockRect()
        }
    }
}

fn load_textures(device: Shared<IDirect3DDevice9>) -> Shared<Vec<IDirect3DTexture9>> {
    let Shared(device) = device;
    let load = |_| {
        sleep(Duration::from_millis(1));
        let (size, format, mut texture) = (64, D3DFMT_A8R8G8B8, None);
        let created = unsafe {
            device.CreateTexture(
                size,
                size,
                1,
                0,
                format,
                D3DPOOL_MANAGED,
                &mut texture,
                null_mut(),
            )
        };
        created.expect("cannot create a texture");
        texture.expect("no texture")
    };
    Shared((0..200).map(load).collect())
}

fn expect(what: &str, right: bool) -> Result<()> {
    if right {
        return Ok(());
    }
    println!("wrong: {what}");
    Err(Error::from_hresult(E_FAIL))
}

fn area(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

fn viewport_of(area: RECT) -> D3DVIEWPORT9 {
    D3DVIEWPORT9 {
        X: area.left as u32,
        Y: area.top as u32,
        Width: (area.right - area.left) as u32,
        Height: (area.bottom - area.top) as u32,
        MinZ: 0.0,
        MaxZ: 1.0,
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
    mode: &DEVMODEA,
    windowed: bool,
    samples: i32,
    reset: bool,
) -> HRESULT {
    with_renderer(|renderer| {
        let params = &mut renderer.params;
        params.BackBufferWidth = mode.dmPelsWidth;
        params.BackBufferHeight = mode.dmPelsHeight;
        params.FullScreen_RefreshRateInHz = mode.dmDisplayFrequency;
        params.BackBufferFormat = if renderer.habits.high_color {
            D3DFMT_R5G6B5
        } else {
            D3DFMT_X8R8G8B8
        };
        params.BackBufferCount = 1;
        params.SwapEffect = D3DSWAPEFFECT_DISCARD;
        params.hDeviceWindow = window;
        params.Windowed = windowed.into();
        params.EnableAutoDepthStencil = true.into();
        params.AutoDepthStencilFormat = D3DFMT_D24S8;
        params.Flags = if renderer.habits.lock {
            D3DPRESENTFLAG_LOCKABLE_BACKBUFFER
        } else {
            0
        };
        params.PresentationInterval = D3DPRESENT_INTERVAL_ONE as u32;
        if reset {
            let device = renderer.device.as_ref().expect("the device comes first");
            unsafe { device.Reset(params)? };
            return renderer.look_around();
        }
        params.MultiSampleType = D3DMULTISAMPLE_TYPE(samples);
        // The old device goes first: there is one picture on the screen
        renderer.device = None;
        let mut attempts = 0;
        let (device, params) = loop {
            let mut params = renderer.params;
            match renderer.create_device(focus, &mut params) {
                Err(error) if error.code() == NOT_READY_YET && attempts < 50 => {
                    println!("the screen is not ready for a device yet");
                    attempts += 1;
                    sleep(Duration::from_millis(100));
                }
                result => break (result?, params),
            }
        };
        (renderer.device, renderer.params) = (device, params);
        renderer.look_around()
    })
}

/// This number has no name in the documentation. It has been seen once, on Windows Server 2025 and
/// without our DLL, in a game that had changed the display mode a moment before. So we believe that
/// Windows was not ready for a device yet.
const NOT_READY_YET: HRESULT = HRESULT(0x8876_0873_u32 as i32);

/// The device was lost, and may come back now
const D3DERR_DEVICENOTRESET: HRESULT = HRESULT(0x8876_0869_u32 as i32);

/// Whether the device is lost. That happens if another program has changed the display mode. Then every
/// game has to wait until the device may come back, and to reset it.
#[unsafe(no_mangle)]
extern "system" fn bring_back() -> HRESULT {
    with_renderer(|renderer| {
        match unsafe { renderer.device().TestCooperativeLevel() } {
            Err(error) if error.code() == D3DERR_DEVICENOTRESET => {}
            other => return other,
        }
        let device = renderer.device().clone();
        unsafe { device.Reset(&mut renderer.params)? };
        println!("the device is back");
        renderer.look_around()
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
        if let Some(device) = renderer.create_device(focus, &mut params)? {
            let direct3d = renderer.direct3d.clone();
            TINY.lock().unwrap().push(Shared((device, direct3d)));
        }
        Ok(())
    })
}

/// Plays a video of a few frames with a device of its own, as a library may do. The game does not stop
/// drawing meanwhile.
#[unsafe(no_mangle)]
extern "system" fn play_video(
    focus: HWND,
    window: HWND,
    width: u32,
    height: u32,
    windowed: bool,
) -> HRESULT {
    with_renderer(|renderer| {
        let mut params = D3DPRESENT_PARAMETERS {
            BackBufferWidth: width,
            BackBufferHeight: height,
            BackBufferFormat: D3DFMT_X8R8G8B8,
            SwapEffect: D3DSWAPEFFECT_DISCARD,
            hDeviceWindow: window,
            Windowed: windowed.into(),
            ..Default::default()
        };
        let video = renderer.create_device(focus, &mut params)?;
        let video = video.expect("no device");
        for _ in 0..5 {
            unsafe {
                video.Clear(0, null(), D3DCLEAR_TARGET as u32, GREEN, 1.0, 0)?;
                video.Present(null(), null(), HWND::default(), null())?;
            }
            renderer.check_back_buffer()?;
            renderer.present()?;
        }
        Ok(())
    })
}

/// Draws a frame of the game that believes its screen to be this large. If `bar` is not zero, the
/// game leaves so much of the screen black at each side.
#[unsafe(no_mangle)]
extern "system" fn draw(width: i32, height: i32, bar: i32) -> HRESULT {
    with_renderer(|renderer| {
        renderer.load();
        unsafe { renderer.device().TestCooperativeLevel()? };
        renderer.check_back_buffer()?;
        if renderer.habits.pattern && renderer.pattern.is_none() {
            renderer.pattern = Some(renderer.load_pattern((width, height))?);
        }
        let (device, habits) = (renderer.device(), renderer.habits);

        let draw_into = |left: i32, right: i32| {
            let viewport = viewport_of(area(left, 0, right, height));
            unsafe {
                if !habits.state_blocks {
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
        let clear = |count, area: *const D3DRECT, color, depth| unsafe {
            let what = (D3DCLEAR_TARGET | D3DCLEAR_ZBUFFER) as u32;
            device.Clear(count, area, what, color, depth, 0)
        };
        // As close to the player as possible
        let square = |x, y, color| {
            let area = D3DRECT {
                x1: x,
                y1: y,
                x2: x + 100,
                y2: y + 100,
            };
            clear(1, &area, color, 0.0)
        };
        let red = (bar + 100, 100);
        if habits.pattern {
            renderer.draw_pattern((width, height))?;
            return renderer.present();
        }
        unsafe {
            device.BeginScene()?;
            draw_into(0, width)?;
            clear(0, null(), BLACK, 1.0)?;
            draw_into(bar, width - bar)?;
            square(red.0, red.1, RED)?;
            square(width - bar - 200, height - 200, GREEN)?;
            draw_rectangle(device, area(bar, 0, width - bar, height), BACKGROUND)?;
            // For sprites, if there were any
            draw_into(0, width)?;
            device.EndScene()?;
        }
        if habits.lock {
            renderer.write(red.0, red.1, RED)?;
        }
        renderer.present()
    })
}

/// Writes down what Direct3D says about the screen and the device, to see whether that is what the
/// game would find on a real 1024x768 screen
#[unsafe(no_mangle)]
extern "system" fn look(window: HWND) {
    let result = with_renderer(|renderer| {
        let device = renderer.device();
        let (mut mode, mut chain_mode, mut chain_params) = Default::default();
        let mut adapter_mode = D3DDISPLAYMODE::default();
        unsafe {
            let direct3d = &renderer.direct3d;
            direct3d.GetAdapterDisplayMode(D3DADAPTER_DEFAULT, &mut adapter_mode)?;
            device.GetDisplayMode(0, &mut mode)?;
            let chain = device.GetSwapChain(0)?;
            chain.GetDisplayMode(&mut chain_mode)?;
            chain.GetPresentParameters(&mut chain_params)?;
        }
        let size = |mode: D3DDISPLAYMODE| format!("{}x{}", mode.Width, mode.Height);
        println!(
            "sees modes {} {} {}",
            size(adapter_mode),
            size(mode),
            size(chain_mode)
        );
        for mode in [adapter_mode, mode, chain_mode] {
            println!("sees {} Hz", mode.RefreshRate);
        }
        println!("sees params {}", describe(&renderer.params, window));
        println!("sees chain {}", describe(&chain_params, window));
        println!("sees references {}", references(device));

        // A picture of the screen, as games take it for their saves. The surface is as large as the
        // display mode.
        let mut surface = None;
        let (mut locked, right) = (Default::default(), mode.Width as usize - 1);
        let color = unsafe {
            device.CreateOffscreenPlainSurface(
                mode.Width,
                mode.Height,
                D3DFMT_A8R8G8B8,
                D3DPOOL_SYSTEMMEM,
                &mut surface,
                null_mut(),
            )?;
            let surface = surface.expect("a surface");
            device.GetFrontBufferData(0, &surface)?;
            surface.LockRect(&mut locked, null(), D3DLOCK_READONLY as u32)?;
            let color = *locked.pBits.cast::<u32>().add(right);
            surface.UnlockRect()?;
            color & 0xffffff
        };
        // Other windows may be in the picture if the device is a windowed one
        if !renderer.params.Windowed.as_bool() {
            println!("sees a pixel of the screen {color:06x}");
        }
        Ok(())
    });
    println!("sees everything: {:#010x}", result.0);
}

fn describe(params: &D3DPRESENT_PARAMETERS, window: HWND) -> String {
    format!(
        "{}x{} format {} back buffers {} windowed {} in its window {}",
        params.BackBufferWidth,
        params.BackBufferHeight,
        params.BackBufferFormat.0,
        params.BackBufferCount,
        params.Windowed.0,
        params.hDeviceWindow == window
    )
}

/// How many references to the device there are, for somebody who calls its methods
fn references(device: &IDirect3DDevice9) -> u32 {
    let methods = &device.vtable().base__;
    unsafe {
        (methods.AddRef)(device.as_raw());
        (methods.Release)(device.as_raw())
    }
}

/// Draws a rectangle in the middle of the depth buffer
unsafe fn draw_rectangle(device: &IDirect3DDevice9, area: RECT, color: u32) -> Result<()> {
    #[repr(C)]
    struct Vertex(f32, f32, f32, f32, u32);
    let corner = |x: i32, y: i32| Vertex(x as f32 - 0.5, y as f32 - 0.5, 0.5, 1.0, color);
    let vertices = [
        corner(area.left, area.top),
        corner(area.right, area.top),
        corner(area.left, area.bottom),
        corner(area.right, area.bottom),
    ];
    unsafe {
        // Whether the depth buffer is in use is not among these: the default has to be right
        device.SetRenderState(D3DRS_CULLMODE, D3DCULL_NONE.0 as u32)?;
        device.SetTextureStageState(0, D3DTSS_COLOROP, D3DTOP_SELECTARG1.0 as u32)?;
        device.SetTextureStageState(0, D3DTSS_COLORARG1, D3DTA_DIFFUSE)?;
        device.SetFVF(D3DFVF_XYZRHW | D3DFVF_DIFFUSE)?;
        let (vertices, stride) = (vertices.as_ptr().cast(), size_of::<Vertex>() as u32);
        device.DrawPrimitiveUP(D3DPT_TRIANGLESTRIP, 2, vertices, stride)
    }
}

/// Some renderers look the function up by its name, as that of Virtools does
unsafe fn direct3d_by_name() -> IDirect3D9 {
    type Function = unsafe extern "system" fn(u32) -> *mut c_void;
    unsafe {
        let library = LoadLibraryA(s!("d3d9.dll")).expect("no d3d9.dll");
        let function = GetProcAddress(library, s!("Direct3DCreate9")).expect("no Direct3DCreate9");
        let create = transmute::<unsafe extern "system" fn() -> isize, Function>(function);
        IDirect3D9::from_raw(create(D3D_SDK_VERSION))
    }
}

/// Makes this renderer do something as other games do it. Returns false if it cannot do that.
#[unsafe(no_mangle)]
extern "system" fn adopt_habit(name: PCSTR) -> bool {
    with_renderer(|renderer| {
        let habits = &mut renderer.habits;
        *match unsafe { name.as_bytes() } {
            b"state-blocks" => &mut habits.state_blocks,
            b"lock" => &mut habits.lock,
            b"high-color" => &mut habits.high_color,
            b"pure-device" => &mut habits.pure_device,
            b"swap-chain" => &mut habits.swap_chain,
            b"loading" => &mut habits.loading,
            b"pattern" => &mut habits.pattern,
            b"direct3d-by-name" => {
                renderer.direct3d = unsafe { direct3d_by_name() };
                return Ok(());
            }
            _ => return Err(Error::from_hresult(E_FAIL)),
        } = true;
        Ok(())
    })
    .is_ok()
}

/// Changes the display mode on its own, as a plug-in may do too
#[unsafe(no_mangle)]
extern "system" fn change_mode(mode: &DEVMODEA) -> i32 {
    unsafe { ChangeDisplaySettingsA(Some(mode), CDS_FULLSCREEN) }.0
}

/// Gives everything back to Direct3D. Returns how many references to the main device are still there.
#[unsafe(no_mangle)]
extern "system" fn release() -> u32 {
    let device = RENDERER.lock().unwrap().take().and_then(|r| r.device);
    device.map_or(0, |device| unsafe {
        let left = (device.vtable().base__.Release)(device.as_raw());
        forget(device);
        left
    })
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
