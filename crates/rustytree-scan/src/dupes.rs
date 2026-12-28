//! Files with the same content, the cheapest question first and each one asked only of what the last one left:
//!
//! 1. the same size: out of the tree, no file is touched, and most of them end here;
//! 2. the same first and last 64 KB (files up to 128 KB are read whole here);
//! 3. the same whole content.
//!
//! What is read is told apart by SHA-256, Windows' own. Two names of one file (hard links) are one file and no copies. A file whose contents
//! lie in the cloud is passed over before it is opened, so nothing is downloaded. What cannot be read, or is no longer what the scan
//! saw, is counted and left out. The idea and the steps are those of rustyfiles' `crates/rf-win/src/duplicates.rs` (MIT, (c) 2026 Özer Güzel).

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use rayon::prelude::*;

use crate::sys;
use crate::tree::{FileId, NodeId, Totals, Tree};

/// What the second step reads at each end of a file.
const EDGE: u64 = 64 << 10;
const BUFFER: u64 = 1 << 20;

type Print = [u8; 32];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Step {
    Sizes,
    Edges,
    Whole,
}

/// How far a search is. The files and bytes are those of the step it is in.
#[derive(Default)]
pub struct Progress {
    step: AtomicU8,
    files: AtomicU64,
    all_files: AtomicU64,
    bytes: AtomicU64,
    all_bytes: AtomicU64,
}

impl Progress {
    pub fn step(&self) -> Step {
        [Step::Sizes, Step::Edges, Step::Whole][self.step.load(Relaxed).min(2) as usize]
    }

    /// Files done and all of them.
    pub fn files(&self) -> (u64, u64) {
        (self.files.load(Relaxed), self.all_files.load(Relaxed))
    }

    pub fn bytes(&self) -> (u64, u64) {
        (self.bytes.load(Relaxed), self.all_bytes.load(Relaxed))
    }

    fn begin(&self, step: Step, files: usize, bytes: u64) {
        [&self.files, &self.bytes].iter().for_each(|x| x.store(0, Relaxed));
        self.all_files.store(files as u64, Relaxed);
        self.all_bytes.store(bytes, Relaxed);
        self.step.store(step as u8, Relaxed);
    }
}

/// One file of a group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copy {
    pub node: NodeId,
    pub id: FileId,
    /// When it was last written to (a FILETIME), as it was read.
    pub written: u64,
    /// How many names it has on its drive. With more than one, taking this one away frees nothing.
    pub names: u32,
    /// Windows, a program or the account needs it where it is.
    pub kept: bool,
    /// Part of a program, which needs its own ([`parts`](crate::parts)): it goes only when it is marked by hand.
    pub part: bool,
}

impl Copy {
    /// One of the user's own with other names: it frees nothing, so it is the one to stay.
    pub fn has_names(&self) -> bool {
        self.names > 1 && !self.kept
    }

    /// Whether the space is free once this one is gone.
    pub fn frees(&self) -> bool {
        self.names < 2 && !self.kept
    }
}

/// Files with the same content: two or more, in the order of their paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub size: u64,
    pub files: Vec<Copy>,
}

impl Group {
    /// What is free when only one copy of the user's own stays, beside those that have to be where they are.
    pub fn wasted(&self) -> u64 {
        let n = self.files.iter().filter(|c| c.frees()).count();
        self.size * if self.files.iter().any(Copy::has_names) { n as u64 } else { n.saturating_sub(1) as u64 }
    }
}

#[derive(Debug, Default, Clone)]
pub struct Found {
    /// What frees the most comes first.
    pub groups: Vec<Group>,
    /// Files of a size that others have too, which could not be compared.
    pub skipped: u32,
    /// Stopped: what is listed is right, and there may be more.
    pub cancelled: bool,
}

/// Whether a file is still the one the search read. No contents are read.
pub fn is_unchanged(tree: &Tree, size: u64, c: &Copy) -> bool {
    let p = tree.path(c.node);
    let ok = |a: u32| a & (sys::CLOUD_ATTRS | sys::FILE_ATTRIBUTE_DIRECTORY) == 0;
    sys::look(&p).is_some_and(|l| ok(l.attrs) && l.size == size && l.written == c.written)
        && sys::open_file(&p, false).and_then(|f| sys::known(&f)).is_some_and(|k| (k.id, k.size, k.written) == (c.id, size, c.written))
}

/// Whether it lies in a Recycle Bin. What waits there to be emptied is no copy: it must not pass for the one that stays.
fn is_in_a_bin(p: &Path) -> bool {
    p.components().any(|c| c.as_os_str().eq_ignore_ascii_case("$recycle.bin"))
}

