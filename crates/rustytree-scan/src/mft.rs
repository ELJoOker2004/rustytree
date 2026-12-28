//! The fast scan: an NTFS volume's file table ($MFT) holds every file's name, folder, sizes and dates in records of one size.
//!
//! The record format follows rustyfiles' `crates/rf-win/src/mft.rs` (MIT, (c) 2026 Özer Güzel); [`Boot::parse`], [`fixup`] and
//! [`runs`] are taken from there with small changes. The reading is written for drives that answer many
//! requests at once (NVMe):
//!
//! - every thread reads a piece of its own into a buffer it keeps, past the file cache, and parses it there at once;
//! - a record is written straight into its row of one big table; no `String`, no `Vec` for a record, no thread that collects;
//! - pieces of the table without a single used record are not read ($MFT's own bitmap says which);
//! - a table in so many fragments that its list goes on in further records is read whole.
//!
//! It only ever reads. Opening a volume needs administrator rights; without them [`scan_volume`] fails and the caller walks.

use std::io;
use std::path::{Component, Path, Prefix};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};

use rayon::prelude::*;

use crate::kind::Kind;
use crate::scan::Progress;
use crate::seg::{Bits, NameWriter, Names, Zeroed, to_wtf8, zeroed_slice};
use crate::sys;
use crate::tree::{CLOUD, DIR, Entry, LINK, POINTS, State, Tree, Worker};

/// Something with an NTFS volume in it: a drive, or a file made for a test.
pub trait Volume: Sync {
    /// Fills `buf` from `pos`. Both are whole sectors, and `buf` is aligned to 4096 bytes.
    fn read_at(&self, buf: &mut [u8], pos: u64) -> io::Result<()>;
}

impl Volume for std::fs::File {
    fn read_at(&self, buf: &mut [u8], pos: u64) -> io::Result<()> {
        use std::os::windows::fs::FileExt;
        let mut at = 0;
        while at < buf.len() {
            match self.seek_read(&mut buf[at..], pos + at as u64)? {
                0 => return Err(io::ErrorKind::UnexpectedEof.into()),
                n => at += n,
            }
        }
        Ok(())
    }
}

impl Volume for [u8] {
    fn read_at(&self, buf: &mut [u8], pos: u64) -> io::Result<()> {
        let from = self.get(pos as usize..).and_then(|s| s.get(..buf.len())).ok_or(io::ErrorKind::UnexpectedEof)?;
        buf.copy_from_slice(from);
        Ok(())
    }
}

/// Opens a volume (`\\.\C:`) or an image of one for reading, past the file cache.
pub fn open(path: &Path) -> io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_FLAG_NO_BUFFERING: u32 = 0x2000_0000;
    std::fs::OpenOptions::new().read(true).share_mode(7).custom_flags(FILE_FLAG_NO_BUFFERING).open(path)
}

/// What reading the table was like.
#[derive(Debug, Clone, Copy, Default)]
pub struct Stats {
    pub records: u64,
    pub used: u64,
    /// Records whose sectors do not belong together: caught while Windows was writing them, or damaged. They are not counted.
    pub torn: u64,
    /// Names whose folder is gone or is another one by now.
    pub orphans: u64,
    pub read_bytes: u64,
    /// Bytes of the table with no used record, not read.
    pub skipped_bytes: u64,
    /// What NTFS keeps for itself (the table, the log, the bitmap): on the disk, in no folder.
    pub system: u64,
    /// Reading and parsing, which happen at the same time.
    pub read: Duration,
    pub build: Duration,
}

fn bad(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

/// The volume's layout, from its first sector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Boot {
    pub sector: u32,
    pub cluster: u32,
    pub mft_lcn: u64,
    pub record: u32,
    /// The volume's size in bytes (`u64::MAX` when the sector does not say): nothing in it can be longer.
    pub size: u64,
}

