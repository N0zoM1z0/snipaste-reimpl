//! The annotation editor's model and renderer, OS-independent.
//!
//! - [`item`]: every tool as plain data (shapes, lines and arrows, pencil,
//!   marker, mosaic/blur, eraser, text, number markers, magnifier).
//! - [`scene`]: items plus exact undo/redo.
//! - [`render`]: CPU rasterization into premultiplied images.
//! - [`hit`]: hit testing; [`smooth`]: freehand smoothing; [`text`]: the
//!   text-shaping interface implemented by the platform layer.

pub mod codec;
pub mod hit;
pub mod item;
pub mod render;
pub mod scene;
pub mod smooth;
pub mod text;

pub use item::{Area, Box2, Dash, EffectKind, Fill, FontSpec, Item, ItemKind, LineEnd, Pen, Pt, Shape, TextStyle};
pub use render::{RenderContext, render, render_all};
pub use scene::{ItemId, Scene};
