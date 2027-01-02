//! A game that does whatever comes to its mind.
//!
//! Every game does the same things in an order of its own. The tests in `device` follow the orders
//! that somebody has thought of, and this one all the others. Whatever the game does, it has to find
//! the device, the screen and the window that it has asked for.

use crate::com::Object;
use crate::d3d9::DEVICE_LOST;
use crate::d3d9::INVALID_CALL;
use crate::d3d9::PresentParams;
use crate::d3d9::device::begin_scene;
use crate::d3d9::device::create_pixel_shader;
use crate::d3d9::device::create_render_target;
use crate::d3d9::device::draw_primitive_up;
use crate::d3d9::device::get_render_state;
use crate::d3d9::device::stretch_rect;
use crate::device::EXPAND_WINDOWS;
use crate::fsr::LIMIT;
use crate::fsr::OFF;
use crate::fsr::ON;
use crate::screen;
use crate::tests::clock::RATE;
use crate::tests::device::fullscreen;
use crate::tests::device::request_mode_at;
use crate::tests::device::windowed;
use crate::tests::fake_d3d::Device;
use crate::tests::fake_d3d::Direct3D;
use crate::tests::fake_d3d::Habit;
use crate::tests::fake_d3d::STORY;
use crate::tests::fake_d3d::X8R8G8B8;
use crate::tests::fake_d3d::describe;
use crate::tests::fake_d3d::lock;
use crate::tests::helpers::GameWindow;
use crate::tests::helpers::edges;
use crate::tests::helpers::exclusive;
use crate::tests::helpers::for_any;
use crate::tests::helpers::in_dll_main;
use crate::tests::helpers::primary_monitor;
use crate::tests::helpers::start_over;
use crate::tests::helpers::window_rect;
use crate::tests::screen::refresh_rates_of_the_screen;
use crate::tests::screen::sizes_of_the_screen;
use crate::window;
use proptest::collection::vec;
use proptest::prelude::any;
use proptest::prop_oneof;
use proptest::sample::select;
use proptest::strategy::Just;
use proptest::strategy::Strategy;
use std::ptr::null;
use std::ptr::null_mut;
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::UI::WindowsAndMessaging::HWND_TOP;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOW;
use windows_sys::Win32::UI::WindowsAndMessaging::SWP_HIDEWINDOW;
use windows_sys::Win32::UI::WindowsAndMessaging::SWP_NOMOVE;
use windows_sys::Win32::UI::WindowsAndMessaging::SWP_NOSIZE;
use windows_sys::Win32::UI::WindowsAndMessaging::SWP_NOZORDER;
use windows_sys::Win32::UI::WindowsAndMessaging::SWP_SHOWWINDOW;
use windows_sys::Win32::UI::WindowsAndMessaging::SetWindowPos;
use windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow;
use windows_sys::core::HRESULT;

type Size = (u32, u32);

/// A size and a refresh rate. Zero stands for whatever Windows likes best.
type Mode = (Size, u32);

const R5G6B5: u32 = 23;

/// What the frames should go to
#[derive(Clone, Copy, Debug)]
enum Target {
    /// The game tells only the focus window, which is the main one
    Nothing,
    MainWindow,
    ChildWindow,
}

/// What a device should be like
#[derive(Clone, Debug)]
struct Wish {
    fullscreen: bool,
    size: Size,
    /// Only a fullscreen device may have one
    rate: u32,
    format: u32,
    samples: u32,
    back_buffers: u32,
    depth: bool,
    interval: u32,
    target: Target,
    /// How the first attempts of the DLL end
    refusals: Vec<HRESULT>,
}

