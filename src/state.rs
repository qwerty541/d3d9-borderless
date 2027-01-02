//! What a device has been told so far.
//!
//! We draw something of our own before a frame is shown. The game does not know that, so it must find
//! everything as it has left it.

use crate::com::Object;
use crate::d3d9::Viewport;
use crate::d3d9::check;
use crate::d3d9::device;
use crate::d3d9::render_state;
use crate::d3d9::sampler_state;
use crate::d3d9::unknown;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::core::HRESULT;

/// What the device draws into, and where
pub struct Bound {
    targets: [Object; 4],
    depth: Object,
    /// Direct3D sets these two anew together with the target
    viewport: Option<Viewport>,
    scissor: Option<RECT>,
}

impl Bound {
    /// Puts `target` into the place of everything
    pub unsafe fn replace(device: Object, target: Object) -> Self {
        let mut targets = [null_mut(); 4];
        for (index, slot) in (0..).zip(&mut targets) {
            device::get_render_target(device, index, slot);
        }
        let mut depth = null_mut();
        device::get_depth_stencil(device, &mut depth);
        let mut viewport = Viewport::default();
        let knows_viewport = device::get_viewport(device, &mut viewport) >= 0;
        let mut scissor = RECT::default();
        let knows_scissor = device::get_scissor_rect(device, &mut scissor) >= 0;
        let bound = Self {
            targets,
            depth,
            viewport: knows_viewport.then_some(viewport),
            scissor: knows_scissor.then_some(scissor),
        };

        bound.each_target(|index, _| {
            let target = if index == 0 { target } else { null_mut() };
            device::set_render_target(device, index, target);
        });
        // A depth buffer has to be as large as the target
        device::set_depth_stencil(device, null_mut());
        bound
    }

    pub unsafe fn restore(self, device: Object) {
        self.each_target(|index, target| {
            device::set_render_target(device, index, target);
            unknown::release(target);
        });
        device::set_depth_stencil(device, self.depth);
        if !self.depth.is_null() {
            unknown::release(self.depth);
        }
        if let Some(viewport) = self.viewport {
            device::set_viewport(device, &viewport);
        }
        if let Some(scissor) = self.scissor {
            device::set_scissor_rect(device, &scissor);
        }
    }

    fn each_target(&self, mut f: impl FnMut(u32, Object)) {
        for (index, &target) in (0..).zip(&self.targets) {
            if !target.is_null() {
                f(index, target);
            }
        }
    }
}

/// What could spoil a picture that is copied by a shader, and the value that does not
const RENDER_STATES: [(u32, u32); 12] = [
    (render_state::Z_ENABLE, 0),
    (render_state::FILL_MODE, 3),
    (render_state::ALPHA_TEST, 0),
    (render_state::CULL_MODE, 1),
    (render_state::ALPHA_BLEND, 0),
    (render_state::FOG, 0),
    (render_state::STENCIL, 0),
    (render_state::CLIPPING, 1),
    (render_state::CLIP_PLANES, 0),
    (render_state::COLOR_WRITE, 0xf),
    (render_state::SCISSOR_TEST, 0),
    (render_state::SRGB_WRITE, 0),
];

/// The same for the texture. It is read pixel by pixel, and the last pixel goes on beyond the edge.
const SAMPLER_STATES: [(u32, u32); 8] = [
    (sampler_state::ADDRESS_U, 3),
    (sampler_state::ADDRESS_V, 3),
    (sampler_state::MAG_FILTER, 1),
    (sampler_state::MIN_FILTER, 1),
    (sampler_state::MIP_FILTER, 0),
    (sampler_state::LOD_BIAS, 0),
    (sampler_state::MAX_MIP_LEVEL, 0),
    (sampler_state::SRGB_TEXTURE, 0),
];

/// How the device draws, apart from that
pub struct Settings {
    render: [u32; RENDER_STATES.len()],
    sampler: [u32; SAMPLER_STATES.len()],
    texture: Object,
    vertex_shader: Object,
    pixel_shader: Object,
    /// The first one of the pixel shader
    constant: [f32; 4],
    declaration: Object,
    buffer: Object,
    offset: u32,
    stride: u32,
    frequency: u32,
}

impl Settings {
    /// Lets the device draw rectangles with a shader, and returns how it has drawn before. Does nothing
    /// if the device does not tell: a pure one does not have to, although that of Windows 10 does.
    pub unsafe fn replace(device: Object) -> Result<Self, HRESULT> {
        let mut before = Self {
            render: [0; _],
            sampler: [0; _],
            texture: null_mut(),
            vertex_shader: null_mut(),
            pixel_shader: null_mut(),
            constant: [0.0; _],
            declaration: null_mut(),
            buffer: null_mut(),
            offset: 0,
            stride: 0,
            frequency: 0,
        };
        if let Err(hr) = before.ask(device) {
            before.release();
            return Err(hr);
        }
        for (state, value) in RENDER_STATES {
            device::set_render_state(device, state, value);
        }
        for (state, value) in SAMPLER_STATES {
            device::set_sampler_state(device, 0, state, value);
        }
        device::set_stream_source_frequency(device, 0, 1);
        Ok(before)
    }

    unsafe fn ask(&mut self, device: Object) -> Result<(), HRESULT> {
        for ((state, _), value) in RENDER_STATES.iter().zip(&mut self.render) {
            check(device::get_render_state(device, *state, value))?;
        }
        for ((state, _), value) in SAMPLER_STATES.iter().zip(&mut self.sampler) {
            check(device::get_sampler_state(device, 0, *state, value))?;
        }
        check(device::get_texture(device, 0, &mut self.texture))?;
        check(device::get_vertex_shader(device, &mut self.vertex_shader))?;
        check(device::get_pixel_shader(device, &mut self.pixel_shader))?;
        let constant = &mut self.constant;
        check(device::get_pixel_shader_constants(device, 0, constant, 1))?;
        check(device::get_vertex_declaration(
            device,
            &mut self.declaration,
        ))?;
        check(device::get_stream_source(
            device,
            0,
            &mut self.buffer,
            &mut self.offset,
            &mut self.stride,
        ))?;
        let frequency = &mut self.frequency;
        check(device::get_stream_source_frequency(device, 0, frequency))
    }

    pub unsafe fn restore(self, device: Object) {
        for ((state, _), value) in RENDER_STATES.iter().zip(self.render) {
            device::set_render_state(device, *state, value);
        }
        for ((state, _), value) in SAMPLER_STATES.iter().zip(self.sampler) {
            device::set_sampler_state(device, 0, *state, value);
        }
        device::set_texture(device, 0, self.texture);
        device::set_vertex_shader(device, self.vertex_shader);
        device::set_pixel_shader(device, self.pixel_shader);
        device::set_pixel_shader_constants(device, 0, &self.constant, 1);
        device::set_vertex_declaration(device, self.declaration);
        device::set_stream_source(device, 0, self.buffer, self.offset, self.stride);
        device::set_stream_source_frequency(device, 0, self.frequency);
        self.release();
    }

    /// Everything that the device has handed out has one more reference now
    unsafe fn release(&self) {
        let handed_out = [
            self.texture,
            self.vertex_shader,
            self.pixel_shader,
            self.declaration,
            self.buffer,
        ];
        for object in handed_out {
            if !object.is_null() {
                unknown::release(object);
            }
        }
    }
}
