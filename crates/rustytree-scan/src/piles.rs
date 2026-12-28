//! Numbered files that belong together (`storm_0001.jpg` … `storm_0240.jpg`) as one thing, for the map and the lists. It is a way to
//! show them: the tree, its sums and its numbers of files stay as they are.
//!
//! [`Numbered`] looks at the names of every folder once, by the rule of [`crate::frames`]; a folder's listing does not change. What is
//! left of each set (files deleted since, or left out by a filter) is worked out anew for every picture: [`Piles`].

use std::collections::HashMap;

use rayon::prelude::*;

use crate::filter::Hits;
use crate::frames;
use crate::tree::{Metric, NodeId, Total, Totals, Tree};

/// The sets found so far.
#[derive(Default)]
pub struct Numbered {
    /// Folders looked at, by their place.
    done: Vec<bool>,
    sets: Vec<Set>,
    caches: bool,
}

struct Set {
    head: String,
    ext: String,
    width: usize,
    step: i64,
    /// By number.
    files: Vec<(i64, NodeId)>,
}

/// Numbered files shown as one.
#[derive(Debug, Clone, PartialEq)]
pub struct Pile {
    /// `storm_[0001–0240].jpg`
    pub name: String,
    /// The files, by number. The first one stands for the pile in the map and the lists.
    pub files: Vec<NodeId>,
    pub total: Total,
    /// How many numbers are missing between the first and the last. A file that a filter hides is not missing.
    pub missing: u64,
    /// How many more of them a filter hides.
    pub hidden: u64,
}

/// The piles to show with some totals.
#[derive(Default)]
pub struct Piles {
    list: Vec<Pile>,
    by_first: HashMap<NodeId, u32>,
    /// The files that are in a pile and do not stand for it.
    inner: Option<Hits>,
}

impl Numbered {
    /// With the sequences of simulations too (`fire.0001.vdb`), for the search for copies: there a file less is a gap as well.
    pub fn with_caches() -> Numbered {
        Numbered { caches: true, ..Default::default() }
    }

    /// Looks at the folders that were listed since the last time.
    pub fn read(&mut self, tree: &Tree) {
        let n = tree.places() as usize;
        self.done.resize(n.max(self.done.len()), false);
        let new: Vec<(u32, Vec<Set>)> = (0..n as u32).into_par_iter().filter(|&p| !self.done[p as usize]).filter_map(|p| Some((p, sets_in(tree, tree.listed(p)?, self.caches)))).collect();
        for (p, sets) in new {
            self.done[p as usize] = true;
            self.sets.extend(sets);
        }
    }

    /// The files of each set that are there, by number. (All names, also a further one of a file that counts elsewhere.)
    pub fn whole<'a>(&'a self, tree: &'a Tree) -> impl Iterator<Item = Vec<(i64, NodeId)>> + 'a {
        self.sets.iter().map(|s| s.files.iter().copied().filter(|f| !tree.is_gone(f.1)).collect())
    }

    /// What is there of them now, and passes the filter `totals` were made with.
    pub fn piles(&self, tree: &Tree, totals: &Totals) -> Piles {
        let list: Vec<Pile> = self.sets.par_iter().filter_map(|s| s.pile(tree, totals)).collect();
        let inner = Hits::new(tree.len());
        list.par_iter().for_each(|p| p.files[1..].iter().for_each(|&f| inner.add(f)));
        let by_first = list.iter().enumerate().map(|(i, p)| (p.files[0], i as u32)).collect();
        Piles { list, by_first, inner: Some(inner) }
    }
}

fn sets_in(tree: &Tree, files: std::ops::Range<NodeId>, caches: bool) -> Vec<Set> {
    let may = |n: &str| frames::may_be_frame(n) || caches && frames::may_be_cache(n);
    let named: Vec<(NodeId, std::borrow::Cow<str>)> =
        files.filter(|&f| !tree.is_dir(f) && !tree.is_link(f)).map(|f| (f, tree.name(f))).filter(|(_, n)| may(n)).collect();
    if named.len() < frames::FEWEST {
        return Vec::new();
    }
    let names = || named.iter().map(|(_, n)| n.as_ref());
    let mut sets = frames::sets(names());
    if caches {
        sets.extend(frames::cache_sets(names()));
    }
    sets.into_iter().map(|s| Set { files: s.frames.iter().map(|f| (f.number, named[f.index].0)).collect(), head: s.head, ext: s.ext, width: s.width, step: s.step }).collect()
}

impl Set {
    fn pile(&self, tree: &Tree, totals: &Totals) -> Option<Pile> {
        // (a further name of a file counts elsewhere)
        let there = || self.files.iter().filter(|f| !tree.is_gone(f.1) && !tree.is_extra_name(f.1));
        let files: Vec<NodeId> = there().map(|f| f.1).filter(|&f| totals.shows(tree, f)).collect();
        if files.len() < 2 {
            return None;
        }
        let mut total = Total::default();
        for &f in &files {
            let t = tree.total(f, totals);
            total.size = total.size.saturating_add(t.size);
            total.alloc = total.alloc.saturating_add(t.alloc);
            total.files += t.files;
            total.mtime = total.mtime.max(t.mtime);
            total.largest = total.largest.max(t.largest);
        }
        let numbers: Vec<i64> = there().map(|f| f.0).collect();
        let missing = numbers.windows(2).map(|w| frames::missing_between(w[0], w[1], self.step)).sum();
        let text = |n: i64| format!("{}{:0w$}", if n < 0 { "-" } else { "" }, n.unsigned_abs(), w = self.width);
        let name = format!("{}[{}–{}].{}", self.head, text(*numbers.first()?), text(*numbers.last()?), self.ext);
        let hidden = (numbers.len() - files.len()) as u64;
        Some(Pile { name, files, total, missing, hidden })
    }
}

impl Piles {
    /// The pile this file stands for.
    pub fn of(&self, id: NodeId) -> Option<&Pile> {
        self.by_first.get(&id).map(|&i| &self.list[i as usize])
    }

    /// The file is in a pile that another file stands for: it has no tile and no row of its own.
    pub fn hides(&self, id: NodeId) -> bool {
        self.inner.as_ref().is_some_and(|h| h.has(id))
    }

    /// The file that stands for the pile this one is hidden in.
    pub fn around(&self, tree: &Tree, id: NodeId) -> Option<NodeId> {
        if !self.hides(id) {
            return None;
        }
        let folder = tree.parent(id);
        self.list.iter().find(|p| tree.parent(p.files[0]) == folder && p.files.contains(&id)).map(|p| p.files[0])
    }

    pub fn list(&self) -> &[Pile] {
        &self.list
    }

    /// What an entry weighs in the map and the lists: a pile all of its files, a file hidden in one nothing.
    pub fn weight(&self, tree: &Tree, id: NodeId, totals: &Totals, m: Metric) -> u64 {
        if self.hides(id) {
            return 0;
        }
        self.of(id).map_or_else(|| tree.weight(id, totals, m), |p| m.of(&p.total))
    }
}