#[derive(Clone, Debug)]
enum Step {
    /// ChangeDisplaySettings, or the mode of the desktop again
    Mode(Option<Mode>),
    /// The old device goes first
    CreateDevice(Wish),
    Reset(Wish),
    /// By way of the device or of the swap chain
    Present(bool),
    Resize(Size),
    ShowWindow(bool),
    /// During the next frame, on another thread
    Load,
    Unload,
    /// Another device, which has nothing to do with the picture
    CreateTinyDevice,
    /// One more that covers the monitor for a while, in a window of its own: inside the main one or not
    PlayVideo(Wish, bool),
    PresentVideo,
    ShowVideo(bool),
    /// Whether the device goes first, or the window
    EndVideo(bool),
    RecordStateBlock,
    /// The device has to draw in another way from now on
    ChangeSettings(u32),
    /// Whether it happens in the `DllMain` of a library, while Windows is unloading it
    ReleaseDevice(bool),
    /// The library with the tiny devices gives them back like that
    ReleaseTinyDevices,
}

/// What else there is, besides the game
#[derive(Clone, Debug)]
struct World {
    /// Or Wine
    windows: bool,
    /// Whether the player wants regular windows to cover the monitor
    option: bool,
    overlay: Option<Habit>,
    /// The index of a method that this graphics card cannot do
    refused: Option<usize>,
    /// Whether the graphics card is too slow for FSR
    slow: bool,
    /// Whether the player wants FSR in any case, or in no case
    fsr: Option<bool>,
}

fn any_world() -> impl Strategy<Value = World> {
    let cannot = [
        None,
        Some(create_render_target::INDEX),
        Some(stretch_rect::INDEX),
        Some(create_pixel_shader::INDEX),
        Some(begin_scene::INDEX),
        Some(draw_primitive_up::INDEX),
        Some(get_render_state::INDEX),
    ];
    let refused = prop_oneof![4 => Just(None), 1 => select(cannot.to_vec())];
    let flags = any::<[bool; 2]>();
    let fsr = (any::<bool>(), select(vec![None, Some(false), Some(true)]));
    let overlay = select(vec![
        None,
        Some(Habit::CountsBefore),
        Some(Habit::LooksAfter),
        Some(Habit::CountsAfter),
    ]);
    (flags, overlay, refused, fsr).prop_map(|([windows, option], overlay, refused, (slow, fsr))| {
        World {
            windows,
            option,
            overlay,
            refused,
            slow,
            fsr,
        }
    })
}

fn any_size() -> impl Strategy<Value = Size> {
    select(vec![(640, 480), (800, 600), (1152, 864), (1280, 720)])
}

fn any_rate() -> impl Strategy<Value = u32> {
    select(vec![0, RATE / 2, RATE * 2 / 3, RATE, RATE * 2])
}

fn any_wish() -> impl Strategy<Value = Wish> {
    let size = prop_oneof![4 => any_size(), 1 => Just((0, 0))];
    let refusals = prop_oneof![
        6 => Just(Vec::new()),
        1 => vec(Just(INVALID_CALL), 1..5),
        1 => vec(select(vec![INVALID_CALL, DEVICE_LOST]), 1..4),
    ];
    let numbers = (
        select(vec![0, R5G6B5, X8R8G8B8]),
        select(vec![0, 4]),
        0..4u32,
        select(vec![0, 1, 2, 4, 8, 0x8000_0000]),
        any_rate(),
    );
    let target = select(vec![
        Target::Nothing,
        Target::MainWindow,
        Target::ChildWindow,
    ]);
    (any::<[bool; 2]>(), size, numbers, target, refusals).prop_map(
        |([fullscreen, depth], size, numbers, target, refusals)| {
            let (format, samples, back_buffers, interval, rate) = numbers;
            Wish {
                fullscreen,
                // Direct3D does not let a fullscreen device do without them
                size: if fullscreen && size == (0, 0) {
                    (800, 600)
                } else {
                    size
                },
                rate: if fullscreen { rate } else { 0 },
                format: if fullscreen {
                    format.max(X8R8G8B8)
                } else {
                    format
                },
                samples,
                back_buffers,
                depth,
                interval,
                target,
                refusals,
            }
        },
    )
}

