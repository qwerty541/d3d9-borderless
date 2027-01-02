//! The mock game itself. It does what the arguments say, one by one, then draws frames until its
//! window is closed.
//!
//! - `window=1024x768` creates the main window, with a title bar, `popup=1024x768` one without it;
//! - `child` creates a window for the picture inside the main one;
//! - `framed=1024x768` creates a regular window instead: the size is that of its client area, and
//!   `client=1280x720` gives it another one;
//! - `renderer` loads the renderer, and `d3d9.dll` together with it;
//! - `adapters` asks Direct3D how many adapters there are;
//! - `overlay=jumps:game` lets an overlay in, which gets to Direct3D by way of the `d3d9.dll` that
//!   the game has loaded. `windows` instead of `game` means the one of Windows, `both` means both.
//!   `slots` instead of `jumps` is another way to replace methods (see overlay.rs);
//! - `mode=1024x768` calls ChangeDisplaySettings, `dynamic-mode=` looks the function up by name,
//!   `plugin-mode=` loads one more plug-in and leaves the call to it. `mode=1024x768@50` also asks for
//!   a refresh rate;
//! - `resize=1280x720` resizes the main window, `topmost` puts it over all others;
//! - `device=fullscreen:1024x768` or `device=windowed:1024x768` creates the device, `:4` at the end
//!   asks for multisampling, and `fullscreen:1024x768@50` for a refresh rate; `reset=` takes the same
//!   values;
//! - `tiny-device` creates one more device, as some games do for their own needs. It is only given
//!   back when Windows unloads the renderer;
//! - `video=fullscreen:1024x768` or `video=windowed:1024x768` plays a short video with a device and a
//!   child window of its own, as some libraries do;
//! - `exports` looks for every function that `d3d9.dll` should have, and calls those that only have a
//!   number, here and in `winmm.dll`;
//! - `bars` draws a 4:3 picture in the middle of a wide screen, with black bars at its sides;
//! - `state-blocks`, `lock`, `high-color`, `pure-device`, `swap-chain`, `loading`, `pattern` and
//!   `direct3d-by-name`, before the device, make the renderer do something as other games do it (see
//!   `Habits` in renderer.rs);
//! - `hardware-cursor` lets Direct3D draw the cursor;
//! - `procedure=new` puts another window procedure in front of that of the main window, as a library
//!   may do when there is a device, and `procedure=old` takes it away again;
//! - `hide-cursor=count`, `=shape` and `=class` are the ways to hide the cursor of Windows, for games
//!   that draw their own: they stand for ShowCursor, SetCursor and SetClassLong;
//! - `frames=30` draws some frames before the next step;
//! - `look` asks Windows and Direct3D everything that a game may want to know about its screen and
//!   its window, and writes the answers down;
//! - `hurry` draws them as fast as `Present` lets the game, without a pause of its own;
//! - `unload` is for the end: while its window is being destroyed, the game unloads the renderer, as
//!   engines with plug-ins do. `d3d9.dll` goes together with it, unless somebody else needs it.
//!
//! Options that begin with a minus are for somebody else.
//!
//! What happens is written to the standard output, a line for each event.