impl Boot {
    /// `None` when it is not NTFS.
    pub fn parse(b: &[u8]) -> Option<Boot> {
        if b.len() < 512 || &b[3..11] != b"NTFS    " {
            return None;
        }
        let sector = u16_at(b, 0x0B)? as u32;
        // above 0x80: a power of two written negative (clusters of 64 KB and more)
        let per = if b[0x0D] > 0x80 { 1u32.checked_shl(256 - b[0x0D] as u32)? } else { b[0x0D] as u32 };
        let cluster = sector.checked_mul(per)?;
        // negative: the record has 2^-n bytes, which is the usual case
        let r = b[0x40] as i8;
        let record = if r < 0 { 1u32.checked_shl(-(r as i32) as u32)? } else { cluster.checked_mul(r as u32)? };
        let ok = sector >= 256 && cluster > 0 && record >= 512 && record <= 65536 && record.is_power_of_two();
        let size = u64_at(b, 0x28).filter(|n| *n > 0).map_or(u64::MAX, |n| n.saturating_mul(sector as u64).saturating_add(cluster as u64));
        ok.then_some(Boot { sector, cluster, mft_lcn: u64_at(b, 0x30)?, record, size })
    }
}

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}
fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}
fn u64_at(b: &[u8], o: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(o..o + 8)?.try_into().ok()?))
}

/// NTFS marks its records every 512 bytes, also on a drive whose sectors have 4096.
const STRIDE: usize = 512;

/// Puts back the last two bytes of each [`STRIDE`], which NTFS keeps apart to notice a record that was written only in part. False when
/// it was.
pub fn fixup(rec: &mut [u8]) -> bool {
    let (Some(off), Some(count)) = (u16_at(rec, 4), u16_at(rec, 6)) else { return false };
    let (off, count) = (off as usize, count as usize);
    if count == 0 || off + count * 2 > rec.len() || (count - 1) * STRIDE > rec.len() {
        return false;
    }
    let check = [rec[off], rec[off + 1]];
    for i in 1..count {
        let end = i * STRIDE;
        if rec[end - 2..end] != check {
            return false;
        }
        (rec[end - 2], rec[end - 1]) = (rec[off + i * 2], rec[off + i * 2 + 1]);
    }
    true
}

/// A run list: (first cluster, number of clusters), `None` for a piece that is not on the disk. `None` when it makes no sense.
pub fn runs(list: &[u8]) -> Option<Vec<(Option<u64>, u64)>> {
    let (mut out, mut i, mut lcn) = (Vec::new(), 0, 0i64);
    loop {
        let head = *list.get(i)?;
        if head == 0 {
            return Some(out);
        }
        let (n, o) = ((head & 15) as usize, (head >> 4) as usize);
        if n == 0 || n > 8 || o > 8 {
            return None;
        }
        let count = list.get(i + 1..i + 1 + n)?.iter().rev().fold(0u64, |v, b| v << 8 | *b as u64);
        let start = if o == 0 {
            None
        } else {
            let b = list.get(i + 1 + n..i + 1 + n + o)?;
            // signed, from the piece before
            let sign = if b[o - 1] & 0x80 != 0 { -1i64 } else { 0 };
            lcn = lcn.checked_add(b.iter().rev().fold(sign, |v, b| v << 8 | *b as i64))?;
            Some(u64::try_from(lcn).ok()?)
        };
        out.push((start, count));
        i += 1 + n + o;
    }
}

const STANDARD_INFORMATION: u32 = 0x10;
const ATTRIBUTE_LIST: u32 = 0x20;
const FILE_NAME: u32 = 0x30;
const DATA: u32 = 0x80;
const BITMAP: u32 = 0xB0;
const REPARSE_POINT: u32 = 0xC0;
const END: u32 = 0xFFFF_FFFF;
const LOW48: u64 = 0xFFFF_FFFF_FFFF;
/// The volume's root folder.
const ROOT: u32 = 5;
/// The records below are NTFS's own files.
const FIRST_USER: u32 = 24;

/// The attributes of a record that was fixed up: (type, attribute with its header).
fn attributes(rec: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    let used = (u32_at(rec, 0x18).unwrap_or(0) as usize).min(rec.len());
    let mut at = u16_at(rec, 0x14).unwrap_or(0) as usize;
    std::iter::from_fn(move || {
        let kind = u32_at(&rec[..used], at)?;
        let len = u32_at(&rec[..used], at + 4)? as usize;
        if kind == END || len < 24 || at + len > used {
            return None;
        }
        let a = &rec[at..at + len];
        at += len;
        Some((kind, a))
    })
}

fn resident(a: &[u8]) -> Option<&[u8]> {
    if a[8] != 0 {
        return None;
    }
    let off = u16_at(a, 0x14)? as usize;
    a.get(off..off + u32_at(a, 0x10)? as usize)
}

