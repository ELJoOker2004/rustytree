//! Made-up NTFS volumes, for the tests and for measuring the file table's reader without administrator rights. Only what the reader
//! looks at is there: a boot sector and a file table, in as many fragments as asked for.

use std::io::{self, Seek, SeekFrom, Write};

pub const RECORD: usize = 1024;
pub const CLUSTER: u64 = 4096;
const SECTOR: usize = 512;

/// One record in the making.
pub struct Rec {
    b: Vec<u8>,
    at: usize,
}

impl Rec {
    /// `base`: the reference (number and sequence number) of the record this one extends; 0 for a file of its own.
    pub fn new(seq: u16, dir: bool, base: u64) -> Rec {
        let mut b = vec![0; RECORD];
        b[..4].copy_from_slice(b"FILE");
        put(&mut b, 4, &0x30u16.to_le_bytes());
        put(&mut b, 6, &3u16.to_le_bytes());
        put(&mut b, 0x10, &seq.to_le_bytes());
        put(&mut b, 0x14, &0x38u16.to_le_bytes());
        put(&mut b, 0x16, &(1 | (dir as u16) << 1).to_le_bytes());
        put(&mut b, 0x1C, &(RECORD as u32).to_le_bytes());
        put(&mut b, 0x20, &base.to_le_bytes());
        Rec { b, at: 0x38 }
    }

    fn attr(mut self, kind: u32, mut a: Vec<u8>) -> Rec {
        a.resize(a.len().next_multiple_of(8), 0);
        let len = a.len() as u32;
        put(&mut a, 0, &kind.to_le_bytes());
        put(&mut a, 4, &len.to_le_bytes());
        assert!(self.at + a.len() + 8 <= RECORD, "too much for one record");
        put(&mut self.b, self.at, &a);
        self.at += a.len();
        self
    }

    pub fn resident(self, kind: u32, name: &str, value: &[u8]) -> Rec {
        let units: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let off = (24 + units.len()).next_multiple_of(8);
        let mut a = vec![0; off];
        a[9] = (units.len() / 2) as u8;
        put(&mut a, 0x0A, &24u16.to_le_bytes());
        put(&mut a, 0x10, &(value.len() as u32).to_le_bytes());
        put(&mut a, 0x14, &(off as u16).to_le_bytes());
        put(&mut a, 24, &units);
        a.extend_from_slice(value);
        self.attr(kind, a)
    }

    pub fn standard(self, modified: u64, attrs: u32) -> Rec {
        let mut v = [0; 0x48];
        put(&mut v, 8, &modified.to_le_bytes());
        put(&mut v, 0x20, &attrs.to_le_bytes());
        self.resident(0x10, "", &v)
    }

    /// `kind`: 0 POSIX, 1 Win32, 2 DOS, 3 both.
    pub fn name(self, parent: u64, name: &str, kind: u8) -> Rec {
        let units: Vec<u16> = name.encode_utf16().collect();
        let mut v = vec![0; 0x42];
        put(&mut v, 0, &parent.to_le_bytes());
        (v[0x40], v[0x41]) = (units.len() as u8, kind);
        v.extend(units.iter().flat_map(|u| u.to_le_bytes()));
        self.resident(0x30, "", &v)
    }

    /// A stream outside the record. `packed`: the clusters in use, for a compressed or sparse one.
    pub fn stream(self, kind: u32, name: &str, vcn: u64, size: u64, alloc: u64, packed: Option<u64>, runs: &[(u64, u64)]) -> Rec {
        let units: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let head = if packed.is_some() { 0x48 } else { 0x40 };
        let off = (head + units.len()).next_multiple_of(8);
        let mut a = vec![0; off];
        (a[8], a[9]) = (1, (units.len() / 2) as u8);
        put(&mut a, 0x0A, &(head as u16).to_le_bytes());
        put(&mut a, 0x0C, &(if packed.is_some() { 0x8000u16 } else { 0 }).to_le_bytes());
        put(&mut a, 0x10, &vcn.to_le_bytes());
        put(&mut a, 0x20, &(off as u16).to_le_bytes());
        put(&mut a, 0x28, &alloc.to_le_bytes());
        put(&mut a, 0x30, &size.to_le_bytes());
        put(&mut a, 0x38, &size.to_le_bytes());
        if let Some(p) = packed {
            put(&mut a, 0x40, &p.to_le_bytes());
        }
        put(&mut a, head, &units);
        a.extend(encode(runs));
        self.attr(kind, a)
    }

