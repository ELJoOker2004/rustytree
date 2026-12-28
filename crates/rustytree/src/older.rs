//! Things that were saved again under a higher version number, as the window lists them, and which of their versions are marked to go.
//! Nothing is marked to begin with. A button marks all but the newest ones, but nothing of a group in which something does not fit
//! together (`rustytree_scan::versions`): there a person has to look. One version of each group always stays.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use rustytree_scan::versions::{self, Group, Warning};
use rustytree_scan::{FileId, NodeId, Tree};

use crate::lang::say;
use crate::recycle;
use crate::text;

/// A line of the list. The numbers are those of a group, and of a version or a warning in it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Line {
    /// The heading over so many groups that somebody should look at.
    ToCheck(usize),
    Head(usize),
    Warning(usize, usize),
    Version(usize, usize),
    /// So many groups have nothing older than what is kept.
    Quiet(usize),
    /// What is left out of the search.
    LeftOut,
}

/// A group, and which of its versions Windows, a program or the account needs.
pub struct Found {
    group: Group<NodeId>,
    kept: Vec<bool>,
}

/// Searches the whole tree. Not on the interface thread.
pub fn search(tree: &Tree) -> Vec<Found> {
    let needed = |ids: &[NodeId]| ids.iter().any(|&n| recycle::kept(&tree.path(n)).is_some());
    versions::in_tree(tree).into_iter().map(|g| Found { kept: g.versions.iter().map(|v| needed(&v.ids)).collect(), group: g }).collect()
}

/// A version on its way to the bin, and what of its group stays: that has to be there still when it goes.
pub struct Going {
    pub ids: Vec<NodeId>,
    pub is_dir: bool,
    pub stay: Vec<(PathBuf, Option<FileId>, Option<u64>)>,
}

#[derive(Default)]
pub struct Older {
    found: Vec<Found>,
    /// The tree shown was searched.
    pub done: bool,
    /// By the first entry of a version.
    marks: HashSet<NodeId>,
    listed: Vec<usize>,
    pub lines: Vec<Line>,
    pub note: Option<String>,
}

impl Older {
    /// Takes what a search found. Marks stay on what is still there.
    pub fn take(&mut self, found: Vec<Found>) {
        let there: HashSet<NodeId> = found.iter().flat_map(|f| &f.group.versions).filter_map(|v| v.ids.first().copied()).collect();
        self.marks.retain(|n| there.contains(n));
        (self.found, self.done) = (found, true);
    }

    /// Lists the groups that `passes` lets through and that have something older than the `keep` newest versions: first those to be
    /// checked, then by what they would free. What is not listed is not marked.
    pub fn lay(&mut self, keep: usize, passes: impl Fn(&Group<NodeId>) -> bool) {
        let (mut listed, mut quiet) = (Vec::new(), 0);
        for (i, f) in self.found.iter().enumerate().filter(|(_, f)| passes(&f.group)) {
            if f.group.older(keep).is_empty() { quiet += 1 } else { listed.push(i) }
        }
        listed.sort_by_cached_key(|&i| {
            let g = &self.found[i].group;
            (!g.is_doubtful(), std::cmp::Reverse(freed(g, keep)), i)
        });
        let left: HashSet<NodeId> = listed.iter().flat_map(|&i| &self.found[i].group.versions).filter_map(|v| v.ids.first().copied()).collect();
        self.marks.retain(|n| left.contains(n));
        self.lines.clear();
        let doubtful = listed.iter().filter(|&&i| self.found[i].group.is_doubtful()).count();
        if doubtful > 0 {
            self.lines.push(Line::ToCheck(doubtful));
        }
        for &i in &listed {
            let g = &self.found[i].group;
            self.lines.push(Line::Head(i));
            self.lines.extend((0..g.warnings.len()).map(|w| Line::Warning(i, w)));
            self.lines.extend((0..g.versions.len()).map(|v| Line::Version(i, v)));
        }
        self.listed = listed;
        if quiet > 0 {
            self.lines.push(Line::Quiet(quiet));
        }
        self.lines.push(Line::LeftOut);
    }

    /// The search is over and there is no group anywhere.
    pub fn is_empty(&self) -> bool {
        self.done && self.found.is_empty()
    }

    pub fn group(&self, g: usize) -> Option<&Group<NodeId>> {
        self.found.get(g).map(|f| &f.group)
    }

    pub fn is_kept(&self, g: usize, v: usize) -> bool {
        self.found.get(g).and_then(|f| f.kept.get(v)).copied().unwrap_or(true)
    }

