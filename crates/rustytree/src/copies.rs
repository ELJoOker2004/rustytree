//! The files with the same content that a search found: which of them are marked to go, and moving those to the Recycle Bin. Nothing is
//! marked to begin with, and one copy of every file stays: the last one cannot be marked, and before each move it is looked whether a
//! copy that stays is still there as it was read.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::Instant;

use rustytree_scan::dupes::{self, Copy, Found, Group, Running};
use rustytree_scan::{NodeId, Tree};

use crate::recycle::{self, Checked, No};

pub enum State {
    /// Not searched yet, or stopped before anything was found.
    Before,
    Searching(Running, Instant),
    Done(Found),
}

/// A line of the list: a group's heading, or one of its files.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Line {
    Head(usize),
    File(usize, usize),
}

/// Files on their way to the bin.
#[derive(Default)]
pub struct Moving {
    stop: AtomicBool,
    done: AtomicU64,
    pub all: u64,
}

impl Moving {
    pub fn of(all: u64) -> Moving {
        Moving { all, ..Default::default() }
    }

    pub fn stop(&self) {
        self.stop.store(true, Relaxed);
    }

    pub fn done(&self) -> u64 {
        self.done.load(Relaxed)
    }
}

pub struct Copies {
    pub state: State,
    /// The folder searched.
    pub folder: NodeId,
    marks: HashSet<NodeId>,
    /// For each group whether it is listed: with a filter those with a file that passes, whole, for what a copy is shows only beside the
    /// others. What is not listed is neither marked nor moved.
    listed: Vec<bool>,
    pub lines: Vec<Line>,
    /// What came of the last action.
    pub note: Option<String>,
    /// Copies of this search went to the bin.
    pub moved: bool,
    pub moving: Option<Arc<Moving>>,
}

impl Default for Copies {
    fn default() -> Self {
        Copies { state: State::Before, folder: 0, marks: HashSet::new(), listed: Vec::new(), lines: Vec::new(), note: None, moved: false, moving: None }
    }
}

/// Whether this one may be marked: nobody needs it where it is, and another copy stays unmarked.
fn may_mark(g: &Group, marks: &HashSet<NodeId>, c: &Copy) -> bool {
    !c.kept && g.files.iter().any(|o| o.node != c.node && !marks.contains(&o.node))
}

/// The copies to go when one of the user's own stays: the newest or the oldest, or one with other names, which would free nothing. A
/// copy that Windows or a program needs does not count as that one: it lies where it can be cleaned away without a word. And what is part
/// of a program does not go this way at all: every program needs its own.
fn all_but_one(g: &Group, newest: bool) -> Vec<NodeId> {
    let going: Vec<&Copy> = g.files.iter().filter(|c| c.frees() && !c.part).collect();
    let stays = match newest {
        _ if g.files.iter().any(|c| c.has_names() && !c.part) => None,
        // (of two written at once the first)
        true => going.iter().rev().max_by_key(|c| c.written),
        false => going.iter().min_by_key(|c| c.written),
    };
    let stays = stays.map(|c| c.node);
    going.iter().map(|c| c.node).filter(|&n| Some(n) != stays).collect()
}

impl Copies {
    /// Forgets the search; copies on their way to the bin go on.
    pub fn reset(&mut self) {
        *self = Copies { moving: self.moving.take(), ..Default::default() };
    }

    pub fn search(&mut self, tree: Arc<Tree>, folder: NodeId, min: u64) {
        *self = Copies { state: State::Searching(Running::start(tree, folder, min, |p| recycle::kept(p).is_some()), Instant::now()), folder, ..Default::default() };
    }

    /// Takes what the search found when it has ended. True when none is running.
    pub fn look(&mut self) -> bool {
        let State::Searching(r, _) = &self.state else { return true };
        let Some(f) = r.take() else { return false };
        self.take(f);
        true
    }

    fn take(&mut self, f: Found) {
        self.listed = vec![true; f.groups.len()];
        self.state = if f.cancelled && f.groups.is_empty() { State::Before } else { State::Done(f) };
        self.lay();
    }

