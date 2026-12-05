//! The annotation editor shared by the snipping window and image windows:
//! the current tool and its styles, the item being drawn, line strips,
//! dragging finished items and text entry.
//!
//! It works in the owner's canvas coordinates (desktop pixels for the
//! snipping window, image pixels for an image window); [`Annotator::scale`]
//! converts style sizes (logical pixels) to canvas pixels.

use sp_core::{Point, Rect, Rgba};
use sp_paint::{Area, Box2, Dash, EffectKind, Fill, FontSpec, Item, ItemId, ItemKind, LineEnd, Pen, Pt, Scene, Shape, TextStyle};

use crate::input::{Key, Mods};
use crate::snipper::{CursorShape, TextRequest};
use crate::toolbar::{Action, DEFAULT_PALETTE, Prop, Tool};

/// A click shorter than this (canvas pixels) is not a drag.
pub const DRAG_THRESHOLD: f32 = 3.0;

#[derive(Clone, Debug, PartialEq)]
pub struct ToolStyle {
    pub sizes: [f32; 3],
    pub size_index: usize,
    pub width: f32,
    pub color: Rgba,
    /// Rect→ellipse, line→arrow, mosaic→blur, pencil smoothing, text outline.
    pub variant: bool,
    /// Filled shape / rectangle-area mode for marker, effect and eraser.
    pub fill: bool,
}

impl ToolStyle {
    fn new(sizes: [f32; 3], color: Rgba, variant: bool) -> Self {
        Self { sizes, size_index: 0, width: sizes[0], color, variant, fill: false }
    }
}

pub fn default_style(t: Tool) -> ToolStyle {
    let red = Rgba::rgb(237, 28, 36);
    match t {
        Tool::Shape => ToolStyle::new([2.0, 4.0, 8.0], red, false),
        Tool::Line => ToolStyle::new([2.0, 4.0, 8.0], red, true),
        Tool::Pencil => ToolStyle::new([2.0, 4.0, 8.0], red, true),
        Tool::Marker => ToolStyle::new([10.0, 16.0, 26.0], Rgba::rgba(255, 242, 0, 110), false),
        Tool::Effect => ToolStyle::new([8.0, 14.0, 22.0], Rgba::BLACK, false),
        Tool::Text => ToolStyle::new([16.0, 22.0, 30.0], red, false),
        Tool::Eraser => ToolStyle::new([12.0, 24.0, 40.0], Rgba::BLACK, false),
        Tool::Number => ToolStyle::new([10.0, 14.0, 20.0], red, false),
        Tool::Magnify => ToolStyle::new([2.0, 3.0, 4.0], Rgba::rgb(32, 128, 240), false),
    }
}

/// What the editor is in the middle of.
#[derive(Clone, Debug, PartialEq)]
pub enum EditState {
    Idle,
    /// Dragging out a new item.
    Drawing { start: Pt },
    /// A line strip built point by point.
    Strip,
    /// Moving a finished item.
    Dragging { id: ItemId, grab: Pt, orig: Item },
    /// The text box is open.
    Text { at: Pt, replaces: Option<ItemId> },
}

#[derive(Clone, Debug)]
pub struct Annotator {
    tool: Option<Tool>,
    styles: Vec<(Tool, ToolStyle)>,
    drawing: Option<Item>,
    strip: Vec<Pt>,
    state: EditState,
    pub palette: Vec<Rgba>,
    /// Pen of the magnifier tool's frame.
    pub theme: Rgba,
    /// Canvas pixels per logical pixel (DPI scale, divided by the zoom of an image window).
    pub scale: f32,
}

impl Default for Annotator {
    fn default() -> Self {
        Self::new(DEFAULT_PALETTE.to_vec(), Rgba::rgb(32, 128, 240))
    }
}

impl Annotator {
    pub fn new(palette: Vec<Rgba>, theme: Rgba) -> Self {
        Self {
            tool: None,
            styles: Tool::ALL.iter().map(|&t| (t, default_style(t))).collect(),
            drawing: None,
            strip: Vec::new(),
            state: EditState::Idle,
            palette,
            theme,
            scale: 1.0,
        }
    }

    pub fn tool(&self) -> Option<Tool> {
        self.tool
    }

    pub fn state(&self) -> &EditState {
        &self.state
    }

    pub fn style(&self, t: Tool) -> &ToolStyle {
        &self.styles.iter().find(|(x, _)| *x == t).unwrap().1
    }

