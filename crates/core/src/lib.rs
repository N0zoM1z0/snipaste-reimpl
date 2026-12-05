//! Shared, OS-independent types for snipaste-reimpl: geometry, colors and
//! their picker formats, key chords compatible with Qt key codes.

pub mod color;
pub mod geom;
pub mod keys;

pub use color::{ColorFormat, Rgba};
pub use geom::{Point, Rect, Size};
pub use keys::KeyChord;
