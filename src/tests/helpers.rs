//! What two or more test files use.

use crate::clock::Clock;
use crate::clock::KNOWN;
use crate::clock::PACE;
use crate::clock::Pace;
use crate::com::Object;
use crate::cursor::HIDE;
use crate::device;
use crate::device::EXPAND_WINDOWS;
use crate::fsr;
use crate::mouse;
use crate::screen;
use crate::steam::IS_USING_MOUSE;
use crate::steam::overlay_has_been_closed;
use crate::tests::clock::WITHOUT_TICK;
use crate::view;
use crate::view::Role;
use crate::view::View;
use crate::window;
use proptest::strategy::Strategy;
use proptest::test_runner::Config;
use proptest::test_runner::TestRunner;
use std::cell::RefCell;
use std::ptr::null;
use std::ptr::null_mut;
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::LPARAM;
use windows_sys::Win32::Foundation::LRESULT;
use windows_sys::Win32::Foundation::NTSTATUS;
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Foundation::WPARAM;
use windows_sys::Win32::Graphics::Gdi::GetMonitorInfoW;
use windows_sys::Win32::Graphics::Gdi::HMONITOR;
use windows_sys::Win32::Graphics::Gdi::MONITOR_DEFAULTTOPRIMARY;
use windows_sys::Win32::Graphics::Gdi::MONITORINFO;
use windows_sys::Win32::Graphics::Gdi::MonitorFromPoint;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::CreateWindowExA;
use windows_sys::Win32::UI::WindowsAndMessaging::CreateWindowExW;
use windows_sys::Win32::UI::WindowsAndMessaging::DefWindowProcA;
use windows_sys::Win32::UI::WindowsAndMessaging::DefWindowProcW;
use windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;
use windows_sys::Win32::UI::WindowsAndMessaging::RegisterClassA;
use windows_sys::Win32::UI::WindowsAndMessaging::RegisterClassW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOW;
use windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::WNDCLASSA;
use windows_sys::Win32::UI::WindowsAndMessaging::WNDCLASSW;
use windows_sys::Win32::UI::WindowsAndMessaging::WS_CAPTION;
use windows_sys::Win32::UI::WindowsAndMessaging::WS_CHILD;
use windows_sys::Win32::UI::WindowsAndMessaging::WS_OVERLAPPEDWINDOW;
use windows_sys::Win32::UI::WindowsAndMessaging::WS_VISIBLE;
use windows_sys::core::w;

/// The DLL keeps its state in statics, because there is one game per process. A test that touches
/// this state holds the guard: such tests run one at a time, and each starts from scratch.
pub fn exclusive() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    // A failed test poisons the lock, which means nothing to the next one
    let guard = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    start_over();
    guard
}

/// Forgets everything that a game has done. Hold the guard.
pub fn start_over() {
    EXPAND_WINDOWS.store(false, Relaxed);
    HIDE.store(false, Relaxed);
    IS_USING_MOUSE.store(0, Relaxed);
    overlay_has_been_closed();
    set_clock(WITHOUT_TICK);
    device::start_over();
    fsr::start_over();
    mouse::start_over();
    unsafe {
        window::leave();
        screen::change_display_settings_a(null(), 0);
    }
}

/// The thread that is in the middle of `in_dll_main`
static IN_DLL_MAIN: AtomicU32 = AtomicU32::new(0);

/// Does something as a library does it in its `DllMain`, while Windows is loading or unloading it
pub fn in_dll_main<T>(f: impl FnOnce() -> T) -> T {
    #[link(name = "ntdll", kind = "raw-dylib", import_name_type = "undecorated")]
    unsafe extern "system" {
        fn LdrLockLoaderLock(flags: u32, state: *mut u32, cookie: *mut usize) -> NTSTATUS;
        fn LdrUnlockLoaderLock(flags: u32, cookie: usize) -> NTSTATUS;
    }
    /// A test that fails has to let go of it, too, or the other threads would wait forever
    struct Lock(usize);
    impl Drop for Lock {
        fn drop(&mut self) {
            IN_DLL_MAIN.store(0, Relaxed);
            unsafe { LdrUnlockLoaderLock(0, self.0) };
        }
    }
    let mut lock = Lock(0);
    unsafe {
        LdrLockLoaderLock(0, null_mut(), &mut lock.0);
        IN_DLL_MAIN.store(GetCurrentThreadId(), Relaxed);
    }
    f()
}