    /// Lists only the groups with a file that `passes`.
    pub fn sift(&mut self, passes: impl Fn(NodeId) -> bool) {
        let State::Done(f) = &self.state else { return };
        self.listed = f.groups.iter().map(|g| g.files.iter().any(|c| passes(c.node))).collect();
        let left: HashSet<NodeId> = self.groups().flat_map(|(_, g)| &g.files).map(|c| c.node).collect();
        self.marks.retain(|n| left.contains(n));
        self.lay();
    }

    /// The groups listed, by their numbers in what was found.
    pub fn groups(&self) -> impl Iterator<Item = (usize, &Group)> {
        self.found().into_iter().flat_map(|f| f.groups.iter().enumerate()).filter(|(i, _)| self.listed.get(*i) == Some(&true))
    }

    fn lay(&mut self) {
        self.lines = self.groups().flat_map(|(g, x)| std::iter::once(Line::Head(g)).chain((0..x.files.len()).map(move |i| Line::File(g, i)))).collect();
    }

    pub fn found(&self) -> Option<&Found> {
        if let State::Done(f) = &self.state { Some(f) } else { None }
    }

    pub fn is_marked(&self, n: NodeId) -> bool {
        self.marks.contains(&n)
    }

    /// [`toggle`](Self::toggle) to a state.
    pub fn set(&mut self, group: usize, file: usize, on: bool) -> bool {
        let Some(c) = self.found().and_then(|f| f.groups.get(group)?.files.get(file)) else { return true };
        c.kept || self.is_marked(c.node) == on || self.toggle(group, file)
    }

    /// Marks a file or takes its mark off. False when it is the last copy, which stays.
    pub fn toggle(&mut self, group: usize, file: usize) -> bool {
        let Some(g) = self.found().and_then(|f| f.groups.get(group)) else { return true };
        let Some(c) = g.files.get(file) else { return true };
        let (n, may) = (c.node, may_mark(g, &self.marks, c));
        if self.marks.remove(&n) {
            return true;
        }
        may && self.marks.insert(n)
    }

    /// Marks all but one of every group, and says how many parts of programs were left out.
    pub fn mark_all(&mut self, newest: bool) -> u64 {
        self.marks = self.groups().flat_map(|(_, g)| all_but_one(g, newest)).collect();
        self.groups().flat_map(|(_, g)| &g.files).filter(|c| c.part && c.frees()).count() as u64
    }

    pub fn clear(&mut self) {
        self.marks.clear();
    }

    /// The marked files, and what is free without them.
    pub fn marked(&self) -> (u64, u64) {
        let mut all = (0, 0);
        for (_, g) in self.groups() {
            for c in g.files.iter().filter(|c| self.is_marked(c.node)) {
                all.0 += 1;
                all.1 += if c.frees() { g.size } else { 0 };
            }
        }
        all
    }

    /// The groups with something marked, and what it is.
    pub fn to_move(&self) -> Vec<(Group, HashSet<NodeId>)> {
        let of = |g: &Group| g.files.iter().map(|c| c.node).filter(|n| self.is_marked(*n)).collect::<HashSet<_>>();
        self.groups().map(|(_, g)| (g.clone(), of(g))).filter(|x| !x.1.is_empty()).collect()
    }

    /// Leaves out the files that were deleted meanwhile, here or elsewhere in the window; a file without copies is none to list.
    pub fn drop_gone(&mut self, tree: &Tree) {
        let gone = |n: NodeId| std::iter::successors(Some(n), |&n| tree.parent(n)).any(|n| tree.is_gone(n));
        if let State::Done(f) = &mut self.state {
            f.groups.iter_mut().for_each(|g| g.files.retain(|c| !gone(c.node)));
            // (what is listed stays so)
            let mut listed = std::mem::take(&mut self.listed).into_iter();
            f.groups.retain(|g| {
                let (on, stays) = (listed.next().unwrap_or(true), g.files.len() > 1);
                if stays {
                    self.listed.push(on);
                }
                stays
            });
            let left: HashSet<NodeId> = f.groups.iter().flat_map(|g| &g.files).map(|c| c.node).collect();
            self.marks.retain(|n| left.contains(n));
            self.lay();
        }
    }
}

/// What came of moving the marked files.
#[derive(Debug, Default)]
pub struct Moved {
    /// No longer in their places.
    pub gone: Vec<NodeId>,
    pub freed: u64,
    /// Those that are, or that the bin was not seen to have, and why.
    pub left: Vec<(NodeId, No)>,
}

