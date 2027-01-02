//! The back buffer as the game knows it.
//!
//! The real one is as large as the monitor. Whatever others draw over the picture, such as the
//! overlay of Steam, goes there, so it is sharp and has the whole monitor to itself. The game draws
//! into a render target of the size that it has asked for and takes it for the back buffer. Every
//! frame goes from there to its place between the black bars, by way of FSR if that is possible.

use crate::com::Object;
use crate::d3d9::A8R8G8B8;
use crate::d3d9::DISCARD_DEPTH_STENCIL;
use crate::d3d9::FILTER_LINEAR;
use crate::d3d9::FILTER_NONE;
use crate::d3d9::FORMAT_UNKNOWN;
use crate::d3d9::INVALID_CALL;
use crate::d3d9::LOCKABLE_BACK_BUFFER;
use crate::d3d9::MULTISAMPLE_NONE;
use crate::d3d9::PresentParams;
use crate::d3d9::SurfaceDesc;
use crate::d3d9::check;
use crate::d3d9::device;
use crate::d3d9::render_state::Z_ENABLE;
use crate::d3d9::surface;
use crate::d3d9::unknown;
use crate::fsr::Fsr;
use crate::state::Bound;
use crate::view::View;
use std::cell::Cell;
use std::ptr::null;
use std::ptr::null_mut;
use std::sync::Once;
use windows_sys::core::BOOL;
use windows_sys::core::HRESULT;

const BLACK: u32 = 0xff00_0000;

thread_local! {
    /// Whether it is not the game that uses the device now
    // It is `const` already, but clippy does not see that on this target
    #[allow(clippy::missing_const_for_thread_local)]
    static BEHIND_THE_SCENES: Cell<bool> = const { Cell::new(false) };
}

/// Whether the real back buffer has to be found, and not that of the game. It is so for this DLL, for
/// overlays, which draw while a frame is on its way to the monitor, and for Direct3D itself: its
/// methods may call each other.
pub fn is_behind_the_scenes() -> bool {
    BEHIND_THE_SCENES.get()
}

/// Runs something that the game has no part in
pub fn behind_the_scenes<R>(run: impl FnOnce() -> R) -> R {
    let before = BEHIND_THE_SCENES.replace(true);
    let result = run();
    BEHIND_THE_SCENES.set(before);
    result
}

/// The back buffer that Direct3D shows. The caller has to release it.
unsafe fn real(device: Object) -> Result<Object, HRESULT> {
    let mut found = null_mut();
    check(behind_the_scenes(|| {
        device::get_back_buffer(device, 0, 0, 0, &mut found)
    }))?;
    Ok(found)
}

unsafe fn size(surface: Object) -> (u32, u32) {
    let mut desc = SurfaceDesc::default();
    surface::get_desc(surface, &mut desc);
    (desc.width, desc.height)
}

/// The number of references to the device
pub unsafe fn references(device: Object) -> u32 {
    unknown::add_ref(device);
    unknown::release(device)
}

/// The surfaces that make up the back buffer.
///
/// Each of them holds a reference to the device, as everything does that belongs to it. But the game
/// may want to know how many references there are, and overlays give their own objects back when they
/// see that nobody else holds the device any more. So these references are given back while the
/// surfaces are still there. Everybody counts what there would be without this DLL, and nobody has to
/// guess whose references these are. In return the surfaces have to go before the device does. The same
/// goes for what FSR needs.
#[derive(Clone, Copy)]
pub struct BackBuffer {
    /// What the game draws into
    target: Object,
    /// The same without multisampling, if the game wants that: such a surface cannot be scaled
    resolved: Object,
    /// The depth buffer that the game wants to come along with the device
    depth: Object,
    /// What enlarges the frames, if it is not Direct3D itself
    fsr: Option<Fsr>,
    /// How many references to the device have been given back for all of these
    given_back: u32,
}

// The game uses the device, and so this, from one thread at a time
unsafe impl Send for BackBuffer {}

impl BackBuffer {
    /// Puts a back buffer like the game has `asked` for into the place of the real one
    pub unsafe fn create(
        device: Object,
        view: &View,
        asked: &PresentParams,
    ) -> Result<Self, HRESULT> {
        let mut new = Self {
            target: null_mut(),
            resolved: null_mut(),
            depth: null_mut(),
            fsr: None,
            given_back: 0,
        };
        let real = real(device)?;
        let before = references(device);
        let result = new.fill(device, real, view, asked);
        if result.is_ok() {
            // One for each object. Not every Direct3D has to do it like that of Windows, and another
            // thread may create something meanwhile, but it must never be more than there are.
            let more = references(device).saturating_sub(before);
            let objects = new.surfaces().count() + new.fsr.map_or(0, |fsr| fsr.objects().len());
            new.given_back = more.min(objects as u32);
            for _ in 0..new.given_back {
                unknown::release(device);
            }
        }
        unknown::release(real);
        if result.is_err() {
            new.release(device);
        }
        result.map(|()| new)
    }

    fn surfaces(&self) -> impl Iterator<Item = Object> + use<> {
        let all = [self.depth, self.resolved, self.target];
        all.into_iter().filter(|surface| !surface.is_null())
    }