    /// The record as it lies on the disk.
    pub fn done(mut self) -> Vec<u8> {
        put(&mut self.b, self.at, &u32::MAX.to_le_bytes());
        let used = (self.at + 8) as u32;
        put(&mut self.b, 0x18, &used.to_le_bytes());
        put(&mut self.b, 0x30, &[0x0B, 0x0A]);
        for i in 1..=2 {
            let end = i * SECTOR;
            let real = [self.b[end - 2], self.b[end - 1]];
            put(&mut self.b, 0x30 + i * 2, &real);
            put(&mut self.b, end - 2, &[0x0B, 0x0A]);
        }
        self.b
    }
}

fn put(b: &mut [u8], at: usize, v: &[u8]) {
    b[at..at + v.len()].copy_from_slice(v);
}

/// Runs (first cluster, clusters) as a run list with 4-byte numbers.
fn encode(runs: &[(u64, u64)]) -> Vec<u8> {
    let (mut out, mut last) = (Vec::new(), 0i64);
    for &(start, count) in runs {
        out.push(0x44);
        out.extend_from_slice(&(count as u32).to_le_bytes());
        out.extend_from_slice(&((start as i64 - last) as i32).to_le_bytes());
        last = start as i64;
    }
    out.push(0);
    out
}

/// A reference: record number and sequence number.
pub fn reference(n: u64, seq: u16) -> u64 {
    n | (seq as u64) << 48
}

/// Writes a volume whose table has `total` records in `fragments` (first cluster, clusters); the last is long enough for the rest.
/// `record(n)` makes record `n` (`None`: not used); 0 and, with more than one fragment and `listed`, 16 are made here: then the runs
/// after the first are named only by record 16, through an attribute list, as in a table with very many fragments.
pub fn write_volume(out: &mut (impl Write + Seek), total: u64, fragments: &[(u64, u64)], listed: bool, mut record: impl FnMut(u64) -> Option<Vec<u8>>) -> io::Result<()> {
    let size = total * RECORD as u64;
    let mut runs = fragments.to_vec();
    let before: u64 = runs[..runs.len() - 1].iter().map(|r| r.1).sum();
    if let Some(l) = runs.last_mut() {
        l.1 = size.div_ceil(CLUSTER) - before;
    }
    let clusters: u64 = runs.iter().map(|r| r.1).sum();
    let mut boot = vec![0u8; CLUSTER as usize];
    put(&mut boot, 3, b"NTFS    ");
    put(&mut boot, 0x0B, &(SECTOR as u16).to_le_bytes());
    boot[0x0D] = (CLUSTER as usize / SECTOR) as u8;
    put(&mut boot, 0x30, &runs[0].0.to_le_bytes());
    boot[0x40] = -10i8 as u8;
    out.seek(SeekFrom::Start(0))?;
    out.write_all(&boot)?;

    // the bitmap lies behind everything else
    let bits_at = runs.iter().map(|r| r.0 + r.1).max().unwrap_or(0);
    let mut bits = vec![0u8; (total.div_ceil(8)).next_multiple_of(CLUSTER) as usize];
    let (mut n, mut left) = (0u64, runs.iter());
    let mut block = Vec::with_capacity(4 << 20);
    while let Some(&(start, count)) = left.next() {
        out.seek(SeekFrom::Start(start * CLUSTER))?;
        for _ in 0..count * CLUSTER / RECORD as u64 {
            let split = listed && runs.len() > 1;
            let made = match n {
                0 => {
                    let r = Rec::new(1, false, 0).standard(0, 6);
                    let own = if split { &runs[..1] } else { &runs[..] };
                    // (the attribute list comes before the attributes it names)
                    let r = if split {
                        let entry = |kind: u32, vcn: u64, rec: u64| {
                            let mut e = [0u8; 0x20];
                            put(&mut e, 0, &kind.to_le_bytes());
                            put(&mut e, 4, &0x20u16.to_le_bytes());
                            put(&mut e, 8, &vcn.to_le_bytes());
                            put(&mut e, 0x10, &reference(rec, 1).to_le_bytes());
                            e
                        };
                        r.resident(0x20, "", &[entry(0x10, 0, 0), entry(0x80, 0, 0), entry(0x80, runs[0].1, 16), entry(0xB0, 0, 0)].concat())
                    } else {
                        r
                    };
                    let r = r.name(reference(5, 5), "$MFT", 3).stream(0x80, "", 0, size, clusters * CLUSTER, None, own);
                    Some(r.stream(0xB0, "", 0, total.div_ceil(8), bits.len() as u64, None, &[(bits_at, bits.len() as u64 / CLUSTER)]).done())
                }
                16 if split => Some(Rec::new(1, false, reference(0, 1)).stream(0x80, "", runs[0].1, 0, 0, None, &runs[1..]).done()),
                n if n < total => record(n),
                _ => None,
            };
            if let Some(m) = made {
                bits[(n / 8) as usize] |= 1 << (n % 8);
                block.extend_from_slice(&m);
            } else {
                block.resize(block.len() + RECORD, 0);
            }
            if block.len() >= 4 << 20 {
                out.write_all(&block)?;
                block.clear();
            }
            n += 1;
        }
        out.write_all(&block)?;
        block.clear();
    }
    out.seek(SeekFrom::Start(bits_at * CLUSTER))?;
    out.write_all(&bits)
}

