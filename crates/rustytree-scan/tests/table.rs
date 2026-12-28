//! The file table's reader on volumes made by hand.

use std::io::Cursor;

use rustytree_scan::synth::{CLUSTER, Rec, like_a_drive, reference, write_volume};
use rustytree_scan::{Metric, Tree, mft};

const T: u64 = 133_000_000_000_000_000;

fn volume(total: u64, fragments: &[(u64, u64)], listed: bool, rec: impl FnMut(u64) -> Option<Vec<u8>>) -> Vec<u8> {
    let mut c = Cursor::new(Vec::new());
    write_volume(&mut c, total, fragments, listed, rec).unwrap();
    c.into_inner()
}

fn root(n: u64) -> Option<Vec<u8>> {
    (n == 5).then(|| Rec::new(5, true, 0).standard(T, 6).name(reference(5, 5), ".", 3).done())
}

fn get(t: &Tree, path: &str) -> u32 {
    t.find(&t.root().join(path)).unwrap_or_else(|| panic!("{path} is not in the tree"))
}

#[test]
fn every_kind_of_record_is_read() {
    let top = reference(5, 5);
    let vol = volume(64, &[(4, 16)], false, |n| {
        let file = |seq| Rec::new(seq, false, 0).standard(T, 0x20);
        Some(match n {
            30 => Rec::new(3, true, 0).standard(T, 0x10).name(top, "FOLDER~1", 2).name(top, "Folder z nazwą", 1).done(),
            // inside its record: 100 bytes take 104
            31 => file(1).name(reference(30, 3), "small.txt", 3).resident(0x80, "", &[1; 100]).resident(0x80, "Zone.Identifier", &[2; 50]).done(),
            32 => file(1).name(reference(30, 3), "plain.bin", 3).stream(0x80, "", 0, 10_000, 12_288, None, &[(900, 3)]).done(),
            // sparse: the clusters in use count
            33 => file(1).name(top, "sparse.vhd", 3).stream(0x80, "", 0, 1 << 30, 1 << 30, Some(65_536), &[(950, 16)]).done(),
            // packed by CompactOS: the unnamed stream is a hole, the bytes are in the named one
            34 => file(1).name(top, "packed.dll", 3).stream(0x80, "", 0, 1_000_000, 1_003_520, Some(0), &[]).stream(0x80, "WofCompressedData", 0, 390_000, 393_216, None, &[(970, 96)]).done(),
            // two names in two folders
            35 => file(1).name(reference(30, 3), "one.iso", 3).name(top, "Another name.iso", 3).stream(0x80, "", 0, 5000, 8192, None, &[(980, 2)]).done(),
            // a junction
            36 => Rec::new(1, true, 0).standard(T, 0x410).name(top, "Junction", 3).resident(0xC0, "", &0xA000_0003u32.to_le_bytes()).done(),
            // its name and size are in another record; the one of an older file in the same place does not count
            37 => file(4).done(),
            38 => Rec::new(1, false, reference(37, 4)).name(top, "scattered.db", 1).stream(0x80, "", 0, 70_000, 73_728, None, &[(990, 18)]).done(),
            39 => Rec::new(1, false, reference(37, 3)).name(top, "old.db", 1).stream(0x80, "", 0, 5, 4096, None, &[(995, 1)]).done(),
            // its folder was deleted and the record used again
            40 => file(1).name(reference(30, 2), "orphan.txt", 3).resident(0x80, "", &[1; 10]).done(),
            // a further piece of a stream, no size of its own
            41 => file(1).name(top, "pieces.bin", 3).stream(0x80, "", 0, 20_000, 20_480, None, &[(1000, 5)]).done(),
            42 => Rec::new(1, false, reference(41, 1)).stream(0x80, "", 5, 999_999, 999_999, None, &[(1010, 5)]).done(),
            // torn: the second sector is from another moment
            43 => {
                let mut r = file(1).name(top, "torn.txt", 3).done();
                r[1022] ^= 0xFF;
                r
            }
            // a cloud file, all of it elsewhere
            44 => Rec::new(1, false, 0).standard(T, 0x40_0420).name(top, "cloud.docx", 3).stream(0x80, "", 0, 7000, 8192, Some(0), &[]).resident(0xC0, "", &0x9000_701Au32.to_le_bytes()).done(),
            n => return root(n),
        })
    });
    let (t, s) = mft::scan_image(&vol[..], &[], 4).unwrap();
    let all = t.totals();
    let of = |p: &str| { let x = t.total(get(&t, p), &all); (x.size, x.alloc) };
    assert_eq!(of("Folder z nazwą/small.txt"), (100, 104));
    assert_eq!(of("Folder z nazwą/plain.bin"), (10_000, 12_288));
    assert_eq!(of("sparse.vhd"), (1 << 30, 65_536));
    assert_eq!(of("packed.dll"), (1_000_000, 393_216));
    assert_eq!(of("scattered.db"), (70_000, 73_728));
    assert_eq!(of("pieces.bin"), (20_000, 20_480));
    assert_eq!(of("cloud.docx"), (7000, 0));
    assert!(t.is_cloud(get(&t, "cloud.docx")) && !t.is_link(get(&t, "cloud.docx")));
    // "Another name.iso" is the smallest path
    assert_eq!((of("Another name.iso"), of("Folder z nazwą/one.iso")), ((5000, 8192), (0, 0)));
    assert!(t.is_extra_name(get(&t, "Folder z nazwą/one.iso")));
    assert!(t.is_link(get(&t, "Junction")));
    for gone in ["FOLDER~1", "old.db", "orphan.txt", "torn.txt", "$MFT"] {
        assert!(t.find(&t.root().join(gone)).is_none(), "{gone}");
    }
    let r = all.root();
    assert_eq!((r.files, r.dirs, r.size), (9 - 1, 1, 100 + 10_000 + (1 << 30) + 1_000_000 + 5000 + 70_000 + 20_000 + 7000));
    assert_eq!((s.torn, s.orphans, r.mtime), (1, 1, (T / 10_000_000 - 11_644_473_600) as u32));
    assert_eq!(s.system, 64 * 1024);
    // one folder of the volume, found without regard to case
    let (t, _) = mft::scan_image(&vol[..], &["folder Z NAZWĄ".into()], 2).unwrap();
    assert_eq!((t.totals().root().files, t.totals().root().size), (3, 15_100));
    assert!(mft::scan_image(&vol[..], &["no such".into()], 2).is_err());
}