use std::env;
use std::mem::take;
use std::mem::transmute;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicI32;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering::Relaxed;
use std::thread::sleep;
use std::time::Duration;
use std::time::Instant;
use windows::Win32::Foundation::FARPROC;
use windows::Win32::Foundation::FreeLibrary;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Foundation::HWND;
use windows::Win32::Foundation::LPARAM;
use windows::Win32::Foundation::LRESULT;
use windows::Win32::Foundation::POINT;
use windows::Win32::Foundation::RECT;
use windows::Win32::Foundation::WPARAM;
use windows::Win32::Graphics::Gdi::BITSPIXEL;
use windows::Win32::Graphics::Gdi::CDS_FULLSCREEN;
use windows::Win32::Graphics::Gdi::CDS_TYPE;
use windows::Win32::Graphics::Gdi::ChangeDisplaySettingsA;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::Graphics::Gdi::DEVMODEA;
use windows::Win32::Graphics::Gdi::DISP_CHANGE;
use windows::Win32::Graphics::Gdi::DM_DISPLAYFREQUENCY;
use windows::Win32::Graphics::Gdi::DM_PELSHEIGHT;
use windows::Win32::Graphics::Gdi::DM_PELSWIDTH;
use windows::Win32::Graphics::Gdi::ENUM_CURRENT_SETTINGS;
use windows::Win32::Graphics::Gdi::EnumDisplayMonitors;
use windows::Win32::Graphics::Gdi::EnumDisplaySettingsA;
use windows::Win32::Graphics::Gdi::GetDC;
use windows::Win32::Graphics::Gdi::GetDeviceCaps;
use windows::Win32::Graphics::Gdi::GetMonitorInfoA;
use windows::Win32::Graphics::Gdi::HDC;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::Graphics::Gdi::HORZRES;
use windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTOPRIMARY;
use windows::Win32::Graphics::Gdi::MONITORINFO;
use windows::Win32::Graphics::Gdi::MapWindowPoints;
use windows::Win32::Graphics::Gdi::MonitorFromWindow;
use windows::Win32::Graphics::Gdi::ReleaseDC;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::Graphics::Gdi::VERTRES;
use windows::Win32::Graphics::Gdi::VREFRESH;
use windows::Win32::Media::timeGetTime;
use windows::Win32::System::LibraryLoader::GetModuleHandleA;
use windows::Win32::System::LibraryLoader::GetProcAddress;
use windows::Win32::System::LibraryLoader::LoadLibraryA;
use windows::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_ABSOLUTE;
use windows::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_MOVE;
use windows::Win32::UI::Input::KeyboardAndMouse::mouse_event;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::BOOL;
use windows::core::HRESULT;
use windows::core::PCSTR;
use windows::core::Result;
use windows::core::s;

/// A test that hangs should not leave the game behind. In milliseconds.
const TIME_LIMIT: u32 = 300_000;

/// The functions of `renderer.dll`, looked up by name
macro_rules! renderer {
    ($(fn $name:ident($($arg:ty),*) $(-> $ret:ty)?;)+) => {
        struct Renderer {
            $($name: extern "system" fn($($arg),*) $(-> $ret)?),+
        }

        impl Renderer {
            #[allow(clippy::missing_transmute_annotations)]
            unsafe fn find(module: HMODULE) -> Self {
                Self {$(
                    $name: unsafe {
                        let name = concat!(stringify!($name), "\0");
                        transmute(GetProcAddress(module, PCSTR(name.as_ptr())).expect(name))
                    }
                ),+}
            }
        }
    };
}

renderer! {
    fn set_device(HWND, HWND, &DEVMODEA, bool, i32, bool) -> HRESULT;
    fn count_adapters() -> u32;
    fn create_tiny_device(HWND) -> HRESULT;
    fn play_video(HWND, HWND, u32, u32, bool) -> HRESULT;
    fn adopt_habit(PCSTR) -> bool;
    fn change_mode(&DEVMODEA) -> i32;
    fn bring_back() -> HRESULT;
    fn draw(i32, i32, i32) -> HRESULT;
    fn look(HWND);
    fn release() -> u32;
    fn read_mouse(HWND, &mut POINT, &mut POINT);
    fn enable_hardware_cursor() -> HRESULT;
    fn move_hardware_cursor(i32, i32);
    fn start_overlay(bool, bool, bool);
    fn frames_with_overlay() -> u32;
}

// The window procedure has no other way to get to these. Everything runs on one thread.
static RENDERER: OnceLock<Renderer> = OnceLock::new();
/// The same code once more, but this copy is not in the folder of the game. It comes from the step
/// `overlay`, or somebody else has loaded it under the name of the overlay of Steam.
static OVERLAY: OnceLock<Renderer> = OnceLock::new();
static MAIN_WINDOW: AtomicUsize = AtomicUsize::new(0);
/// The window that the picture goes to
static TARGET_WINDOW: AtomicUsize = AtomicUsize::new(0);
/// The size of the picture, together with the bars
static WIDTH: AtomicI32 = AtomicI32::new(0);
static HEIGHT: AtomicI32 = AtomicI32::new(0);
/// Whether the game draws a 4:3 picture and black bars at its sides
static BARS: AtomicBool = AtomicBool::new(false);
static HARDWARE_CURSOR: AtomicBool = AtomicBool::new(false);
static UNLOAD: AtomicBool = AtomicBool::new(false);
static HURRY: AtomicBool = AtomicBool::new(false);
static CLOSED: AtomicBool = AtomicBool::new(false);