/// Record `n` of a drive like a used Windows one: every seventh entry a folder, names of 8 to 40 letters, a short DOS name on some, a
/// second hard link on some, a few percent of the records free.
pub fn like_a_drive(n: u64) -> Option<Vec<u8>> {
    let mix = |k: u64| (n ^ k.wrapping_mul(0x9E37_79B9_7F4A_7C15)).wrapping_mul(0xD6E8_FEB8_6659_FD93).rotate_left(29).wrapping_mul(0xD6E8_FEB8_6659_FD93);
    let is_dir = |n: u64| n % 7 == 0;
    let free = |n: u64| n % 23 == 9;
    if n == 5 {
        return Some(Rec::new(5, true, 0).standard(130_000_000_000_000_000, 6).name(reference(5, 5), ".", 3).done());
    }
    if n < 28 || free(n) {
        return None;
    }
    // a folder made before this entry, near it more often than not
    let up = |r: u64| {
        let near = if r & 3 == 0 { n } else { n.min(700 + (r >> 8) % 60_000) };
        let mut p = near.saturating_sub(7 + (r >> 32) % near.max(8)) / 7 * 7;
        while p >= 28 && free(p) {
            p -= 7;
        }
        if p < 28 { reference(5, 5) } else { reference(p, 1) }
    };
    let r = mix(1);
    let ext = ["dll", "js", "json", "png", "txt", "exe", "dat", "py"][(r >> 20) as usize % 8];
    let body = &"component_runtime_library_resource_x64_common"[..4 + (r >> 40) as usize % 36];
    let name = if is_dir(n) { format!("{body}{n}") } else { format!("{body}{n}.{ext}") };
    let date = 130_000_000_000_000_000 + r % 4_000_000_000_000_000;
    let mut rec = Rec::new(1, is_dir(n), 0).standard(date, 0x20);
    if r & 0xF0 == 0 {
        rec = rec.name(up(mix(2)), &format!("COMPO~{}", n % 10), 2);
    }
    rec = rec.name(up(mix(2)), &name, 1);
    if !is_dir(n) && n % 31 == 3 {
        rec = rec.name(up(mix(3)), &format!("link{n}.{ext}"), 1);
    }
    if is_dir(n) {
        return Some(rec.done());
    }
    let size = 1 << (r >> 50) % 24;
    Some(if size < 400 { rec.resident(0x80, "", &vec![7; size]) } else { rec.stream(0x80, "", 0, size as u64, (size as u64).next_multiple_of(CLUSTER), None, &[(n, 1)]) }.done())
}