fn any_step() -> impl Strategy<Value = Step> {
    prop_oneof![
        2 => (any_size(), any_rate()).prop_map(|mode| Step::Mode(Some(mode))),
        1 => Just(Step::Mode(None)),
        3 => any_wish().prop_map(Step::CreateDevice),
        4 => any_wish().prop_map(Step::Reset),
        4 => any::<bool>().prop_map(Step::Present),
        2 => any_size().prop_map(Step::Resize),
        1 => any::<bool>().prop_map(Step::ShowWindow),
        1 => Just(Step::Load),
        1 => Just(Step::Unload),
        1 => Just(Step::CreateTinyDevice),
        1 => (any_wish(), any::<bool>()).prop_map(|(wish, is_child)| Step::PlayVideo(wish, is_child)),
        2 => Just(Step::PresentVideo),
        1 => any::<bool>().prop_map(Step::ShowVideo),
        1 => any::<bool>().prop_map(Step::EndVideo),
        1 => Just(Step::RecordStateBlock),
        2 => (2..9u32).prop_map(Step::ChangeSettings),
        1 => any::<bool>().prop_map(Step::ReleaseDevice),
        1 => Just(Step::ReleaseTinyDevices),
    ]
}

fn desktop_size() -> Size {
    let monitor = primary_monitor().1;
    (monitor.right as u32, monitor.bottom as u32)
}

/// A video that a library plays with a device and a window of its own
struct Video {
    device: Device,
    window: GameWindow,
    expected: PresentParams,
}

struct Game {
    world: World,
    window: GameWindow,
    child: GameWindow,
    d3d: Direct3D,
    device: Option<Device>,
    /// What the device has to be like, if the last call has worked
    expected: Option<PresentParams>,
    /// Whether the format may be another one, because Direct3D has refused too much
    any_format: bool,
    /// The display modes that the game and its fullscreen device have asked for
    mode: Option<Mode>,
    mode_of_device: Option<Mode>,
    tiny: Vec<Device>,
    video: Option<Video>,
    /// Whether the screen may belong to a video. The main device gets it back with a frame.
    may_be_video: bool,
    /// The size of the picture and the refresh rate, and whether the device is a fullscreen one, if it
    /// covers the monitor
    cover: Option<(Mode, bool)>,
    /// How many objects the game has loaded
    loaded: u32,
    is_loading: bool,
    /// Whether the overlay has created something that belongs to the device
    overlay_is_there: bool,
}

impl Game {
    fn new(world: World) -> Self {
        EXPAND_WINDOWS.store(world.option, Relaxed);
        let d3d = Direct3D::new();
        if world.windows {
            d3d.is_that_of_windows();
        }
        if let Some(method) = world.refused {
            d3d.will_refuse(method);
        }
        if world.slow {
            d3d.will_take(LIMIT * 2, 0);
        }
        OFF.store(world.fsr == Some(false), Relaxed);
        ON.store(world.fsr == Some(true), Relaxed);
        let window = GameWindow::new();
        Self {
            world,
            child: GameWindow::child_of(&window),
            window,
            d3d,
            device: None,
            expected: None,
            any_format: false,
            mode: None,
            mode_of_device: None,
            tiny: Vec::new(),
            video: None,
            may_be_video: false,
            cover: None,
            loaded: 0,
            is_loading: false,
            overlay_is_there: false,
        }
    }

    fn params(&self, wish: &Wish) -> PresentParams {
        let window = match wish.target {
            Target::Nothing => null_mut(),
            Target::MainWindow => self.window.0,
            Target::ChildWindow => self.child.0,
        };
        let (width, height) = wish.size;
        let kind = if wish.fullscreen {
            fullscreen
        } else {
            windowed
        };
        PresentParams {
            format: wish.format,
            back_buffers: wish.back_buffers,
            multisample: wish.samples,
            auto_depth_stencil: wish.depth.into(),
            interval: wish.interval,
            refresh_rate: wish.rate,
            ..kind(width, height, window)
        }
    }

    /// The window that a device with these parameters draws into
    fn target(&self, params: &PresentParams) -> HWND {
        window::target(self.window.0, params.window)
    }

    /// How large the client area of a window is in the eyes of the game
    fn client_size(&self, hwnd: HWND) -> Size {
        let mut rect = RECT::default();
        unsafe { screen::get_client_rect(hwnd, &mut rect) };
        (rect.right as u32, rect.bottom as u32)
    }