fn run_list(a: &[u8]) -> Option<Vec<(Option<u64>, u64)>> {
    if a[8] == 0 {
        return None;
    }
    runs(a.get(u16_at(a, 0x20)? as usize..)?)
}

const USED: u8 = 128;
/// The name is a DOS 8.3 one: any other name of the file replaces it.
const SHORT: u8 = 64;

/// One record of the table, as far as the tree needs it.
#[derive(Clone, Copy, Default)]
struct Rec {
    size: u64,
    alloc: u64,
    parent: u32,
    name: u32,
    mtime: u32,
    seq: u16,
    parent_seq: u16,
    len: u16,
    flags: u8,
    kind: u8,
}
unsafe impl Zeroed for Rec {}

/// A name that is not a record's first: a further hard link, or one kept in an extension record.
#[derive(Clone, Copy)]
struct Extra {
    record: u32,
    parent: u32,
    name: u32,
    seq: u16,
    parent_seq: u16,
    len: u16,
    kind: u8,
    short: bool,
    /// From an extension record: `seq` is the one its base must have.
    outside: bool,
}

/// What a piece of the table holds beside its rows.
#[derive(Default)]
struct Side {
    names: Vec<Extra>,
    /// Sizes found in extension records: (base, its sequence number, size, size on disk).
    data: Vec<(u32, u16, u64, u64)>,
    points: Vec<(u32, u16)>,
    torn: u64,
    used: u64,
}

/// The whole table, ready to become a tree.
pub struct Table {
    recs: Box<[Rec]>,
    extra: Vec<Extra>,
    pub stats: Stats,
}

/// Memory aligned as reads past the file cache need it.
struct Aligned {
    mem: Box<[Page]>,
}
#[derive(Clone, Copy)]
#[repr(C, align(4096))]
struct Page([u8; 4096]);
unsafe impl Zeroed for Page {}

impl Aligned {
    fn new(len: usize) -> Aligned {
        Aligned { mem: zeroed_slice(len.div_ceil(4096)) }
    }

    fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: a page is 4096 plain bytes.
        unsafe { std::slice::from_raw_parts_mut(self.mem.as_mut_ptr() as *mut u8, self.mem.len() * 4096) }
    }
}

/// One read: a piece of 2 MB is large enough that the drive's speed counts and not the number of requests, and small enough that the
/// threads end together.
const PIECE: u64 = 2 << 20;

fn read_record(vol: &(impl Volume + ?Sized), b: &Boot, extents: &[(Option<u64>, u64)], n: u64) -> io::Result<Vec<u8>> {
    let (rs, cl) = (b.record as u64, b.cluster as u64);
    let mut left = n * rs;
    for &(start, count) in extents {
        let long = count.saturating_mul(cl);
        if left < long {
            let pos = start.and_then(|s| s.checked_mul(cl)?.checked_add(left)).ok_or_else(|| bad("a record in a hole of the file table"))?;
            let mut buf = Aligned::new(8192.max(rs as usize + 4096));
            let from = pos & !4095;
            let len = ((pos - from) + rs).next_multiple_of(4096) as usize;
            vol.read_at(&mut buf.bytes()[..len], from)?;
            let mut rec = buf.bytes()[(pos - from) as usize..][..rs as usize].to_vec();
            if rec.get(..4) != Some(b"FILE") || !fixup(&mut rec) {
                return Err(bad("a damaged record at the start of the file table"));
            }
            return Ok(rec);
        }
        left -= long;
    }
    Err(bad("a record past the end of the file table"))
}

/// Reads a list of runs, which may have `most` bytes: a damaged one can name any length, and that much memory would be asked for.
fn read_runs(vol: &(impl Volume + ?Sized), cluster: u64, list: &[(Option<u64>, u64)], most: u64) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    for &(start, count) in list {
        let len = count.checked_mul(cluster).filter(|l| l.saturating_add(out.len() as u64) <= most).ok_or_else(|| bad("a list of an impossible length"))? as usize;
        let mut buf = Aligned::new(len);
        if let Some(s) = start {
            vol.read_at(&mut buf.bytes()[..len], s.checked_mul(cluster).ok_or_else(|| bad("a place past the end of the volume"))?)?;
        }
        out.extend_from_slice(&buf.bytes()[..len]);
    }
    Ok(out)
}