/// The files below `folder` of `min` bytes or more (never empty ones) whose size another one has too, by size.
fn same_size(tree: &Tree, folder: NodeId, min: u64) -> Vec<Vec<(NodeId, u64)>> {
    let (none, min) = (Totals::default(), min.max(1));
    let size = |id: NodeId| tree.total(id, &none).size;
    let file = |id: &NodeId| !tree.is_dir(*id) && !tree.is_link(*id);
    let mut all: Vec<(NodeId, u64)> = tree.below(folder).filter(file).map(|id| (id, size(id))).filter(|f| f.1 >= min).collect();
    if folder != 0 {
        // A file with several names has its size at one of them. When that one lies outside, a name in here stands for it.
        let extra: Vec<(u64, NodeId)> = tree.below(folder).filter(|&id| tree.is_extra_name(id)).filter_map(|id| Some((tree.file_id(id)?.file, id))).collect();
        let mut here: HashMap<u64, NodeId> = HashMap::new();
        extra.into_iter().for_each(|(f, id)| _ = here.entry(f).or_insert(id));
        if !here.is_empty() {
            all.iter().filter_map(|f| tree.file_id(f.0)).for_each(|i| _ = here.remove(&i.file));
            let outside = (1..tree.len()).into_par_iter().filter(file).filter(|&id| !tree.is_extra_name(id) && size(id) >= min);
            all.par_extend(outside.filter_map(|id| Some((*here.get(&tree.file_id(id)?.file)?, size(id)))));
        }
    }
    all.par_sort_unstable_by_key(|&(id, s)| (s, id));
    all.chunk_by(|a, b| a.1 == b.1).filter(|g| g.len() > 1).map(<[_]>::to_vec).collect()
}

/// A file whose edges were read.
#[derive(Clone)]
struct Seen {
    copy: Copy,
    size: u64,
    print: Print,
}

struct Search<'a> {
    tree: &'a Tree,
    cancel: &'a AtomicBool,
    progress: &'a Progress,
    skipped: AtomicU32,
}

impl Search<'_> {
    /// Reads on from where the file stands. `None`: stopped, or it ended early.
    fn read(&self, f: &mut File, h: &mut sys::Sha, mut left: u64) -> Option<()> {
        let mut buffer = vec![0u8; left.min(BUFFER) as usize];
        while left > 0 {
            if self.cancel.load(Relaxed) {
                return None;
            }
            let want = left.min(BUFFER) as usize;
            let n = f.read(&mut buffer[..want]).ok().filter(|&n| n > 0)?;
            h.add(&buffer[..n])?;
            left -= n as u64;
            self.progress.bytes.fetch_add(n as u64, Relaxed);
        }
        Some(())
    }

    fn edges(&self, node: NodeId, size: u64, kept: bool) -> Option<Seen> {
        let p = self.tree.path(node);
        // (asked without opening it: opening is what makes Windows fetch a file from the cloud)
        let l = sys::look(&p)?;
        if self.tree.is_cloud(node) || l.attrs & (sys::CLOUD_ATTRS | sys::FILE_ATTRIBUTE_DIRECTORY) != 0 || l.size != size {
            return None;
        }
        let mut f = sys::open_file(&p, true)?;
        let k = sys::known(&f)?;
        if k.size != size || self.tree.file_id(node).is_some_and(|id| id != k.id) {
            return None;
        }
        let mut h = sys::Sha::new()?;
        if size <= 2 * EDGE {
            self.read(&mut f, &mut h, size)?;
        } else {
            self.read(&mut f, &mut h, EDGE)?;
            f.seek(SeekFrom::End(-(EDGE as i64))).ok()?;
            self.read(&mut f, &mut h, EDGE)?;
        }
        Some(Seen { copy: Copy { node, id: k.id, written: k.written, names: k.names, kept, part: crate::parts::is_part(&p) }, size, print: h.end()? })
    }

    /// The whole content's print of a file that is still the one whose edges were read, before this and after it.
    fn whole(&self, s: &Seen) -> Option<Print> {
        let same = |f: &File| sys::known(f).is_some_and(|k| (k.id, k.size, k.written) == (s.copy.id, s.size, s.copy.written));
        let mut f = sys::open_file(&self.tree.path(s.copy.node), true).filter(same)?;
        let mut h = sys::Sha::new()?;
        self.read(&mut f, &mut h, s.size)?;
        if same(&f) { h.end() } else { None }
    }

    /// One step over many files, some at a time.
    fn step<T: Sync, R: Send>(&self, list: &[T], work: impl Fn(&T) -> Option<R> + Sync) -> Vec<R> {
        list.par_iter().with_max_len(1).filter_map(|t| {
            let r = if self.cancel.load(Relaxed) { None } else { work(t) };
            self.progress.files.fetch_add(1, Relaxed);
            if r.is_none() && !self.cancel.load(Relaxed) {
                self.skipped.fetch_add(1, Relaxed);
            }
            r
        }).collect()
    }
}

