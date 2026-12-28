//! Finds the entries of one scan in a later one of the same folder: by their names, folder by folder.

use std::collections::HashMap;

use crate::tree::{NodeId, Tree};

pub struct Same<'a> {
    old: &'a Tree,
    new: &'a Tree,
    known: HashMap<NodeId, Option<NodeId>>,
    /// What lies in the folders of the new scan that were asked about.
    names: HashMap<NodeId, HashMap<&'a [u8], NodeId>>,
}

impl<'a> Same<'a> {
    pub fn new(old: &'a Tree, new: &'a Tree) -> Same<'a> {
        Same { old, new, known: HashMap::from([(0, Some(0))]), names: HashMap::new() }
    }

    /// The entry `id` of the old scan in the new one. A file that became a folder is another entry.
    pub fn of(&mut self, id: NodeId) -> Option<NodeId> {
        // (from the entry up to a folder that is known, and down again: a very deep tree must not go deep into the stack)
        let mut way = Vec::new();
        let mut at = id;
        while !self.known.contains_key(&at) {
            way.push(at);
            at = self.old.parent(at)?;
        }
        let (old, new) = (self.old, self.new);
        let mut found = self.known[&at];
        for id in way.into_iter().rev() {
            found = found.and_then(|folder| {
                let names = self.names.entry(folder).or_insert_with(|| new.children(folder).map(|k| (new.name_bytes(k), k)).collect());
                names.get(old.name_bytes(id)).copied().filter(|&k| new.is_dir(k) == old.is_dir(id))
            });
            self.known.insert(id, found);
        }
        found
    }

    /// The same, and only when it is the very same item: not another one that was put under its name.
    pub fn of_itself(&mut self, id: NodeId) -> Option<NodeId> {
        self.of(id).filter(|&k| self.old.file_id(id) == self.new.file_id(k))
    }

    /// The same, or the nearest folder around it that is still there.
    pub fn of_or_around(&mut self, id: NodeId) -> NodeId {
        let mut at = Some(id);
        while let Some(id) = at {
            if let Some(new) = self.of(id) {
                return new;
            }
            at = self.old.parent(id);
        }
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Options, Scan};
    use std::fs;

    #[test]
    fn entries_are_found_again_in_a_later_scan() {
        let root = std::env::temp_dir().join(format!("rustytree-same-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join(r"a\deep")).unwrap();
        fs::create_dir_all(root.join("b")).unwrap();
        for f in [r"a\deep\x", r"a\y", r"b\x", "turns"] {
            fs::write(root.join(f), "1").unwrap();
        }
        let scan = || Scan::start(&root, Options::default()).wait().unwrap().0;
        let old = scan();
        fs::remove_dir_all(root.join(r"a\deep")).unwrap();
        fs::remove_file(root.join("turns")).unwrap();
        fs::create_dir_all(root.join("turns")).unwrap();
        fs::write(root.join("0 new"), "1").unwrap();
        // (kept aside, or the new file could get its id)
        fs::rename(root.join(r"b\x"), root.join("aside")).unwrap();
        fs::write(root.join(r"b\x"), "1").unwrap();
        let new = scan();
        let mut s = Same::new(&old, &new);
        let id = |p: &str| old.find(&root.join(p)).unwrap();
        for p in [r"a", r"a\y", "b", r"b\x"] {
            assert_eq!(s.of(id(p)), new.find(&root.join(p)), "{p}");
            assert!(s.of(id(p)).is_some());
        }
        assert_eq!((s.of_itself(id(r"a\y")), s.of_itself(id(r"b\x"))), (new.find(&root.join(r"a\y")), None));
        assert_eq!((s.of(0), s.of(id(r"a\deep\x")), s.of(id(r"a\deep")), s.of(id("turns"))), (Some(0), None, None, None));
        assert_eq!((Some(s.of_or_around(id(r"a\deep\x"))), s.of_or_around(id("turns"))), (new.find(&root.join("a")), 0));
        let _ = fs::remove_dir_all(&root);
    }
}