    pub fn style_mut(&mut self, t: Tool) -> &mut ToolStyle {
        &mut self.styles.iter_mut().find(|(x, _)| *x == t).unwrap().1
    }

    /// The item being drawn or dragged.
    pub fn drawing(&self) -> Option<&Item> {
        self.drawing.as_ref()
    }

    /// Picks a tool (or none). A pending line strip is finished first;
    /// an open text box stays open.
    pub fn set_tool(&mut self, scene: &mut Scene, t: Option<Tool>) {
        if self.state == EditState::Strip {
            self.finish_strip(scene);
        }
        if !matches!(self.state, EditState::Text { .. }) {
            self.state = EditState::Idle;
            self.drawing = None;
        }
        self.tool = t;
    }

    /// Items to show: the scene without the item being dragged, plus the one in progress.
    pub fn visible_items<'a>(&'a self, scene: &'a Scene) -> Vec<&'a Item> {
        let dragged = match &self.state {
            EditState::Dragging { id, .. } => scene.get(*id),
            _ => None,
        };
        let mut items: Vec<&Item> = scene.items().map(|(_, i)| i).filter(|i| Some(*i) != dragged).collect();
        items.extend(self.drawing.iter());
        items
    }

    /// Cursor over the canvas with the current tool.
    pub fn cursor(&self) -> Option<CursorShape> {
        match self.tool? {
            Tool::Text => Some(CursorShape::IBeam),
            _ => Some(CursorShape::Cross),
        }
    }

    /// Left button down at `p`; new items start only inside `area`.
    /// Returns a request to open the text box for the text tool.
    pub fn press(&mut self, scene: &mut Scene, p: Pt, area: Rect) -> Option<TextRequest> {
        if self.state == EditState::Strip {
            self.strip.push(p);
            self.drawing = Some(self.line_item(self.strip.clone()));
            return None;
        }
        let t = self.tool?;
        if !area.contains(ipt(p)) {
            return None;
        }
        if let Some(id) = scene.item_at(p, 3.0 * self.scale.max(1.0)).filter(|_| t != Tool::Text && t != Tool::Number) {
            let orig = scene.get(id).cloned().unwrap();
            self.state = EditState::Dragging { id, grab: p, orig };
            return None;
        }
        match t {
            Tool::Text => {
                let st = self.style(Tool::Text).clone();
                let font = FontSpec { size: st.width * self.scale, ..Default::default() };
                self.state = EditState::Text { at: p, replaces: None };
                return Some(TextRequest { at: p, font, color: st.color, text: String::new() });
            }
            Tool::Number => {
                let st = self.style(Tool::Number).clone();
                let value = scene.next_number(0, 1);
                scene.add(Item::new(ItemKind::Number { center: p, radius: st.width * self.scale, value, group: 0, color: st.color, text_color: Rgba::WHITE }));
            }
            _ => {
                self.state = EditState::Drawing { start: p };
                self.update_drawing(p, p);
            }
        }
        None
    }

    /// Pointer moved (button held while drawing or dragging).
    pub fn drag(&mut self, p: Pt) {
        match self.state.clone() {
            EditState::Drawing { start } => self.update_drawing(start, p),
            EditState::Dragging { grab, orig, .. } => {
                let mut it = orig;
                it.translate(p.x - grab.x, p.y - grab.y);
                self.drawing = Some(it);
            }
            EditState::Strip => {
                let mut pts = self.strip.clone();
                pts.push(p);
                self.drawing = Some(self.line_item(pts));
            }
            EditState::Idle | EditState::Text { .. } => {}
        }
    }

    /// Left button up.
    pub fn release(&mut self, scene: &mut Scene, p: Pt) {
        match self.state.clone() {
            EditState::Drawing { start } => {
                let item = self.drawing.take();
                self.state = EditState::Idle;
                if self.tool == Some(Tool::Line) && start.dist(p) < DRAG_THRESHOLD {
                    // A click starts a line strip.
                    self.strip = vec![start];
                    self.state = EditState::Strip;
                    return;
                }
                if let Some(item) = item.filter(meaningful) {
                    scene.add(item);
                }
            }
            EditState::Dragging { id, .. } => {
                if let Some(item) = self.drawing.take() {
                    scene.modify(id, item);
                }
                self.state = EditState::Idle;
            }
            _ => {}
        }
    }

