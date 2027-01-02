#![forbid(unsafe_code)]

//! Draws the glass of the user interface in software: the colored light behind
//! the controls, the panes in front of it and the icons. This crate knows
//! neither the window nor the browser engine.

mod color;
mod icon;
mod scene;
mod slide;
mod wash;
pub use color::Rgb;
pub use icon::Icon;
pub use scene::{Area, Back, Glyph, Painting, Picture, Scene, Shadow, Shape};
pub use slide::Slide;
pub use wash::{Tint, Wash};