/// For those who should not ask the function that is being tested
pub fn is_in_dll_main() -> bool {
    IN_DLL_MAIN.load(Relaxed) == unsafe { GetCurrentThreadId() }
}

/// Runs a test with many inputs that nobody has thought of. If one of them fails, simpler and simpler
/// ones follow, and the simplest that still fails is in the message.
pub fn for_any<S: Strategy>(inputs: S, test: impl Fn(S::Value)) {
    let config = Config {
        // A failure is worth a test of its own, and not a line in a file of numbers
        failure_persistence: None,
        ..Config::default()
    };
    let result = TestRunner::new(config).run(&inputs, |input| {
        test(input);
        Ok(())
    });
    if let Err(error) = result {
        panic!("{error}");
    }
}

/// What the DLL knows about the monitor
pub fn set_clock(clock: Clock) {
    let monitor = primary_monitor().0 as usize;
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    *known = Some((monitor, clock));
    *PACE.lock().unwrap_or_else(PoisonError::into_inner) = Pace::NEW;
}

/// The method that a program gets when it calls the object
pub unsafe fn method(object: Object, index: usize) -> usize {
    *(*(object as *const *const usize)).add(index)
}

/// Makes the DLL believe that the overlay of Steam is open, or that it is closed
pub fn set_overlay_of_steam(open: bool) {
    extern "C" fn yes() -> u8 {
        1
    }
    extern "C" fn no() -> u8 {
        0
    }
    let answer = if open { yes } else { no } as extern "C" fn() -> u8;
    IS_USING_MOUSE.store(answer as usize, Relaxed);
}

/// The size of the monitor that all of this happens on
pub fn desktop() -> (i32, i32) {
    let monitor = primary_monitor().1;
    (monitor.right, monitor.bottom)
}

/// (left, top, right, bottom), because `RECT` can neither be compared nor printed
pub fn edges(r: RECT) -> (i32, i32, i32, i32) {
    (r.left, r.top, r.right, r.bottom)
}

pub fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

/// A view without windows, for the arithmetic
pub fn view(monitor: RECT, game: (i32, i32)) -> View {
    View {
        root: null_mut(),
        target: null_mut(),
        canvas: null_mut(),
        stretched: false,
        arranged: false,
        role: Role::Screen,
        game,
        monitor,
        picture: view::fit(monitor, game),
        area: view::whole(game),
    }
}

pub fn primary_monitor() -> (HMONITOR, RECT) {
    unsafe {
        let monitor = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        assert_ne!(GetMonitorInfoW(monitor, &mut info), 0);
        (monitor, info.rcMonitor)
    }
}

pub fn window_rect(hwnd: HWND) -> (i32, i32, i32, i32) {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut r) };
    edges(r)
}

type Message = (u32, WPARAM, LPARAM);

/// A message, and what the game does whenever it gets that
type Reaction = (u32, Rc<dyn Fn()>);

thread_local! {
    static REACTION: RefCell<Option<Reaction>> = const { RefCell::new(None) };
}

/// What the window procedures of the test windows got, by window
static MESSAGES: Mutex<Vec<(usize, Message)>> = Mutex::new(Vec::new());

fn write_down(hwnd: HWND, message: Message) {
    let mut messages = MESSAGES.lock().unwrap_or_else(PoisonError::into_inner);
    messages.push((hwnd as usize, message));
    drop(messages);
    let reaction = REACTION.with_borrow(Clone::clone);
    if let Some((_, react)) = reaction.filter(|(msg, _)| *msg == message.0) {
        react();
    }
}

