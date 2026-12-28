//! Finds things that were saved again under a higher version number (`film_v1.mp4`, `film_v2.mp4`; folders `v01`, `v02`), and says
//! where the names, sizes or dates do not fit together. Only names, sizes and dates are looked at; no file is opened and nothing is
//! renamed.
//!
//! The rule: a version is `v`, `ver`, `version` or `rev` as a word of its own, then a number of up to four digits (`v2.1` too). What
//! differs only in that number and lies in the same folder is one [`Group`]. Capitals, zeros in front, spaces and underscores make no
//! difference. Numbered files that belong together ([`crate::frames`]) are one thing with one version.
//!
//! Programs and their code are left out: they are kept side by side because something needs them all.
//!
//! A group with a [`Warning`] that [`blocks`](Warning::blocks) is never marked by [`Group::to_mark`]: a person has to look at it.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::frames;
use crate::kind::Kind;
use crate::tree::{NodeId, State, Totals, Tree};

/// What is searched: a scan's tree, or a list of names.
pub trait Source {
    type Id: Copy + PartialEq;
    /// What lies directly in a folder, without links and without what was deleted since.
    fn children(&self, folder: Self::Id) -> Vec<Self::Id>;
    fn is_dir(&self, id: Self::Id) -> bool;
    fn name(&self, id: Self::Id) -> Cow<'_, str>;
    /// A file's size.
    fn size(&self, id: Self::Id) -> u64;
    /// A file's last change, seconds since 1970; 0 when it is not known.
    fn mtime(&self, id: Self::Id) -> u32;
    /// The folder was read whole (what lies in its subfolders is asked for them).
    fn is_read(&self, folder: Self::Id) -> bool;
}

/// A scan, whole: what a filter hides is looked at too, or an older version could pass for the newest.
struct Whole<'a> {
    tree: &'a Tree,
    totals: Totals,
}

impl Source for Whole<'_> {
    type Id = NodeId;
    fn children(&self, folder: NodeId) -> Vec<NodeId> {
        self.tree.children(folder).filter(|&c| !self.tree.is_gone(c) && !self.tree.is_link(c)).collect()
    }
    fn is_dir(&self, id: NodeId) -> bool {
        self.tree.is_dir(id)
    }
    fn name(&self, id: NodeId) -> Cow<'_, str> {
        self.tree.name(id)
    }
    fn size(&self, id: NodeId) -> u64 {
        self.tree.total(id, &self.totals).size
    }
    fn mtime(&self, id: NodeId) -> u32 {
        self.tree.total(id, &self.totals).mtime
    }
    fn is_read(&self, folder: NodeId) -> bool {
        self.tree.state(folder) == Some(State::Listed)
    }
}

/// Every group in a scan that has ended.
pub fn in_tree(tree: &Tree) -> Vec<Group<NodeId>> {
    find(&Whole { tree, totals: tree.totals() }, 0, tree.root().parent().is_none())
}

/// A version's number: `v2.1` is `[2, 1]`.
pub type Number = Vec<u32>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version<I> {
    pub number: Number,
    /// As it stands in the name: `v03`.
    pub label: String,
    /// The name; numbered files that belong together have their range in it: `storm_v02_[0001–0240].jpg`.
    pub name: String,
    pub is_dir: bool,
    /// The folder, the file, or all the numbered files.
    pub ids: Vec<I>,
    pub files: u64,
    pub size: u64,
    /// The newest change of a file in it.
    pub mtime: u32,
}

/// What does not fit in a group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Warning {
    /// `count` of the `files` in the folder of version `of` say `says` in their names.
    OtherNumber { of: String, says: String, count: u64, files: u64 },
    /// The files in this version's folder have none of the names the other versions have.
    OtherNames { of: String },
    /// Two spellings of one number.
    Twice { a: String, b: String },
    /// The newest version is empty, has gaps in its numbered files, or is much smaller than the one before.
    Unfinished { newest: String, files: u64, size: u64, missing: u64, before: String, before_files: u64, before_size: u64 },
    /// The older one was changed after the newer one.
    OlderIsNewer { older: String, newer: String },
    /// All were saved in one go: copied, unpacked or made together, so nothing says that one replaced the other.
    SameTime,
    /// A folder in this version could not be read.
    Unread { of: String },
    /// Numbers that are not there.
    Missing { numbers: Vec<u32> },
}