    fn first(&self, g: usize, v: usize) -> Option<NodeId> {
        self.group(g)?.versions.get(v)?.ids.first().copied()
    }

    pub fn is_marked(&self, g: usize, v: usize) -> bool {
        self.first(g, v).is_some_and(|n| self.marks.contains(&n))
    }

    pub fn has_marks(&self) -> bool {
        !self.marks.is_empty()
    }

    /// The newest version of a group. Drawing over its box does not mark it, only a click on it does: drawn over a whole group, all but
    /// the oldest would go.
    pub fn is_newest(&self, g: usize, v: usize) -> bool {
        self.group(g).is_some_and(|g| g.versions.get(v).is_some_and(|x| x.number == g.versions[0].number))
    }

    /// Marks a version or takes its mark off. False when it is the last one of its group without a mark: that one stays.
    pub fn set(&mut self, g: usize, v: usize, on: bool) -> bool {
        let Some(n) = self.first(g, v).filter(|_| !self.is_kept(g, v)) else { return true };
        if !on {
            self.marks.remove(&n);
            return true;
        }
        let all = self.group(g).map_or(0, |g| g.versions.len());
        let others = (0..all).filter(|&i| i != v && !self.is_marked(g, i)).count();
        others > 0 && {
            self.marks.insert(n);
            true
        }
    }

    /// All but the `keep` newest versions of every group listed, and none where something has to be checked.
    fn to_mark(&self, keep: usize) -> impl Iterator<Item = NodeId> {
        self.listed.iter().filter_map(|&i| self.found.get(i)).flat_map(move |f| {
            let going = f.group.to_mark(keep);
            let from = f.group.versions.len() - going.len();
            going.iter().zip(&f.kept[from..]).filter(|(_, kept)| !**kept).filter_map(|(v, _)| v.ids.first().copied())
        })
    }

    /// Whether [`mark_all`](Self::mark_all) would mark anything.
    pub fn can_mark(&self, keep: usize) -> bool {
        self.to_mark(keep).next().is_some()
    }

    pub fn mark_all(&mut self, keep: usize) {
        self.marks = self.to_mark(keep).collect();
    }

    pub fn clear(&mut self) {
        self.marks.clear();
    }

    /// Takes the mark off the version with this entry: it cannot go.
    pub fn unmark(&mut self, id: NodeId) {
        let first = self.found.iter().flat_map(|f| &f.group.versions).find(|v| v.ids.contains(&id)).and_then(|v| v.ids.first().copied());
        first.iter().for_each(|n| _ = self.marks.remove(n));
    }

    fn marked_ones(&self) -> impl Iterator<Item = (&Found, Vec<usize>)> {
        self.listed.iter().filter_map(|&i| {
            let of: Vec<usize> = (0..self.found.get(i)?.group.versions.len()).filter(|&v| self.is_marked(i, v)).collect();
            (!of.is_empty()).then(|| (&self.found[i], of))
        })
    }

    /// How many versions are marked, the files in them, and their size.
    pub fn marked(&self) -> (u64, u64, u64) {
        self.marked_ones().flat_map(|(f, of)| of.into_iter().map(|v| &f.group.versions[v])).fold((0, 0, 0), |a, v| (a.0 + 1, a.1 + v.files, a.2 + v.size))
    }

    /// What the listed groups could free: those that fit together, and those to be checked first.
    pub fn frees(&self, keep: usize) -> (u64, u64) {
        self.listed.iter().filter_map(|&i| self.group(i)).fold((0, 0), |(sure, check), g| {
            if g.is_doubtful() { (sure, check + freed(g, keep)) } else { (sure + freed(g, keep), check) }
        })
    }

    pub fn groups(&self) -> usize {
        self.listed.len()
    }

    /// The marked versions.
    pub fn to_move(&self, tree: &Tree) -> Vec<Going> {
        let (mut out, totals) = (Vec::new(), tree.totals());
        for (f, of) in self.marked_ones() {
            let stay: Vec<_> = f.group.versions.iter().enumerate().filter(|(i, _)| !of.contains(i)).filter_map(|(_, v)| {
                let n = *v.ids.first()?;
                Some((tree.path(n), tree.file_id(n), (!v.is_dir).then(|| tree.total(n, &totals).size)))
            }).collect();
            out.extend(of.iter().map(|&v| Going { ids: f.group.versions[v].ids.clone(), is_dir: f.group.versions[v].is_dir, stay: stay.clone() }));
        }
        out
    }