/// The next file would fare no better.
fn is_for_all(no: &No) -> bool {
    matches!(no, No::Off | No::Admin | No::NoPlaces | No::NoBin | No::BinOff | No::BinUnknown | No::BinFull { .. })
}

/// Moves the marked files, one after another. `same`: is it still the file that was read? `send` moves one.
fn move_with(list: &[(Group, HashSet<NodeId>)], m: &Moving, same: impl Fn(u64, &Copy) -> bool, send: impl Fn(u64, &Copy) -> Result<(), No>) -> Moved {
    let mut out = Moved::default();
    for (g, marked) in list {
        let (going, stay): (Vec<&Copy>, Vec<&Copy>) = g.files.iter().partition(|c| marked.contains(&c.node));
        for c in going {
            if m.stop.load(Relaxed) {
                return out;
            }
            // (before every single one: what stays is looked at anew each time)
            // (and it has to be another file: one file seen on two ways has one id, and would go as its own copy)
            let r = if !stay.iter().any(|s| s.id != c.id && same(g.size, s)) {
                Err(No::Last)
            } else if !same(g.size, c) {
                Err(No::Changed)
            } else {
                send(g.size, c)
            };
            m.done.fetch_add(1, Relaxed);
            if matches!(r, Ok(()) | Err(No::Unsure)) {
                out.gone.push(c.node);
            }
            match r {
                Ok(()) => out.freed += if c.frees() { g.size } else { 0 },
                Err(no) => {
                    let end = is_for_all(&no);
                    out.left.push((c.node, no));
                    if end {
                        return out;
                    }
                }
            }
        }
    }
    out
}

/// Moves the marked files to the Recycle Bin. Not on the interface thread.
pub fn move_marked(tree: &Tree, list: &[(Group, HashSet<NodeId>)], m: &Moving) -> Moved {
    move_with(list, m, |size, c| dupes::is_unchanged(tree, size, c), |size, c| {
        // (the scan's own id, as for a single file: where it has none nothing is deleted)
        let now = recycle::check(&tree.path(c.node), tree.file_id(c.node), false)?;
        if (now.id, now.size) != (c.id, size) { Err(No::Changed) } else { recycle::recycle(&now) }
    })
}

/// Moves the files of a question one after another, each looked at again like a single one.
fn each_with(list: &[(NodeId, Checked)], m: &Moving, send: impl Fn(usize, &Checked) -> Result<(), No>) -> Moved {
    let mut out = Moved::default();
    for (i, (n, c)) in list.iter().enumerate() {
        if m.stop.load(Relaxed) {
            break;
        }
        let r = send(i, c);
        m.done.fetch_add(1, Relaxed);
        if matches!(r, Ok(()) | Err(No::Unsure)) {
            out.gone.push(*n);
        }
        match r {
            Ok(()) => out.freed += c.size,
            Err(no) => {
                let end = is_for_all(&no);
                out.left.push((*n, no));
                if end {
                    break;
                }
            }
        }
    }
    out
}

/// Moves these files to the Recycle Bin. Not on the interface thread.
pub fn move_each(list: &[(NodeId, Checked)], m: &Moving) -> Moved {
    each_with(list, m, |_, c| recycle::recycle(c))
}

/// What has to be there still for an entry to go: its path, its id, and a file's size.
pub type Stays = std::sync::Arc<Vec<(std::path::PathBuf, Option<rustytree_scan::FileId>, Option<u64>)>>;

/// The same for older versions: `stay` has, for each entry, the versions beside it that are not marked. One of them has to be there as it
/// was scanned, looked at anew before every move, or the entry stays too.
pub fn move_older(list: &[(NodeId, Checked)], stay: &[Stays], m: &Moving) -> Moved {
    each_with(list, m, |i, c| older_goes(stay.get(i), c, recycle::recycle))
}