/// Where the table lies, how many records it has, and which of them are used.
#[allow(clippy::type_complexity)]
fn locate(vol: &(impl Volume + ?Sized), b: &Boot) -> io::Result<(Vec<(Option<u64>, u64)>, u64, Option<Vec<u8>>)> {
    let first = read_record(vol, b, &[(Some(b.mft_lcn), u64::MAX / b.cluster as u64)], 0)?;
    let data = attributes(&first).find(|(k, a)| *k == DATA && a[9] == 0).ok_or_else(|| bad("the file table's own record has no data"))?.1;
    let mut extents = run_list(data).ok_or_else(|| bad("the file table's place could not be read"))?;
    // (records past the initialized size were never written)
    let size = u64_at(data, 0x30).unwrap_or(0).min(u64_at(data, 0x38).unwrap_or(0));
    let mut bitmap = attributes(&first).find(|(k, _)| *k == BITMAP).and_then(|(_, a)| run_list(a));
    // a table in very many pieces: the rest of its list is in further records, named by an attribute list
    if let Some((_, a)) = attributes(&first).find(|(k, _)| *k == ATTRIBUTE_LIST) {
        let list = match resident(a) {
            Some(v) => v.to_vec(),
            None => {
                let mut v = read_runs(vol, b.cluster as u64, &run_list(a).ok_or_else(|| bad("the file table's attribute list"))?, 64 << 20)?;
                v.truncate(u64_at(a, 0x30).unwrap_or(0) as usize);
                v
            }
        };
        let mut at = 0;
        while let (Some(kind), Some(len)) = (u32_at(&list, at), u16_at(&list, at + 4)) {
            if len < 0x1A {
                break;
            }
            let from = u64_at(&list, at + 0x10).unwrap_or(0) & LOW48;
            if from != 0 && (kind == DATA || kind == BITMAP) && list[at + 6] == 0 {
                let rec = read_record(vol, b, &extents, from)?;
                let vcn = u64_at(&list, at + 8);
                let more = attributes(&rec).find(|(k, a)| *k == kind && a[9] == 0 && u64_at(a, 0x10) == vcn).and_then(|(_, a)| run_list(a));
                match (kind, more) {
                    (DATA, Some(m)) => extents.extend(m),
                    (DATA, None) => return Err(bad("a part of the file table's place could not be read")),
                    (_, Some(m)) if vcn == Some(0) => bitmap = Some(m),
                    // (without the whole bitmap everything is read)
                    _ => bitmap = None,
                }
            }
            at += len as usize;
        }
    }
    let have = extents.iter().fold(0u64, |n, e| n.saturating_add(e.1.saturating_mul(b.cluster as u64)));
    let ends_inside = |&(s, n): &(Option<u64>, u64)| s.is_none_or(|s| s.saturating_add(n).checked_mul(b.cluster as u64).is_some_and(|e| e <= b.size));
    if have > b.size.min(1 << 62) || !extents.iter().all(ends_inside) {
        return Err(bad("a file table larger than its volume"));
    }
    if have < size {
        return Err(bad("the file table's place is known only in part"));
    }
    if extents.iter().any(|e| !(e.1 * b.cluster as u64).is_multiple_of(b.record as u64)) {
        return Err(bad("records cut by the edge of a cluster are not supported"));
    }
    let records = size / b.record as u64;
    // (one bit for a record, and NTFS sets some room aside)
    let bits = bitmap.and_then(|r| read_runs(vol, b.cluster as u64, &r, records / 8 + (64 << 20)).ok()).filter(|v| v.len() as u64 * 8 >= records);
    Ok((extents, records, bits))
}

struct Reader {
    buf: Aligned,
    names: NameWriter,
    text: Vec<u8>,
}

