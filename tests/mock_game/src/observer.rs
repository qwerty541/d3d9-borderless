//! The eyes and hands of the test. The DLL is not in this process, so it sees the desktop as it
//! really is.
//!
//! Reads commands from the standard input and answers each with one line:
//!
//! - `mode`: the current display mode, such as `1920x1080`;
//! - `modes`: every mode that there has been since the last `modes`;
//! - `switch 1280x1024`: changes the mode, as another game in fullscreen does, `switch back`: brings
//!   the old one back;
//! - `pixel X Y`: the color of a point on the monitor, such as `ff0000`;
//! - `window X Y`: which window is there, in case that something else gets in front of the game;
//! - `sharp 320x240 LEFT TOP RIGHT BOTTOM`: compares this part of the monitor with what FSR 1 makes of the
//!   pattern of the renderer in that size. The answer is the largest difference, from 0 to 255, and how
//!   many of a million colors differ by more than 4;
//! - `cursor`: where the cursor is;
//! - `visible`: whether it is visible. Without a mouse Windows does not show it before the first
//!   `click`;
//! - `move X Y`: moves the cursor there and tells where it is a moment later;
//! - `click X Y`: the same, but also presses the left button;
//! - `clip`: the rectangle that the cursor cannot leave;
//! - `game`: the rectangle of the game window, then its state;
//! - `keys down`: presses Shift+Tab, which opens and closes the overlay, and holds the keys until
//!   `keys up`;
//! - `leave`: switches to another window, `return`: switches back to the game;
//! - `about FILE`: the product and its version, as Windows shows them in the properties of a file;
//! - `close`: closes the game.

mod fsr;
mod pattern;

use fsr::Picture;
use std::ffi::CStr;
use std::ffi::CString;
use std::io;
use std::io::BufRead;
use std::ptr::null_mut;
use std::slice;
use std::sync::Mutex;
use std::sync::mpsc;
use std::thread;
use std::thread::JoinHandle;
use std::thread::sleep;
use std::time::Duration;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Foundation::HWND;
use windows::Win32::Foundation::LPARAM;
use windows::Win32::Foundation::LRESULT;
use windows::Win32::Foundation::POINT;
use windows::Win32::Foundation::RECT;
use windows::Win32::Foundation::WPARAM;
use windows::Win32::Graphics::Gdi::BI_RGB;
use windows::Win32::Graphics::Gdi::BITMAPINFO;
use windows::Win32::Graphics::Gdi::BITMAPINFOHEADER;
use windows::Win32::Graphics::Gdi::BitBlt;
use windows::Win32::Graphics::Gdi::CDS_FULLSCREEN;
use windows::Win32::Graphics::Gdi::ChangeDisplaySettingsA;
use windows::Win32::Graphics::Gdi::CreateCompatibleDC;
use windows::Win32::Graphics::Gdi::CreateDIBSection;
use windows::Win32::Graphics::Gdi::DEVMODEA;
use windows::Win32::Graphics::Gdi::DIB_RGB_COLORS;
use windows::Win32::Graphics::Gdi::DISP_CHANGE_SUCCESSFUL;
use windows::Win32::Graphics::Gdi::DM_PELSHEIGHT;
use windows::Win32::Graphics::Gdi::DM_PELSWIDTH;
use windows::Win32::Graphics::Gdi::DeleteDC;
use windows::Win32::Graphics::Gdi::DeleteObject;
use windows::Win32::Graphics::Gdi::ENUM_CURRENT_SETTINGS;
use windows::Win32::Graphics::Gdi::EnumDisplaySettingsA;
use windows::Win32::Graphics::Gdi::GetDC;
use windows::Win32::Graphics::Gdi::GetPixel;
use windows::Win32::Graphics::Gdi::ReleaseDC;
use windows::Win32::Graphics::Gdi::SRCCOPY;
use windows::Win32::Graphics::Gdi::SelectObject;
use windows::Win32::Storage::FileSystem::GetFileVersionInfoA;
use windows::Win32::Storage::FileSystem::GetFileVersionInfoSizeA;
use windows::Win32::Storage::FileSystem::VerQueryValueA;
use windows::Win32::System::Threading::OpenProcess;
use windows::Win32::System::Threading::PROCESS_NAME_WIN32;
use windows::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION;
use windows::Win32::System::Threading::QueryFullProcessImageNameA;
use windows::Win32::UI::Input::KeyboardAndMouse::INPUT;
use windows::Win32::UI::Input::KeyboardAndMouse::INPUT_0;
use windows::Win32::UI::Input::KeyboardAndMouse::INPUT_KEYBOARD;
use windows::Win32::UI::Input::KeyboardAndMouse::INPUT_MOUSE;
use windows::Win32::UI::Input::KeyboardAndMouse::KEYBD_EVENT_FLAGS;
use windows::Win32::UI::Input::KeyboardAndMouse::KEYBDINPUT;
use windows::Win32::UI::Input::KeyboardAndMouse::KEYEVENTF_KEYUP;
use windows::Win32::UI::Input::KeyboardAndMouse::MOUSE_EVENT_FLAGS;
use windows::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_ABSOLUTE;
use windows::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_LEFTDOWN;
use windows::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_LEFTUP;
use windows::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_MOVE;
use windows::Win32::UI::Input::KeyboardAndMouse::MOUSEINPUT;
use windows::Win32::UI::Input::KeyboardAndMouse::SendInput;
use windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_MENU;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_TAB;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Error;
use windows::core::PCSTR;
use windows::core::PSTR;
use windows::core::Result;
use windows::core::s;

