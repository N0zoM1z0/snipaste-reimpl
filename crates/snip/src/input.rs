//! Input events in desktop pixels (the captured virtual screen's coordinates).

use sp_core::{Point, Rect};
use sp_paint::Pt;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub win: bool,
}

impl Mods {
    pub const NONE: Mods = Mods { shift: false, ctrl: false, alt: false, win: false };
    pub const SHIFT: Mods = Mods { shift: true, ctrl: false, alt: false, win: false };
    pub const CTRL: Mods = Mods { shift: false, ctrl: true, alt: false, win: false };
    pub const CTRL_SHIFT: Mods = Mods { shift: true, ctrl: true, alt: false, win: false };
    pub const ALT: Mods = Mods { shift: false, ctrl: false, alt: true, win: false };
    pub const CTRL_ALT: Mods = Mods { shift: false, ctrl: true, alt: true, win: false };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

/// Keys the snipping window reacts to. Printable keys are `Char` in lower case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Esc,
    Enter,
    Tab,
    Space,
    Backspace,
    Delete,
    Insert,
    Left,
    Right,
    Up,
    Down,
    F(u8),
    /// Modifier keys pressed alone (Alt toggles aids, Shift cycles formats).
    Shift,
    Ctrl,
    Alt,
    Char(char),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Move(Pt),
    Down(Pt, Button, Mods),
    Up(Pt, Button, Mods),
    DoubleClick(Pt, Button, Mods),
    /// Wheel notches (positive = away from the user).
    Wheel(Pt, f32, Mods),
    KeyDown(Key, Mods),
    KeyUp(Key, Mods),
    /// The text editor the shell showed for `Effect::EditText` finished.
    TextCommitted(String),
    /// The text edit was cancelled.
    TextCancelled,
    /// UI elements the platform found at a point (answer to
    /// `Effect::FindElements`): rectangles in desktop pixels, deepest
    /// first, without the top-level window.
    Elements(Point, Vec<Rect>),
    /// Time passed (milliseconds since any fixed origin); answers `Effect::Wake`.
    Tick(u64),
    /// The "Adjust the snipping area" answer to `Effect::EditArea`: a new
    /// top-left (desktop pixels) and/or size (pixels).
    SetArea(Option<sp_core::Point>, Option<(u32, u32)>),
    /// The colour dialog's answer to `Effect::PickColor` / `PinEffect::PickColor`.
    ColorPicked(sp_core::Rgba),
}
