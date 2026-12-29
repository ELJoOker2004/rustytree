//! The walk on real folders made for the test.

use std::fs;
use std::path::{Path, PathBuf};

use rustytree_scan::map::{self, Look, Rect, What};
use rustytree_scan::{Filter, Method, Metric, Options, Scan, State, Tree, stats, Total};

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let p = std::env::temp_dir().join(format!("rustytree-test-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
    fn file(&self, name: &str, len: usize) -> PathBuf {
        let p = self.0.join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, vec![b'x'; len]).unwrap();
        p
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn scan(p: &Path) -> std::sync::Arc<Tree> {
    Scan::start(p, Options::default()).wait().unwrap().0
}

fn id(t: &Tree, rel: &str) -> u32 {
    t.find(&t.root().join(rel)).unwrap_or_else(|| panic!("{rel} is not in the tree"))
}

#[test]
fn totals_are_what_lies_below() {
    let d = Temp::new("totals");
    d.file("a.txt", 1000);
    d.file("one/b.bin", 5000);
    d.file("one/deep/c.mp4", 70_000);
    d.file("Zażółć 🦀/plik.txt", 10);
    fs::create_dir_all(d.0.join("empty")).unwrap();
    let t = scan(&d.0);
    let all = t.totals();
    let r = all.root();
    assert_eq!((r.size, r.files, r.dirs, r.unread, r.waiting), (76_010, 4, 4, 0, 0));
    let one = t.total(id(&t, "one"), &all);
    assert_eq!((one.size, one.files, one.dirs), (75_000, 2, 1));
    assert!(r.alloc >= 70_000 && r.mtime > 1_700_000_000);
    let crab = id(&t, "Zażółć 🦀/plik.txt");
    assert_eq!(t.path(crab), d.0.join("Zażółć 🦀").join("plik.txt"));
    assert_eq!(fs::metadata(t.path(crab)).unwrap().len(), 10);
    assert_eq!(t.state(id(&t, "empty")), Some(State::Listed));
    assert!(t.children(id(&t, "empty")).is_empty() && t.children(crab).is_empty());

    let big = stats::largest(&t, &t.totals(), 0, 2, Metric::Size);
    assert_eq!(big.iter().map(|b| (t.name(b.0).into_owned(), b.1)).collect::<Vec<_>>(), [("c.mp4".into(), 70_000), ("b.bin".into(), 5000)]);
    let ext = stats::extensions(&t, &t.totals(), 0);
    assert_eq!((ext[0].0.as_str(), ext[2].0.as_str(), ext[2].2.files, ext[2].2.size), ("mp4", "txt", 2, 1010));
}

#[test]
fn a_file_with_several_names_counts_once_at_the_smallest_path() {
    let d = Temp::new("links");
    let real = d.file("m/real.bin", 40_000);
    fs::create_dir_all(d.0.join("a")).unwrap();
    fs::create_dir_all(d.0.join("z")).unwrap();
    fs::hard_link(&real, d.0.join("a/second.bin")).unwrap();
    fs::hard_link(&real, d.0.join("z/third.bin")).unwrap();
    // changed through one name: the listing of the other folders keeps the old size
    fs::OpenOptions::new().append(true).open(&real).and_then(|mut f| std::io::Write::write_all(&mut f, &[1; 2000])).unwrap();
    for _ in 0..5 {
        let t = scan(&d.0);
        let all = t.totals();
        assert_eq!((all.root().size, all.root().files), (42_000, 1));
        assert_eq!(t.total(id(&t, "a"), &all).size, 42_000);
        assert_eq!(t.total(id(&t, "z"), &all).size, 0);
        assert_eq!((t.total(id(&t, "a"), &all).largest, t.total(id(&t, "m"), &all).largest, all.root().largest), (42_000, 0, 42_000));
        assert!(t.is_extra_name(id(&t, "m/real.bin")) && !t.is_extra_name(id(&t, "a/second.bin")));
    }
}

#[test]
fn a_junction_is_shown_and_not_followed() {
    let d = Temp::new("junction");
    d.file("real/big.bin", 9000);
    let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(d.0.join("loop")).arg(&d.0).output().unwrap();
    assert!(made.status.success(), "{made:?}");
    let t = scan(&d.0);
    let r = t.totals().root();
    assert_eq!((r.size, r.files, r.dirs), (9000, 1, 1));
    let j = id(&t, "loop");
    assert!(t.is_link(j) && !t.is_dir(j) && t.children(j).is_empty());
    // (the link itself, before the folder is removed with what is in it)
    fs::remove_dir(d.0.join("loop")).unwrap();
}

#[test]
fn a_folder_without_access_is_counted() {
    let d = Temp::new("denied");
    d.file("open/a", 100);
    d.file("shut/b", 100);
    let shut = d.0.join("shut");
    let acl = |args: &[&str]| assert!(std::process::Command::new("icacls").arg(&shut).args(args).output().unwrap().status.success());
    acl(&["/deny", "*S-1-1-0:(RD)"]);
    let t = scan(&d.0);
    acl(&["/remove:d", "*S-1-1-0"]);
    assert_eq!((t.totals().root().size, t.totals().root().unread), (100, 1));
    assert_eq!(t.state(id(&t, "shut")), Some(State::Denied));
}

#[test]
fn a_missing_folder_is_an_error_and_a_stopped_scan_says_so() {
    assert!(Scan::start(r"C:\there\is\no\such\folder", Options::default()).wait().is_err());
    let d = Temp::new("stop");
    (0..300).for_each(|i| _ = d.file(&format!("d{i}/e/f.txt"), 10));
    let s = Scan::start(&d.0, Options { threads: Some(1), ..Default::default() });
    s.cancel();
    let (t, o) = s.wait().unwrap();
    assert!(o.cancelled);
    let r = t.totals().root();
    assert!(r.waiting > 0 && r.files <= 300, "{r:?}");
}

#[test]
fn the_tree_can_be_read_while_it_grows() {
    let d = Temp::new("live");
    (0..400).for_each(|i| _ = d.file(&format!("d{}/e{i}/f.txt", i % 20), 100));
    let s = Scan::start(&d.0, Options::default());
    let mut last = 0;
    while !s.is_done() {
        let all = s.tree.totals();
        let r = all.root();
        assert!(r.size >= last && r.size <= 40_000, "{} after {last}", r.size);
        last = r.size;
        map::layout(&s.tree, &all, 0, Rect::new(0., 0., 800., 600.), Metric::Size, &Look::default());
    }
    assert_eq!(s.wait().unwrap().0.totals().root().size, 40_000);
}

#[test]
fn the_file_table_falls_back_to_the_walk() {
    let d = Temp::new("auto");
    d.file("a", 10);
    // (without administrator rights the table cannot be opened; with them it can, and both must say the same)
    let (t, o) = Scan::start(&d.0, Options { method: Method::Auto, ..Default::default() }).wait().unwrap();
    assert_ne!(o.table.is_some(), o.fell_back.is_some());
    assert_eq!(t.totals().root().size, 10);
}

#[test]
fn the_map_draws_what_can_be_seen() {
    let d = Temp::new("map");
    d.file("big/deep/deeper/film.mp4", 600_000);
    d.file("big/deep/other.bin", 200_000);
    d.file("side.bin", 100_000);
    (0..500).for_each(|i| _ = d.file(&format!("dust/{i}"), 1 + i % 3));
    let t = scan(&d.0);
    let all = t.totals();
    let area = Rect::new(0., 0., 800., 500.);
    let tiles = map::layout(&t, &all, 0, area, Metric::Size, &Look::default());
    let of = |rel: &str| tiles.iter().find(|x| x.node == id(&t, rel) && !matches!(x.what, What::Rest { .. })).unwrap_or_else(|| panic!("{rel}"));
    assert_eq!((of("big").depth, of("big/deep").depth, of("big/deep/deeper/film.mp4").depth), (1, 2, 4));
    assert_eq!(of("big").what, What::Folder { header: true });
    // every tile lies in its folder's
    for x in &tiles {
        let up = if matches!(x.what, What::Rest { .. }) { Some(x.node) } else { t.parent(x.node) };
        if let Some(p) = up.filter(|&p| p != 0) {
            let p = tiles.iter().find(|q| q.node == p && matches!(q.what, What::Folder { .. })).unwrap().rect;
            assert!(x.rect.x >= p.x && x.rect.y >= p.y && x.rect.x + x.rect.w <= p.x + p.w + 0.01 && x.rect.y + x.rect.h <= p.y + p.h + 0.01);
        }
    }
    // the dust is one tile, not five hundred
    assert!(tiles.len() < 12, "{}", tiles.len());
    let film = of("big/deep/deeper/film.mp4").rect;
    assert_eq!(map::hit(&tiles, film.x + 5., film.y + 5.).unwrap().node, id(&t, "big/deep/deeper/film.mp4"));
    assert!(map::hit(&tiles, -1., 0.).is_none());
    // the files alone, largest first, the dust again one tile and the last
    let files = map::layout_files(&t, &all, 0, area, Metric::Size, &Look::default());
    let names: Vec<_> = files.iter().map(|x| (t.name(x.node).into_owned(), x.what)).collect();
    assert_eq!(names[..3].iter().map(|n| n.0.as_str()).collect::<Vec<_>>(), ["film.mp4", "other.bin", "side.bin"]);
    assert!(names[3..].iter().all(|n| matches!(n.1, What::Rest { entries: 500, .. })) && names.len() <= 4);
    // each knows how deep it lies, also below a folder shown alone
    assert_eq!(files[..3].iter().map(|x| x.depth).collect::<Vec<_>>(), [4, 3, 1]);
    let below = map::layout_files(&t, &all, id(&t, "big/deep"), area, Metric::Size, &Look::default());
    assert_eq!(below.iter().map(|x| x.depth).collect::<Vec<_>>(), [2, 1]);
    // on every screen the edges lie on whole pixels, and between two tiles there is always a line
    for (scale, gaps) in [(1., 0.25), (1., 0.5), (1.25, 0.5), (1.5, 0.5), (1.75, 1.), (2., 0.25)] {
        let look = Look { gaps, pixel: 1. / scale, ..Default::default() };
        for tiles in [map::layout(&t, &all, 0, area, Metric::Size, &look), map::layout_files(&t, &all, 0, area, Metric::Size, &look)] {
            let edges: Vec<_> = tiles.iter().map(|x| [x.rect.x, x.rect.y, x.rect.x + x.rect.w, x.rect.y + x.rect.h].map(|v| v * scale)).collect();
            assert!(edges.iter().flatten().all(|v| (v - v.round()).abs() < 0.01), "{scale} {gaps} {edges:?}");
            for (i, a) in edges.iter().enumerate() {
                for (b, _) in edges[i + 1..].iter().zip(&tiles[i + 1..]).filter(|(_, x)| !matches!(tiles[i].what, What::Folder { .. }) && !matches!(x.what, What::Folder { .. })) {
                    let apart = (b[0] - a[2]).max(a[0] - b[2]).max(b[1] - a[3]).max(a[1] - b[3]);
                    assert!(apart > 0.99, "{scale} {gaps}: {a:?} {b:?}");
                }
            }
        }
    }
    // by number of files the dust is nearly everything
    let by_files = map::layout(&t, &all, 0, area, Metric::Files, &Look::default());
    assert!(by_files[0].node == id(&t, "dust") && by_files[0].rect.area() > area.area() * 0.9);
}

#[test]
fn many_small_files_are_one_tile_that_opens() {
    let d = Temp::new("small");
    (0..4).for_each(|i| _ = d.file(&format!("big{i}.bin"), 100_000));
    (0..300).for_each(|i| _ = d.file(&format!("small{i}"), 200 + i));
    d.file("folder/in.bin", 20_000);
    d.file("folder/two.bin", 200);
    let t = scan(&d.0);
    let all = t.totals();
    let area = Rect::new(0., 0., 800., 500.);
    let lay = |join: f32| map::layout(&t, &all, 0, area, Metric::Size, &Look { join, ..Default::default() });
    let rest = |tiles: &[map::Tile]| tiles.iter().filter_map(|x| match x.what { What::Rest { entries, weight, largest, loose } => Some((entries, weight, t.name(largest).into_owned(), loose, x.rect)), _ => None }).collect::<Vec<_>>();
    // one by one, as far as they are seen
    assert!(rest(&lay(0.)).is_empty() && lay(0.).len() > 300);
    // too small for the pointer: one tile, and the large ones and the folder stay
    let tiles = lay(24.);
    let one = rest(&tiles);
    assert_eq!((one.len(), one[0].0, one[0].1, one[0].2.as_str(), tiles.iter().filter(|x| x.depth == 1).count()), (1, 300, (200..500).sum(), "small299", 6));
    assert!((one[0].4.area() / area.area() - one[0].1 as f32 / all.root().size as f32).abs() < 0.02);
    // alone on the map they are told apart again, and nothing else is there
    let alone = map::layout_loose(&t, &all, 0, one[0].3, area, Metric::Size, &Look { join: 24., ..Default::default() });
    assert!(alone.len() == 300 && rest(&alone).is_empty() && alone.iter().all(|x| t.name(x.node).starts_with("small") && x.depth == 1));
    // all files of a folder: the four large ones with them, also the two inside the folder when it is open
    let all_in_one = rest(&lay(f32::INFINITY));
    assert_eq!((all_in_one[0].0, all_in_one[0].2.as_str()), (304, "big3.bin"));
    let alone = map::layout_loose(&t, &all, 0, all_in_one[0].3, area, Metric::Size, &Look::default());
    assert_eq!(alone.iter().filter(|x| t.name(x.node).starts_with("big")).count(), 4);
    // on a map that is larger more of them are large enough
    let large = map::layout(&t, &all, 0, Rect::new(0., 0., 3200., 2000.), Metric::Size, &Look { join: 24., ..Default::default() });
    assert!(rest(&large).first().is_none_or(|r| r.0 < 300) && large.len() > 100, "{}", large.len());
}

#[test]
fn what_was_deleted_leaves_the_numbers() {
    let d = Temp::new("gone");
    d.file("a/one.bin", 5000);
    d.file("a/b/two.bin", 300);
    d.file("a/b/three.bin", 20);
    d.file("four.bin", 1);
    let t = scan(&d.0);
    t.forget(id(&t, "a/one.bin"));
    let all = t.totals();
    let a = t.total(id(&t, "a"), &all);
    assert_eq!((a.size, a.files, a.dirs, a.largest), (320, 2, 1, 300));
    assert_eq!(t.total(id(&t, "a/one.bin"), &all), Total::default());
    let b = id(&t, "a/b");
    t.forget(b);
    t.forget(b);
    let all = t.totals();
    assert_eq!((all.root().size, all.root().files, all.root().dirs), (1, 1, 1));
    assert_eq!(stats::largest(&t, &t.totals(), 0, 9, Metric::Size).len(), 1);
}

/// A sparse file, such as a virtual disk, is long and may hold next to nothing: the size on disk says what it really takes.
#[test]
fn a_sparse_file_takes_on_the_disk_what_it_holds() {
    const LEN: u64 = 1 << 30;
    let d = Temp::new("sparse");
    let p = d.file("disk.vhdx", 0);
    let ok = std::process::Command::new("fsutil").args(["sparse", "setflag"]).arg(&p).output().is_ok_and(|o| o.status.success());
    // (set_len moves the end of the file and writes nothing. Without the flag NTFS would set the whole length aside, so no flag, no try.)
    if !ok {
        return eprintln!("no sparse files here, nothing tried");
    }
    fs::File::options().write(true).open(&p).unwrap().set_len(LEN).unwrap();
    d.file("plain.bin", 100_000);
    let t = scan(&d.0);
    let all = t.total(0, &t.totals());
    assert_eq!(all.size, LEN + 100_000);
    assert!((100_000..1 << 20).contains(&all.alloc), "{} bytes on the disk", all.alloc);
}

/// With a filter every number, list and tile is about the files that pass, and what it hides is counted before a folder goes.
#[test]
fn a_filter_shows_only_what_passes() {
    let d = Temp::new("filter");
    d.file("holidays/a.mp4", 5000);
    d.file("holidays/b.jpg", 300);
    d.file("holidays/deep/c.jpg", 200);
    d.file("work/film.mp4", 1000);
    d.file("work/old copy/film.mp4", 900);
    d.file("work/notes.txt", 40);
    d.file("top.mp4", 7);
    fs::hard_link(d.0.join("top.mp4"), d.0.join("work/top too.mp4")).unwrap();
    let t = scan(&d.0);
    let none = |_, _, _| None;
    let of = |text: &str| t.totals_of(&Filter::parse(text, &none));
    let r = |text: &str| { let r = of(text).root(); (r.files, r.size, r.dirs, r.largest) };
    let all = t.totals().root();
    assert_eq!((all.files, all.size, all.dirs), (7, 7447, 4));
    assert_eq!(r(""), (7, 7447, 4, 5000), "an empty filter changes nothing");
    assert_eq!(r("ext:mp4"), (4, 6907, 3, 5000));
    assert_eq!(r("holidays"), (3, 5500, 2, 5000), "a folder's name takes what is in it");
    assert_eq!(r("holidays ext:jpg"), (2, 500, 2, 300));
    assert_eq!(r("ext:mp4 -copy size:>900"), (2, 6000, 2, 5000));
    assert_eq!(r("nowhere"), (0, 0, 0, 0));

    let mp4 = of("ext:mp4");
    let one = |rel: &str| t.total(id(&t, rel), &mp4);
    assert_eq!((one("holidays").size, one("holidays").files, one("holidays/b.jpg").size, one("holidays/deep").size), (5000, 1, 0, 0));
    let shown = |rel: &str| mp4.shows(&t, id(&t, rel));
    assert!(shown("holidays") && shown("holidays/a.mp4") && shown("work/old copy") && !shown("holidays/b.jpg") && !shown("holidays/deep") && !shown("work/notes.txt"));
    let big = stats::largest(&t, &mp4, 0, 9, Metric::Size);
    assert_eq!(big.iter().map(|b| b.1).collect::<Vec<_>>(), [5000, 1000, 900, 7]);
    let ext = stats::extensions(&t, &mp4, 0);
    assert_eq!(ext.iter().map(|e| (&*e.0, e.2.files, e.2.size)).collect::<Vec<_>>(), [("mp4", 4, 6907)]);
    let tiles = map::layout(&t, &mp4, 0, Rect::new(0., 0., 800., 600.), Metric::Size, &Look::default());
    assert!(tiles.iter().all(|x| shown_tile(&t, &mp4, x.node)) && tiles.iter().any(|x| x.node == id(&t, "holidays/a.mp4")));

    assert_eq!(t.hidden_in(id(&t, "holidays"), &mp4), (2, 500));
    assert_eq!(t.hidden_in(id(&t, "work/old copy"), &mp4), (0, 0));
    assert_eq!(t.hidden_in(0, &t.totals()), (0, 0));
    // what is deleted is not shown again
    t.forget(id(&t, "holidays/a.mp4"));
    let after = of("ext:mp4");
    assert_eq!((after.root().size, after.shows(&t, id(&t, "holidays")), t.hidden_in(id(&t, "holidays"), &after)), (1907, false, (2, 500)));
}

fn shown_tile(t: &Tree, totals: &rustytree_scan::Totals, node: u32) -> bool {
    totals.shows(t, node)
}