    fn unload(&mut self) {
        assert_eq!(self.d3d.unload() as u32, self.loaded);
        (self.loaded, self.is_loading) = (0, false);
    }

    fn release(&mut self, is_in_dll_main: bool) {
        self.unload();
        (self.expected, self.mode_of_device, self.cover) = (None, None, None);
        if let Some(device) = self.device.take() {
            if is_in_dll_main {
                assert_eq!(in_dll_main(|| device.release()), (0, 1), "references");
            } else {
                assert_eq!(device.release(), (0, 0), "references");
            }
            self.overlay_is_there = false;
            self.may_be_video |= self.video.is_some();
        }
    }

    /// The overlay begins with a new device from scratch
    fn wait_for_overlay(&mut self) {
        self.overlay_is_there = false;
        if let Some(habit) = self.world.overlay {
            self.d3d.will_meet_an_overlay(habit);
        }
    }

    fn run(&mut self, step: &Step) {
        match step {
            Step::Mode(mode) => {
                match *mode {
                    Some(((w, h), rate)) => request_mode_at(w, h, rate),
                    None => _ = unsafe { screen::change_display_settings_a(null(), 0) },
                }
                (self.mode, self.mode_of_device) = (*mode, None);
                // The picture gets another size, and the next `Reset` still another one
                self.cover = None;
            }
            Step::CreateDevice(wish) => {
                self.release(false);
                self.wait_for_overlay();
                let mut params = self.params(wish);
                self.d3d.will_return(&wish.refusals);
                let device = self.d3d.create_device(self.window.0, &mut params);
                self.d3d.will_return_nothing();
                self.device = device.ok();
                self.may_be_video &= self.video.is_some();
                self.check_params(wish, params);
            }
            Step::Reset(wish) => {
                self.unload();
                let mut params = self.params(wish);
                let Some(device) = &self.device else { return };
                self.d3d.will_return(&wish.refusals);
                let result = device.reset(&mut params);
                self.overlay_is_there = false;
                self.d3d.will_return_nothing();
                (self.expected, self.cover) = (None, None);
                if result >= 0 {
                    self.may_be_video &= self.video.is_some();
                    self.check_params(wish, params);
                } else if window::current().is_none() {
                    self.mode_of_device = None;
                }
            }
            Step::Present(by_chain) => {
                // After a failed `Reset` a game does nothing but repeat it
                let (Some(device), Some(_)) = (&self.device, self.expected) else {
                    return;
                };
                let before = device.state();
                if *by_chain {
                    device.present_by_chain();
                } else {
                    device.present();
                }
                assert_eq!(device.state(), before);
                self.loaded += u32::from(self.is_loading);
                self.overlay_is_there = self.world.overlay.is_some();
                self.take_the_screen_back();
            }
            Step::Resize((w, h)) => {
                let (hwnd, w, h) = (self.window.0, *w as i32, *h as i32);
                unsafe { SetWindowPos(hwnd, null_mut(), 0, 0, w, h, SWP_NOZORDER) };
                if self.world.option {
                    self.cover = None;
                }
            }
            Step::ShowWindow(show) => unsafe {
                ShowWindow(self.window.0, if *show { SW_SHOW } else { SW_HIDE });
            },
            Step::Load => {
                if !self.is_loading {
                    self.d3d.will_load_on_another_thread();
                    self.is_loading = true;
                }
            }
            Step::Unload => self.unload(),
            Step::CreateTinyDevice => {
                let mut params = windowed(8, 8, null_mut());
                let device = self.d3d.create_device(self.window.0, &mut params);
                self.tiny.push(device.unwrap());
            }
            Step::PlayVideo(wish, is_child) => {
                if self.video.is_none() {
                    self.play_video(wish, *is_child);
                }
            }
            Step::PresentVideo => {
                // What the overlay and the other thread do is about the first device that they meet
                let is_simple = self.world.overlay.is_none() || self.overlay_is_there;
                if let Some(video) = &self.video
                    && is_simple
                    && !self.is_loading
                {
                    let before = video.device.state();
                    video.device.present();
                    assert_eq!(video.device.state(), before);
                    self.may_be_video = true;
                }
            }
            Step::ShowVideo(show) => {
                if let Some(video) = &self.video {
                    let show = if *show {
                        SWP_SHOWWINDOW
                    } else {
                        SWP_HIDEWINDOW
                    };
                    let flags = SWP_NOMOVE | SWP_NOSIZE | show;
                    unsafe { SetWindowPos(video.window.0, HWND_TOP, 0, 0, 0, 0, flags) };
                }
            }
            Step::EndVideo(device_first) => {
                if let Some(Video { device, window, .. }) = self.video.take() {
                    if *device_first {
                        assert_eq!(device.release(), (0, 0));
                        drop(window);
                    } else {
                        drop(window);
                        assert_eq!(device.release(), (0, 0));
                    }
                }
            }
            Step::RecordStateBlock => {
                if let Some(device) = &self.device {
                    device.record_state_block();
                }
            }
            Step::ChangeSettings(number) => {
                if let Some(device) = &self.device {
                    device.change_settings(*number);
                }
            }
            Step::ReleaseDevice(is_in_dll_main) => self.release(*is_in_dll_main),
            Step::ReleaseTinyDevices => {
                for device in self.tiny.drain(..) {
                    assert_eq!(in_dll_main(|| device.release()), (0, 1));
                }
            }
        }
    }

