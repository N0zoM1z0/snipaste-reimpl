//! Image groups: named sets of image windows, one of them current. Only
//! the current group is on screen; the shell keeps the others as records
//! ([`crate::session`]) on disk.
//!
//! Index record: `"SPGI" · u32 version (1) · QString current id ·
//! QString previous id (null if none) · u32 count · count × (QString id,
//! QString name)`.

use sp_formats::datastream::{Reader, Writer};

pub const MAGIC: &[u8; 4] = b"SPGI";
const VERSION: u32 = 1;
pub const DEFAULT_NAME: &str = "Default";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// Six characters [A-Z0-9], also the file name of its record.
    pub id: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupError {
    EmptyName,
    Exists,
}

impl std::fmt::Display for GroupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            GroupError::EmptyName => "The group title should not be empty.",
            GroupError::Exists => "This group already exists.",
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Groups {
    list: Vec<Group>,
    current: usize,
    previous: Option<String>,
    seed: u64,
}

impl Groups {
    /// One group, "Default". `seed` varies the generated ids.
    pub fn new(seed: u64) -> Self {
        let mut g = Groups { list: Vec::new(), current: 0, previous: None, seed: seed | 1 };
        let id = g.new_id();
        g.list.push(Group { id, name: DEFAULT_NAME.into() });
        g
    }

    pub fn list(&self) -> &[Group] {
        &self.list
    }

    pub fn current_index(&self) -> usize {
        self.current
    }

    pub fn current(&self) -> &Group {
        &self.list[self.current]
    }

    pub fn previous_index(&self) -> Option<usize> {
        let id = self.previous.as_deref()?;
        self.list.iter().position(|g| g.id == id)
    }

    /// The first group with this name.
    pub fn find(&self, name: &str) -> Option<usize> {
        self.list.iter().position(|g| g.name == name)
    }

    /// The group after the current one (wrapping).
    pub fn next_index(&self) -> usize {
        (self.current + 1) % self.list.len()
    }