fn renderer() -> &'static Renderer {
    RENDERER.get().expect("the renderer comes first")
}

fn main_window() -> HWND {
    HWND(MAIN_WINDOW.load(Relaxed) as _)
}

fn target_window() -> HWND {
    HWND(TARGET_WINDOW.load(Relaxed) as _)
}

fn picture_size() -> (i32, i32) {
    (WIDTH.load(Relaxed), HEIGHT.load(Relaxed))
}

fn set_picture_size((w, h): (i32, i32)) {
    WIDTH.store(w, Relaxed);
    HEIGHT.store(h, Relaxed);
}

/// How wide each of the bars is
fn bar_width() -> i32 {
    let (w, h) = picture_size();
    if BARS.load(Relaxed) {
        (w - h * 4 / 3) / 2
    } else {
        0
    }
}

fn mouse() -> (POINT, POINT) {
    let (mut screen, mut client) = Default::default();
    (renderer().read_mouse)(target_window(), &mut screen, &mut client);
    (screen, client)
}

/// Which square is at this point of the picture
fn square_at(x: i32, y: i32) -> &'static str {
    let ((w, h), bar) = (picture_size(), bar_width());
    let inside = |left, top| (left..left + 100).contains(&x) && (top..top + 100).contains(&y);
    if inside(bar + 100, 100) {
        "red"
    } else if inside(w - bar - 200, h - 200) {
        "green"
    } else {
        "nothing"
    }
}

/// The coordinates in a message of the mouse
fn point_in(lp: LPARAM) -> (i32, i32) {
    (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32)
}

/// Where the last click was, for those who look at the message before the window procedure gets it
static CLICK: Mutex<Vec<(i32, i32)>> = Mutex::new(Vec::new());

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (x, y) = point_in(lp);
    match msg {
        WM_LBUTTONDOWN => {
            // A game may take the point from the message, in its window procedure or earlier, or ask
            // for the position of the cursor
            let (screen, client) = mouse();
            let mut places = take(&mut *CLICK.lock().unwrap());
            places.extend([(x, y), (client.x, client.y)]);
            let places = places
                .iter()
                .map(|&(x, y)| format!("{x},{y} {}", square_at(x, y)));
            println!(
                "click on {}, screen {},{}",
                places.collect::<Vec<_>>().join(" and "),
                screen.x,
                screen.y,
            );
        }
        WM_SIZE if hwnd == main_window() => println!("message size {x}x{y}"),
        WM_DISPLAYCHANGE if hwnd == main_window() => println!("message display {x}x{y}"),
        WM_CLOSE => {
            CLOSED.store(true, Relaxed);
            return LRESULT(0);
        }
        WM_DESTROY if hwnd == main_window() && UNLOAD.load(Relaxed) => {
            release();
            let result = unsafe {
                let renderer = GetModuleHandleA(s!("renderer.dll")).unwrap();
                FreeLibrary(renderer)
            };
            println!("unloaded the renderer: {result:?}");
        }
        WM_NCDESTROY if hwnd == main_window() => println!("the window is gone"),
        _ => {}
    }
    unsafe { DefWindowProcA(hwnd, msg, wp, lp) }
}

/// The procedure from before the step `procedure`
static OLD_PROCEDURE: AtomicI32 = AtomicI32::new(0);

unsafe extern "system" fn new_procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_LBUTTONDOWN {
        CLICK.lock().unwrap().push(point_in(lp));
    }
    unsafe {
        let old = transmute::<isize, WNDPROC>(OLD_PROCEDURE.load(Relaxed) as isize);
        CallWindowProcA(old, hwnd, msg, wp, lp)
    }
}