    /// What does not fit in the groups with a mark, for the question before the bin.
    pub fn doubts(&self) -> Vec<String> {
        self.marked_ones().flat_map(|(f, _)| f.group.warnings.iter().filter(|w| w.blocks()).map(|w| format!("{}: {}", f.group.title, words(w)))).collect()
    }

    /// For the map: the marked entries, and the older ones that are not marked.
    pub fn shades(&self, keep: usize) -> HashMap<NodeId, bool> {
        let mut out = HashMap::new();
        for g in self.listed.iter().filter_map(|&i| self.group(i)) {
            let from = g.versions.len() - g.older(keep).len();
            for (i, v) in g.versions.iter().enumerate() {
                let marked = v.ids.first().is_some_and(|n| self.marks.contains(n));
                if marked || i >= from {
                    out.extend(v.ids.iter().map(|&n| (n, marked)));
                }
            }
        }
        out
    }
}

fn freed(g: &Group<NodeId>, keep: usize) -> u64 {
    g.older(keep).iter().fold(0, |a, v| v.size.saturating_add(a))
}

/// What does not fit, for the user.
pub fn words(w: &Warning) -> String {
    match w {
        Warning::OtherNumber { of, says, count, files } => {
            say("{version}: {items} have {other} in their names").replace("{version}", of).replace("{items}", &text::files_of(*count, *files)).replace("{other}", says)
        }
        Warning::OtherNames { of } => say("The names in {version} are not those of the other versions").replace("{version}", of),
        Warning::Twice { a, b } => say("{version} and {other} are the same number").replace("{version}", a).replace("{other}", b),
        Warning::Unfinished { newest, files, size, missing, before, before_files, before_size } => {
            // (by what gives it away)
            let (this, that) = match () {
                _ if *missing > 0 => (text::files_of(*files, files.saturating_add(*missing)), text::files(*before_files)),
                _ if files != before_files => (text::files(*files), text::files(*before_files)),
                _ => (text::size(*size), text::size(*before_size)),
            };
            say("{version} looks unfinished: {items}, and {other} has {more}").replace("{version}", newest).replace("{items}", &this).replace("{other}", before).replace("{more}", &that)
        }
        Warning::OlderIsNewer { older, newer } => say("{version} was changed later than {other}").replace("{version}", older).replace("{other}", newer),
        Warning::SameTime => say("All were saved at the same time").to_string(),
        Warning::Unread { of } => say("Not all of {version} could be read").replace("{version}", of),
        Warning::Missing { numbers } => say("Not there: {items}").replace("{items}", &numbers.iter().map(|n| format!("v{n}")).collect::<Vec<_>>().join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustytree_scan::versions::Version;

    fn version(n: u32, ids: &[NodeId], size: u64) -> Version<NodeId> {
        Version { number: vec![n], label: format!("v{n}"), name: format!("a_v{n}.mp4"), is_dir: false, ids: ids.to_vec(), files: ids.len() as u64, size, mtime: 0 }
    }

    /// A group of versions, the newest first, each one file of 10 bytes.
    fn found(ids: &[NodeId], warnings: Vec<Warning>, kept: &[usize]) -> Found {
        let n = ids.len() as u32;
        let versions = ids.iter().enumerate().map(|(i, &id)| version(n - i as u32, &[id], 10)).collect();
        Found { group: Group { title: "a_v#.mp4".into(), folder: 0, versions, warnings }, kept: (0..ids.len()).map(|i| kept.contains(&i)).collect() }
    }

    fn older(found: Vec<Found>, keep: usize) -> Older {
        let mut o = Older::default();
        o.take(found);
        o.lay(keep, |_| true);
        o
    }

    fn marks(o: &Older) -> Vec<NodeId> {
        let mut m: Vec<_> = o.marks.iter().copied().collect();
        m.sort_unstable();
        m
    }

    fn doubt() -> Warning {
        Warning::Twice { a: "v3".into(), b: "v03".into() }
    }

    #[test]
    fn nothing_is_marked_by_itself_and_never_where_something_does_not_fit() {
        let mut o = older(vec![found(&[1, 2, 3], vec![], &[]), found(&[4, 5, 6], vec![doubt()], &[]), found(&[7, 8, 9], vec![Warning::Missing { numbers: vec![2] }], &[]), found(&[10, 11], vec![], &[])], 2);
        assert!(!o.has_marks() && o.marked() == (0, 0, 0) && o.to_move_ids().is_empty());
        // the one to be checked stands first; one with nothing older is only counted
        use Line::{Head, LeftOut, Quiet, ToCheck, Version};
        assert_eq!(o.lines, [ToCheck(1), Head(1), Line::Warning(1, 0), Version(1, 0), Version(1, 1), Version(1, 2), Head(0), Version(0, 0), Version(0, 1), Version(0, 2),
            Head(2), Line::Warning(2, 0), Version(2, 0), Version(2, 1), Version(2, 2), Quiet(1), LeftOut]);
        assert_eq!(o.frees(2), (20, 10));
        assert!(o.can_mark(2));
        o.mark_all(2);
        assert_eq!((marks(&o), o.marked()), (vec![3, 9], (2, 2, 20)));
        // by hand it can be marked, and then the question says what is wrong
        assert!(o.doubts().is_empty());
        assert!(o.set(1, 2, true));
        assert_eq!((marks(&o), o.doubts()), (vec![3, 6, 9], vec!["a_v#.mp4: v3 and v03 are the same number".to_string()]));
        o.clear();
        assert!(!o.has_marks());
    }

    impl Older {
        fn to_move_ids(&self) -> Vec<NodeId> {
            self.marked_ones().flat_map(|(f, of)| of.into_iter().flat_map(|v| f.group.versions[v].ids.clone())).collect()
        }
    }

    #[test]
    fn one_version_always_stays() {
        let mut o = older(vec![found(&[1, 2, 3], vec![], &[])], 1);
        assert!(o.set(0, 0, true) && o.set(0, 1, true) && !o.set(0, 2, true));
        assert_eq!(marks(&o), [1, 2]);
        assert!(o.set(0, 1, false) && o.set(0, 2, true));
        assert_eq!(marks(&o), [1, 3]);
        for keep in 0..4 {
            o.mark_all(keep);
            assert!(o.marks.len() < 3 && !o.is_marked(0, 0), "keep {keep}");
        }
    }

    #[test]
    fn both_spellings_of_the_newest_are_the_newest() {
        let mut f = found(&[1, 2, 3], vec![doubt()], &[]);
        f.group.versions[1].number = f.group.versions[0].number.clone();
        assert_eq!([0, 1, 2, 3].map(|v| older(vec![], 1).is_newest(0, v)), [false; 4]);
        let o = older(vec![f], 1);
        assert_eq!([0, 1, 2, 3].map(|v| o.is_newest(0, v)), [true, true, false, false]);
    }

    #[test]
    fn what_windows_needs_is_not_marked() {
        let mut o = older(vec![found(&[1, 2, 3], vec![], &[1])], 1);
        // (no button that would do nothing: all of it is needed, or has to be checked)
        assert!(o.can_mark(1) && !o.can_mark(3));
        assert!(!older(vec![found(&[1, 2], vec![], &[1]), found(&[4, 5], vec![doubt()], &[])], 1).can_mark(1));
        o.mark_all(1);
        assert_eq!(marks(&o), [3]);
        o.set(0, 1, true);
        assert_eq!(marks(&o), [3]);
    }

    #[test]
    fn marks_go_with_what_is_no_longer_listed() {
        let all = || vec![found(&[1, 2, 3], vec![], &[]), found(&[4, 5, 6], vec![], &[])];
        let mut o = older(all(), 1);
        o.mark_all(1);
        assert_eq!(marks(&o), [2, 3, 5, 6]);
        o.lay(1, |g| g.versions[0].ids[0] == 4);
        assert_eq!((marks(&o), o.groups()), (vec![5, 6], 1));
        // searched again after 6 is gone
        o.take(vec![found(&[4, 5], vec![], &[])]);
        o.lay(1, |_| true);
        assert_eq!(marks(&o), [5]);
        o.lay(2, |_| true);
        assert!(!o.has_marks() && o.lines == [Line::Quiet(1), Line::LeftOut]);
        // (nothing found at all is another thing than nothing listed)
        assert!(!o.is_empty());
        o.take(Vec::new());
        assert!(o.is_empty());
    }

    #[test]
    fn the_map_knows_the_marked_and_the_older_ones() {
        let mut o = older(vec![found(&[1, 2, 3], vec![], &[])], 1);
        o.set(0, 2, true);
        assert_eq!(o.shades(1), HashMap::from([(2, false), (3, true)]));
        // also the newest one, when it is marked by hand
        o.set(0, 0, true);
        assert_eq!(o.shades(2), HashMap::from([(1, true), (3, true)]));
    }
}