    unsafe fn fill(
        &mut self,
        device: Object,
        real: Object,
        view: &View,
        asked: &PresentParams,
    ) -> Result<(), HRESULT> {
        let (width, height) = (view.game.0 as u32, view.game.1 as u32);
        let mut desc = SurfaceDesc::default();
        check(surface::get_desc(real, &mut desc))?;
        let format = match asked.format {
            FORMAT_UNKNOWN => desc.format,
            format => format,
        };
        let (samples, quality) = (asked.multisample, asked.multisample_quality);
        let flag = |flag| BOOL::from(asked.flags & flag != 0);

        let new_target = |samples, quality, lockable, out| {
            let shared = null_mut();
            check(device::create_render_target(
                device, width, height, format, samples, quality, lockable, out, shared,
            ))
        };
        new_target(
            samples,
            quality,
            flag(LOCKABLE_BACK_BUFFER),
            &mut self.target,
        )?;
        if samples != MULTISAMPLE_NONE {
            new_target(MULTISAMPLE_NONE, 0, 0, &mut self.resolved)?;
        }
        if asked.auto_depth_stencil != 0 {
            check(device::create_depth_stencil(
                device,
                width,
                height,
                asked.depth_stencil_format,
                samples,
                quality,
                flag(DISCARD_DEPTH_STENCIL),
                &mut self.depth,
                null_mut(),
            ))?;
        }

        check(device::set_render_target(device, 0, self.target))?;
        check(device::set_depth_stencil(device, self.depth))?;
        if asked.auto_depth_stencil != 0 {
            // This is the default for a device that has come with a depth buffer
            check(device::set_render_state(device, Z_ENABLE, 1))?;
        }
        self.fsr = Fsr::create(device, view, self.target, real);
        // The game may show a frame before it has drawn one. And if this device cannot copy such a
        // surface, it is better to know it now.
        device::clear(device, BLACK);
        let bound = Bound::replace(device, real);
        let result = self.copy(device, real, Some(view));
        bound.restore(device);
        result
    }

    pub unsafe fn size(&self) -> (u32, u32) {
        size(self.target)
    }

    /// One more reference to the surface that the game draws into
    pub unsafe fn get(&self) -> Object {
        unknown::add_ref(self.target);
        self.target
    }

    /// The frame as a surface that can be scaled
    unsafe fn without_samples(&self, device: Object) -> Result<Object, HRESULT> {
        if self.resolved.is_null() {
            return Ok(self.target);
        }
        let whole = null();
        check(device::stretch_rect(
            device,
            self.target,
            whole,
            self.resolved,
            whole,
            FILTER_NONE,
        ))?;
        Ok(self.resolved)
    }

    /// Puts the frame into its place on the real back buffer, black around it. The device has to draw into
    /// that one already. Without a view the frame fills all of it, and Direct3D stretches that over the
    /// window.
    unsafe fn copy(&self, device: Object, to: Object, view: Option<&View>) -> Result<(), HRESULT> {
        if view.is_some_and(View::has_bars) {
            check(device::color_fill(device, to, null(), BLACK))?;
        }
        let place = view.map(View::picture_in_window);
        if let (Some(fsr), Some(place)) = (self.fsr, &place)
            && fsr.fits(place)
        {
            let Err(hr) = fsr.draw(device, self.target, to, place) else {
                return Ok(());
            };
            static LOGGED: Once = Once::new();
            LOGGED.call_once(|| crate::log!("a frame without FSR 1: {hr:#010x}"));
        }
        let place = place.as_ref().map_or(null(), |place| &raw const *place);
        check(device::stretch_rect(
            device,
            self.without_samples(device)?,
            null(),
            to,
            place,
            FILTER_LINEAR,
        ))
    }

    /// Copies the last frame into a surface in the memory of the game, as `GetFrontBufferData` does
    /// with the whole screen. Fails if this is not what the surface has been made for.
    pub unsafe fn read(&self, device: Object, to: Object) -> Result<(), HRESULT> {
        let (width, height) = self.size();
        if size(to) != (width, height) {
            return Err(INVALID_CALL);
        }
        let from = self.without_samples(device)?;
        // The format of the frame may be another one, and only this method converts it
        let (whole, shared) = (null(), null_mut());
        let mut converted = null_mut();
        check(device::create_render_target(
            device,
            width,
            height,
            A8R8G8B8,
            MULTISAMPLE_NONE,
            0,
            0,
            &mut converted,
            shared,
        ))?;
        let copied = device::stretch_rect(device, from, whole, converted, whole, FILTER_NONE);
        let result = check(copied)
            .and_then(|()| check(device::get_render_target_data(device, converted, to)));
        unknown::release(converted);
        result
    }

    /// Lets `present` show the frame, with the real back buffer in place, as every program that
    /// draws over the picture expects it. The game finds everything as it was.
    pub unsafe fn show(
        &self,
        device: Object,
        view: Option<&View>,
        present: impl FnOnce() -> HRESULT,
    ) -> HRESULT {
        // Nothing here works while the device is lost, but `present` is going to tell the game
        let Ok(real) = real(device) else {
            return present();
        };
        let bound = Bound::replace(device, real);
        if let Err(hr) = self.copy(device, real, view) {
            static LOGGED: Once = Once::new();
            LOGGED.call_once(|| crate::log!("a frame could not be copied: {hr:#010x}"));
        }
        let result = behind_the_scenes(present);
        bound.restore(device);
        unknown::release(real);
        result
    }

    /// Gives everything back. Direct3D does not reset a device while there is a render target that
    /// belongs to somebody.
    pub unsafe fn release(&self, device: Object) {
        if let Ok(real) = real(device) {
            device::set_render_target(device, 0, real);
            device::set_depth_stencil(device, null_mut());
            unknown::release(real);
        }
        // Each of them is going to give its reference back
        for _ in 0..self.given_back {
            unknown::add_ref(device);
        }
        for surface in self.surfaces() {
            unknown::release(surface);
        }
        if let Some(fsr) = self.fsr {
            fsr.release();
        }
    }
}
