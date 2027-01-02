//! The unit tests.
//!
//! The whole tree is compiled only under `#[cfg(test)]`, via the gated `mod tests;` declaration in
//! [`lib.rs`](../lib.rs), so the submodules need no `cfg` attribute of their own.
//!
//! The tests of a module go in the file of the same name; those of `lib.rs` itself are in
//! `exports`. `any_game` is about all of them together: a game that does whatever comes to its mind.
//! `helpers` and `fake_d3d` hold what the tests share, and `time` is the time in which they live.
//!
//! This is 32-bit Windows code, so the tests run on Windows, or under Wine on Linux. They create
//! real windows but no Direct3D devices: `fake_d3d` stands in for Direct3D and writes down how it
//! is called. The compiled DLL inside a running game is the subject of
//! `scripts/integration_test.py`.

mod any_game;
mod clock;
mod com;
mod cursor;
mod device;
mod exports;
mod factory;
mod fake_d3d;
mod fsr;
mod helpers;
mod hooks;
mod iat;
mod loader;
mod log;
mod messages;
mod mouse;
mod owner;
mod pc;
mod release;
mod screen;
mod state;
mod steam;
mod subclass;
pub mod time;
mod view;
mod window;