fn older_goes(stay: Option<&Stays>, c: &Checked, send: impl Fn(&Checked) -> Result<(), No>) -> Result<(), No> {
    let is_left = stay.is_some_and(|s| s.iter().any(|(p, id, size)| *id != Some(c.id) && recycle::is_there(p, *id, *size)));
    if is_left { send(c) } else { Err(No::Changed) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustytree_scan::{FileId, Options, Scan};
    use std::cell::RefCell;
    use std::fs;

    fn copy(node: NodeId, written: u64) -> Copy {
        Copy { node, id: FileId { volume: 1, file: node as u64 }, written, names: 1, kept: false, part: false }
    }

    fn with(groups: Vec<Group>) -> Copies {
        let mut c = Copies::default();
        c.take(Found { groups, ..Default::default() });
        c
    }

    fn sorted(c: &Copies) -> Vec<NodeId> {
        let mut m: Vec<_> = c.marks.iter().copied().collect();
        m.sort_unstable();
        m
    }

    #[test]
    fn nothing_is_marked_at_first_and_the_last_copy_never_is() {
        let mut c = with(vec![Group { size: 10, files: vec![copy(1, 5), copy(2, 9), copy(3, 5)] }]);
        assert!(c.marks.is_empty() && c.marked() == (0, 0) && c.to_move().is_empty());
        assert_eq!(c.lines, [Line::Head(0), Line::File(0, 0), Line::File(0, 1), Line::File(0, 2)]);
        assert!(c.toggle(0, 0) && c.toggle(0, 1));
        assert!(!c.toggle(0, 2));
        assert_eq!((sorted(&c), c.marked()), (vec![1, 2], (2, 20)));
        // one is let go: then the third can be marked
        assert!(c.toggle(0, 0) && c.toggle(0, 2));
        assert_eq!(sorted(&c), [2, 3]);
        c.clear();
        assert!(c.marks.is_empty());
    }

    #[test]
    fn numbered_files_go_one_by_one() {
        let d = std::env::temp_dir().join(format!("rustytree-each-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        for i in 1..=5 {
            fs::write(d.join(format!("a_{i}.jpg")), vec![0; i]).unwrap();
        }
        let (tree, _) = Scan::start(&d, Options::default()).wait().unwrap();
        // (looked at only: nothing of this test goes to the bin)
        let list: Vec<(NodeId, Checked)> = (1..=5).filter_map(|i| {
            let n = tree.find(&d.join(format!("a_{i}.jpg")))?;
            Some((n, recycle::check(&tree.path(n), tree.file_id(n), false).ok()?))
        }).collect();
        if list.len() < 5 {
            eprintln!("skipped: the bin of this drive takes nothing");
            return fs::remove_dir_all(&d).unwrap();
        }
        let of = |i: usize| list[i].0;
        // one that is in use stays, the others go on
        let m = Moving::of(5);
        let r = each_with(&list, &m, |_, c| if c.size == 2 { Err(No::Failed(5)) } else { Ok(()) });
        assert_eq!((r.gone, r.freed, r.left.len(), m.done()), (vec![of(0), of(2), of(3), of(4)], 13, 1, 5));
        // a bin that is full ends it, and so does "stop"
        let r = each_with(&list, &Moving::of(5), |_, c| if c.size == 2 { Err(No::BinFull { size: 1, room: 0 }) } else { Ok(()) });
        assert_eq!((r.gone, r.left.len()), (vec![of(0)], 1));
        let m = Moving::of(5);
        let r = each_with(&list, &m, |_, c| {
            if c.size == 3 { m.stop() }
            Ok(())
        });
        assert_eq!((r.gone.len(), r.left.len()), (3, 0));
        // all together: one that changed stops the question
        let mut asked: Vec<_> = list.iter().map(|(n, _)| (tree.path(*n), tree.file_id(*n), false)).collect();
        assert_eq!(recycle::check_all(&asked).unwrap().iter().map(|c| c.size).sum::<u64>(), 15);
        asked[3].1 = asked[2].1;
        assert_eq!(recycle::check_all(&asked), Err((3, No::Changed)));
        // an older version goes only while one that stays is there as it was scanned
        let goes = |stay: &[usize]| {
            let stay: Vec<_> = stay.iter().map(|&i| (list[i].1.path.clone(), Some(list[i].1.id), Some(list[i].1.size))).collect();
            older_goes(Some(&stay.into()), &list[0].1, |_| Ok(()))
        };
        assert_eq!([goes(&[3]), goes(&[]), goes(&[0])], [Ok(()), Err(No::Changed), Err(No::Changed)]);
        fs::write(d.join("a_4.jpg"), "changed").unwrap();
        assert_eq!([goes(&[3]), goes(&[3, 4])], [Err(No::Changed), Ok(())]);
        fs::remove_file(d.join("a_5.jpg")).unwrap();
        assert_eq!(goes(&[3, 4]), Err(No::Changed));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn marking_all_leaves_one_of_each() {
        let (linked, kept) = (Copy { names: 2, ..copy(5, 1) }, Copy { kept: true, ..copy(8, 1) });
        let groups = vec![
            Group { size: 30, files: vec![copy(1, 5), copy(2, 9), copy(3, 5), copy(4, 9)] },
            // a file with other names stays: it frees nothing
            Group { size: 20, files: vec![linked.clone(), copy(6, 7), copy(7, 8)] },
            Group { size: 10, files: vec![kept.clone(), copy(9, 7)] },
            Group { size: 10, files: vec![Copy { node: 10, ..linked }, Copy { node: 11, ..kept.clone() }] },
            // the one that Windows needs is not the user's: one of the user's two stays too, and an only one always (the third group)
            Group { size: 10, files: vec![Copy { node: 12, ..kept }, copy(13, 5), copy(14, 9)] },
        ];
        let mut c = with(groups);
        for (newest, all) in [(true, [1, 3, 4, 6, 7, 13]), (false, [2, 3, 4, 6, 7, 14])] {
            c.mark_all(newest);
            assert_eq!(sorted(&c), all);
            assert!(c.found().unwrap().groups.iter().all(|g| g.files.iter().any(|x| !x.kept && !c.is_marked(x.node))));
            assert_eq!(c.marked(), (6, 3 * 30 + 2 * 20 + 10));
        }
        // the one that Windows needs cannot be marked by hand either, the one with other names can
        c.clear();
        assert!(!c.toggle(3, 1) && c.toggle(3, 0));
        assert_eq!(c.marked(), (1, 0));
    }

    #[test]
    fn marking_all_leaves_the_parts_of_programs() {
        // (each group's files with the time they were written, numbered through)
        let mut node = 0;
        let mut group = |size, files: &[(&str, u64)]| {
            let of = |&(path, written): &(&str, u64)| {
                node += 1;
                Copy { part: rustytree_scan::parts::is_part(std::path::Path::new(path)), ..copy(node, written) }
            };
            Group { size, files: files.iter().map(of).collect() }
        };
        let mut c = with(vec![
            // 1 to 4, the same library in four programs: each needs its own
            group(50, &[(r"C:\Users\Anna\AppData\Local\Paint\core.dll", 5), (r"D:\film\.venv\Lib\core.dll", 7), (r"D:\web\node_modules\x\core.dll", 9), (r"D:\Tools\core.dll", 8)]),
            // 5 and 6, a picture and the one a program keeps of it: neither goes, for the picture is the only one of the user's own
            group(40, &[(r"C:\Users\Anna\Pictures\church.jpg", 5), (r"C:\Users\Anna\AppData\Roaming\Chat\church.jpg", 9)]),
            // 7 to 9, two of the user's own: one of them goes
            group(30, &[(r"D:\Photos\sea.jpg", 5), (r"D:\Photos copy\sea.jpg", 7), (r"C:\Users\Anna\AppData\Roaming\Chat\sea.jpg", 9)]),
            // 10 and 11, without a program
            group(20, &[(r"D:\Films\holiday.mp4", 5), (r"E:\Backup\holiday.mp4", 7)]),
        ]);
        // 12 to 14: a program's file with other names frees nothing, and is not the one to stay either
        let mut linked = group(10, &[(r"D:\Tools\.cache\a.bin", 1), (r"D:\a.bin", 5), (r"D:\b.bin", 7)]);
        linked.files[0].names = 2;
        if let State::Done(f) = &mut c.state {
            f.groups.push(linked);
        }
        c.sift(|_| true);
        for (newest, all) in [(true, [7, 10, 13]), (false, [8, 11, 14])] {
            assert_eq!(c.mark_all(newest), 6);
            assert_eq!(sorted(&c), all);
            assert!(c.to_move().iter().all(|(g, going)| g.files.iter().all(|x| !x.part || !going.contains(&x.node))));
        }
        // whoever knows better marks them by hand, and one stays then too
        c.clear();
        assert!(c.toggle(0, 0) && c.toggle(0, 1) && c.toggle(0, 2) && !c.toggle(0, 3));
    }

    #[test]
    fn a_group_that_the_filter_hides_is_neither_marked_nor_moved() {
        let mut c = with(vec![Group { size: 30, files: vec![copy(1, 5), copy(2, 9)] }, Group { size: 20, files: vec![copy(3, 5), copy(4, 9)] }, Group { size: 10, files: vec![copy(5, 5), copy(6, 9)] }]);
        c.mark_all(true);
        assert_eq!((sorted(&c), c.marked()), (vec![1, 3, 5], (3, 60)));
        // one copy passes: its group is listed whole, and the marks of the others are gone
        c.sift(|n| n == 4 || n == 6);
        assert_eq!((sorted(&c), c.marked(), c.to_move().len()), (vec![3, 5], (2, 30), 2));
        assert_eq!(c.lines, [Line::Head(1), Line::File(1, 0), Line::File(1, 1), Line::Head(2), Line::File(2, 0), Line::File(2, 1)]);
        c.mark_all(false);
        assert_eq!(sorted(&c), [4, 6]);
        // without the filter they are back, unmarked
        c.sift(|_| true);
        assert_eq!((c.lines.len(), sorted(&c)), (9, vec![4, 6]));
    }

    #[test]
    fn a_copy_that_stays_is_looked_at_before_every_move() {
        let list = [(Group { size: 10, files: vec![copy(1, 0), copy(2, 0), copy(3, 0)] }, HashSet::from([1, 2]))];
        let sent = RefCell::new(Vec::new());
        let run = |same: &dyn Fn(&Copy) -> bool| {
            let m = move_with(&list, &Moving::default(), |_, c| same(c), |_, c| {
                sent.borrow_mut().push(c.node);
                Ok(())
            });
            assert_eq!(m.gone, sent.take());
            m
        };
        assert_eq!(run(&|_| true).gone, [1, 2]);
        // the copy to stay is not what it was: nothing goes
        let m = run(&|c| c.node != 3);
        assert!(m.gone.is_empty() && m.left == [(1, No::Last), (2, No::Last)]);
        // it changes after the first was moved
        let m = run(&|c| c.node != 3 || sent.borrow().is_empty());
        assert!(m.gone == [1] && m.left == [(2, No::Last)] && m.freed == 10);
        // one of those to go changed: only that one is left
        let m = run(&|c| c.node != 1);
        assert!(m.gone == [2] && m.left == [(1, No::Changed)] && m.freed == 10);
    }

    #[test]
    fn one_file_seen_on_two_ways_is_no_copy_of_itself() {
        let twice = Copy { id: copy(1, 0).id, ..copy(2, 0) };
        let go = |files: Vec<Copy>| move_with(&[(Group { size: 10, files }, HashSet::from([1]))], &Moving::default(), |_, _| true, |_, _| Ok(()));
        let m = go(vec![copy(1, 0), twice.clone()]);
        assert!(m.gone.is_empty() && m.left == [(1, No::Last)]);
        // with a real copy beside them it can go
        assert_eq!(go(vec![copy(1, 0), twice, copy(3, 0)]).gone, [1]);
    }

    /// The folder of one copy is exchanged for a junction to the folder of the other: from then on both paths lead to one file.
    #[test]
    fn a_folder_that_became_a_link_to_the_other_copy_takes_nothing_along() {
        let d = std::env::temp_dir().join(format!("rustytree-app-junction-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let (a, b) = (d.join("a"), d.join("b"));
        for f in [&a, &b] {
            fs::create_dir_all(f).unwrap();
            fs::write(f.join("x.txt"), "the same in both").unwrap();
        }
        let tree = Scan::start(&d, Options::default()).wait().unwrap().0;
        let found = dupes::find(&tree, 0, 1, |_| false, &AtomicBool::new(false), &dupes::Progress::default());
        assert_eq!(found.groups[0].files.len(), 2);
        fs::rename(&b, d.join("b aside")).unwrap();
        let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&b).arg(&a).output().unwrap();
        assert!(made.status.success() && b.join("x.txt").exists());
        let node = |p: &std::path::Path| tree.find(&p.join("x.txt")).unwrap();
        for (goes, no) in [(node(&a), No::Last), (node(&b), No::Changed)] {
            let m = move_marked(&tree, &[(found.groups[0].clone(), HashSet::from([goes]))], &Moving::default());
            assert!(m.gone.is_empty() && m.left == [(goes, no)], "{m:?}");
        }
        assert_eq!(fs::read_to_string(a.join("x.txt")).unwrap(), "the same in both");
        // (the link alone: what it leads to is removed after it)
        fs::remove_dir(&b).unwrap();
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_bin_that_takes_nothing_ends_it_and_so_does_a_stop() {
        let list = [(Group { size: 10, files: (1..6).map(|n| copy(n, 0)).collect() }, HashSet::from([1, 2, 3, 4]))];
        let go = |no: No| move_with(&list, &Moving::default(), |_, _| true, |_, c| if c.node == 2 { Err(no.clone()) } else { Ok(()) });
        assert_eq!(go(No::Failed(-5)).gone, [1, 3, 4]);
        let m = go(No::BinFull { size: 1, room: 0 });
        assert_eq!((m.gone.len(), m.left.len()), (1, 1));
        let stopped = Moving::default();
        stopped.stop();
        assert!(move_with(&list, &stopped, |_, _| true, |_, _| Ok(())).gone.is_empty());
    }

    /// The window is closed while files go to the bin, with a move that only pretends: the program ends after the file that is on its
    /// way, whole, and does not begin the next.
    #[test]
    fn a_window_closed_in_the_middle_waits_for_one_file_only() {
        use std::sync::atomic::AtomicUsize;
        let moving = Arc::new(Moving::of(4));
        let (begun, whole) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let busy = recycle::Busy::new();
        let work = std::thread::spawn({
            let (m, begun, whole) = (moving.clone(), begun.clone(), whole.clone());
            move || {
                let _busy = busy;
                let list = [(Group { size: 10, files: (1..6).map(|n| copy(n, 0)).collect() }, HashSet::from([1, 2, 3, 4]))];
                move_with(&list, &m, |_, _| true, |_, _| {
                    begun.fetch_add(1, Relaxed);
                    std::thread::sleep(std::time::Duration::from_millis(300));
                    whole.fetch_add(1, Relaxed);
                    Ok(())
                })
            }
        });
        while begun.load(Relaxed) == 0 {
            std::thread::yield_now();
        }
        moving.stop();
        assert_eq!(whole.load(Relaxed), 0);
        recycle::wait_until_done();
        assert_eq!((begun.load(Relaxed), whole.load(Relaxed)), (1, 1));
        assert_eq!(work.join().unwrap().gone.len(), 1);
    }

    /// Everything but the move itself, on real files: what is found, what is still the same, and what the window lists afterwards.
    #[test]
    fn real_copies_from_the_search_to_what_is_left_of_them() {
        let d = std::env::temp_dir().join(format!("rustytree-app-copies-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("b")).unwrap();
        let all = ["a.txt", "b/a.txt", "b/c.txt"].map(|p| d.join(p));
        all.iter().for_each(|p| fs::write(p, "the same in all three").unwrap());
        let tree = Scan::start(&d, Options::default()).wait().unwrap().0;
        let mut c = Copies::default();
        c.search(tree.clone(), 0, 1);
        let from = Instant::now();
        while !c.look() {
            assert!(from.elapsed().as_secs() < 20, "it never ends");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(c.found().unwrap().groups[0].files.len(), 3);
        // (by hand: the folder for temporary files lies where programs keep theirs)
        assert!(c.toggle(0, 1) && c.toggle(0, 2) && !c.toggle(0, 0));
        let list = c.to_move();
        assert_eq!(list[0].1.len(), 2);
        // the one that stays was changed: not one goes
        let stay = list[0].0.files.iter().find(|x| !c.is_marked(x.node)).unwrap();
        fs::write(tree.path(stay.node), "another text by now").unwrap();
        let m = move_marked(&tree, &list, &Moving::default());
        assert!(m.gone.is_empty() && m.left.len() == 2 && m.left.iter().all(|l| l.1 == No::Last), "{m:?}");
        assert!(all.iter().all(|p| p.exists()));
        // a folder deleted elsewhere in the window takes its files off the list, and a file alone is no copy
        tree.forget(tree.find(&d.join("b")).unwrap());
        c.drop_gone(&tree);
        assert!(c.found().unwrap().groups.is_empty() && c.lines.is_empty() && c.marked() == (0, 0));
        fs::remove_dir_all(&d).unwrap();
    }
}