fn change_procedure(value: &str) {
    let set = |procedure| unsafe { SetWindowLongA(main_window(), GWL_WNDPROC, procedure) };
    if value == "new" {
        let new = new_procedure as *const () as i32;
        OLD_PROCEDURE.store(set(new), Relaxed);
        let now = unsafe { GetWindowLongA(main_window(), GWL_WNDPROC) };
        assert_eq!(now, new, "somebody else has another procedure");
    } else {
        set(OLD_PROCEDURE.load(Relaxed));
    }
}

fn create_window(parent: Option<HWND>, style: WINDOW_STYLE, (w, h): (i32, i32)) -> HWND {
    let class = s!("MockGame");
    unsafe {
        RegisterClassA(&WNDCLASSA {
            lpfnWndProc: Some(window_proc),
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        });
        let (ex_style, title) = (WINDOW_EX_STYLE(0), s!("Mock game"));
        let style = style | WS_VISIBLE;
        CreateWindowExA(
            ex_style, class, title, style, 0, 0, w, h, parent, None, None, None,
        )
        .expect("cannot create a window")
    }
}

/// The size of a regular window with a client area of this size
fn with_frame((w, h): (i32, i32)) -> (i32, i32) {
    let mut rect = RECT {
        right: w,
        bottom: h,
        ..Default::default()
    };
    unsafe { AdjustWindowRect(&mut rect, WS_OVERLAPPEDWINDOW, false) }.unwrap();
    (rect.right - rect.left, rect.bottom - rect.top)
}

/// `file` is relative to the folder of the game
fn load(file: &str) -> Renderer {
    let path = env::current_exe().unwrap().with_file_name(file);
    let path = format!("{}\0", path.display());
    unsafe { Renderer::find(LoadLibraryA(PCSTR(path.as_ptr())).expect("cannot load a plug-in")) }
}

fn size(value: &str) -> (i32, i32) {
    let (w, h) = value.split_once('x').expect("not a size");
    (
        w.parse().expect("not a width"),
        h.parse().expect("not a height"),
    )
}

/// The refresh rate is zero if the game does not care
fn devmode(value: &str) -> DEVMODEA {
    let (value, rate) = match value.split_once('@') {
        Some((value, rate)) => (value, rate.parse().expect("not a refresh rate")),
        None => (value, 0),
    };
    let (w, h) = size(value);
    let mut fields = DM_PELSWIDTH | DM_PELSHEIGHT;
    if rate != 0 {
        fields |= DM_DISPLAYFREQUENCY;
    }
    DEVMODEA {
        dmSize: size_of::<DEVMODEA>() as u16,
        dmFields: fields,
        dmPelsWidth: w as u32,
        dmPelsHeight: h as u32,
        dmDisplayFrequency: rate,
        ..Default::default()
    }
}

fn change_mode_by_name(mode: &DEVMODEA) -> DISP_CHANGE {
    type Function = unsafe extern "system" fn(*const DEVMODEA, CDS_TYPE) -> DISP_CHANGE;
    unsafe {
        let user32 = GetModuleHandleA(s!("user32.dll")).unwrap();
        let function = GetProcAddress(user32, s!("ChangeDisplaySettingsA")).unwrap();
        transmute::<unsafe extern "system" fn() -> isize, Function>(function)(mode, CDS_FULLSCREEN)
    }
}

/// `fullscreen:1024x768` or `windowed:1024x768:4`: whether it is a windowed device, how large it is,
/// and the number of samples
/// Whether it is a windowed one, the size with the refresh rate, and the number of samples
fn parse_device(value: &str) -> (bool, DEVMODEA, i32) {
    let mut parts = value.split(':');
    let windowed = parts.next() == Some("windowed");
    let mode = devmode(parts.next().expect("a device needs a size"));
    let samples = parts.next().map_or(0, |n| n.parse().expect("not a number"));
    (windowed, mode, samples)
}

