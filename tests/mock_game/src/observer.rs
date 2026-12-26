//! The eyes and hands of the test. The DLL is not in this process, so it sees the desktop as it
//! really is.
//!
//! Reads commands from the standard input and answers each with one line:
//!
//! - `mode`: the current display mode, such as `1920x1080`;
//! - `modes`: every mode that there has been since the last `modes`;
//! - `pixel X Y`: the color of a point on the monitor, such as `ff0000`;
//! - `click X Y`: moves the mouse there and presses the left button;
//! - `clip`: the rectangle that the cursor cannot leave;
//! - `game`: the rectangle of the game window, then its state;
//! - `leave`: switches to another window, `return`: switches back to the game;
//! - `close`: closes the game.

use std::io;
use std::io::BufRead;
use std::sync::Mutex;
use std::sync::mpsc;
use std::thread;
use std::thread::JoinHandle;
use std::thread::sleep;
use std::time::Duration;
use windows::Win32::Foundation::HWND;
use windows::Win32::Foundation::LPARAM;
use windows::Win32::Foundation::LRESULT;
use windows::Win32::Foundation::RECT;
use windows::Win32::Foundation::WPARAM;
use windows::Win32::Graphics::Gdi::DEVMODEA;
use windows::Win32::Graphics::Gdi::ENUM_CURRENT_SETTINGS;
use windows::Win32::Graphics::Gdi::EnumDisplaySettingsA;
use windows::Win32::Graphics::Gdi::GetDC;
use windows::Win32::Graphics::Gdi::GetPixel;
use windows::Win32::Graphics::Gdi::ReleaseDC;
use windows::Win32::UI::Input::KeyboardAndMouse::INPUT;
use windows::Win32::UI::Input::KeyboardAndMouse::INPUT_0;
use windows::Win32::UI::Input::KeyboardAndMouse::INPUT_KEYBOARD;
use windows::Win32::UI::Input::KeyboardAndMouse::INPUT_MOUSE;
use windows::Win32::UI::Input::KeyboardAndMouse::KEYBD_EVENT_FLAGS;
use windows::Win32::UI::Input::KeyboardAndMouse::KEYBDINPUT;
use windows::Win32::UI::Input::KeyboardAndMouse::KEYEVENTF_KEYUP;
use windows::Win32::UI::Input::KeyboardAndMouse::MOUSE_EVENT_FLAGS;
use windows::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_LEFTDOWN;
use windows::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_LEFTUP;
use windows::Win32::UI::Input::KeyboardAndMouse::MOUSEINPUT;
use windows::Win32::UI::Input::KeyboardAndMouse::SendInput;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_MENU;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Error;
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

fn watch_modes() {
    loop {
        remember(&mut MODES.lock().unwrap(), mode());
        sleep(Duration::from_millis(10));
    }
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

fn send(input: INPUT) {
    unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
    sleep(Duration::from_millis(60));
}

fn press_button(flags: MOUSE_EVENT_FLAGS) {
    let mi = MOUSEINPUT {
        dwFlags: flags,
        ..Default::default()
    };
    send(INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi },
    });
}

fn press_alt(flags: KEYBD_EVENT_FLAGS) {
    let ki = KEYBDINPUT {
        wVk: VK_MENU,
        dwFlags: flags,
        ..Default::default()
    };
    send(INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki },
    });
}

fn click(x: i32, y: i32) -> Result<String> {
    unsafe { SetCursorPos(x, y)? };
    // The game should notice where the cursor is before the click
    sleep(Duration::from_millis(150));
    press_button(MOUSEEVENTF_LEFTDOWN);
    press_button(MOUSEEVENTF_LEFTUP);
    Ok("done".to_string())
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
        press_alt(KEYBD_EVENT_FLAGS(0));
        press_alt(KEYEVENTF_KEYUP);
        let _ = unsafe { SetForegroundWindow(hwnd) };
        sleep(Duration::from_millis(100));
    }
    Err(Error::from_thread())
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { DefWindowProcA(hwnd, msg, wp, lp) }
}

/// Another program to switch to
struct OtherWindow {
    hwnd: usize,
    thread: JoinHandle<()>,
}

impl OtherWindow {
    fn open() -> Self {
        let (sender, receiver) = mpsc::channel();
        // A window needs a thread that handles its messages, and the main one waits for commands
        let thread = thread::spawn(move || unsafe {
            let class = s!("OtherWindow");
            RegisterClassA(&WNDCLASSA {
                lpfnWndProc: Some(window_proc),
                lpszClassName: class,
                ..Default::default()
            });
            let (ex_style, title) = (WINDOW_EX_STYLE(0), s!("Another window"));
            let style = WS_OVERLAPPEDWINDOW | WS_VISIBLE;
            let hwnd = CreateWindowExA(
                ex_style, class, title, style, 50, 50, 300, 200, None, None, None, None,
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

    fn close(self) {
        // DefWindowProc destroys the window
        let _ = unsafe { PostMessageA(Some(self.handle()), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        let _ = self.thread.join();
    }
}

fn main() {
    // Coordinates on a monitor with display scaling should be real too
    let _ = unsafe { SetProcessDPIAware() };
    MODES.lock().unwrap().push(mode());
    thread::spawn(watch_modes);
    let mut other = None;
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let words = line.split_whitespace().collect::<Vec<_>>();
        let number = |i: usize| words[i].parse::<i32>().expect("not a number");
        let answer = match words[0] {
            "mode" => Ok(mode()),
            "modes" => {
                let mut modes = MODES.lock().unwrap();
                remember(&mut modes, mode());
                let answer = modes.join(" ");
                let last = modes.len() - 1;
                modes.drain(..last);
                Ok(answer)
            }
            "pixel" => Ok(pixel(number(1), number(2))),
            "click" => click(number(1), number(2)),
            "clip" => clip(),
            "game" => describe_game(),
            "leave" => {
                let window = other.insert(OtherWindow::open());
                activate(window.handle()).map(|()| "done".to_string())
            }
            "return" => {
                if let Some(window) = other.take() {
                    window.close();
                }
                game().and_then(activate).map(|()| "done".to_string())
            }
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
