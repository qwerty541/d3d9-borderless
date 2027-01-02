//! FidelityFX Super Resolution 1 by AMD, or FSR 1: enlarges the picture of the game and keeps it sharp.
//!
//! Direct3D itself mixes the pixels that are next to each other, no matter what they show, and everything
//! is blurred. FSR looks for edges and mixes the pixels along them. It does not have to know anything
//! about the game. A second step sharpens the result.
//!
//! Both steps are programs for the graphics card, see `shaders/fsr.hlsl`. They take their time, so a card
//! that is too slow for that goes on without them.

use crate::com::Object;
use crate::d3d9::EVENT;
use crate::d3d9::FILTER_NONE;
use crate::d3d9::RENDER_TARGET;
use crate::d3d9::SurfaceDesc;
use crate::d3d9::TRIANGLE_STRIP;
use crate::d3d9::VertexElement;
use crate::d3d9::check;
use crate::d3d9::device;
use crate::d3d9::query;
use crate::d3d9::surface;
use crate::d3d9::texture;
use crate::d3d9::unknown;
use crate::state::Bound;
use crate::state::Settings;
#[cfg(test)]
use crate::tests::time::Instant;
use crate::view::View;
use std::hint::black_box;
use std::ptr::null;
use std::ptr::null_mut;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;
use std::thread::yield_now;
use std::time::Duration;
#[cfg(not(test))]
use std::time::Instant;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::core::BOOL;
use windows_sys::core::HRESULT;

/// The player adds the first one to the command line of the game to do without FSR, and the second one to
/// have it even if it is too slow
pub const OPTION_OFF: &str = "-d3d9-no-fsr";
pub const OPTION_ON: &str = "-d3d9-fsr";

/// Whether the options are there
pub static OFF: AtomicBool = AtomicBool::new(false);
pub static ON: AtomicBool = AtomicBool::new(false);

/// Whether the graphics card has turned out to be too slow
static TOO_SLOW: AtomicBool = AtomicBool::new(false);

/// How long a frame may take. A game that shows 60 of them per second has 17 ms for each, and it needs
/// some of that for itself.
pub const LIMIT: Duration = Duration::from_millis(12);

/// So many frames are measured at once: some drivers look only every 16 ms whether something is done
pub const AT_ONCE: u32 = 4;

/// A graphics card that has had nothing to do so far needs a moment to get going
const PATIENCE: Duration = Duration::from_millis(500);

/// A compiled shader. Direct3D reads it in words of four bytes.
#[repr(align(4))]
struct Shader<const N: usize>([u8; N]);

macro_rules! shader {
    ($name:ident = $file:literal) => {
        static $name: Shader<{ include_bytes!($file).len() }> = Shader(*include_bytes!($file));
    };
}

shader!(CORNER = "shaders/corner.cso");
shader!(ENLARGE = "shaders/enlarge.cso");
shader!(SHARPEN = "shaders/sharpen.cso");

/// It has to come along with every copy of the shaders, and players get nothing but the DLL
static LICENSE: &[u8] = include_bytes!("shaders/LICENSE-FSR");

/// A corner of a rectangle is a place, which is made of two numbers, and nothing else
static CORNERS: [VertexElement; 2] = [
    VertexElement {
        stream: 0,
        offset: 0,
        kind: 1,
        method: 0,
        usage: 0,
        usage_index: 0,
    },
    // This one says that there is nothing more
    VertexElement {
        stream: 0xff,
        offset: 0,
        kind: 17,
        method: 0,
        usage: 0,
        usage_index: 0,
    },
];

/// A texture that can be drawn into
#[derive(Clone, Copy)]
struct Texture {
    texture: Object,
    surface: Object,
    size: (u32, u32),
}

impl Texture {
    const NONE: Self = Self {
        texture: null_mut(),
        surface: null_mut(),
        size: (0, 0),
    };

    unsafe fn fill(
        &mut self,
        device: Object,
        size: (i32, i32),
        format: u32,
    ) -> Result<(), HRESULT> {
        let (width, height) = (size.0 as u32, size.1 as u32);
        let (levels, pool, shared) = (1, 0, null_mut());
        self.size = (width, height);
        check(device::create_texture(
            device,
            width,
            height,
            levels,
            RENDER_TARGET,
            format,
            pool,
            &mut self.texture,
            shared,
        ))?;
        check(texture::get_surface_level(
            self.texture,
            0,
            &mut self.surface,
        ))
    }
}