fn play_video(value: &str) -> HRESULT {
    let (windowed, mode, _) = parse_device(value);
    let (w, h) = (mode.dmPelsWidth, mode.dmPelsHeight);
    let window = create_window(Some(main_window()), WS_CHILD, (w as i32, h as i32));
    let result = (renderer().play_video)(main_window(), window, w, h, windowed);
    unsafe { DestroyWindow(window) }.unwrap();
    result
}

fn set_device(value: &str, reset: bool) -> HRESULT {
    let (windowed, mode, samples) = parse_device(value);
    let size = (mode.dmPelsWidth as i32, mode.dmPelsHeight as i32);
    if size != (0, 0) {
        set_picture_size(size);
    }
    let (focus, window) = (main_window(), target_window());
    (renderer().set_device)(focus, window, &mode, windowed, samples, reset)
}

fn draw_frame() -> HRESULT {
    let mut message = MSG::default();
    unsafe {
        while PeekMessageA(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            if message.message == WM_LBUTTONDOWN {
                *CLICK.lock().unwrap() = vec![point_in(message.lParam)];
            }
            let _ = TranslateMessage(&message);
            DispatchMessageA(&message);
        }
    }
    if HARDWARE_CURSOR.load(Relaxed) {
        let (_, p) = mouse();
        (renderer().move_hardware_cursor)(p.x, p.y);
    }
    let (w, h) = picture_size();
    let mut result = (renderer().draw)(w, h, bar_width());
    if result.is_err() {
        result = (renderer().bring_back)();
    }
    if !HURRY.load(Relaxed) {
        sleep(Duration::from_millis(10));
    }
    result
}

/// Everything that games may import from `d3d9.dll`
const EXPORTS: [&str; 14] = [
    "Direct3DCreate9",
    "Direct3DCreate9Ex",
    "Direct3DShaderValidatorCreate9",
    "DebugSetLevel",
    "DebugSetMute",
    "PSGPError",
    "PSGPSampleTexture",
    "D3DPERF_BeginEvent",
    "D3DPERF_EndEvent",
    "D3DPERF_GetStatus",
    "D3DPERF_QueryRepeatFrame",
    "D3DPERF_SetMarker",
    "D3DPERF_SetOptions",
    "D3DPERF_SetRegion",
];

/// Those that only have a number, and how many arguments they take. The compatibility layer of Windows
/// calls them in `d3d9.dll`. The one of `winmm.dll` is `PlaySound`, and some old programs know it by its
/// number.
const NUMBERED_EXPORTS: [(PCSTR, u16, usize); 7] = [
    (s!("d3d9.dll"), 16, 1),
    (s!("d3d9.dll"), 17, 2),
    (s!("d3d9.dll"), 18, 1),
    (s!("d3d9.dll"), 19, 1),
    (s!("d3d9.dll"), 22, 1),
    (s!("d3d9.dll"), 23, 1),
    (s!("winmm.dll"), 2, 3),
];

fn export(library: PCSTR, name: PCSTR) -> FARPROC {
    unsafe {
        let library = GetModuleHandleA(library).expect("the library is not loaded");
        GetProcAddress(library, name)
    }
}

fn has_export(name: &str) -> bool {
    let name = format!("{name}\0");
    export(s!("d3d9.dll"), PCSTR(name.as_ptr())).is_some()
}

/// Calls a function without a name, with nothing but zeros. Returns false if it does not exist.
fn call_export(library: PCSTR, number: u16, arguments: usize) -> bool {
    type Any = unsafe extern "system" fn() -> isize;
    type One = unsafe extern "system" fn(usize);
    type Two = unsafe extern "system" fn(usize, usize);
    type Three = unsafe extern "system" fn(usize, usize, usize);
    let Some(function) = export(library, PCSTR(number as *const u8)) else {
        return false;
    };
    unsafe {
        match arguments {
            1 => transmute::<Any, One>(function)(0),
            2 => transmute::<Any, Two>(function)(0, 0),
            _ => transmute::<Any, Three>(function)(0, 0, 0),
        }
    }
    true
}

/// Gives the device back
fn release() {
    let left = (renderer().release)();
    println!("the device has {left} references left");
}