    fn check_name(&self, name: &str, except: Option<usize>) -> Result<String, GroupError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(GroupError::EmptyName);
        }
        if self.list.iter().enumerate().any(|(i, g)| Some(i) != except && g.name == name) {
            return Err(GroupError::Exists);
        }
        Ok(name.to_string())
    }

    /// Adds a group (not switched to). Returns its index.
    pub fn create(&mut self, name: &str) -> Result<usize, GroupError> {
        let name = self.check_name(name, None)?;
        let id = self.new_id();
        self.list.push(Group { id, name });
        Ok(self.list.len() - 1)
    }

    /// A free name like "Group 2" for prompts.
    pub fn suggest_name(&self) -> String {
        (2..).map(|n| format!("Group {n}")).find(|n| self.find(n).is_none()).unwrap()
    }

    pub fn rename(&mut self, i: usize, name: &str) -> Result<(), GroupError> {
        let name = self.check_name(name, Some(i))?;
        self.list[i].name = name;
        Ok(())
    }

    /// Makes group `i` current. Returns whether it changed.
    pub fn switch(&mut self, i: usize) -> bool {
        if i >= self.list.len() || i == self.current {
            return false;
        }
        self.previous = Some(self.list[self.current].id.clone());
        self.current = i;
        true
    }

    /// Removes group `i`. The last group cannot be removed; removing the
    /// current one makes its neighbour current. Returns the removed group.
    pub fn remove(&mut self, i: usize) -> Option<Group> {
        if i >= self.list.len() || self.list.len() == 1 {
            return None;
        }
        let cur_id = self.list[self.current].id.clone();
        let g = self.list.remove(i);
        self.current = self.list.iter().position(|x| x.id == cur_id).unwrap_or(i.min(self.list.len() - 1));
        if self.previous.as_deref() == Some(g.id.as_str()) {
            self.previous = None;
        }
        Some(g)
    }

    /// Moves group `i` to position `to` (manager ordering).
    pub fn reorder(&mut self, i: usize, to: usize) {
        if i >= self.list.len() || to >= self.list.len() {
            return;
        }
        let cur_id = self.list[self.current].id.clone();
        let g = self.list.remove(i);
        self.list.insert(to, g);
        self.current = self.list.iter().position(|x| x.id == cur_id).unwrap();
    }

    fn new_id(&mut self) -> String {
        const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
        loop {
            let id: String = (0..6)
                .map(|_| {
                    // xorshift64*
                    self.seed ^= self.seed >> 12;
                    self.seed ^= self.seed << 25;
                    self.seed ^= self.seed >> 27;
                    let v = self.seed.wrapping_mul(0x2545_F491_4F6C_DD1D);
                    CHARS[(v >> 33) as usize % CHARS.len()] as char
                })
                .collect();
            if !self.list.iter().any(|g| g.id == id) {
                return id;
            }
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.buf.extend_from_slice(MAGIC);
        w.u32(VERSION).qstring(Some(&self.current().id)).qstring(self.previous.as_deref()).u32(self.list.len() as u32);
        for g in &self.list {
            w.qstring(Some(&g.id)).qstring(Some(&g.name));
        }
        w.buf
    }

    pub fn decode(data: &[u8], seed: u64) -> Option<Self> {
        if data.get(..4)? != MAGIC {
            return None;
        }
        let mut r = Reader::new(&data[4..]);
        if r.u32().ok()? != VERSION {
            return None;
        }
        let current = r.qstring().ok()??;
        let previous = r.qstring().ok()?;
        let n = r.u32().ok()?;
        let mut list = Vec::new();
        for _ in 0..n.min(10_000) {
            let id = r.qstring().ok()??;
            let name = r.qstring().ok()??;
            let valid = id.len() == 6 && id.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
            if valid && !list.iter().any(|g: &Group| g.id == id) {
                list.push(Group { id, name });
            }
        }
        if list.is_empty() {
            return None;
        }
        let cur = list.iter().position(|g| g.id == current).unwrap_or(0);
        Some(Groups { list, current: cur, previous, seed: seed | 1 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_switch_rename_remove() {
        let mut g = Groups::new(42);
        assert_eq!(g.current().name, "Default");
        assert_eq!(g.create(" Work "), Ok(1));
        assert_eq!(g.list()[1].name, "Work");
        assert_eq!(g.create("Work"), Err(GroupError::Exists));
        assert_eq!(g.create("  "), Err(GroupError::EmptyName));
        assert_eq!(g.suggest_name(), "Group 2");
        g.create("Group 2").unwrap();
        assert_ne!(g.list()[1].id, g.list()[2].id);
        assert!(g.list().iter().all(|x| x.id.len() == 6));

        assert!(g.switch(1) && !g.switch(1));
        assert_eq!(g.previous_index(), Some(0));
        assert_eq!(g.next_index(), 2);
        assert!(g.switch(2));
        assert_eq!(g.next_index(), 0, "wraps");
        assert_eq!(g.previous_index(), Some(1));
        assert_eq!(g.find("Work"), Some(1));

        assert_eq!(g.rename(1, "Group 2"), Err(GroupError::Exists));
        g.rename(1, "Notes").unwrap();
        g.rename(1, "Notes").unwrap(); // its own name is fine

        // Removing the previous group forgets it; removing the current one
        // makes a neighbour current; the last group stays.
        let removed = g.remove(1).unwrap();
        assert_eq!(removed.name, "Notes");
        assert_eq!(g.previous_index(), None);
        assert_eq!(g.current().name, "Group 2");
        g.remove(g.current_index());
        assert_eq!(g.current().name, "Default");
        assert!(g.remove(0).is_none());
    }

    #[test]
    fn index_round_trips() {
        let mut g = Groups::new(7);
        g.create("截图 群组").unwrap();
        g.create("B").unwrap();
        g.switch(2);
        g.switch(1);
        g.reorder(0, 2);
        let back = Groups::decode(&g.encode(), 9).unwrap();
        assert_eq!(back.list(), g.list());
        assert_eq!(back.current(), g.current());
        assert_eq!(back.previous_index(), g.previous_index());
        assert!(Groups::decode(b"SPGI\0\0\0\x01", 1).is_none());
    }
}
