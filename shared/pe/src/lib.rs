//! Reads 64-bit PE images, as a file on disk or as a module mapped into memory, and finds byte patterns in their
//! code.

mod image;
mod pattern;

pub use image::{Image, Layout, PeError, Section};
pub use pattern::{Pattern, PatternError};