/// The drive read with one thread, straight from the records: what the reader must say.
fn by_hand(total: u64) -> (u32, u32) {
    let (mut files, mut dirs) = (0, 0);
    (28..total).filter_map(like_a_drive).for_each(|r| if r[0x16] & 2 != 0 { dirs += 1 } else { files += 1 });
    (files, dirs)
}

#[test]
fn a_table_in_pieces_is_read_whole() {
    const N: u64 = 30_000;
    let (files, dirs) = by_hand(N);
    let whole = volume(N, &[(4, 0)], false, like_a_drive);
    let mut same = None;
    // in one piece; in three, out of order on the disk; in four, all but the first named only by an attribute list
    for vol in [whole.clone(), volume(N, &[(6000, 700), (4, 900), (9000, 0)], false, like_a_drive), volume(N, &[(6000, 700), (4, 900), (1000, 64), (9000, 0)], true, like_a_drive)] {
        for threads in [1, 7] {
            let (t, s) = mft::scan_image(&vol[..], &[], threads).unwrap();
            let r = t.totals().root();
            assert_eq!((r.files, r.dirs, s.records, s.orphans, s.torn, r.waiting), (files, dirs, N, 0, 0, 0), "{threads} threads, {s:?}, {r:?}");
            // which name of a file counts does not depend on the threads
            let big: Vec<_> = rustytree_scan::stats::largest(&t, &t.totals(), 0, 200, Metric::Size).iter().map(|b| t.path(b.0)).collect();
            let sizes = (r.size, r.alloc, {let mut p = big; p.sort(); p.truncate(20); p.len()});
            assert_eq!(*same.get_or_insert(sizes), sizes);
        }
    }
    // a table whose rest cannot be found is refused, not shown in part
    let cut = &whole[..whole.len() / 2];
    assert!(mft::scan_image(cut, &[], 2).is_err());
    assert!(mft::scan_image(&vec![0u8; 8192][..], &[], 2).is_err(), "not NTFS");
}