    /// Double click: finishes a line strip. Returns whether it was used.
    pub fn double_click(&mut self, scene: &mut Scene) -> bool {
        if self.state == EditState::Strip {
            self.finish_strip(scene);
            return true;
        }
        false
    }

    /// Right click: finishes a strip, or puts the tool down. Returns whether it was used.
    pub fn right_click(&mut self, scene: &mut Scene) -> bool {
        match self.state {
            EditState::Strip => self.finish_strip(scene),
            EditState::Drawing { .. } => {}
            _ if self.tool.is_some() => {
                self.tool = None;
                self.drawing = None;
            }
            _ => return false,
        }
        true
    }

    /// The wheel changes the pen width while a tool is active.
    pub fn wheel(&mut self, d: f32) -> bool {
        let Some(t) = self.tool else { return false };
        let st = self.style_mut(t);
        st.width = (st.width + d.signum()).clamp(1.0, 200.0);
        true
    }

    /// Editing keys. Returns whether the key was used.
    pub fn key(&mut self, scene: &mut Scene, k: Key, m: Mods) -> bool {
        match (k, m.ctrl, m.shift) {
            (Key::Esc | Key::Enter, ..) if self.state == EditState::Strip => self.finish_strip(scene),
            (Key::Esc, ..) if self.tool.is_some() => self.set_tool(scene, None),
            (Key::Char('z'), true, false) => {
                scene.undo();
            }
            (Key::Char('y'), true, _) | (Key::Char('z'), true, true) => {
                scene.redo();
            }
            (Key::Tab, false, _) if self.tool.is_some() => {
                let st = self.style_mut(self.tool.unwrap());
                st.variant = !st.variant;
            }
            (Key::Char('1' | '['), false, _) if self.tool.is_some() => {
                let st = self.style_mut(self.tool.unwrap());
                st.width = (st.width - 1.0).max(1.0);
            }
            (Key::Char('2' | ']'), false, _) if self.tool.is_some() => {
                let st = self.style_mut(self.tool.unwrap());
                st.width = (st.width + 1.0).min(200.0);
            }
            (Key::Delete | Key::Backspace, ..) if matches!(self.state, EditState::Dragging { .. }) => {
                if let EditState::Dragging { id, .. } = self.state {
                    scene.delete(&[id]);
                }
                self.state = EditState::Idle;
                self.drawing = None;
            }
            _ => return false,
        }
        true
    }

    /// Tool, undo and redo buttons. Returns whether the action was one of them.
    pub fn action(&mut self, scene: &mut Scene, a: Action) -> bool {
        match a {
            Action::Tool(t) if self.tool == Some(t) => {
                // Clicking the active tool switches its variant (rect/ellipse, line/arrow, …).
                let st = self.style_mut(t);
                st.variant = !st.variant;
            }
            Action::Tool(t) => self.set_tool(scene, Some(t)),
            Action::Undo => {
                scene.undo();
            }
            Action::Redo => {
                scene.redo();
            }
            _ => return false,
        }
        true
    }

    /// A property-bar control.
    pub fn prop(&mut self, prop: Prop) {
        let Some(t) = self.tool else { return };
        let palette = self.palette.clone();
        let st = self.style_mut(t);
        match prop {
            Prop::Size(i) => {
                st.size_index = i;
                st.width = st.sizes[i];
            }
            Prop::Color(i) => {
                let c = palette[i];
                // Keep the highlighter translucent.
                st.color = if t == Tool::Marker { Rgba::rgba(c.r, c.g, c.b, st.color.a) } else { c };
            }
            Prop::Variant => st.variant = !st.variant,
            Prop::Fill => st.fill = !st.fill,
            Prop::Custom => {}
        }
    }

    /// A colour from the colour dialog for the current tool.
    pub fn set_color(&mut self, c: Rgba) {
        let Some(t) = self.tool else { return };
        let st = self.style_mut(t);
        st.color = if t == Tool::Marker { Rgba::rgba(c.r, c.g, c.b, st.color.a) } else { c };
    }

    /// Controls of the property bar for a tool: (sizes, colors, toggles).
    pub fn prop_counts(&self, t: Tool) -> (usize, usize, usize) {
        let toggles = match t {
            Tool::Shape | Tool::Marker | Tool::Effect | Tool::Eraser => 2,
            Tool::Line | Tool::Pencil | Tool::Text => 1,
            Tool::Number | Tool::Magnify => 0,
        };
        let colors = if matches!(t, Tool::Effect | Tool::Eraser) { 0 } else { self.palette.len() };
        (3, colors, toggles)
    }