/// The display modes that there have been, without repetitions in a row
static MODES: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn remember(modes: &mut Vec<String>, mode: String) {
    if modes.last() != Some(&mode) {
        modes.push(mode);
    }
}

fn mode() -> String {
    let mut mode = DEVMODEA {
        dmSize: size_of::<DEVMODEA>() as u16,
        ..Default::default()
    };
    let _ = unsafe { EnumDisplaySettingsA(None, ENUM_CURRENT_SETTINGS, &mut mode) };
    format!("{}x{}", mode.dmPelsWidth, mode.dmPelsHeight)
}

/// Windows takes it back when this program ends, at the latest
fn switch_mode(wanted: &str) -> Result<String> {
    let mode = wanted.split_once('x').map(|(width, height)| DEVMODEA {
        dmSize: size_of::<DEVMODEA>() as u16,
        dmFields: DM_PELSWIDTH | DM_PELSHEIGHT,
        dmPelsWidth: width.parse().expect("not a width"),
        dmPelsHeight: height.parse().expect("not a height"),
        ..Default::default()
    });
    let result =
        unsafe { ChangeDisplaySettingsA(mode.as_ref().map(|mode| mode as _), CDS_FULLSCREEN) };
    if result != DISP_CHANGE_SUCCESSFUL {
        return Err(Error::new(E_FAIL, "this monitor does not have the mode"));
    }
    Ok(self::mode())
}

/// Windows tells every window about a new mode. Nobody has to look at the right moment, so a mode that
/// does not last for long is not missed.
unsafe extern "system" fn watch_modes(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_DISPLAYCHANGE {
        let mode = format!("{}x{}", lp.0 as u16, (lp.0 >> 16) as u16);
        remember(&mut MODES.lock().unwrap(), mode);
    }
    unsafe { DefWindowProcA(hwnd, msg, wp, lp) }
}

fn pixel(x: i32, y: i32) -> String {
    // 0x00bbggrr
    let color = unsafe {
        let screen = GetDC(None);
        let color = GetPixel(screen, x, y);
        ReleaseDC(None, screen);
        color.0
    };
    format!(
        "{:02x}{:02x}{:02x}",
        color as u8,
        (color >> 8) as u8,
        (color >> 16) as u8
    )
}