/// What the picture is enlarged with
#[derive(Clone, Copy)]
pub struct Fsr {
    /// The frame as the game has drawn it, without multisampling
    frame: Texture,
    /// The frame as large as it is on the monitor, before it is sharpened
    enlarged: Texture,
    /// How large the real back buffer is
    monitor: (u32, u32),
    corner: Object,
    corners: Object,
    enlarge: Object,
    sharpen: Object,
}

impl Fsr {
    /// Returns nothing if the picture is not enlarged at all, if the player does not want this, or if it
    /// does not work here. `from` is what the game draws into, and `to` is the real back buffer.
    pub unsafe fn create(device: Object, view: &View, from: Object, to: Object) -> Option<Self> {
        let (game, place) = (view.game, view.picture_in_window());
        let picture = (place.right - place.left, place.bottom - place.top);
        // The picture has the shape of the game screen, so one of the sides tells it for both
        let is_enlarged = picture.0 > game.0;
        if !is_enlarged || OFF.load(Relaxed) || TOO_SLOW.load(Relaxed) {
            return None;
        }
        black_box(LICENSE);
        let mut new = Self {
            frame: Texture::NONE,
            enlarged: Texture::NONE,
            monitor: (0, 0),
            corner: null_mut(),
            corners: null_mut(),
            enlarge: null_mut(),
            sharpen: null_mut(),
        };
        let result = new.fill(device, game, picture, [from, to]);
        match result.and_then(|()| new.measure(device, from, to, &place)) {
            Ok(time) => {
                let ms = time.as_secs_f64() * 1000.0;
                if time <= LIMIT || ON.load(Relaxed) {
                    crate::log!(
                        "FSR 1 enlarges {}x{} to {}x{}, {ms:.1} ms for each frame",
                        game.0,
                        game.1,
                        picture.0,
                        picture.1
                    );
                    return Some(new);
                }
                crate::log!("no FSR 1: it takes {ms:.0} ms for each frame, which is too slow");
                TOO_SLOW.store(true, Relaxed);
            }
            Err(hr) => crate::log!("no FSR 1: {hr:#010x}"),
        }
        new.release();
        None
    }

    unsafe fn fill(
        &mut self,
        device: Object,
        game: (i32, i32),
        picture: (i32, i32),
        surfaces: [Object; 2],
    ) -> Result<(), HRESULT> {
        let [from, to] = surfaces.map(|surface| {
            let mut desc = SurfaceDesc::default();
            surface::get_desc(surface, &mut desc);
            desc
        });
        self.monitor = (to.width, to.height);
        self.frame.fill(device, game, from.format)?;
        self.enlarged.fill(device, picture, to.format)?;
        let code = CORNER.0.as_ptr().cast();
        check(device::create_vertex_shader(device, code, &mut self.corner))?;
        check(device::create_vertex_declaration(
            device,
            CORNERS.as_ptr(),
            &mut self.corners,
        ))?;
        let code = ENLARGE.0.as_ptr().cast();
        check(device::create_pixel_shader(device, code, &mut self.enlarge))?;
        let code = SHARPEN.0.as_ptr().cast();
        check(device::create_pixel_shader(device, code, &mut self.sharpen))
    }

    /// The objects that hold the device. A surface of a texture does not, the texture does it for both.
    pub fn objects(&self) -> [Object; 6] {
        [
            self.frame.texture,
            self.enlarged.texture,
            self.corner,
            self.corners,
            self.enlarge,
            self.sharpen,
        ]
    }

    pub unsafe fn release(&self) {
        let surfaces = [self.frame.surface, self.enlarged.surface];
        for object in surfaces.into_iter().chain(self.objects()) {
            if !object.is_null() {
                unknown::release(object);
            }
        }
    }

    /// Whether the picture is as large as it was in the beginning
    pub fn fits(&self, place: &RECT) -> bool {
        let size = (place.right - place.left, place.bottom - place.top);
        (size.0 as u32, size.1 as u32) == self.enlarged.size
    }

    /// Puts the frame into its `place` on the real back buffer, which the device has to draw into already.
    /// It does not matter what else the game has told the device, and it stays like that.
    pub unsafe fn draw(
        &self,
        device: Object,
        from: Object,
        to: Object,
        place: &RECT,
    ) -> Result<(), HRESULT> {
        let whole = null();
        check(device::stretch_rect(
            device,
            from,
            whole,
            self.frame.surface,
            whole,
            FILTER_NONE,
        ))?;
        let before = Settings::replace(device)?;
        let mut result = check(device::begin_scene(device));
        if result.is_ok() {
            result = self.draw_twice(device, to, place);
            let ended = check(device::end_scene(device));
            result = result.and(ended);
        }
        before.restore(device);
        result
    }

