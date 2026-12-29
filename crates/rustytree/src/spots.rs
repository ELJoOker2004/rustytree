//! Where the copies are on the map and in the tree: which tile stands for a file (its own, or the one of a folder or of the small things it
//! is drawn in), and how much of a folder has copies.

use std::collections::HashMap;
use std::rc::Rc;

use rustytree_scan::map::{Key, Tile, What};
use rustytree_scan::{NodeId, Tree};

use crate::copies::Copies;
use crate::model::Model;

/// Worked out once for a map and a list, not for every picture.
pub struct Spots {
    model: Rc<Model>,
    stamp: u64,
    /// The tiles, and whether one is an open folder.
    tiles: HashMap<Key, bool>,
    /// The files that a pile hides, and the one that stands for it.
    hidden: HashMap<NodeId, NodeId>,
    /// What the files with copies in a folder take, and each such file itself.
    pub size: HashMap<NodeId, u64>,
}

/// The tile a file is seen in: its own, that of the folder around it that is too small to open, or that of the small things there. A folder
/// that is open and shows no such tile has it nowhere.
fn tile_of(n: NodeId, tiles: &HashMap<Key, bool>, parent: impl Fn(NodeId) -> Option<NodeId>) -> Option<Key> {
    std::iter::successors(Some(n), |&n| parent(n)).find_map(|n| match (tiles.get(&(n, false)), tiles.contains_key(&(n, true))) {
        (Some(false), _) => Some(Some((n, false))),
        (_, true) => Some(Some((n, true))),
        (Some(true), false) => Some(None),
        (None, false) => None,
    })?
}

impl Spots {
    pub fn new(tree: &Tree, model: &Rc<Model>, copies: &Copies) -> Spots {
        let tiles = model.tiles.iter().map(|t: &Tile| (t.key(), matches!(t.what, What::Folder { .. }))).collect();
        let hidden = model.totals.piles().list().iter().flat_map(|p| p.files.iter().skip(1).map(|&n| (n, p.files[0]))).collect();
        let mut s = Spots { model: model.clone(), stamp: copies.stamp(), tiles, hidden, size: HashMap::new() };
        for (i, g) in copies.groups() {
            // (a frame counts once, with its sequence)
            for c in g.files.iter().filter(|c| copies.group_of(c.node) == Some(i)) {
                // (a sequence that is not shown as one has its size file by file)
                let single = c.frames.get(1).is_some_and(|f| !s.hidden.contains_key(&f.node));
                if single {
                    c.frames.iter().for_each(|f| *s.size.entry(f.node).or_default() += f.size);
                }
                let from = if single { tree.parent(c.node) } else { Some(c.node) };
                std::iter::successors(from, |&n| tree.parent(n)).for_each(|n| *s.size.entry(n).or_default() += g.size);
            }
        }
        s
    }

    pub fn is_of(&self, model: &Rc<Model>, copies: &Copies) -> bool {
        Rc::ptr_eq(&self.model, model) && self.stamp == copies.stamp()
    }

    pub fn tile(&self, tree: &Tree, n: NodeId) -> Option<Key> {
        tile_of(self.hidden.get(&n).copied().unwrap_or(n), &self.tiles, |n| tree.parent(n))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_seen_in_its_own_tile_or_in_the_one_around_it() {
        // 0 is open with the open folder 1, the folder 2 that is too small to open, and the file 3; 1 has the file 4, and small things
        let tiles = HashMap::from([((0, false), true), ((1, false), true), ((2, false), false), ((3, false), false), ((4, false), false), ((1, true), false)]);
        let parent = |n: NodeId| match n { 0 => None, 1..=3 => Some(0), 4 | 5 => Some(1), 6 => Some(2), 7 => Some(6), _ => Some(0) };
        let at = |n| tile_of(n, &tiles, parent);
        assert_eq!([at(3), at(4)], [Some((3, false)), Some((4, false))]);
        // one of the small things; deep in the small folder; and one that the open folder does not show at all
        assert_eq!([at(5), at(7), at(8)], [Some((1, true)), Some((2, false)), None]);
    }
}
