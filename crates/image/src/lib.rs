//! Premultiplied 8-bit images and the operations snipaste-reimpl needs:
//! effects (blur, mosaic, shadow), transforms, resampling, compositing and
//! codecs. Everything is CPU-only and OS-independent.

pub mod buffer;
pub mod codec;
pub mod composite;
pub mod effects;
pub mod resample;
pub mod transform;

pub use buffer::{Image, Order};
pub use composite::Mask;