    /// The text box closed with `text` (empty text removes an edited item).
    pub fn commit_text(&mut self, scene: &mut Scene, text: String) {
        let EditState::Text { at, replaces } = self.state.clone() else { return };
        self.state = EditState::Idle;
        if text.trim().is_empty() {
            if let Some(id) = replaces {
                scene.delete(&[id]);
            }
            return;
        }
        let st = self.style(Tool::Text).clone();
        let style = TextStyle {
            font: FontSpec { size: st.width * self.scale, ..Default::default() },
            color: st.color,
            outline: st.variant.then_some((Rgba::WHITE, 2.0)),
            background: None,
            shadow: false,
        };
        let item = Item::new(ItemKind::Text { text, origin: at, style });
        match replaces {
            Some(id) => scene.modify(id, item),
            None => {
                scene.add(item);
            }
        }
    }

    pub fn cancel_text(&mut self) {
        if let EditState::Text { .. } = self.state {
            self.state = EditState::Idle;
        }
    }

    /// Key-binding tips for the current state, if editing.
    pub fn tips(&self) -> Option<Vec<(&'static str, &'static str)>> {
        match (&self.state, self.tool) {
            (EditState::Strip, _) => Some(vec![("Click", "Add a point"), ("Right-click / Enter", "Finish the line"), ("Esc", "Finish the line")]),
            (EditState::Text { .. }, _) => Some(vec![("Esc / click outside", "Finish the text")]),
            (_, Some(t)) => {
                let variant = match t {
                    Tool::Shape => "Rectangle ↔ ellipse",
                    Tool::Line => "Line ↔ arrow",
                    Tool::Effect => "Mosaic ↔ blur",
                    Tool::Pencil => "Smoothing on/off",
                    _ => "Variant",
                };
                Some(vec![
                    ("Wheel / 1 2", "Pen width"),
                    ("Tab", variant),
                    ("Ctrl+Z / Ctrl+Y", "Undo / redo"),
                    ("Delete", "Remove the dragged shape"),
                    ("Right-click / Esc", "Done with the tool"),
                ])
            }
            _ => None,
        }
    }

    fn line_item(&self, points: Vec<Pt>) -> Item {
        let st = self.style(Tool::Line);
        Item::new(ItemKind::Line {
            points,
            pen: Pen { color: st.color, width: st.width * self.scale, dash: Dash::Solid },
            start: LineEnd::None,
            end: if st.variant { LineEnd::Arrow } else { LineEnd::None },
        })
    }

    fn finish_strip(&mut self, scene: &mut Scene) {
        let item = self.drawing.take();
        if self.strip.len() >= 2 {
            let pts = std::mem::take(&mut self.strip);
            scene.add(self.line_item(pts));
        } else if let Some(item) = item.filter(meaningful) {
            scene.add(item);
        }
        self.strip.clear();
        self.state = EditState::Idle;
    }

    fn update_drawing(&mut self, start: Pt, p: Pt) {
        let Some(t) = self.tool else { return };
        let st = self.style(t).clone();
        let scale = self.scale;
        let w = st.width * scale;
        let bx = Box2::from_corners(start, p);
        let grow_points = |prev: Option<&Item>| -> Vec<Pt> {
            let mut pts = match prev.map(|i| &i.kind) {
                Some(ItemKind::Pencil { points, .. }) => points.clone(),
                Some(ItemKind::Marker { area: Area::Brush { points, .. }, .. })
                | Some(ItemKind::Effect { area: Area::Brush { points, .. }, .. })
                | Some(ItemKind::Eraser { area: Area::Brush { points, .. } }) => points.clone(),
                _ => vec![start],
            };
            if pts.last().is_none_or(|l| l.dist(p) >= 0.5) {
                pts.push(p);
            }
            pts
        };
        let area = |prev: Option<&Item>, width: f32| {
            if st.fill {
                Area::Shape { shape: if t == Tool::Marker || !st.variant { Shape::Rect } else { Shape::Ellipse }, bounds: bx }
            } else {
                Area::Brush { points: grow_points(prev), width }
            }
        };
        let prev = self.drawing.take();
        let kind = match t {
            Tool::Shape => ItemKind::Shape {
                shape: if st.variant { Shape::Ellipse } else { Shape::Rect },
                bounds: bx,
                pen: Pen { color: st.color, width: w, dash: Dash::Solid },
                fill: if st.fill { Fill::Filled } else { Fill::Outline },
                fill_color: st.color,
                corner_radius: 0.0,
            },
            Tool::Line => return self.drawing = Some(self.line_item(vec![start, p])),
            Tool::Pencil => ItemKind::Pencil { points: grow_points(prev.as_ref()), pen: Pen { color: st.color, width: w, dash: Dash::Solid }, smooth: st.variant },
            Tool::Marker => ItemKind::Marker { area: area(prev.as_ref(), w), color: st.color },
            Tool::Effect => ItemKind::Effect {
                area: area(prev.as_ref(), w * 2.5),
                effect: if st.variant { EffectKind::Blur { radius: st.width * scale } } else { EffectKind::Mosaic { tile: (st.width * scale).round().max(2.0) as u32 } },
            },
            Tool::Eraser => ItemKind::Eraser { area: area(prev.as_ref(), w) },
            Tool::Magnify => {
                let target = Box2::new(bx.x + bx.w + 10.0 * scale, bx.y, bx.w * 2.0, bx.h * 2.0);
                ItemKind::Magnify { source: bx, target, pen: Pen { color: self.theme, width: w, dash: Dash::Solid } }
            }
            Tool::Text | Tool::Number => return,
        };
        self.drawing = Some(Item::new(kind));
    }
}

