//! Harfnevis: private, offline speech to text. The library behind the command line, the server and the desktop app.

pub mod app;
pub mod audio;
pub mod catalog;
pub mod engine;
pub mod resample;
pub mod server;
pub mod sql;
pub mod store;
pub mod text;

/// Sample rate of all audio inside the app (mono f32).
pub const RATE: u32 = tinyasr::SAMPLE_RATE;
