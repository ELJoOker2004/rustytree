//! Numbered files shown as one, on real folders made for the test.

use std::fs;
use std::path::PathBuf;

use rustytree_scan::map::{self, Look, Rect, What};
use rustytree_scan::piles::Numbered;
use rustytree_scan::{Filter, Metric, Options, Scan, Tree, stats};

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Two sets with a gap in the second, camera photos, and other files.
fn made(tag: &str) -> (Temp, std::sync::Arc<Tree>) {
    let d = Temp(std::env::temp_dir().join(format!("rustytree-piles-{tag}-{}", std::process::id())));
    let mut files: Vec<(String, usize)> = (1..=20).map(|n| (format!("film/storm_{n:04}.jpg"), 100)).collect();
    files.extend((1..=10).filter(|n| *n != 4).map(|n| (format!("film/deep/sea.{n:03}.png"), 1000)));
    files.extend((1..=5).map(|n| (format!("photos/IMG_{n:04}.JPG"), 300)));
    files.extend([("film/notes.txt".to_string(), 50), ("film/storm_final.jpg".into(), 70)]);
    for (name, size) in files {
        let p = d.0.join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, vec![b'x'; size]).unwrap();
    }
    let t = Scan::start(&d.0, Options::default()).wait().unwrap().0;
    (d, t)
}

fn id(t: &Tree, rel: &str) -> u32 {
    t.find(&t.root().join(rel)).unwrap_or_else(|| panic!("{rel} is not in the tree"))
}

#[test]
fn numbered_files_are_one_tile_and_one_line() {
    let (_d, t) = made("one");
    let (mut n, mut all) = (Numbered::default(), t.totals());
    n.read(&t);
    n.read(&t);
    let (root, film) = (all.root(), t.total(id(&t, "film"), &all));
    all.show_as_one(n.piles(&t, &all));
    assert_eq!((all.root(), t.total(id(&t, "film"), &all)), (root, film), "the sums stay as they are");

    let mut list: Vec<_> = all.piles().list().iter().map(|p| (p.name.as_str(), p.files.len(), p.total.size, p.total.files, p.missing)).collect();
    list.sort();
    assert_eq!(list, [("sea.[001–010].png", 9, 9000, 9, 1), ("storm_[0001–0020].jpg", 20, 2000, 20, 0)], "photos are no set, and nothing is read twice");
    let (first, second) = (id(&t, "film/storm_0001.jpg"), id(&t, "film/storm_0002.jpg"));
    assert!(all.pile(first).is_some() && !all.piles().hides(first) && all.pile(second).is_none() && all.piles().hides(second));

    let big = stats::largest(&t, &all, 0, 100, Metric::Size);
    assert_eq!(big.iter().take(3).map(|b| b.1).collect::<Vec<_>>(), [9000, 2000, 300]);
    assert_eq!((big[1].0, big.len()), (first, 2 + 5 + 2));
    assert_eq!(big.iter().map(|b| b.1).sum::<u64>(), root.size);

    let area = Rect::new(0., 0., 900., 700.);
    for tiles in [map::layout(&t, &all, 0, area, Metric::Size, &Look::default()), map::layout_files(&t, &all, 0, area, Metric::Size, &Look::default())] {
        let leaves: Vec<u32> = tiles.iter().filter(|x| x.what == What::Leaf).map(|x| x.node).collect();
        assert!(leaves.contains(&first) && leaves.iter().all(|&l| !all.piles().hides(l)), "{leaves:?}");
        let area = |n: u32| tiles.iter().find(|x| x.node == n && x.what == What::Leaf).unwrap().rect.area();
        assert!(area(first) > 4. * area(id(&t, "photos/IMG_0001.JPG")));
    }
    // by the number of files a pile weighs all of its own
    let by_files = map::layout(&t, &all, 0, area, Metric::Files, &Look::default());
    let area = |n: u32| by_files.iter().find(|x| x.node == n && x.what == What::Leaf).unwrap().rect.area();
    assert!(area(first) > 10. * area(id(&t, "film/notes.txt")));
}

#[test]
fn what_is_hidden_or_deleted_leaves_the_pile() {
    let (_d, t) = made("less");
    let mut n = Numbered::default();
    n.read(&t);
    let with = |text: &str| {
        let mut all = t.totals_of(&Filter::parse(text, &|_, _, _| None));
        all.show_as_one(n.piles(&t, &all));
        all.piles().list().iter().map(|p| (p.name.clone(), p.files.len(), p.missing)).collect::<Vec<_>>()
    };
    let storm = "storm_[0001–0020].jpg".to_string();
    // a filter hides some of them: they are not missing
    assert_eq!(with("storm_000"), [(storm.clone(), 9, 0)]);
    assert_eq!(with("storm_0007"), [], "one file is a file");
    assert_eq!(with("ext:txt"), []);
    // deleted ones are
    t.forget(id(&t, "film/storm_0003.jpg"));
    t.forget(id(&t, "film/storm_0001.jpg"));
    assert_eq!(with("ext:jpg"), [("storm_[0002–0020].jpg".to_string(), 18, 1)]);
    t.forget(id(&t, "film"));
    assert_eq!(with(""), []);
}