unsafe extern "system" fn proc_a(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    write_down(hwnd, (msg, wp, lp));
    DefWindowProcA(hwnd, msg, wp, lp)
}

unsafe extern "system" fn proc_w(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    write_down(hwnd, (msg, wp, lp));
    DefWindowProcW(hwnd, msg, wp, lp)
}

/// A window of the game, 640x480 at first and hidden. Remembers the messages that reach its own
/// procedure.
pub struct GameWindow(pub HWND);

impl GameWindow {
    /// A framed window of an ANSI program, as old games have
    pub fn new() -> Self {
        Self::create(null_mut(), WS_OVERLAPPEDWINDOW)
    }

    pub fn child_of(parent: &GameWindow) -> Self {
        Self::create(parent.0, WS_CHILD | WS_VISIBLE)
    }

    fn create(parent: HWND, style: u32) -> Self {
        let class = c"D3D9BorderlessTestA".as_ptr() as *const u8;
        let hwnd = unsafe {
            RegisterClassA(&WNDCLASSA {
                lpfnWndProc: Some(proc_a),
                lpszClassName: class,
                ..Default::default()
            });
            let (none, title) = (null_mut(), c"game".as_ptr() as *const u8);
            CreateWindowExA(
                0,
                class,
                title,
                style,
                30,
                40,
                640,
                480,
                parent,
                none,
                none,
                null(),
            )
        };
        assert!(!hwnd.is_null(), "a test needs a desktop to create windows");
        Self(hwnd)
    }

    pub fn unicode() -> Self {
        let class = w!("D3D9BorderlessTestW");
        let hwnd = unsafe {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(proc_w),
                lpszClassName: class,
                ..Default::default()
            });
            let (none, title) = (null_mut(), w!("game"));
            CreateWindowExW(
                0,
                class,
                title,
                WS_CAPTION,
                30,
                40,
                640,
                480,
                none,
                none,
                none,
                null(),
            )
        };
        assert!(!hwnd.is_null(), "a test needs a desktop to create windows");
        Self(hwnd)
    }

    pub fn show(&self) {
        unsafe { ShowWindow(self.0, SW_SHOW) };
    }

    /// Makes the game do this with every such message
    pub fn will_react_to(&self, msg: u32, reaction: impl Fn() + 'static) {
        REACTION.set(Some((msg, Rc::new(reaction))));
    }

    /// What the game was told in messages of this kind, the last one first
    pub fn received(&self, msg: u32) -> Vec<(WPARAM, LPARAM)> {
        let messages = MESSAGES.lock().unwrap_or_else(PoisonError::into_inner);
        messages
            .iter()
            .rev()
            .filter(|(hwnd, message)| *hwnd == self.0 as usize && message.0 == msg)
            .map(|(_, (_, wp, lp))| (*wp, *lp))
            .collect()
    }

    /// Turns the window into a borderless one, as for a device of this size
    pub fn enter(&self, game: (i32, i32)) -> View {
        self.enter_as(Role::Screen, game)
    }

    pub fn enter_as(&self, role: Role, game: (i32, i32)) -> View {
        let monitor = primary_monitor().0;
        let view = unsafe { window::enter(self.0, monitor, game, role, false) };
        view.expect("no borderless window")
    }

    /// The same for a device whose frames Direct3D is going to stretch
    pub fn enter_stretched(&self, game: (i32, i32)) -> View {
        let monitor = primary_monitor().0;
        let view = unsafe { window::enter(self.0, monitor, game, Role::Screen, true) };
        view.expect("no borderless window")
    }
}

impl Drop for GameWindow {
    fn drop(&mut self) {
        REACTION.set(None);
        // The handle may go to another window later, so its messages must not stay
        unsafe { DestroyWindow(self.0) };
        let mut messages = MESSAGES.lock().unwrap_or_else(PoisonError::into_inner);
        messages.retain(|(hwnd, _)| *hwnd != self.0 as usize);
    }
}