    unsafe fn draw_twice(&self, device: Object, to: Object, place: &RECT) -> Result<(), HRESULT> {
        device::set_vertex_shader(device, self.corner);
        device::set_vertex_declaration(device, self.corners);

        let (small, large) = (self.frame.size, self.enlarged.size);
        let all = RECT {
            left: 0,
            top: 0,
            right: large.0 as i32,
            bottom: large.1 as i32,
        };
        let ratio = (
            small.0 as f32 / large.0 as f32,
            small.1 as f32 / large.1 as f32,
        );
        check(device::set_render_target(device, 0, self.enlarged.surface))?;
        let enlarged = step(device, self.enlarge, &self.frame, ratio, &all, large);

        // This is the last target in any case. An overlay may still want to draw over the picture.
        check(device::set_render_target(device, 0, to))?;
        enlarged?;
        let origin = (place.left as f32, place.top as f32);
        step(
            device,
            self.sharpen,
            &self.enlarged,
            origin,
            place,
            self.monitor,
        )
    }

    /// How long it takes to draw a frame
    unsafe fn measure(
        &self,
        device: Object,
        from: Object,
        to: Object,
        place: &RECT,
    ) -> Result<Duration, HRESULT> {
        let mut query = null_mut();
        check(device::create_query(device, EVENT, &mut query))?;
        let bound = Bound::replace(device, to);
        let start = Instant::now();
        let result = loop {
            let time = time(query, || self.draw(device, from, to, place));
            let is_slow = time.is_ok_and(|time| time > LIMIT && !ON.load(Relaxed));
            if !is_slow || start.elapsed() > PATIENCE {
                break time;
            }
        };
        bound.restore(device);
        unknown::release(query);
        result
    }
}

/// How long it takes to `draw` a frame
unsafe fn time(query: Object, draw: impl Fn() -> Result<(), HRESULT>) -> Result<Duration, HRESULT> {
    // It may still be busy with something else
    finish(query)?;
    let start = Instant::now();
    for _ in 0..AT_ONCE {
        draw()?;
    }
    finish(query)?;
    Ok(start.elapsed() / AT_ONCE)
}

/// Draws a picture with a shader into `place` on a render target of this `size`. What the shader wants to
/// know besides the picture is in `more`.
unsafe fn step(
    device: Object,
    shader: Object,
    from: &Texture,
    more: (f32, f32),
    place: &RECT,
    size: (u32, u32),
) -> Result<(), HRESULT> {
    let given = [
        1.0 / from.size.0 as f32,
        1.0 / from.size.1 as f32,
        more.0,
        more.1,
    ];
    device::set_texture(device, 0, from.texture);
    device::set_pixel_shader(device, shader);
    device::set_pixel_shader_constants(device, 0, &given, 1);
    let corners = corners(place, size);
    check(device::draw_primitive_up(
        device,
        TRIANGLE_STRIP,
        2,
        corners.as_ptr().cast(),
        size_of_val(&corners[0]) as u32,
    ))
}

/// The corners of a rectangle as Direct3D wants them, where the whole target goes from -1 to 1 and the
/// other way round from top to bottom. The middle of a pixel is a whole number, so its edges are half a
/// pixel away from that.
pub fn corners(place: &RECT, size: (u32, u32)) -> [[f32; 2]; 4] {
    let x = |x: i32| (x as f32 - 0.5) / size.0 as f32 * 2.0 - 1.0;
    let y = |y: i32| 1.0 - (y as f32 - 0.5) / size.1 as f32 * 2.0;
    let (left, right) = (x(place.left), x(place.right));
    let (top, bottom) = (y(place.top), y(place.bottom));
    [[left, top], [right, top], [left, bottom], [right, bottom]]
}

/// Waits until the graphics card has done everything that it has got so far, but not forever
unsafe fn finish(query: Object) -> Result<(), HRESULT> {
    const END: u32 = 1;
    const FLUSH: u32 = 1;
    check(query::issue(query, END))?;
    let start = Instant::now();
    loop {
        let mut is_done: BOOL = 0;
        let data = (&raw mut is_done).cast();
        match query::get_data(query, data, size_of::<BOOL>() as u32, FLUSH) {
            0 => return Ok(()),
            hr @ ..0 => return Err(hr),
            // Whatever it is doing, this is too slow
            _ if start.elapsed() > Duration::from_secs(2) => return Ok(()),
            _ => yield_now(),
        }
    }
}

/// Every test has another graphics card, and other options
#[cfg(test)]
pub fn start_over() {
    for flag in [&OFF, &ON, &TOO_SLOW] {
        flag.store(false, Relaxed);
    }
}
