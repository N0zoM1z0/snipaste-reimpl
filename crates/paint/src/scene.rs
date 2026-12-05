//! The annotation scene and its undo history.
//!
//! Every change is a [`Command`] holding whole-item snapshots, so undo and
//! redo are exact and moves/rotations are undoable like any other edit.

use crate::item::{Item, ItemKind};

pub type ItemId = u64;

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Add { id: ItemId, index: usize, item: Item },
    Delete { entries: Vec<(usize, ItemId, Item)> },
    Modify { id: ItemId, before: Item, after: Item },
    Batch(Vec<Command>),
}

#[derive(Clone, Debug, Default)]
pub struct Scene {
    items: Vec<(ItemId, Item)>,
    next_id: ItemId,
    undo: Vec<Command>,
    redo: Vec<Command>,
}

impl Scene {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Items bottom to top.
    pub fn items(&self) -> impl DoubleEndedIterator<Item = (ItemId, &Item)> {
        self.items.iter().map(|(id, it)| (*id, it))
    }

    pub fn get(&self, id: ItemId) -> Option<&Item> {
        self.items.iter().find(|(i, _)| *i == id).map(|(_, it)| it)
    }

    fn index_of(&self, id: ItemId) -> Option<usize> {
        self.items.iter().position(|(i, _)| *i == id)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    fn push(&mut self, cmd: Command) {
        self.undo.push(cmd);
        self.redo.clear();
    }

    /// Adds an item on top.
    pub fn add(&mut self, item: Item) -> ItemId {
        let id = self.next_id;
        self.next_id += 1;
        let index = self.items.len();
        self.items.push((id, item.clone()));
        self.push(Command::Add { id, index, item });
        id
    }

    /// Deletes items (ignoring unknown ids).
    pub fn delete(&mut self, ids: &[ItemId]) {
        let mut entries: Vec<(usize, ItemId, Item)> =
            ids.iter().filter_map(|&id| self.index_of(id).map(|i| (i, id, self.items[i].1.clone()))).collect();
        if entries.is_empty() {
            return;
        }
        entries.sort_by_key(|e| e.0);
        for (i, _, _) in entries.iter().rev() {
            self.items.remove(*i);
        }
        self.push(Command::Delete { entries });
    }

    /// Replaces an item; recorded only if it changed.
    pub fn modify(&mut self, id: ItemId, after: Item) {
        let Some(i) = self.index_of(id) else { return };
        if self.items[i].1 == after {
            return;
        }
        let before = std::mem::replace(&mut self.items[i].1, after.clone());
        self.push(Command::Modify { id, before, after });
    }

    /// Applies several changes as one undo step.
    pub fn batch(&mut self, f: impl FnOnce(&mut Scene)) {
        let mark = self.undo.len();
        f(self);
        if self.undo.len() > mark + 1 {
            let cmds = self.undo.split_off(mark);
            self.undo.push(Command::Batch(cmds));
        }
    }

    pub fn undo(&mut self) -> bool {
        let Some(cmd) = self.undo.pop() else { return false };
        self.revert(&cmd);
        self.redo.push(cmd);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(cmd) = self.redo.pop() else { return false };
        self.apply(&cmd);
        self.undo.push(cmd);
        true
    }

    fn apply(&mut self, cmd: &Command) {
        match cmd {
            Command::Add { id, index, item } => self.items.insert((*index).min(self.items.len()), (*id, item.clone())),
            Command::Delete { entries } => {
                for (_, id, _) in entries.iter().rev() {
                    if let Some(i) = self.index_of(*id) {
                        self.items.remove(i);
                    }
                }
            }
            Command::Modify { id, after, .. } => {
                if let Some(i) = self.index_of(*id) {
                    self.items[i].1 = after.clone();
                }
            }
            Command::Batch(cmds) => cmds.iter().for_each(|c| self.apply(c)),
        }
    }

    fn revert(&mut self, cmd: &Command) {
        match cmd {
            Command::Add { id, .. } => {
                if let Some(i) = self.index_of(*id) {
                    self.items.remove(i);
                }
            }
            Command::Delete { entries } => {
                for (index, id, item) in entries {
                    self.items.insert((*index).min(self.items.len()), (*id, item.clone()));
                }
            }
            Command::Modify { id, before, .. } => {
                if let Some(i) = self.index_of(*id) {
                    self.items[i].1 = before.clone();
                }
            }
            Command::Batch(cmds) => cmds.iter().rev().for_each(|c| self.revert(c)),
        }
    }

    /// "Remove all edits": clears items and history (cannot be undone).
    pub fn clear_all(&mut self) {
        self.items.clear();
        self.undo.clear();
        self.redo.clear();
    }

    /// The next number for a marker in `group`: one more than the largest
    /// in the group, or `start` for an empty group.
    pub fn next_number(&self, group: u32, start: i32) -> i32 {
        self.items
            .iter()
            .filter_map(|(_, it)| match it.kind {
                ItemKind::Number { value, group: g, .. } if g == group => Some(value),
                _ => None,
            })
            .max()
            .map_or(start, |m| m + 1)
    }

    /// Topmost item hit at `p` (see [`crate::hit::hit_test`]).
    pub fn item_at(&self, p: crate::item::Pt, tolerance: f32) -> Option<ItemId> {
        self.items.iter().rev().find(|(_, it)| crate::hit::hit_test(it, p, tolerance)).map(|(id, _)| *id)
    }
}