    fn play_video(&mut self, wish: &Wish, is_child: bool) {
        let window = if is_child {
            GameWindow::child_of(&self.window)
        } else {
            GameWindow::new()
        };
        window.show();
        let mut params = PresentParams {
            window: window.0,
            ..self.params(wish)
        };
        let device = self.d3d.create_device(self.window.0, &mut params);
        let expected = self.expected_params(wish, window.0, params);
        self.may_be_video = true;
        self.video = Some(Video {
            device: device.unwrap(),
            window,
            expected,
        });
    }

    /// Nobody can see the video any more, and the game has shown a frame of its own
    fn take_the_screen_back(&mut self) {
        let video = self.video.as_ref();
        let is_playing = video.is_some_and(|video| window::is_visible(video.window.0));
        let target = self.target(&self.expected.unwrap());
        if let Some((mode, fullscreen)) = self.cover
            && self.may_be_video
            && !is_playing
            && window::is_visible(target)
        {
            let view = window::current().expect("no borderless window");
            let (width, height) = mode.0;
            assert_eq!(view.target, target);
            assert_eq!(view.game, (width as i32, height as i32));
            self.may_be_video = false;
            self.mode_of_device = fullscreen.then_some(mode);
        }
    }

    /// The game finds what it has asked for, and what it has left to Direct3D
    fn check_params(&mut self, wish: &Wish, params: PresentParams) {
        if self.device.is_none() {
            return;
        }
        let window = self.params(wish).window;
        self.expected = Some(self.expected_params(wish, window, params));
        let size = (params.width, params.height);
        // The first refusal is about the real back buffer, if the game has another one. A window may be
        // as large as the monitor, though, and then there is only one.
        let has_its_own = size != desktop_size();
        self.any_format = wish.refusals.len() > usize::from(has_its_own);
        let target = self.target(&params);
        let is_borderless = window::current().is_some_and(|view| view.target == target);
        assert!(!wish.fullscreen || is_borderless || wish.refusals.len() >= 2);
        let mode = (size, wish.rate);
        self.mode_of_device = (wish.fullscreen && is_borderless).then_some(mode);
        self.cover = is_borderless.then_some((mode, wish.fullscreen));
    }