impl Warning {
    /// Whether a person has to look before anything of the group is marked. A number that is missing says nothing about the others.
    pub fn blocks(&self) -> bool {
        !matches!(self, Warning::Missing { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group<I> {
    /// The newest name with `#` for the number: `film_v#.mp4`.
    pub title: String,
    pub folder: I,
    /// The newest first.
    pub versions: Vec<Version<I>>,
    pub warnings: Vec<Warning>,
}

impl<I> Group<I> {
    pub fn is_doubtful(&self) -> bool {
        self.warnings.iter().any(Warning::blocks)
    }

    /// All but the `keep` newest numbers, whatever the warnings say. At least one always stays.
    pub fn older(&self, keep: usize) -> &[Version<I>] {
        let mut numbers = 0;
        let mut last: Option<&Number> = None;
        let at = self.versions.iter().position(|v| {
            if last != Some(&v.number) {
                numbers += 1;
                last = Some(&v.number);
            }
            numbers > keep.max(1)
        });
        &self.versions[at.unwrap_or(self.versions.len())..]
    }

    /// What a click on "keep the newest" marks: nothing where something does not fit.
    pub fn to_mark(&self, keep: usize) -> &[Version<I>] {
        if self.is_doubtful() { &[] } else { self.older(keep) }
    }
}

/// Folders in which programs keep versions side by side because they need them all.
const OF_PROGRAMS: &[&str] = &["node_modules", "site-packages", "__pycache__", "appdata", "$recycle.bin", "system volume information"];
/// The same, directly on a drive.
const ON_A_DRIVE: &[&str] = &["windows", "program files", "program files (x86)", "programdata"];
/// Files Windows and macOS put into folders by themselves: their dates and names say nothing.
const BY_THEMSELVES: &[&str] = &["thumbs.db", "desktop.ini", ".ds_store"];

/// Changes closer together than this are one save.
const SAME_TIME: u32 = 60;

/// A version in a name: where it stands, and its number.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Token {
    start: usize,
    /// Where the number starts.
    digits: usize,
    end: usize,
    number: Number,
}

/// The last version in `name`.
fn token(name: &str) -> Option<Token> {
    let b = name.as_bytes();
    let mut found = None;
    let mut before: Option<char> = None;
    for (i, c) in name.char_indices() {
        let starts = before.is_none_or(|p| !p.is_alphanumeric());
        before = Some(c);
        if !starts {
            continue;
        }
        let word = b[i..].iter().take_while(|c| c.is_ascii_alphabetic()).count();
        if !["v", "ver", "version", "rev"].iter().any(|w| b[i..i + word].eq_ignore_ascii_case(w.as_bytes())) {
            continue;
        }
        let digits = i + word + b.get(i + word).is_some_and(|c| b"_- .".contains(c)) as usize;
        let count = |at: usize| b[at.min(b.len())..].iter().take_while(|c| c.is_ascii_digit()).count();
        // (a letter or a further digit right behind it: `v2a`, `v1080p`, `v20261228` are something else)
        let ends = |at: usize| name[at..].chars().next().is_none_or(|c| !c.is_alphanumeric());
        let n = count(digits);
        if !(1..=4).contains(&n) || !ends(digits + n) {
            continue;
        }
        let (mut end, mut number) = (digits + n, vec![name[digits..digits + n].parse().unwrap_or(0)]);
        while b.get(end) == Some(&b'.') {
            let n = count(end + 1);
            if !(1..=2).contains(&n) || !ends(end + 1 + n) {
                break;
            }
            number.push(name[end + 1..end + 1 + n].parse().unwrap_or(0));
            end += 1 + n;
        }
        found = Some(Token { start: i, digits, end, number });
    }
    found
}

/// A name for comparing: small letters, and one space for any run of spaces, underscores and hyphens.
fn plain(s: &str, out: &mut String) {
    for c in s.chars().flat_map(char::to_lowercase) {
        if !matches!(c, ' ' | '_' | '-') {
            out.push(c);
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
}

/// What two versions of one thing have in common.
fn key(name: &str, t: &Token) -> String {
    let mut k = String::with_capacity(name.len() + 2);
    plain(&name[..t.start], &mut k);
    k.push('\u{1}');
    plain(&name[t.end..], &mut k);
    k
}

/// A name with every number left out: `Clip_03_v2.mp4` and `clip 4 v1.mp4` are alike.
fn without_numbers(name: &str) -> String {
    let mut k = String::new();
    plain(name, &mut k);
    let mut out = String::with_capacity(k.len());
    for c in k.chars() {
        if !c.is_ascii_digit() {
            out.push(c);
        } else if !out.ends_with('#') {
            out.push('#');
        }
    }
    out
}

/// One file inside a version's folder.
struct Inner {
    name: String,
    /// Which of the folders it lies in.
    folder: usize,
    size: u64,
    mtime: u32,
}

/// All files below `folder`, and whether every folder was read.
fn inside<S: Source>(s: &S, folder: S::Id) -> (Vec<Inner>, bool) {
    let (mut open, mut files, mut read, mut at) = (vec![folder], Vec::new(), true, 0);
    while let Some(f) = open.pop() {
        read &= s.is_read(f);
        for c in s.children(f) {
            if s.is_dir(c) {
                open.push(c);
            } else {
                files.push(Inner { name: s.name(c).into_owned(), folder: at, size: s.size(c), mtime: s.mtime(c) });
            }
        }
        at += 1;
    }
    (files, read)
}

fn is_by_itself(name: &str) -> bool {
    BY_THEMSELVES.iter().any(|n| name.eq_ignore_ascii_case(n))
}

/// A program, or something it is made of. (`.obj` is both a piece of a program and a 3D model; as a model it has versions.)
fn is_of_a_program(name: &str) -> bool {
    let is_model = name.rsplit_once('.').is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("obj"));
    !is_model && matches!(Kind::of(name.as_bytes()), Kind::Code | Kind::Program)
}

/// One number is the other, or goes on where the other ends. (`film_v02.10.png` may be frame 10 of version 2.)
fn agree(a: &Number, b: &Number) -> bool {
    a.iter().zip(b).all(|(a, b)| a == b)
}

/// Every group below `root`. `is_drive`: `root` is a whole drive, so Windows' and the programs' own folders are left out.
pub fn find<S: Source>(s: &S, root: S::Id, is_drive: bool) -> Vec<Group<S::Id>> {
    let mut out = Vec::new();
    let mut open = vec![(root, true)];
    while let Some((folder, is_root)) = open.pop() {
        let (dirs, files): (Vec<_>, Vec<_>) = s.children(folder).into_iter().partition(|&c| s.is_dir(c));
        let mut by_key: BTreeMap<(bool, String), Vec<(Token, Version<S::Id>, u64)>> = BTreeMap::new();

        // Only the files with a version in their names are asked about frames: the version is the same in all of them.
        let named: Vec<(S::Id, Cow<str>)> = files.iter().map(|&f| (f, s.name(f))).filter(|(_, n)| token(n).is_some() && !is_of_a_program(n)).collect();
        let mut in_a_set = vec![false; named.len()];
        for set in frames::sets(named.iter().map(|(_, n)| n.as_ref())) {
            let Some(t) = token(&set.head) else { continue };
            set.frames.iter().for_each(|f| in_a_set[f.index] = true);
            let ids: Vec<S::Id> = set.frames.iter().map(|f| named[f.index].0).collect();
            let (first, last) = set.range();
            let version = Version {
                number: t.number.clone(),
                label: set.head[t.start..t.end].to_string(),
                name: format!("{}[{}–{}].{}", set.head, set.number_text(first), set.number_text(last), set.ext),
                is_dir: false,
                files: ids.len() as u64,
                size: ids.iter().fold(0, |a, &i| s.size(i).saturating_add(a)),
                mtime: ids.iter().map(|&i| s.mtime(i)).max().unwrap_or(0),
                ids,
            };
            let missing = set.missing();
            by_key.entry((false, key(&set.head, &t) + "\u{2}" + &set.ext)).or_default().push((t, version, missing));
        }
        for ((id, name), _) in named.iter().zip(&in_a_set).filter(|(_, taken)| !**taken) {
            let Some(t) = token(name) else { continue };
            let version = Version {
                number: t.number.clone(),
                label: name[t.start..t.end].to_string(),
                name: name.to_string(),
                is_dir: false,
                ids: vec![*id],
                files: 1,
                size: s.size(*id),
                mtime: s.mtime(*id),
            };
            by_key.entry((false, key(name, &t))).or_default().push((t, version, 0));
        }
        for &d in &dirs {
            let name = s.name(d);
            let of_programs = |list: &[&str]| list.iter().any(|n| name.eq_ignore_ascii_case(n));
            // (a name that starts with a dot: `.git`, `.cache`, what a program keeps for itself)
            if name.starts_with('.') || of_programs(OF_PROGRAMS) || (is_drive && is_root && of_programs(ON_A_DRIVE)) {
                continue;
            }
            let Some(t) = token(&name) else {
                open.push((d, false));
                continue;
            };
            let version = Version { number: t.number.clone(), label: name[t.start..t.end].to_string(), name: name.to_string(), is_dir: true, ids: vec![d], files: 0, size: 0, mtime: 0 };
            by_key.entry((true, key(&name, &t))).or_default().push((t, version, 0));
        }

        for ((is_dir, _), mut found) in by_key {
            if found.len() < 2 {
                // (a folder with a version of its own and no other beside it is a folder like any)
                if is_dir {
                    open.extend(found.iter().flat_map(|f| &f.1.ids).map(|&d| (d, false)));
                }
                continue;
            }
            let mut contents: Vec<(Vec<Inner>, bool)> = Vec::new();
            found.sort_by(|a, b| b.1.number.cmp(&a.1.number).then_with(|| a.1.name.cmp(&b.1.name)));
            if is_dir {
                for (_, v, missing) in &mut found {
                    let (files, read) = inside(s, v.ids[0]);
                    v.files = files.len() as u64;
                    v.size = files.iter().fold(0, |a, f| f.size.saturating_add(a));
                    v.mtime = files.iter().filter(|f| !is_by_itself(&f.name)).map(|f| f.mtime).max().unwrap_or(0);
                    *missing = gaps(&files);
                    contents.push((files, read));
                }
                let of_a_program = |files: &[Inner]| files.iter().filter(|f| is_of_a_program(&f.name)).count() * 2 > files.len();
                if contents.iter().any(|(files, _)| of_a_program(files)) {
                    continue;
                }
            }
            let missing = found[0].2;
            let (t, newest) = (&found[0].0, &found[0].1);
            // (a set's name has the same start as the head its token was found in)
            let title = format!("{}#{}", &newest.name[..t.digits], &newest.name[t.end..]);
            let versions: Vec<_> = found.into_iter().map(|f| f.1).collect();
            let warnings = check(&versions, &contents, missing);
            out.push(Group { title, folder, versions, warnings });
        }
    }
    out
}

/// The numbers missing in the numbered files of a folder and its subfolders.
fn gaps(files: &[Inner]) -> u64 {
    let mut by_folder: HashMap<usize, Vec<&str>> = HashMap::new();
    files.iter().filter(|f| frames::may_be_frame(&f.name)).for_each(|f| by_folder.entry(f.folder).or_default().push(&f.name));
    by_folder.into_values().flat_map(frames::sets).map(|s| s.missing()).fold(0, u64::saturating_add)
}

/// What does not fit. `versions` are the newest first; `contents` belong to them when they are folders; `missing`: the gaps in the newest.
fn check<I>(versions: &[Version<I>], contents: &[(Vec<Inner>, bool)], missing: u64) -> Vec<Warning> {
    let mut out = Vec::new();
    for (v, (files, read)) in versions.iter().zip(contents) {
        if !read {
            out.push(Warning::Unread { of: v.label.clone() });
        }
        // the number most of the files with a wrong one have
        let mut wrong: BTreeMap<Number, (String, u64)> = BTreeMap::new();
        for f in files {
            if let Some(t) = token(&f.name).filter(|t| !agree(&t.number, &v.number)) {
                wrong.entry(t.number).or_insert_with(|| (f.name[t.start..t.end].to_string(), 0)).1 += 1;
            }
        }
        if let Some((says, count)) = wrong.into_values().max_by_key(|w| w.1) {
            out.push(Warning::OtherNumber { of: v.label.clone(), says, count, files: files.len() as u64 });
        }
    }

    let names: Vec<HashSet<String>> =
        contents.iter().map(|(files, _)| files.iter().filter(|f| !is_by_itself(&f.name)).map(|f| without_numbers(&f.name)).collect()).collect();
    let alone = |i: usize| {
        !names[i].is_empty() && {
            let mut others = names.iter().enumerate().filter(|(k, n)| *k != i && !n.is_empty()).map(|(_, n)| n).peekable();
            others.peek().is_some() && others.all(|n| n.is_disjoint(&names[i]))
        }
    };
    // (of two that differ from each other, the newer one is named)
    if let Some(i) = (0..names.len()).find(|&i| alone(i)) {
        out.push(Warning::OtherNames { of: versions[i].label.clone() });
    }

    if let Some(w) = versions.windows(2).find(|w| w[0].number == w[1].number) {
        out.push(Warning::Twice { a: w[0].label.clone(), b: w[1].label.clone() });
    }

    let newest = &versions[0];
    let small = |before: &Version<I>| newest.files.saturating_mul(2) < before.files || newest.size.saturating_mul(3) < before.size;
    let mut others = versions.iter().filter(|v| v.number != newest.number).peekable();
    // (beside every older one: the one just before can be a failed try as well)
    if let Some(last) = others.peek().copied() {
        let whole = others.find(|v| small(v));
        let empty = newest.files == 0 || newest.size == 0;
        if empty || missing > 0 || whole.is_some() {
            let before = whole.unwrap_or(last);
            out.push(Warning::Unfinished {
                newest: newest.label.clone(),
                files: newest.files,
                size: newest.size,
                missing,
                before: before.label.clone(),
                before_files: before.files,
                before_size: before.size,
            });
        }
    }

    // (0: a date that is not known, or an empty folder)
    let dated: Vec<_> = versions.iter().filter(|v| v.mtime != 0).collect();
    if let Some(w) = dated.windows(2).find(|w| w[0].number != w[1].number && w[1].mtime > w[0].mtime.saturating_add(SAME_TIME)) {
        out.push(Warning::OlderIsNewer { older: w[1].label.clone(), newer: w[0].label.clone() });
    }

    let times = || dated.iter().map(|v| v.mtime);
    if dated.len() > 1 && let (Some(first), Some(last)) = (times().min(), times().max()) && last - first <= SAME_TIME {
        out.push(Warning::SameTime);
    }

    if versions.iter().all(|v| v.number.len() == 1) {
        let numbers: Vec<u32> = versions.windows(2).flat_map(|w| w[1].number[0] + 1..w[0].number[0]).take(11).collect();
        // (a year as a version, or a jump to v100, is no list of lost files)
        if (1..=10).contains(&numbers.len()) {
            let mut numbers = numbers;
            numbers.sort_unstable();
            out.push(Warning::Missing { numbers });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Files by path, with size and date; a path that ends with `/` is an empty folder, one that ends with `!` a folder not read.
    struct List {
        names: Vec<(String, usize, bool, u64, u32)>,
        unread: Vec<usize>,
    }

    impl List {
        fn new(files: &[(&str, u64, u32)]) -> List {
            let mut l = List { names: vec![(String::new(), usize::MAX, true, 0, 0)], unread: Vec::new() };
            for &(path, size, mtime) in files {
                let parts: Vec<&str> = path.split('/').collect();
                let mut at = 0;
                for (i, part) in parts.iter().enumerate() {
                    match *part {
                        "" => break,
                        "!" => { l.unread.push(at); break }
                        _ => {}
                    }
                    let is_dir = i + 1 < parts.len();
                    at = l.names.iter().position(|n| n.1 == at && n.0 == *part).unwrap_or_else(|| {
                        l.names.push((part.to_string(), at, is_dir, size, mtime));
                        l.names.len() - 1
                    });
                }
            }
            l
        }

        fn groups(&self) -> Vec<Group<usize>> {
            find(self, 0, true)
        }
    }

    impl Source for List {
        type Id = usize;
        fn children(&self, folder: usize) -> Vec<usize> {
            (1..self.names.len()).filter(|&i| self.names[i].1 == folder).collect()
        }
        fn is_dir(&self, id: usize) -> bool {
            self.names[id].2
        }
        fn name(&self, id: usize) -> Cow<'_, str> {
            Cow::Borrowed(&self.names[id].0)
        }
        fn size(&self, id: usize) -> u64 {
            self.names[id].3
        }
        fn mtime(&self, id: usize) -> u32 {
            self.names[id].4
        }
        fn is_read(&self, folder: usize) -> bool {
            !self.unread.contains(&folder)
        }
    }

    fn number(name: &str) -> Option<Number> {
        token(name).map(|t| t.number)
    }

    /// The one group of these files.
    fn group(files: &[(&str, u64, u32)]) -> Group<usize> {
        let mut g = List::new(files).groups();
        assert_eq!(g.len(), 1, "{g:?}");
        g.remove(0)
    }

    fn labels(v: &[Version<usize>]) -> Vec<&str> {
        v.iter().map(|v| v.label.as_str()).collect()
    }

    /// A group that must not mark itself, for this one reason.
    fn doubt(files: &[(&str, u64, u32)]) -> Warning {
        let mut g = group(files);
        assert!(g.is_doubtful(), "{g:?}");
        assert!((0..4).all(|keep| g.to_mark(keep).is_empty()), "marked by itself: {g:?}");
        assert!(!g.older(1).is_empty(), "by hand it can be marked");
        g.warnings.retain(Warning::blocks);
        assert_eq!(g.warnings.len(), 1, "{:?}", g.warnings);
        g.warnings.remove(0)
    }

    #[test]
    fn a_version_is_a_word_with_a_number() {
        for (name, n) in [
            ("film_v2.mp4", vec![2]), ("Film V02.mp4", vec![2]), ("v0003", vec![3]), ("film ver 4.mp4", vec![4]), ("film-version-12.doc", vec![12]),
            ("plan rev.3.pdf", vec![3]), ("game v2.1.zip", vec![2, 1]), ("game v2.1.3.zip", vec![2, 1, 3]), ("a_v1.7z", vec![1]), ("a_v1.3gp", vec![1]),
            ("cut_v1_sound_v4.wav", vec![4]), ("ślub_v2.mp4", vec![2]), ("storm_v02.0001.jpg", vec![2]), ("backup_v3.001", vec![3]),
        ] {
            assert_eq!(number(name), Some(n), "{name}");
        }
        for name in ["mov2.mp4", "v1080p.mp4", "film v2a.mp4", "v20261228", "tv 4.txt", "śv2.mp4", "movie 2.mp4", "v", "v_", "love.txt", "", "v.mp4"] {
            assert_eq!(number(name), None, "{name}");
        }
    }

    #[test]
    fn versions_are_grouped_and_the_newest_stay() {
        let g = group(&[("Videos/wedding_v1.mp4", 100, 1000), ("Videos/wedding_v3.mp4", 120, 3000), ("Videos/wedding_v2.mp4", 110, 2000), ("Videos/other.mp4", 9, 9)]);
        assert_eq!((g.title.as_str(), labels(&g.versions)), ("wedding_v#.mp4", vec!["v3", "v2", "v1"]));
        assert_eq!(g.warnings, []);
        assert_eq!(labels(g.to_mark(1)), ["v2", "v1"]);
        assert_eq!(labels(g.to_mark(2)), ["v1"]);
        assert!(g.to_mark(3).is_empty());
        assert_eq!(labels(g.to_mark(0)), ["v2", "v1"], "one always stays");
    }

    #[test]
    fn models_have_versions() {
        let g = group(&[("car_v1.obj", 100, 1000), ("car_v2.OBJ", 100, 2000)]);
        assert_eq!((labels(&g.versions), g.warnings), (vec!["v2", "v1"], vec![]));
        let mut files = numbered("v01/water_", 1..=6, 1000);
        files.extend(numbered("v02/water_", 1..=6, 2000));
        files.iter_mut().for_each(|f| f.0 = f.0.replace(".jpg", ".obj"));
        assert_eq!(labels(&group(&borrowed(&files)).versions), ["v02", "v01"]);
        assert!(List::new(&[("a_v1.dll", 1, 1), ("a_v2.dll", 1, 2)]).groups().is_empty());
    }

    #[test]
    fn ten_comes_after_nine() {
        let g = group(&[("a_v9.mp4", 100, 1000), ("a_v10.mp4", 100, 2000), ("a_v8.mp4", 100, 500)]);
        assert_eq!(labels(&g.versions), ["v10", "v9", "v8"]);
    }

    #[test]
    fn spelling_makes_no_group_of_its_own() {
        let g = group(&[("My Film_v1.mp4", 100, 1000), ("my_film v02.MP4", 100, 2000), ("MY-FILM_V003.mp4", 100, 3000)]);
        assert_eq!((labels(&g.versions), g.warnings), (vec!["V003", "v02", "v1"], vec![]));
    }

    #[test]
    fn other_names_kinds_and_folders_stay_apart() {
        let none = |files: &[(&str, u64, u32)]| assert!(List::new(files).groups().is_empty(), "{files:?}");
        none(&[("a_v1.mp4", 1, 1), ("b_v2.mp4", 1, 2)]);
        none(&[("a_v1.mp4", 1, 1), ("a_v2.mov", 1, 2)]);
        none(&[("x/a_v1.mp4", 1, 1), ("y/a_v2.mp4", 1, 2)]);
        none(&[("clip 1 1_v1.mp4", 1, 1), ("clip 11_v2.mp4", 1, 2)]);
        none(&[("a_v1/x.txt", 1, 1), ("a_v2", 1, 2)]);
        none(&[("a_v1.mp4", 1, 1)]);
    }

    #[test]
    fn folders_are_versions_with_all_that_is_in_them() {
        let g = group(&[
            ("Album/v01/page 1.jpg", 10, 1000), ("Album/v01/more/page 2.jpg", 10, 1100),
            ("Album/v02/page 1.jpg", 10, 2000), ("Album/v02/more/page 2.jpg", 12, 2100), ("Album/v02/Thumbs.db", 1, 9000),
        ]);
        assert_eq!((g.title.as_str(), labels(&g.versions)), ("v#", vec!["v02", "v01"]));
        assert_eq!((g.versions[0].files, g.versions[0].size, g.versions[0].mtime), (3, 23, 2100), "a file Windows made has no say in the date");
        assert_eq!(g.warnings, [], "files without a version in a version's folder are as they should be");
        // the versions in the folders of a group are not listed again
        let nested = [("v1/a_v1.mp4", 5, 1000), ("v1/a_v2.mp4", 5, 2000), ("v2/a_v1.mp4", 5, 3000), ("v2/a_v2.mp4", 5, 4000)];
        assert_eq!(List::new(&nested).groups().len(), 1);
        // a folder that is the only version is looked into
        assert_eq!(group(&[("v1/a_v1.mp4", 5, 1000), ("v1/a_v2.mp4", 5, 2000)]).title, "a_v#.mp4");
    }

    fn numbered(head: &str, numbers: impl Iterator<Item = u32>, mtime: u32) -> Vec<(String, u64, u32)> {
        numbers.map(|n| (format!("{head}{n:04}.jpg"), 10, mtime)).collect()
    }

    fn borrowed(files: &[(String, u64, u32)]) -> Vec<(&str, u64, u32)> {
        files.iter().map(|f| (f.0.as_str(), f.1, f.2)).collect()
    }

    #[test]
    fn numbered_files_are_one_version() {
        let mut files = numbered("storm_v01_", 1..=20, 1000);
        files.extend(numbered("storm_v02_", 1..=24, 2000));
        let g = group(&borrowed(&files));
        assert_eq!((g.title.as_str(), g.versions[0].name.as_str()), ("storm_v#_[0001–0024].jpg", "storm_v02_[0001–0024].jpg"));
        assert_eq!((g.versions[0].ids.len(), g.versions[0].files, g.versions[0].size, g.versions[1].files), (24, 24, 240, 20));
        assert_eq!(g.warnings, []);
        assert_eq!(g.to_mark(1)[0].ids.len(), 20);
    }

    #[test]
    fn another_number_in_the_folder() {
        let mut files = numbered("v02/storm_v02_", 1..=8, 1000);
        files.extend(numbered("v03/storm_v03_", 1..=6, 2000));
        files.extend(numbered("v03/storm_v02_", 7..=8, 2000));
        // (two files are no set of numbered files, so nothing else is wrong)
        assert_eq!(doubt(&borrowed(&files)), Warning::OtherNumber { of: "v03".into(), says: "v02".into(), count: 2, files: 8 });
    }

    #[test]
    fn a_short_frame_number_is_no_other_version() {
        let g = group(&[("v1/a_v1.01.txt", 5, 1000), ("v1/a_v1.02.txt", 5, 1000), ("v2/a_v2.01.txt", 5, 2000), ("v2/a_v2.02.txt", 5, 2000)]);
        assert_eq!(g.warnings, []);
    }

    #[test]
    fn other_names_in_the_folder() {
        let files = [("v01/tree.jpg", 10, 1000), ("v02/tree.jpg", 10, 2000), ("v03/invoice.jpg", 10, 3000)];
        assert_eq!(doubt(&files), Warning::OtherNames { of: "v03".into() });
        // of two, the newer is named
        assert_eq!(doubt(&files[1..]), Warning::OtherNames { of: "v03".into() });
        // names that differ in numbers only are the same names
        assert_eq!(group(&[("v1/clip 1.mp4", 9, 1000), ("v2/Clip_7.mp4", 9, 2000)]).warnings, []);
    }

    #[test]
    fn one_number_written_twice() {
        let files = [("a_v3.mp4", 100, 2000), ("a_v03.mp4", 100, 2000), ("a_v2.mp4", 100, 1000)];
        assert_eq!(doubt(&files), Warning::Twice { a: "v03".into(), b: "v3".into() });
        let g = group(&files);
        assert_eq!(labels(g.older(1)), ["v2"], "both spellings of the newest stay");
        // with nothing older beside them
        let g = group(&files[..2]);
        assert!(g.is_doubtful() && g.older(1).is_empty());
    }

    #[test]
    fn the_newest_looks_unfinished() {
        let unfinished = |files: &[(&str, u64, u32)]| match doubt(files) {
            Warning::Unfinished { newest, files, missing, before, before_files, .. } => (newest, files, missing, before, before_files),
            w => panic!("{w:?}"),
        };
        // empty
        assert_eq!(unfinished(&[("a_v1.mp4", 100, 1000), ("a_v2.mp4", 0, 2000)]), ("v2".into(), 1, 0, "v1".into(), 1));
        assert_eq!(unfinished(&[("v1/a.mp4", 100, 1000), ("v2/", 0, 0)]), ("v2".into(), 0, 0, "v1".into(), 1));
        // much smaller
        assert_eq!(unfinished(&[("a_v1.mp4", 100, 1000), ("a_v2.mp4", 33, 2000)]).0, "v2");
        assert_eq!(group(&[("a_v1.mp4", 100, 1000), ("a_v2.mp4", 34, 2000)]).warnings, []);
        // smaller than one further back: the one before was a failed try too
        let Warning::Unfinished { newest, before, .. } = doubt(&[("a_v1.abc", 900, 1000), ("a_v2.abc", 12, 2000), ("a_v3.abc", 100, 3000)]) else { panic!() };
        assert_eq!((newest.as_str(), before.as_str()), ("v3", "v1"));
        // far fewer files
        let mut files = numbered("v03/page_", 1..=70, 1000);
        files.extend(numbered("v04/page_", 1..=18, 2000));
        assert_eq!(unfinished(&borrowed(&files)), ("v04".into(), 18, 0, "v03".into(), 70));
        // gaps, in files and in folders
        for (old, new) in [("storm_v01_", "storm_v02_"), ("v01/storm_", "v02/storm_")] {
            let mut files = numbered(old, 1..=20, 1000);
            files.extend(numbered(new, (1..=20).filter(|n| *n != 7), 2000));
            assert_eq!(unfinished(&borrowed(&files)), ("v02".into(), 19, 1, "v01".into(), 20));
        }
    }

    #[test]
    fn the_older_one_was_changed_later() {
        assert_eq!(doubt(&[("a_v1.mp4", 100, 5000), ("a_v2.mp4", 100, 2000)]), Warning::OlderIsNewer { older: "v1".into(), newer: "v2".into() });
        // without a date
        assert_eq!(group(&[("a_v1.mp4", 100, 5000), ("a_v2.mp4", 100, 0)]).warnings, []);
    }

    #[test]
    fn all_saved_in_one_go() {
        assert_eq!(doubt(&[("a_v1.mp4", 100, 2060), ("a_v2.mp4", 100, 2000)]), Warning::SameTime);
        assert_eq!(doubt(&[("a_v1.mp4", 100, 2000), ("a_v2.mp4", 100, 2000), ("a_v3.mp4", 100, 2050)]), Warning::SameTime);
        assert_eq!(group(&[("a_v1.mp4", 100, 2000), ("a_v2.mp4", 100, 2050), ("a_v3.mp4", 100, 2061)]).warnings, []);
        assert_eq!(group(&[("a_v1.mp4", 100, 0), ("a_v2.mp4", 100, 2000)]).warnings, []);
    }

    #[test]
    fn a_folder_that_was_not_read() {
        let files = [("v1/a.mp4", 100, 1000), ("v2/a.mp4", 100, 2000), ("v1/locked/!", 0, 0)];
        assert_eq!(doubt(&files), Warning::Unread { of: "v1".into() });
    }

    #[test]
    fn a_missing_number_is_only_said() {
        let g = group(&[("a_v1.mp4", 100, 1000), ("a_v2.mp4", 100, 2000), ("a_v4.mp4", 100, 4000)]);
        assert_eq!(g.warnings, [Warning::Missing { numbers: vec![3] }]);
        assert!(!g.is_doubtful());
        assert_eq!(labels(g.to_mark(2)), ["v1"]);
        assert_eq!(group(&[("a_v1.mp4", 100, 1000), ("a_v2026.mp4", 100, 2000)]).warnings, [], "no list of two thousand numbers");
    }

    #[test]
    fn what_programs_keep_is_left_alone() {
        let l = List::new(&[
            ("Windows/v3.0/a.dll", 9, 1000), ("Windows/v3.5/a.dll", 9, 2000), ("Users/me/AppData/x_v1.dat", 9, 1000), ("Users/me/AppData/x_v2.dat", 9, 2000),
            ("web/node_modules/api/v1/a.js", 9, 1000), ("web/node_modules/api/v2/a.js", 9, 2000),
            (".tool/history/8f2@v1", 9, 1000), (".tool/history/8f2@v2", 9, 2000), ("plugin/version_30_x.py", 9, 1000), ("plugin/version_31_x.py", 9, 2000),
            ("api/V2/a.cpp", 9, 1000), ("api/V2/notes.txt", 9, 1000), ("api/V2/a.h", 9, 1000), ("api/V3/a.cpp", 9, 2000),
            ("Photos/Windows/house_v1.jpg", 9, 1000), ("Photos/Windows/house_v2.jpg", 9, 2000),
        ]);
        assert_eq!(l.groups().iter().map(|g| g.title.as_str()).collect::<Vec<_>>(), ["house_v#.jpg"]);
    }
}