/// The colors of a part of the monitor, line by line. Each is 0x00rrggbb.
fn photo((left, top): (i32, i32), (width, height): (i32, i32)) -> Result<Vec<u32>> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // From top to bottom
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let (mut pixels, count) = (null_mut(), (width * height) as usize);
    unsafe {
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let usage = DIB_RGB_COLORS;
        let bitmap = CreateDIBSection(Some(screen), &info, usage, &mut pixels, None, 0)?;
        let before = SelectObject(memory, bitmap.into());
        let result = BitBlt(
            memory,
            0,
            0,
            width,
            height,
            Some(screen),
            left,
            top,
            SRCCOPY,
        );
        let photo = slice::from_raw_parts(pixels.cast::<u32>(), count).to_vec();
        SelectObject(memory, before);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        result.map(|()| photo)
    }
}

/// Compares the pattern on the monitor, `width` x `height` at this place, with what FSR makes of it
fn compare(small: (i32, i32), from: (i32, i32), to: (i32, i32)) -> Result<String> {
    let size = (to.0 - from.0, to.1 - from.1);
    let expected = Picture::new(small, |x, y| pattern::color(x, y, small));
    let expected = expected.enlarge(size).sharpen();
    let (mut largest, mut wrong) = (0, 0);
    for (place, pixel) in (0..).zip(photo(from, size)?) {
        let [blue, green, red, _] = pixel.to_le_bytes();
        let color = expected.color(place % size.0, place / size.0);
        for (seen, expected) in [red, green, blue].into_iter().zip(color) {
            let difference = seen.abs_diff(expected);
            largest = largest.max(difference);
            // One graphics card rounds up where another one rounds down. Sharpening makes that 3 times as
            // large.
            wrong += u64::from(difference > 4);
        }
    }
    let colors = size.0 as u64 * size.1 as u64 * 3;
    Ok(format!("{largest} {}", wrong * 1_000_000 / colors))
}

/// The class, the title and the program of the window at this point, if there is any
fn describe_window(x: i32, y: i32) -> String {
    let mut process = 0;
    let hwnd = unsafe {
        let hwnd = GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT);
        GetWindowThreadProcessId(hwnd, Some(&mut process));
        hwnd
    };
    if hwnd.is_invalid() {
        return "nobody".to_string();
    }
    let class = text(|buf| unsafe { GetClassNameA(hwnd, buf) } as u32);
    let title = text(|buf| unsafe { GetWindowTextA(hwnd, buf) } as u32);
    let program = text(|buf| unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process) else {
            return 0;
        };
        let (name, mut len) = (PSTR(buf.as_mut_ptr()), buf.len() as u32);
        let result = QueryFullProcessImageNameA(process, PROCESS_NAME_WIN32, name, &mut len);
        let _ = CloseHandle(process);
        result.map_or(0, |()| len)
    });
    format!("{hwnd:?} of the class `{class}` with the title `{title}` from {program}")
}

/// A text that a function of Windows writes down. It returns the length.
fn text(write: impl FnOnce(&mut [u8]) -> u32) -> String {
    let mut buf = [0; 300];
    let len = write(&mut buf) as usize;
    String::from_utf8_lossy(&buf[..len]).replace(['\r', '\n'], " ")
}

fn send(inputs: &[INPUT]) {
    unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    sleep(Duration::from_millis(60));
}

fn mouse(dx: i32, dy: i32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    let mi = MOUSEINPUT {
        dx,
        dy,
        dwFlags: flags,
        ..Default::default()
    };
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi },
    }
}

const DOWN: KEYBD_EVENT_FLAGS = KEYBD_EVENT_FLAGS(0);
const UP: KEYBD_EVENT_FLAGS = KEYEVENTF_KEYUP;

/// Presses all these keys at once, or releases them
fn send_keys(keys: &[VIRTUAL_KEY], flags: KEYBD_EVENT_FLAGS) {
    let inputs = keys.iter().map(|&key| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                dwFlags: flags,
                ..Default::default()
            },
        },
    });
    send(&inputs.collect::<Vec<_>>());
}

fn cursor() -> Result<String> {
    let mut now = POINT::default();
    unsafe { GetCursorPos(&mut now)? };
    Ok(format!("{} {}", now.x, now.y))
}