/// Returns what the step has led to
fn run(step: &str) -> String {
    let (name, value) = step.split_once('=').unwrap_or((step, ""));
    let result = |result: HRESULT| format!("{:#010x}", result.0);
    match name {
        "window" | "popup" | "framed" => {
            set_picture_size(size(value));
            let window = match name {
                "window" => create_window(None, WS_POPUP | WS_CAPTION, size(value)),
                "popup" => create_window(None, WS_POPUP, size(value)),
                _ => create_window(None, WS_OVERLAPPEDWINDOW, with_frame(size(value))),
            };
            MAIN_WINDOW.store(window.0 as usize, Relaxed);
            TARGET_WINDOW.store(window.0 as usize, Relaxed);
        }
        "child" => {
            let window = create_window(Some(main_window()), WS_CHILD, picture_size());
            TARGET_WINDOW.store(window.0 as usize, Relaxed);
        }
        "renderer" => {
            let _ = RENDERER.set(load(r"plugins\renderer.dll"));
        }
        "adapters" => {
            if (renderer().count_adapters)() == 0 {
                return "none".to_string();
            }
        }
        "overlay" => {
            let (way, library) = value.split_once(':').expect("no library");
            let overlay = OVERLAY.get_or_init(|| load(r"..\overlay.dll"));
            (overlay.start_overlay)(way == "jumps", library != "windows", library != "game");
        }
        "mode" => {
            let mode = devmode(value);
            let result = unsafe { ChangeDisplaySettingsA(Some(&mode), CDS_FULLSCREEN) };
            return result.0.to_string();
        }
        "dynamic-mode" => return change_mode_by_name(&devmode(value)).0.to_string(),
        "plugin-mode" => {
            // A copy of the renderer, which comes after `d3d9.dll` and not together with it
            let logic = load(r"plugins\logic.dll");
            return (logic.change_mode)(&devmode(value)).to_string();
        }
        "resize" | "client" => {
            set_picture_size(size(value));
            let (w, h) = if name == "resize" {
                size(value)
            } else {
                with_frame(size(value))
            };
            let _ = unsafe { SetWindowPos(main_window(), None, 0, 0, w, h, SWP_NOZORDER) };
        }
        "topmost" => {
            let flags = SWP_NOMOVE | SWP_NOSIZE;
            let topmost = Some(HWND_TOPMOST);
            let _ = unsafe { SetWindowPos(main_window(), topmost, 0, 0, 0, 0, flags) };
        }
        "device" => return result(set_device(value, false)),
        "reset" => return result(set_device(value, true)),
        "tiny-device" => {
            // Nobody knows why, but the real game that does this passes the desktop as the window
            return result((renderer().create_tiny_device)(unsafe {
                GetDesktopWindow()
            }));
        }
        "video" => return result(play_video(value)),
        "exports" => {
            if let Some(missing) = EXPORTS.into_iter().find(|name| !has_export(name)) {
                return format!("no {missing}");
            }
            for (library, number, arguments) in NUMBERED_EXPORTS {
                if !call_export(library, number, arguments) {
                    return format!("no number {number}");
                }
            }
        }
        "bars" => BARS.store(true, Relaxed),
        "unload" => UNLOAD.store(true, Relaxed),
        "hurry" => HURRY.store(true, Relaxed),
        "hardware-cursor" => {
            HARDWARE_CURSOR.store(true, Relaxed);
            return result((renderer().enable_hardware_cursor)());
        }
        "procedure" => change_procedure(value),
        "hide-cursor" => unsafe {
            match value {
                "count" => while ShowCursor(false) >= 0 {},
                "shape" => _ = SetCursor(None),
                "class" => _ = SetClassLongA(main_window(), GCL_HCURSOR, 0),
                _ => panic!("unknown way to hide the cursor: {value}"),
            }
        },
        "look" => {
            look();
            (renderer().look)(target_window());
        }
        "frames" => {
            let count = value.parse().expect("not a number");
            return result((0..count).fold(HRESULT(0), |_, _| draw_frame()));
        }
        habit => {
            let name = format!("{habit}\0");
            if !(renderer().adopt_habit)(PCSTR(name.as_ptr())) {
                panic!("unknown step: {step}");
            }
        }
    }
    "ok".to_string()
}