/// The files split into groups of one print, further names of one file taken as one, and only groups in which something can go.
fn groups(mut all: Vec<Seen>) -> Vec<Vec<Seen>> {
    all.sort_by_key(|s| (s.size, s.print, s.copy.id.volume, s.copy.id.file, s.copy.node));
    // (only a file that has several names: a drive that knows no ids may say the same number for all)
    all.dedup_by(|b, a| a.copy.names > 1 && b.copy.id == a.copy.id);
    all.chunk_by(|a, b| (a.size, a.print) == (b.size, b.print)).filter(|g| g.len() > 1 && g.iter().any(|s| !s.copy.kept)).map(<[_]>::to_vec).collect()
}

/// Searches the files below `folder`. `keep` says of a path that the file has to stay where it is: groups of such files alone are left out
/// before anything of them is read.
pub fn find(tree: &Tree, folder: NodeId, min: u64, keep: impl Fn(&Path) -> bool + Sync, cancel: &AtomicBool, progress: &Progress) -> Found {
    let s = Search { tree, cancel, progress, skipped: AtomicU32::new(0) };
    progress.begin(Step::Sizes, 0, 0);
    let todo: Vec<(NodeId, u64, bool)> = same_size(tree, folder, min).into_par_iter().flat_map_iter(|g| {
        let paths = g.into_iter().map(|(id, size)| (id, size, tree.path(id))).filter(|f| !is_in_a_bin(&f.2));
        let g: Vec<_> = paths.map(|(id, size, p)| (id, size, cancel.load(Relaxed) || keep(&p))).collect();
        if g.len() < 2 || g.iter().all(|f| f.2) { Vec::new() } else { g }
    }).collect();
    progress.begin(Step::Edges, todo.len(), todo.iter().map(|f| f.1.min(2 * EDGE)).sum());
    let seen = s.step(&todo, |&(id, size, kept)| s.edges(id, size, kept));
    let (mut done, open): (Vec<_>, Vec<_>) = groups(seen).into_iter().partition(|g| g[0].size <= 2 * EDGE);
    let open: Vec<Seen> = open.into_iter().flatten().collect();
    progress.begin(Step::Whole, open.len(), open.iter().map(|f| f.size).sum());
    done.extend(groups(s.step(&open, |f| Some(Seen { print: s.whole(f)?, ..f.clone() }))));
    let mut found: Vec<Group> = done.into_iter().map(|g| {
        let size = g[0].size;
        let mut files: Vec<Copy> = g.into_iter().map(|s| s.copy).collect();
        files.sort_by_cached_key(|c| tree.path(c.node));
        Group { size, files }
    }).collect();
    found.sort_by_key(|g| (std::cmp::Reverse((g.wasted(), g.size)), g.files[0].node));
    Found { groups: found, skipped: s.skipped.into_inner(), cancelled: cancel.load(Relaxed) }
}

/// A search in the background. Dropping it stops it.
pub struct Running {
    pub progress: Arc<Progress>,
    cancel: Arc<AtomicBool>,
    result: Arc<Mutex<Option<Found>>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Running {
    pub fn start(tree: Arc<Tree>, folder: NodeId, min: u64, keep: fn(&Path) -> bool) -> Running {
        let (progress, cancel, result) = (Arc::<Progress>::default(), Arc::<AtomicBool>::default(), Arc::<Mutex<Option<Found>>>::default());
        let (p, c, r) = (progress.clone(), cancel.clone(), result.clone());
        let thread = std::thread::Builder::new().name("rustytree-copies".into()).spawn(move || {
            // (a disk that turns has one head: more readers would only make it jump)
            let threads = if sys::has_heads(tree.root()) { 1 } else { 4 };
            let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).thread_name(|i| format!("rustytree-copies-{i}")).start_handler(|_| sys::lower_priority()).build();
            if let Ok(pool) = pool {
                let found = pool.install(|| find(&tree, folder, min, keep, &c, &p));
                *r.lock().unwrap_or_else(|e| e.into_inner()) = Some(found);
            }
        });
        Running { progress, cancel, result, thread: thread.ok() }
    }