fn is_cursor_visible() -> Result<String> {
    let mut info = CURSORINFO {
        cbSize: size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetCursorInfo(&mut info)? };
    let visible = info.flags == CURSOR_SHOWING && !info.hCursor.is_invalid();
    Ok(if visible { "yes" } else { "no" }.to_string())
}

/// Moves the cursor, gives the game time to notice it and tells where the cursor is then
fn move_cursor(x: i32, y: i32) -> Result<String> {
    // Under Wine a late event of the X server can bring the cursor back, so try more than once
    for _ in 0..5 {
        unsafe { SetCursorPos(x, y)? };
        sleep(Duration::from_millis(150));
        if cursor()? == format!("{x} {y}") {
            break;
        }
    }
    cursor()
}

fn click(x: i32, y: i32) -> Result<String> {
    let answer = move_cursor(x, y);
    // The same event can still come before the click, unless both are sent at once. The monitor is
    // 65536 units wide and high, and Windows rounds down.
    let units = |v: i32, size| v * 65536 / unsafe { GetSystemMetrics(size) } + 1;
    let (dx, dy) = (units(x, SM_CXSCREEN), units(y, SM_CYSCREEN));
    send(&[
        mouse(dx, dy, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE),
        mouse(0, 0, MOUSEEVENTF_LEFTDOWN),
    ]);
    send(&[mouse(0, 0, MOUSEEVENTF_LEFTUP)]);
    answer
}

fn describe(r: RECT) -> String {
    format!("{} {} {} {}", r.left, r.top, r.right, r.bottom)
}

fn clip() -> Result<String> {
    let mut rect = RECT::default();
    unsafe { GetClipCursor(&mut rect)? };
    Ok(describe(rect))
}

fn game() -> Result<HWND> {
    unsafe { FindWindowA(s!("MockGame"), None) }
}

fn describe_game() -> Result<String> {
    let game = game()?;
    let mut rect = RECT::default();
    let state = unsafe {
        GetWindowRect(game, &mut rect)?;
        let style = WINDOW_EX_STYLE(GetWindowLongA(game, GWL_EXSTYLE) as u32);
        if IsIconic(game).as_bool() {
            "minimized"
        } else if style.contains(WS_EX_TOPMOST) {
            "topmost"
        } else {
            "normal"
        }
    };
    Ok(format!("{} {state}", describe(rect)))
}

/// Windows does not let every program put its window in front of the others. A key press changes
/// its mind.
fn activate(hwnd: HWND) -> Result<()> {
    for _ in 0..20 {
        if unsafe { GetForegroundWindow() } == hwnd {
            return Ok(());
        }
        send_keys(&[VK_MENU], DOWN);
        send_keys(&[VK_MENU], UP);
        let _ = unsafe { SetForegroundWindow(hwnd) };
        sleep(Duration::from_millis(100));
    }
    Err(Error::from_thread())
}

type Procedure = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

unsafe extern "system" fn do_nothing(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { DefWindowProcA(hwnd, msg, wp, lp) }
}

/// A window with a thread that handles its messages. The main one waits for commands.
struct Window {
    hwnd: usize,
    thread: JoinHandle<()>,
}

impl Window {
    fn open(title: &'static CStr, procedure: Procedure, style: WINDOW_STYLE) -> Self {
        let (sender, receiver) = mpsc::channel();
        let thread = thread::spawn(move || unsafe {
            let class = PCSTR(title.as_ptr().cast());
            RegisterClassA(&WNDCLASSA {
                lpfnWndProc: Some(procedure),
                lpszClassName: class,
                ..Default::default()
            });
            let ex_style = WINDOW_EX_STYLE(0);
            let hwnd = CreateWindowExA(
                ex_style, class, class, style, 50, 50, 300, 200, None, None, None, None,
            )
            .expect("cannot create a window");
            sender.send(hwnd.0 as usize).unwrap();
            let mut message = MSG::default();
            while IsWindow(Some(hwnd)).as_bool() && GetMessageA(&mut message, None, 0, 0).as_bool()
            {
                DispatchMessageA(&message);
            }
        });
        let hwnd = receiver.recv().unwrap();
        Self { hwnd, thread }
    }