#[test]
fn free_parts_of_the_table_are_not_read() {
    const N: u64 = 40_000;
    // used records only at both ends
    let vol = volume(N, &[(4, 0)], false, |n| if (100..39_000).contains(&n) { None } else { root(n).or_else(|| {
        (n >= 30).then(|| Rec::new(1, false, 0).standard(T, 0x20).name(reference(5, 5), &format!("f{n}.txt"), 1).resident(0x80, "", &[1; 8]).done())
    }) });
    let (t, s) = mft::scan_image(&vol[..], &[], 4).unwrap();
    assert_eq!(t.totals().root().files, 70 + 1000);
    assert!(s.skipped_bytes > 30 << 20 && s.read_bytes < 8 << 20, "{s:?}");
    assert_eq!(s.read_bytes + s.skipped_bytes, (N * 1024).next_multiple_of(CLUSTER));
}

#[test]
fn a_damaged_table_never_panics() {
    let good = volume(3000, &[(4, 0)], false, like_a_drive);
    let mut x = 0x1234_5678_9ABC_DEF1u64;
    for _ in 0..60 {
        let mut v = good.clone();
        for _ in 0..400 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let at = (x as usize) % v.len();
            v[at] = (x >> 56) as u8;
        }
        if let Ok((t, _)) = mft::scan_image(&v[..], &[], 4) {
            assert!(t.totals().root().files < 3100);
        }
    }
}

/// A drive whose sectors have 4096 bytes: NTFS still marks its records every 512.
#[test]
fn a_drive_with_large_sectors_is_read() {
    const N: u64 = 3000;
    let mut vol = volume(N, &[(4, 0)], false, like_a_drive);
    vol[0x0B..0x0D].copy_from_slice(&4096u16.to_le_bytes());
    vol[0x0D] = 1;
    let b = mft::Boot::parse(&vol).unwrap();
    assert_eq!((b.sector, b.cluster, b.record), (4096, 4096, 1024));
    let (t, s) = mft::scan_image(&vol[..], &[], 2).unwrap();
    let r = t.totals().root();
    assert_eq!(((r.files, r.dirs), s.torn), (by_hand(N), 0));

    // and the record of 4096 bytes such a drive is formatted with: eight marks
    let mut rec = vec![0u8; 4096];
    rec[4] = 0x30;
    rec[6] = 9;
    (rec[0x30], rec[0x31]) = (0x0B, 0x0A);
    for i in 1..=8usize {
        rec[0x30 + i * 2] = i as u8;
        rec[i * 512 - 2..i * 512].copy_from_slice(&[0x0B, 0x0A]);
    }
    let mut torn = rec.clone();
    assert!(mft::fixup(&mut rec));
    assert!((1..=8usize).all(|i| rec[i * 512 - 2..i * 512] == [i as u8, 0]));
    torn[5 * 512 - 1] ^= 1;
    assert!(!mft::fixup(&mut torn));
}

/// A damaged list of used records may name any length: it is left out, not asked for as memory.
#[test]
fn a_bitmap_of_an_impossible_length_is_left_out() {
    const N: u64 = 3000;
    let mut vol = volume(N, &[(4, 0)], false, like_a_drive);
    let run = [&[0x44u8, 1, 0, 0, 0][..], &754u32.to_le_bytes()].concat();
    let at = vol[16384..17408].windows(run.len()).position(|w| w == run).expect("the bitmap's run") + 16384;
    vol[at + 1..at + 5].copy_from_slice(&0x7FFF_FFFFu32.to_le_bytes());
    let (t, s) = mft::scan_image(&vol[..], &[], 2).unwrap();
    let r = t.totals().root();
    assert_eq!(((r.files, r.dirs), s.skipped_bytes), (by_hand(N), 0));
    // the same of the table itself: nothing can be shown
    let run = [&[0x44u8][..], &750u32.to_le_bytes(), &4u32.to_le_bytes()].concat();
    let at = vol[16384..17408].windows(run.len()).position(|w| w == run).expect("the table's run") + 16384;
    vol[at + 1..at + 5].copy_from_slice(&0x7FFF_FFFFu32.to_le_bytes());
    vol[0x28..0x30].copy_from_slice(&100_000u64.to_le_bytes());
    assert!(mft::scan_image(&vol[..], &[], 2).is_err());
}
