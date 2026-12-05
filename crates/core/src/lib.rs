//! Shared, OS-independent types for snipaste-reimpl.

pub mod color;
pub mod geom;

pub use color::Rgba;
pub use geom::{Point, Rect, Size};