    pub fn stop(&self) {
        self.cancel.store(true, Relaxed);
    }

    /// What was found, once it has ended. (A search whose thread fell ends like a stopped one.)
    pub fn take(&self) -> Option<Found> {
        let ended = self.thread.as_ref().is_none_or(|t| t.is_finished());
        let found = self.result.lock().unwrap_or_else(|e| e.into_inner()).take();
        found.or_else(|| ended.then(|| Found { cancelled: true, ..Default::default() }))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Options, Scan};
    use std::fs;
    use std::path::PathBuf;

    struct Temp(PathBuf);
    impl Temp {
        fn new(tag: &str) -> Temp {
            let p = std::env::temp_dir().join(format!("rustytree-copies-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&p);
            fs::create_dir_all(&p).unwrap();
            Temp(p)
        }
        fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let p = self.0.join(name);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, bytes).unwrap();
            p
        }
        fn scan(&self) -> Arc<Tree> {
            Scan::start(&self.0, Options::default()).wait().unwrap().0
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn search(t: &Tree, folder: NodeId, min: u64, keep: impl Fn(&Path) -> bool + Sync) -> Found {
        find(t, folder, min, keep, &AtomicBool::new(false), &Progress::default())
    }

    fn names(t: &Tree, f: &Found) -> Vec<Vec<String>> {
        f.groups.iter().map(|g| g.files.iter().map(|c| t.name(c.node).into_owned()).collect()).collect()
    }

    fn noise(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect()
    }

    #[test]
    fn a_print_is_the_known_one() {
        let mut h = sys::Sha::new().unwrap();
        h.add(b"a").and_then(|_| h.add(b"bc")).unwrap();
        let hex: String = h.end().unwrap().iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn the_same_content_is_found_and_what_only_looks_like_it_is_not() {
        let d = Temp::new("find");
        let big = noise(400_000);
        d.file("a.bin", &big);
        d.file("sub/b.bin", &big);
        // the same size, and one byte is another: at the start, at the end, and in the middle, where only reading all of it tells
        for (name, at) in [("head", 0), ("tail", big.len() - 1), ("middle", 200_000)] {
            let mut other = big.clone();
            other[at] ^= 1;
            d.file(name, &other);
        }
        d.file("s1.txt", b"small and the same");
        d.file("s2.txt", b"small and the same");
        d.file("s3.txt", b"small and the sam3");
        d.file("empty1", b"");
        d.file("empty2", b"");
        let t = d.scan();
        let f = search(&t, 0, 1, |_| false);
        assert_eq!((names(&t, &f), f.skipped, f.cancelled), (vec![vec!["a.bin".to_string(), "b.bin".into()], vec!["s1.txt".into(), "s2.txt".into()]], 0, false));
        assert_eq!((f.groups[0].size, f.groups[0].wasted()), (400_000, 400_000));
        // a smallest size, and one folder alone
        assert_eq!(search(&t, 0, 1000, |_| false).groups.len(), 1);
        assert!(search(&t, t.find(&d.0.join("sub")).unwrap(), 1, |_| false).groups.is_empty());
    }

    #[test]
    fn two_names_of_one_file_are_no_copies() {
        let d = Temp::new("names");
        let body = noise(200_000);
        let one = d.file("x/one.bin", &body);
        fs::hard_link(&one, d.0.join("x/one too.bin")).unwrap();
        fs::create_dir(d.0.join("y")).unwrap();
        fs::hard_link(&one, d.0.join("y/one more.bin")).unwrap();
        assert!(search(&d.scan(), 0, 1, |_| false).groups.is_empty());
        // a real copy beside them: two files. The one with several names frees nothing, so the other is what can go
        d.file("y/two.bin", &body);
        let t = d.scan();
        let f = search(&t, 0, 1, |_| false);
        assert_eq!((f.groups.len(), f.groups[0].files.len(), f.groups[0].wasted()), (1, 2, 200_000));
        assert_eq!(f.groups[0].files.iter().map(|c| c.names).max(), Some(3));
        // the folder `y` alone: the file counts in `x`, and its name in here still stands for it
        let y = search(&t, t.find(&d.0.join("y")).unwrap(), 1, |_| false);
        assert_eq!(names(&t, &y), [["one more.bin", "two.bin"]]);
    }

    #[test]
    fn a_file_in_the_cloud_is_not_opened() {
        use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_OFFLINE, SetFileAttributesW};
        let d = Temp::new("cloud");
        let away = d.file("away.bin", b"the same in both");
        d.file("here.bin", b"the same in both");
        assert!(unsafe { SetFileAttributesW(sys::long(&away).as_ptr(), FILE_ATTRIBUTE_OFFLINE) } != 0);
        let t = d.scan();
        assert!(t.is_cloud(t.find(&away).unwrap()));
        let f = search(&t, 0, 1, |_| false);
        assert!(f.groups.is_empty() && f.skipped == 1, "{f:?}");
    }

    #[test]
    fn what_changed_since_the_scan_is_left_out() {
        let d = Temp::new("changed");
        let p: Vec<_> = ["a", "b", "c", "d"].iter().map(|n| d.file(n, b"twelve bytes")).collect();
        let t = d.scan();
        // one is gone, one has another size, and one is another file of the same name and content
        fs::remove_file(&p[2]).unwrap();
        fs::write(&p[3], b"more than twelve").unwrap();
        let f = search(&t, 0, 1, |_| false);
        assert_eq!((names(&t, &f), f.skipped), (vec![vec!["a".to_string(), "b".into()]], 2));
        let (size, c) = (f.groups[0].size, &f.groups[0].files[0]);
        assert!(is_unchanged(&t, size, c));
        fs::write(&p[0], b"twelve bytez").unwrap();
        // (a time that is the same by chance does not count here: the file is made anew)
        fs::rename(&p[0], d.0.join("aside")).unwrap();
        fs::write(&p[0], b"twelve bytes").unwrap();
        assert!(!is_unchanged(&t, size, c));
        fs::remove_file(&p[0]).unwrap();
        assert!(!is_unchanged(&t, size, c));
    }

    #[test]
    fn what_lies_in_the_bin_is_no_copy() {
        let d = Temp::new("bin");
        for n in ["$RECYCLE.BIN/S-1-5/$R1.txt", "alone.txt"] {
            d.file(n, b"the only one that is not thrown away");
        }
        assert!(search(&d.scan(), 0, 1, |_| false).groups.is_empty());
        d.file("another.txt", b"the only one that is not thrown away");
        let t = d.scan();
        assert_eq!(names(&t, &search(&t, 0, 1, |_| false)), [["alone.txt", "another.txt"]]);
    }

    #[test]
    fn what_has_to_stay_is_the_copy_that_stays() {
        let d = Temp::new("kept");
        for (n, b) in [("windows/a", "one"), ("windows/b", "one"), ("windows/c", "three"), ("mine/c1", "three"), ("mine/c2", "three")] {
            d.file(n, b.as_bytes());
        }
        let t = d.scan();
        let f = search(&t, 0, 1, |p| p.parent().is_some_and(|p| p.ends_with("windows")));
        // (two files that both have to stay are nothing to show)
        assert_eq!(names(&t, &f), [["c1", "c2", "c"]]);
        assert_eq!((f.groups[0].wasted(), f.groups[0].files.iter().filter(|c| c.kept).count()), (5, 1));
    }

    #[test]
    fn what_frees_the_most_comes_first_and_a_stop_ends_it() {
        let c = |names, kept| Copy { node: 1, id: FileId { volume: 1, file: 1 }, written: 0, names, kept, part: false };
        let g = |size, files: &[Copy]| Group { size, files: files.to_vec() }.wasted();
        assert_eq!([g(10, &[c(1, false), c(1, false), c(1, false)]), g(10, &[c(2, false), c(1, false), c(1, false)]), g(10, &[c(2, false), c(2, false)]), g(10, &[c(1, true), c(1, false)])], [20, 20, 0, 0]);
        let d = Temp::new("stop");
        for i in 0..4 {
            d.file(&format!("small{i}"), b"0123456789");
            d.file(&format!("large{}", i % 2), &[7; 25]);
        }
        let t = d.scan();
        assert_eq!(search(&t, 0, 1, |_| false).groups.iter().map(|g| g.size).collect::<Vec<_>>(), [10, 25]);
        let f = find(&t, 0, 1, |_| false, &AtomicBool::new(true), &Progress::default());
        assert!(f.cancelled && f.groups.is_empty() && f.skipped == 0);
        // in the background, to its end
        let r = Running::start(t, 0, 1, |_| false);
        let from = std::time::Instant::now();
        let found = loop {
            match r.take() {
                Some(f) => break f,
                None => assert!(from.elapsed().as_secs() < 20, "it never ends"),
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        };
        assert!(!found.cancelled && found.groups.len() == 2 && r.progress.step() == Step::Whole);
    }
}