/// Reads the volume's file table. The names go into `names`.
pub fn read_table(vol: &(impl Volume + ?Sized), names: &Names, progress: &Progress, cancel: &(dyn Fn() -> bool + Sync), pool: &rayon::ThreadPool) -> io::Result<Table> {
    let started = Instant::now();
    let mut first = Aligned::new(4096);
    vol.read_at(first.bytes(), 0)?;
    let b = Boot::parse(first.bytes()).ok_or_else(|| bad("not an NTFS volume"))?;
    let (extents, records, bits) = locate(vol, &b)?;
    let rs = b.record as u64;
    let total = u32::try_from(records).ok().filter(|n| *n > ROOT).ok_or_else(|| bad("a file table of an impossible size"))?;
    let mut recs: Box<[Rec]> = zeroed_slice(total as usize);
    let mut stats = Stats { records, ..Default::default() };

    // the pieces to read, each with its rows
    let mut pieces = Vec::new();
    let (mut rest, mut n) = (&mut recs[..], 0u64);
    for (start, count) in extents {
        let (mut left, mut pos) = (count * b.cluster as u64, start.map(|s| s * b.cluster as u64));
        while left > 0 && n < records {
            let len = left.min(PIECE.max(rs));
            let rows = (len / rs).min(records - n);
            let (mine, after) = std::mem::take(&mut rest).split_at_mut(rows as usize);
            rest = after;
            let any = bits.as_ref().is_none_or(|b| (n..n + rows).any(|r| b[(r / 8) as usize] >> (r % 8) & 1 != 0));
            match pos {
                Some(at) if any => {
                    stats.read_bytes += len;
                    pieces.push((n as u32, at, len, mine));
                }
                _ => stats.skipped_bytes += len,
            }
            n += rows;
            left -= len;
            pos = pos.map(|p| p + len);
        }
    }
    progress.table_all.store(stats.read_bytes, Relaxed);

    let readers: Vec<Mutex<Reader>> = (0..pool.current_num_threads())
        .map(|_| Mutex::new(Reader { buf: Aligned::new(PIECE.max(rs) as usize), names: NameWriter::default(), text: Vec::new() }))
        .collect();
    let sides: Vec<Side> = pool.install(|| {
        pieces
            .into_par_iter()
            .with_max_len(1)
            .map(|(first, pos, len, rows)| {
                if cancel() {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                let mut r = readers[rayon::current_thread_index().unwrap_or(0)].lock().unwrap_or_else(|e| e.into_inner());
                let Reader { buf, names: w, text } = &mut *r;
                let raw = &mut buf.bytes()[..len as usize];
                vol.read_at(raw, pos)?;
                let mut side = Side::default();
                for (k, (rec, row)) in raw.chunks_exact_mut(rs as usize).zip(rows.iter_mut()).enumerate() {
                    if &rec[..4] != b"FILE" || rec[0x16] & 1 == 0 {
                        continue;
                    }
                    if !fixup(rec) {
                        side.torn += 1;
                        continue;
                    }
                    parse(rec, first + k as u32, row, &mut side, &mut |units| {
                        to_wtf8(units.as_chunks::<2>().0.iter().map(|&c| u16::from_le_bytes(c)), text);
                        Some((names.push(w, text)?, text.len() as u16, Kind::of(text) as u8))
                    });
                }
                progress.table_done.fetch_add(len, Relaxed);
                progress.add(side.used, 0);
                Ok(side)
            })
            .collect::<io::Result<_>>()
    })?;

    // what the extension records had for their bases
    let mut extra = Vec::with_capacity(sides.iter().map(|s| s.names.len()).sum());
    for s in &sides {
        stats.torn += s.torn;
        stats.used += s.used;
        for &(base, seq, size, alloc) in &s.data {
            if let Some(r) = recs.get_mut(base as usize).filter(|r| r.flags & USED != 0 && r.seq == seq) {
                r.size = r.size.saturating_add(size);
                r.alloc = r.alloc.saturating_add(alloc);
            }
        }
        for &(base, seq) in &s.points {
            if let Some(r) = recs.get_mut(base as usize).filter(|r| r.flags & USED != 0 && r.seq == seq) {
                r.flags |= POINTS;
            }
        }
        for x in &s.names {
            let Some(r) = recs.get_mut(x.record as usize).filter(|r| r.flags & USED != 0 && (!x.outside || r.seq == x.seq)) else { continue };
            if r.len == 0 || r.flags & SHORT != 0 && !x.short {
                (r.name, r.len, r.parent, r.parent_seq, r.kind) = (x.name, x.len, x.parent, x.parent_seq, x.kind);
                r.flags = r.flags & !SHORT | if x.short { SHORT } else { 0 };
            } else if !x.short {
                extra.push(*x);
            }
        }
    }
    stats.system = recs[..FIRST_USER.min(total) as usize].iter().map(|r| r.alloc).sum();
    stats.read = started.elapsed();
    Ok(Table { recs, extra, stats })
}

/// Reads one record into its row; what belongs to another record, or does not fit the row, goes to `side`.
fn parse(rec: &[u8], number: u32, row: &mut Rec, side: &mut Side, keep: &mut dyn FnMut(&[u8]) -> Option<(u32, u16, u8)>) {
    let base = u64_at(rec, 0x20).unwrap_or(0);
    let (seq, outside) = (u16_at(rec, 0x10).unwrap_or(0), base & LOW48 != 0);
    let (owner, owner_seq) = if outside { ((base & LOW48) as u32, (base >> 48) as u16) } else { (number, seq) };
    let dir = rec[0x16] & 2 != 0;
    let mut r = Rec { seq, flags: USED | if dir { DIR } else { 0 }, ..Default::default() };
    let mut points = false;
    for (kind, a) in attributes(rec) {
        match kind {
            STANDARD_INFORMATION => {
                if let Some(v) = resident(a) {
                    r.mtime = sys::unix(u64_at(v, 8).unwrap_or(0) as i64);
                    if u32_at(v, 0x20).unwrap_or(0) & sys::CLOUD_ATTRS != 0 {
                        r.flags |= CLOUD;
                    }
                }
            }
            FILE_NAME => {
                let Some(v) = resident(a).filter(|v| v.len() >= 0x42) else { continue };
                const DOS: u8 = 2;
                let short = v[0x41] == DOS;
                // (a short name only counts for a file that has no other; most often the long one was here already)
                if short && !outside && r.len > 0 {
                    continue;
                }
                let Some((name, len, group)) = v.get(0x42..0x42 + v[0x40] as usize * 2).filter(|n| !n.is_empty()).and_then(&mut *keep) else { continue };
                let up = u64_at(v, 0).unwrap_or(0);
                let (Ok(parent), parent_seq) = (u32::try_from(up & LOW48), (up >> 48) as u16) else { continue };
                if !outside && (r.len == 0 || r.flags & SHORT != 0) {
                    (r.name, r.len, r.parent, r.parent_seq, r.kind) = (name, len, parent, parent_seq, group);
                    r.flags = r.flags & !SHORT | if short { SHORT } else { 0 };
                } else {
                    side.names.push(Extra { record: owner, parent, name, seq: owner_seq, parent_seq, len, kind: group, short, outside });
                }
            }
            DATA => {
                let (size, alloc) = data(a);
                r.size += size;
                r.alloc += alloc;
            }
            REPARSE_POINT => {
                let tag = resident(a).and_then(|v| u32_at(v, 0)).unwrap_or(0);
                points |= sys::is_link_tag(tag);
                // IO_REPARSE_TAG_CLOUD and its fifteen variants
                if tag & 0xFFFF_0FFF == 0x9000_001A {
                    r.flags |= CLOUD;
                }
            }
            _ => {}
        }
    }
    if outside {
        if r.size > 0 || r.alloc > 0 {
            side.data.push((owner, owner_seq, r.size, r.alloc));
        }
        if points {
            side.points.push((owner, owner_seq));
        }
        return;
    }
    if points {
        r.flags |= POINTS;
    }
    side.used += 1;
    *row = r;
}

/// The size and the size on disk a data attribute adds to its file.
fn data(a: &[u8]) -> (u64, u64) {
    // a file packed by Windows (CompactOS): its unnamed stream is a hole, and the bytes are in this one
    const PACKED: &[u8] = b"W\0o\0f\0C\0o\0m\0p\0r\0e\0s\0s\0e\0d\0D\0a\0t\0a\0";
    let named = a[9] != 0;
    let name = || a.get(u16_at(a, 0x0A)? as usize..)?.get(..a[9] as usize * 2);
    if named && name() != Some(PACKED) {
        // another stream (a "downloaded from the internet" mark): a listing does not count it either
        return (0, 0);
    }
    let (size, alloc) = if a[8] == 0 {
        // inside the record; listings round its place up to 8 bytes
        let n = u32_at(a, 0x10).unwrap_or(0) as u64;
        (n, n.next_multiple_of(8))
    } else if u64_at(a, 0x10) == Some(0) {
        // (the first piece of a stream says the sizes of all of it; compressed and sparse ones have what is really used behind)
        let sparse = u16_at(a, 0x0C).unwrap_or(0) & 0x8001 != 0 && u16_at(a, 0x20).unwrap_or(0) >= 0x48;
        (u64_at(a, 0x30).unwrap_or(0), u64_at(a, if sparse { 0x40 } else { 0x28 }).unwrap_or(0))
    } else {
        (0, 0)
    };
    // no file on NTFS is larger than 8 PB: a larger number is damage
    let sane = |n: u64| if n > 1 << 53 { 0 } else { n };
    (if named { 0 } else { sane(size) }, sane(alloc))
}

/// The names of the table by folder: those of folder `p` are `order[starts[p]..starts[p + 1]]`, a number below `recs.len()` for a
/// record's first name, above it for one of `extra`.
struct ByFolder {
    starts: Box<[AtomicU32]>,
    order: Box<[AtomicU32]>,
}

impl ByFolder {
    fn of(&self, p: u32) -> &[AtomicU32] {
        &self.order[self.starts[p as usize].load(Relaxed) as usize..self.starts[p as usize + 1].load(Relaxed) as usize]
    }
}

impl Table {
    /// Name `i` (see [`ByFolder`]) as (record, folder, sequence number of the folder).
    fn link(&self, i: u32) -> (u32, u32, u16) {
        match self.extra.get((i as usize).wrapping_sub(self.recs.len())) {
            Some(x) => (x.record, x.parent, x.parent_seq),
            None => (i, self.recs[i as usize].parent, self.recs[i as usize].parent_seq),
        }
    }

    fn by_folder(&self) -> (ByFolder, u64) {
        let n = self.recs.len();
        let all = (n + self.extra.len()) as u32;
        // the names that lie in a folder which is still the one they mean
        let place = |i: u32| {
            let (rec, parent, seq) = self.link(i);
            let r = &self.recs[rec as usize];
            let named = r.flags & USED != 0 && r.len > 0 && rec != ROOT;
            let ok = named && self.recs.get(parent as usize).is_some_and(|p| p.flags & (USED | DIR) == USED | DIR && p.seq == seq);
            (named, ok.then_some(parent))
        };
        // counted one place on, so that filling moves each start to its own place
        let starts: Box<[AtomicU32]> = zeroed_slice(n + 2);
        let lost = (0..all).into_par_iter().with_min_len(4096).filter(|&i| {
            let (named, p) = place(i);
            if let Some(p) = p {
                starts[p as usize + 2].fetch_add(1, Relaxed);
            }
            named && p.is_none()
        }).count() as u64;
        let mut sum = 0;
        for s in &starts[..] {
            sum += s.load(Relaxed);
            s.store(sum, Relaxed);
        }
        let order: Box<[AtomicU32]> = zeroed_slice(sum as usize);
        (0..all).into_par_iter().with_min_len(4096).for_each(|i| {
            if let Some(p) = place(i).1 {
                order[starts[p as usize + 1].fetch_add(1, Relaxed) as usize].store(i, Relaxed);
            }
        });
        (ByFolder { starts, order }, lost)
    }

    /// Fills `tree` with the folder `inside` (names from the volume's root down). `Err` when it is not in the table.
    pub(crate) fn build(mut self, tree: &Tree, inside: &[String], progress: &Progress, pool: &rayon::ThreadPool) -> io::Result<Stats> {
        let started = Instant::now();
        let (folders, lost) = pool.install(|| self.by_folder());
        self.stats.orphans = lost;
        let name_of = |i: u32| match self.extra.get((i as usize).wrapping_sub(self.recs.len())) {
            Some(x) => (x.name, x.len, x.kind),
            None => (self.recs[i as usize].name, self.recs[i as usize].len, self.recs[i as usize].kind),
        };
        let mut root = ROOT;
        for want in inside {
            let want = want.to_lowercase();
            root = folders.of(root).iter().map(|i| i.load(Relaxed)).find_map(|i| {
                let (rec, (name, len, _)) = (self.link(i).0, name_of(i));
                let is = self.recs[rec as usize].flags & (DIR | POINTS) == DIR && String::from_utf8_lossy(tree.names.get(name, len as usize)).to_lowercase() == want;
                is.then_some(rec)
            }).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "the folder is not in the file table"))?;
        }
        let met = Bits::new();
        met.claim(root);
        let lanes: Vec<Mutex<(Worker, Vec<Entry>, Vec<u32>)>> = (0..pool.current_num_threads()).map(|_| Default::default()).collect();
        let job = Job { table: &self, folders: &folders, tree, met, lanes, name_of: &name_of, progress };
        pool.scope(|sc| job.folder(sc, root, 0));
        let workers = job.lanes.into_iter().map(|l| l.into_inner().unwrap_or_else(|e| e.into_inner()).0).collect();
        // (every name of a file has the sizes of its one record: nothing to ask)
        pool.install(|| tree.settle_links(workers, |_| None));
        self.stats.build = started.elapsed();
        Ok(self.stats)
    }
}

