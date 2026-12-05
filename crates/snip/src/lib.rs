//! The snipping window without a window: selection with window/element
//! detection, keyboard adjustment, the annotation toolbar, magnifier and
//! outputs, as a state machine driven by [`Input`]s. The platform shell
//! captures the screen, forwards input, presents [`Snipper::render`]ed
//! rectangles and performs the [`Effect`]s.

pub mod art;
pub mod detect;
pub mod editor;
pub mod input;
pub mod snipper;
pub mod toolbar;

pub use detect::{Region, Regions};
pub use editor::{Annotator, EditState, ToolStyle};
pub use input::{Button, Input, Key, Mods};
pub use snipper::{CursorShape, Effect, Monitor, OutputKind, SizeUnit, SnipConfig, SnipSource, Snipper, TextRequest, parse_ratio};
pub use toolbar::{Action, Tool};