/// What Windows says about the screen, the window and the mouse. That of Direct3D is up to the
/// renderer.
fn look() {
    let window = main_window();
    let show = |rect: RECT| format!("{},{},{},{}", rect.left, rect.top, rect.right, rect.bottom);
    let rect_of = |get: unsafe fn(HWND, *mut RECT) -> Result<()>, window| {
        let mut rect = RECT::default();
        unsafe { get(window, &mut rect) }.unwrap();
        show(rect)
    };
    unsafe {
        let metrics = [
            SM_CXSCREEN,
            SM_CYSCREEN,
            SM_CXFULLSCREEN,
            SM_CYFULLSCREEN,
            SM_CXMAXIMIZED,
            SM_CXVIRTUALSCREEN,
        ];
        println!("sees metrics {:?}", metrics.map(|m| GetSystemMetrics(m)));
        let mut mode = devmode("0x0");
        let _ = EnumDisplaySettingsA(None, ENUM_CURRENT_SETTINGS, &mut mode);
        println!("sees mode {}x{}", mode.dmPelsWidth, mode.dmPelsHeight);
        let dc = GetDC(None);
        let caps = [HORZRES, VERTRES, BITSPIXEL].map(|index| GetDeviceCaps(Some(dc), index));
        println!("sees caps {caps:?}");
        println!("sees {} Hz", mode.dmDisplayFrequency);
        println!("sees {} Hz", GetDeviceCaps(Some(dc), VREFRESH));
        ReleaseDC(None, dc);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTOPRIMARY);
        let _ = GetMonitorInfoA(monitor, &mut info);
        println!("sees monitor {:?} {:?}", info.rcMonitor, info.rcWork);
        let mut monitors: Vec<RECT> = Vec::new();
        let data = LPARAM(&raw mut monitors as isize);
        let _ = EnumDisplayMonitors(None, None, Some(add_monitor), data);
        println!(
            "sees monitors {:?}",
            monitors.into_iter().map(show).collect::<Vec<_>>()
        );
        let mut work = RECT::default();
        let data = Some((&raw mut work).cast());
        let _ = SystemParametersInfoA(SPI_GETWORKAREA, 0, data, Default::default());
        println!("sees work area {work:?}");
        println!(
            "sees desktop {} window {} client {}",
            rect_of(GetWindowRect, GetDesktopWindow()),
            rect_of(GetWindowRect, window),
            rect_of(GetClientRect, window)
        );
        let mut placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        let _ = GetWindowPlacement(window, &mut placement);
        println!("sees placement {}", show(placement.rcNormalPosition));
        let mut clip = RECT::default();
        let _ = GetClipCursor(&mut clip);
        println!("sees clip {}", show(clip));
        for (from, to) in [(window, None), (GetDesktopWindow(), Some(window))] {
            let mut corners = [POINT { x: 10, y: 20 }, POINT { x: 30, y: 40 }];
            MapWindowPoints(Some(from), to, &mut corners);
            println!("sees corners {:?}", corners.map(|p| (p.x, p.y)));
        }
        let mut p = POINT { x: 10, y: 20 };
        let _ = ClientToScreen(GetDesktopWindow(), &mut p);
        print!("sees point {},{}", p.x, p.y);
        let _ = ScreenToClient(GetDesktopWindow(), &mut p);
        println!(" and {},{}", p.x, p.y);

        let place = POINT { x: 100, y: 200 };
        let _ = SetCursorPos(place.x, place.y);
        look_at_cursor(place);
        let is_ours = WindowFromPoint(place) == window;
        println!("sees itself under the cursor: {is_ours}");
        // Art of Murder does it like this. The whole screen is 65535 units wide, whatever its size is
        let place = POINT { x: 300, y: 400 };
        let on_scale = |v, size| ((f64::from(v) + 0.5) / f64::from(size) * 65535.0) as i32;
        let (x, y) = (
            on_scale(place.x, mode.dmPelsWidth),
            on_scale(place.y, mode.dmPelsHeight),
        );
        mouse_event(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE, x, y, 0, 0);
        look_at_cursor(place);
    }
}