    fn handle(&self) -> HWND {
        HWND(self.hwnd as _)
    }

    /// Comes back when the window is done with all the messages that it has got so far
    fn catch_up(&self) {
        unsafe { SendMessageA(self.handle(), WM_NULL, WPARAM(0), LPARAM(0)) };
    }

    fn close(self) {
        // DefWindowProc destroys the window
        let _ = unsafe { PostMessageA(Some(self.handle()), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        let _ = self.thread.join();
    }
}

fn about(file: &str) -> Result<String> {
    let file = CString::new(file).unwrap();
    let file = PCSTR(file.as_ptr().cast());
    let mut data = vec![0u8; unsafe { GetFileVersionInfoSizeA(file, None) } as usize];
    unsafe { GetFileVersionInfoA(file, None, data.len() as u32, data.as_mut_ptr().cast()) }?;
    let text = |name: &str| {
        let path = CString::new(format!(r"\StringFileInfo\040904b0\{name}")).unwrap();
        let (mut text, mut length) = (null_mut(), 0);
        unsafe {
            let path = PCSTR(path.as_ptr().cast());
            VerQueryValueA(data.as_ptr().cast(), path, &mut text, &mut length).ok()?;
            Ok::<_, Error>(CStr::from_ptr(text.cast()).to_string_lossy())
        }
    };
    Ok(format!(
        "{} {}",
        text("ProductName")?,
        text("ProductVersion")?
    ))
}

fn main() {
    // Coordinates on a monitor with display scaling should be real too
    let _ = unsafe { SetProcessDPIAware() };
    MODES.lock().unwrap().push(mode());
    let watcher = Window::open(c"Watcher", watch_modes, WS_OVERLAPPED);
    let mut other = None;
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let words = line.split_whitespace().collect::<Vec<_>>();
        let number = |i: usize| words[i].parse::<i32>().expect("not a number");
        let answer = match words[0] {
            "mode" => Ok(mode()),
            "modes" => {
                watcher.catch_up();
                let mut modes = MODES.lock().unwrap();
                remember(&mut modes, mode());
                let answer = modes.join(" ");
                let last = modes.len() - 1;
                modes.drain(..last);
                Ok(answer)
            }
            "switch" => switch_mode(words[1]),
            "pixel" => Ok(pixel(number(1), number(2))),
            "window" => Ok(describe_window(number(1), number(2))),
            "sharp" => {
                let (width, height) = words[1].split_once('x').expect("not a size");
                let small = [width, height].map(|v| v.parse().expect("not a number"));
                let (from, to) = ((number(2), number(3)), (number(4), number(5)));
                compare(small.into(), from, to)
            }
            "cursor" => cursor(),
            "visible" => is_cursor_visible(),
            "move" => move_cursor(number(1), number(2)),
            "click" => click(number(1), number(2)),
            "clip" => clip(),
            "game" => describe_game(),
            "keys" => {
                let flags = if words[1] == "down" { DOWN } else { UP };
                send_keys(&[VK_SHIFT, VK_TAB], flags);
                Ok("done".to_string())
            }
            "leave" => {
                let style = WS_OVERLAPPEDWINDOW | WS_VISIBLE;
                let window = other.insert(Window::open(c"Another window", do_nothing, style));
                activate(window.handle()).map(|()| "done".to_string())
            }
            "return" => {
                if let Some(window) = other.take() {
                    window.close();
                }
                game().and_then(activate).map(|()| "done".to_string())
            }
            "about" => about(line.split_once(' ').unwrap().1),
            "close" => game()
                .and_then(|game| unsafe {
                    PostMessageA(Some(game), WM_CLOSE, WPARAM(0), LPARAM(0))
                })
                .map(|()| "done".to_string()),
            _ => panic!("unknown command: {line}"),
        };
        match answer {
            Ok(answer) => println!("{answer}"),
            Err(error) => println!("error {error}"),
        }
    }
}