struct Job<'a, F> {
    table: &'a Table,
    folders: &'a ByFolder,
    tree: &'a Tree,
    met: Bits,
    lanes: Vec<Mutex<(Worker, Vec<Entry>, Vec<u32>)>>,
    name_of: &'a F,
    progress: &'a Progress,
}

impl<'a, F: Fn(u32) -> (u32, u16, u8) + Sync> Job<'a, F> {
    fn folder(&'a self, sc: &rayon::Scope<'a>, record: u32, place: u32) {
        if self.tree.cancel.load(Relaxed) {
            return;
        }
        let mut lane = self.lanes[rayon::current_thread_index().unwrap_or(0)].lock().unwrap_or_else(|e| e.into_inner());
        let (w, entries, subs) = &mut *lane;
        entries.clear();
        subs.clear();
        let mut bytes = 0;
        for i in self.folders.of(record) {
            let i = i.load(Relaxed);
            let rec = self.table.link(i).0;
            let r = &self.table.recs[rec as usize];
            if rec < FIRST_USER {
                continue;
            }
            let (name, len, kind) = (self.name_of)(i);
            let mut e = Entry { name, len, kind, mtime: r.mtime, flags: r.flags & (DIR | POINTS | CLOUD), record: rec, seq: r.seq, ..Default::default() };
            match r.flags & (DIR | POINTS) {
                DIR => {
                    // (a folder in two folders is a damaged table: it counts where it is met first)
                    if !self.met.claim(rec) {
                        continue;
                    }
                    e.kind = 0;
                    subs.push(rec);
                }
                0 => {
                    (e.size, e.alloc) = (r.size, r.alloc);
                    if self.tree.claim(rec) {
                        bytes += r.size;
                    } else {
                        e.flags |= LINK;
                    }
                }
                _ => {}
            }
            entries.push(e);
        }
        self.progress.add(0, bytes);
        let Some(first) = self.tree.add_listing(w, place, entries, State::Listed) else { return };
        for (k, &rec) in subs.iter().enumerate() {
            let place = first.dirs + k as u32;
            sc.spawn(move |sc| self.folder(sc, rec, place));
        }
    }
}