unsafe extern "system" fn add_monitor(_: HMONITOR, _: HDC, rect: *mut RECT, list: LPARAM) -> BOOL {
    unsafe { (*(list.0 as *mut Vec<RECT>)).push(*rect) };
    true.into()
}

/// Windows reports success at once, but the cursor may get to its place a little later
fn look_at_cursor(expected: POINT) {
    let mut there = POINT::default();
    let mut info = CURSORINFO {
        cbSize: size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    for _ in 0..50 {
        let _ = unsafe { GetCursorPos(&mut there) };
        let _ = unsafe { GetCursorInfo(&mut info) };
        if [there, info.ptScreenPos] == [expected; 2] {
            break;
        }
        sleep(Duration::from_millis(10));
    }
    let places = [there, info.ptScreenPos].map(|p| format!("{},{}", p.x, p.y));
    println!("sees the cursor at {}", places.join(" and "));
}

/// How large the screen and the window are in the eyes of the game
fn describe_screen() -> String {
    let (mut client, mut window) = (RECT::default(), RECT::default());
    let (w, h) = unsafe {
        let _ = GetClientRect(target_window(), &mut client);
        let _ = GetWindowRect(main_window(), &mut window);
        (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN))
    };
    let (left, top, right, bottom) = (window.left, window.top, window.right, window.bottom);
    format!(
        "screen {w}x{h} client {}x{} window {left},{top},{right},{bottom}",
        client.right, client.bottom
    )
}

/// So many of them tell how fast the game is
const ENOUGH_FRAMES: usize = 100;

/// A machine that is busy with something else has slow frames, but the game is not a slow one if it has
/// quick ones as well. So these are the times of most frames, and of a quarter of them.
fn describe_speed(mut times: Vec<Duration>) -> String {
    times.sort();
    let ms = |place: usize| times[place].as_secs_f64() * 1000.0;
    let (usual, quick) = (ms(times.len() / 2), ms(times.len() / 4));
    format!("a frame takes {usual:.1} ms, and a quick one {quick:.1} ms")
}

fn main() {
    // Old games look at the clock like this, and that is why they need `winmm.dll`
    let start = unsafe { timeGetTime() };
    // If there is no mouse, the cursor is hidden from the beginning
    while unsafe { ShowCursor(true) } < 1 {}
    unsafe { ShowCursor(false) };
    for step in env::args().skip(1).filter(|arg| !arg.starts_with('-')) {
        println!("step {step}: {}", run(&step));
    }
    println!("step last: {:#010x}", draw_frame().0);
    println!("{}", describe_screen());
    println!("ready");

    let (mut times, mut result) = (Vec::new(), HRESULT(0));
    while !CLOSED.load(Relaxed) && unsafe { timeGetTime() } - start < TIME_LIMIT {
        let begin = Instant::now();
        result = draw_frame();
        times.push(begin.elapsed());
        if times.len() == ENOUGH_FRAMES {
            println!("{}", describe_speed(times.clone()));
        }
    }
    println!(
        "drew {} frames, the last result is {:#010x}",
        times.len(),
        result.0
    );
    if let Ok(module) = unsafe { GetModuleHandleA(s!("GameOverlayRenderer.dll")) } {
        OVERLAY.get_or_init(|| unsafe { Renderer::find(module) });
    }
    if let Some(overlay) = OVERLAY.get() {
        println!(
            "the overlay was in {} frames",
            (overlay.frames_with_overlay)()
        );
    }
    unsafe { ChangeDisplaySettingsA(None, CDS_TYPE(0)) };
    if UNLOAD.load(Relaxed) {
        unsafe { DestroyWindow(main_window()) }.unwrap();
    } else {
        release();
    }
    // Direct3D of Wine has a thread of its own, which is ending now. If the process ended at the
    // same moment, it could hang.
    sleep(Duration::from_millis(200));
}