    /// The parameters after the call: as before, with the values that Direct3D has filled in
    fn expected_params(&self, wish: &Wish, window: HWND, params: PresentParams) -> PresentParams {
        let asked = self.params(wish);
        let size = if wish.size == (0, 0) {
            self.client_size(self.target(&params))
        } else {
            wish.size
        };
        assert_eq!((params.width, params.height), size);
        let format = if wish.format == 0 {
            X8R8G8B8
        } else {
            wish.format
        };
        assert_eq!(params.format, format);
        assert_eq!(params.back_buffers, wish.back_buffers.max(1));
        assert_eq!(params.windowed, asked.windowed);
        assert_eq!(params.window, window);
        assert_eq!(params.interval, asked.interval);
        assert_eq!(params.refresh_rate, asked.refresh_rate);
        params
    }

    /// What must always be true
    fn check(&self) {
        if !self.may_be_video {
            self.check_screen();
        }
        if let (Some(device), Some(expected)) = (&self.device, self.expected) {
            // As many as there would be without this DLL. Every game can see the overlay.
            let habit = self.world.overlay.filter(|_| self.overlay_is_there);
            let references = 1 + self.loaded + habit.map_or(0, Habit::references);
            self.check_device(device, expected, references);
        }
        if let Some(video) = &self.video {
            self.check_device(&video.device, video.expected, 1);
        }
    }

    fn check_screen(&self) {
        let monitor = primary_monitor().1;
        let mode = self.mode_of_device.or(self.mode);
        let (mode, rate) = mode.unwrap_or((desktop_size(), 0));
        for (function, size) in sizes_of_the_screen() {
            assert_eq!(size, (mode.0 as i32, mode.1 as i32), "{function}");
        }
        // A monitor cannot be faster than it is
        let expected_rate = |real: u32| if rate == 0 { real } else { rate.min(real) };
        for (function, found, real) in refresh_rates_of_the_screen() {
            assert_eq!(found, expected_rate(real), "{function}");
        }
        let rate = expected_rate(RATE);
        assert_eq!(self.d3d.display_mode(), mode, "GetAdapterDisplayMode");
        assert_eq!(self.d3d.refresh_rate(), rate, "GetAdapterDisplayMode");
        if let (Some(device), Some(_)) = (&self.device, self.expected) {
            assert_eq!(device.display_modes(), [mode; 2], "GetDisplayMode");
            assert_eq!(device.refresh_rates(), [rate; 2], "GetDisplayMode");
        }

        let real = window_rect(self.window.0);
        match window::current() {
            Some(_) => assert_eq!(real, edges(monitor)),
            None => {
                let mut rect = RECT::default();
                unsafe { screen::get_window_rect(self.window.0, &mut rect) };
                assert_eq!(edges(rect), real);
            }
        }
    }

    fn check_device(&self, device: &Device, expected: PresentParams, references: u32) {
        let size = (expected.width, expected.height);
        let back_buffer = device.back_buffer(0).unwrap();
        let (found, format, samples) = describe(back_buffer);
        assert_eq!((found, samples), (size, expected.multisample));
        assert!(format == expected.format || self.any_format, "{format}");
        assert_eq!(device.back_buffer_of_chain(), back_buffer);
        for index in 0..4 {
            let found: Result<Object, _> = device.back_buffer(index);
            assert_eq!(found.is_ok(), index < expected.back_buffers, "{index}");
        }
        let state = device.state();
        assert_eq!(state.targets[0], back_buffer);
        assert_eq!(state.depth.is_null(), expected.auto_depth_stencil == 0);

        let chain = device.parameters_of_chain();
        assert_eq!((chain.width, chain.height), size);
        assert_eq!(chain.multisample, expected.multisample);
        assert!(chain.format == expected.format || self.any_format);
        assert_eq!(chain.windowed, expected.windowed);
        assert_eq!(chain.window, self.target(&expected));
        assert_eq!(device.count_references(), (references + 1, references));
    }
}

#[test]
fn game_finds_what_it_has_asked_for_whatever_it_does() {
    let _guard = exclusive();
    for_any((any_world(), vec(any_step(), 1..12)), |(world, steps)| {
        start_over();
        *lock(&STORY) = format!("{steps:?} in {world:?}");
        let mut game = Game::new(world);
        for step in &steps {
            game.run(step);
            game.check();
        }
        game.run(&Step::EndVideo(true));
        game.release(false);
        lock(&STORY).clear();
    });
}