/// The volume to open for a folder (`\\.\C:`) and the names from its root down to the folder.
fn place_of(root: &Path) -> io::Result<(String, Vec<String>)> {
    let full = std::path::absolute(root)?;
    let mut parts = full.components();
    let letter = match parts.next() {
        Some(Component::Prefix(p)) => match p.kind() {
            Prefix::Disk(d) | Prefix::VerbatimDisk(d) => d as char,
            _ => return Err(io::Error::new(io::ErrorKind::Unsupported, "the file table is read from a drive with a letter")),
        },
        _ => return Err(io::ErrorKind::InvalidInput.into()),
    };
    let inside = parts.filter_map(|c| if let Component::Normal(n) = c { Some(n.to_string_lossy().into_owned()) } else { None }).collect();
    Ok((format!(r"\\.\{letter}:"), inside))
}

/// Scans the tree's root by its volume's file table.
pub(crate) fn scan_volume(tree: &Tree, progress: &Progress, pool: &rayon::ThreadPool) -> io::Result<Stats> {
    let v = sys::volume(tree.root());
    if !v.local || v.fs != "NTFS" {
        return Err(io::Error::new(io::ErrorKind::Unsupported, "only a local NTFS drive has a file table"));
    }
    let (volume, inside) = place_of(tree.root())?;
    let table = read_table(&open(Path::new(&volume))?, &tree.names, progress, &|| tree.cancel.load(Relaxed), pool)?;
    table.build(tree, &inside, progress, pool)
}

/// Scans an image of a volume (a test's, or one made by `synth`): the same work as a drive's, without its rights.
#[doc(hidden)]
pub fn scan_image(vol: &(impl Volume + ?Sized), inside: &[String], threads: usize) -> io::Result<(Tree, Stats)> {
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().map_err(io::Error::other)?;
    let (tree, progress) = (Tree::new(Path::new(r"X:\")), Progress::default());
    let table = read_table(vol, &tree.names, &progress, &|| false, &pool)?;
    let stats = table.build(&tree, inside, &progress, &pool)?;
    Ok((tree, stats))
}