/// Whether a just-drawn item is more than a stray click.
pub fn meaningful(item: &Item) -> bool {
    let b = item.local_bounds();
    match &item.kind {
        ItemKind::Shape { bounds, .. } => bounds.w >= 2.0 && bounds.h >= 2.0,
        ItemKind::Line { points, .. } => points.len() >= 2 && points[0].dist(*points.last().unwrap()) >= 2.0,
        ItemKind::Magnify { source, .. } => source.w >= 4.0 && source.h >= 4.0,
        _ => b.w > 0.0 && b.h > 0.0,
    }
}

fn ipt(p: Pt) -> Point {
    Point::new(p.x.floor() as i32, p.y.floor() as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area() -> Rect {
        Rect::new(0, 0, 200, 200)
    }

    fn draw(a: &mut Annotator, scene: &mut Scene, from: Pt, to: Pt) {
        assert!(a.press(scene, from, area()).is_none());
        a.drag(Pt::new((from.x + to.x) / 2.0, (from.y + to.y) / 2.0));
        a.drag(to);
        a.release(scene, to);
    }

    #[test]
    fn shapes_are_drawn_inside_the_area_only() {
        let (mut a, mut scene) = (Annotator::default(), Scene::new());
        a.set_tool(&mut scene, Some(Tool::Shape));
        draw(&mut a, &mut scene, Pt::new(10.0, 10.0), Pt::new(60.0, 40.0));
        assert_eq!(scene.len(), 1);
        // Starting outside the area does nothing.
        assert!(a.press(&mut scene, Pt::new(250.0, 10.0), area()).is_none());
        assert_eq!(a.state(), &EditState::Idle);
        // A stray click adds nothing.
        draw(&mut a, &mut scene, Pt::new(100.0, 100.0), Pt::new(100.5, 100.0));
        assert_eq!(scene.len(), 1);
        // Pen widths follow the scale.
        a.scale = 2.0;
        draw(&mut a, &mut scene, Pt::new(10.0, 100.0), Pt::new(60.0, 140.0));
        let widths: Vec<f32> = scene.items().filter_map(|(_, i)| if let ItemKind::Shape { pen, .. } = &i.kind { Some(pen.width) } else { None }).collect();
        assert_eq!(widths, [2.0, 4.0]);
    }

    #[test]
    fn a_click_with_the_line_tool_builds_a_strip() {
        let (mut a, mut scene) = (Annotator::default(), Scene::new());
        a.set_tool(&mut scene, Some(Tool::Line));
        draw(&mut a, &mut scene, Pt::new(10.0, 10.0), Pt::new(10.0, 10.0));
        assert_eq!(a.state(), &EditState::Strip);
        a.press(&mut scene, Pt::new(50.0, 10.0), area());
        a.drag(Pt::new(80.0, 40.0));
        assert!(a.drawing().is_some(), "the next segment follows the pointer");
        a.press(&mut scene, Pt::new(80.0, 40.0), area());
        assert!(a.right_click(&mut scene));
        assert_eq!(a.state(), &EditState::Idle);
        let (_, item) = scene.items().next().unwrap();
        let ItemKind::Line { points, .. } = &item.kind else { panic!("{item:?}") };
        assert_eq!(points.len(), 3);
        // Switching tools finishes a pending strip too.
        draw(&mut a, &mut scene, Pt::new(10.0, 100.0), Pt::new(10.0, 100.0));
        a.press(&mut scene, Pt::new(60.0, 100.0), area());
        a.set_tool(&mut scene, Some(Tool::Shape));
        assert_eq!(scene.len(), 2);
        assert_eq!(a.state(), &EditState::Idle);
    }

    #[test]
    fn items_can_be_dragged_and_deleted() {
        let (mut a, mut scene) = (Annotator::default(), Scene::new());
        a.set_tool(&mut scene, Some(Tool::Shape));
        draw(&mut a, &mut scene, Pt::new(10.0, 10.0), Pt::new(60.0, 40.0));
        // Grab the outline and move it.
        assert!(a.press(&mut scene, Pt::new(10.0, 25.0), area()).is_none());
        assert!(matches!(a.state(), EditState::Dragging { .. }));
        a.drag(Pt::new(30.0, 45.0));
        assert_eq!(a.visible_items(&scene).len(), 1, "the dragged copy replaces the original");
        a.release(&mut scene, Pt::new(30.0, 45.0));
        let b = scene.items().next().unwrap().1.bounds();
        assert!((b.x - 29.0).abs() < 2.0 && (b.y - 29.0).abs() < 2.0, "{b:?}");
        // Delete while dragging; undo brings it back.
        a.press(&mut scene, Pt::new(30.0, 45.0), area());
        assert!(a.key(&mut scene, Key::Delete, Mods::NONE));
        assert!(scene.is_empty());
        assert!(a.key(&mut scene, Key::Char('z'), Mods::CTRL));
        assert_eq!(scene.len(), 1);
    }

    #[test]
    fn text_and_numbers() {
        let (mut a, mut scene) = (Annotator::default(), Scene::new());
        a.scale = 1.5;
        a.set_tool(&mut scene, Some(Tool::Text));
        let req = a.press(&mut scene, Pt::new(20.0, 30.0), area()).expect("text box");
        assert_eq!(req.font.size, 16.0 * 1.5);
        a.commit_text(&mut scene, "hello".into());
        assert_eq!(scene.len(), 1);
        // Empty text adds nothing; a cancelled box neither.
        a.press(&mut scene, Pt::new(20.0, 80.0), area()).unwrap();
        a.commit_text(&mut scene, "  ".into());
        a.press(&mut scene, Pt::new(20.0, 120.0), area()).unwrap();
        a.cancel_text();
        assert_eq!((scene.len(), a.state()), (1, &EditState::Idle));

        a.set_tool(&mut scene, Some(Tool::Number));
        a.press(&mut scene, Pt::new(50.0, 50.0), area());
        a.press(&mut scene, Pt::new(90.0, 50.0), area());
        let values: Vec<i32> = scene.items().filter_map(|(_, i)| if let ItemKind::Number { value, .. } = i.kind { Some(value) } else { None }).collect();
        assert_eq!(values, [1, 2]);
    }

    #[test]
    fn styles_keys_and_props() {
        let (mut a, mut scene) = (Annotator::default(), Scene::new());
        assert!(!a.wheel(1.0), "no tool: the wheel is the owner's");
        assert!(!a.key(&mut scene, Key::Esc, Mods::NONE));
        a.set_tool(&mut scene, Some(Tool::Marker));
        a.prop(Prop::Color(4));
        assert_eq!(a.style(Tool::Marker).color.a, 110, "the highlighter stays translucent");
        a.prop(Prop::Size(2));
        assert_eq!(a.style(Tool::Marker).width, 26.0);
        assert!(a.wheel(1.0) && a.key(&mut scene, Key::Char(']'), Mods::NONE));
        assert_eq!(a.style(Tool::Marker).width, 28.0);
        // Clicking the active tool switches its variant.
        a.action(&mut scene, Action::Tool(Tool::Shape));
        assert!(!a.style(Tool::Shape).variant);
        a.action(&mut scene, Action::Tool(Tool::Shape));
        assert!(a.style(Tool::Shape).variant);
        assert!(!a.action(&mut scene, Action::Save));
        assert!(a.key(&mut scene, Key::Esc, Mods::NONE));
        assert_eq!(a.tool(), None);
        assert_eq!(a.prop_counts(Tool::Effect), (3, 0, 2));
    }
}
