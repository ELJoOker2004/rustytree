//! Arrays that many threads append to while others read them.
//!
//! A growing `Vec` would move its contents, so every reader would need a lock and the end of a scan would need a copy. These arrays
//! grow by whole pieces that never move: an index stays valid for as long as the tree lives.

use std::cell::UnsafeCell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

/// A type for which memory filled with zeros is a valid value.
///
/// # Safety
/// Only for types made of integers and atomics.
pub unsafe trait Zeroed: Sized {}
unsafe impl Zeroed for AtomicU64 {}
unsafe impl Zeroed for AtomicU32 {}
unsafe impl Zeroed for UnsafeCell<u8> {}

pub fn zeroed_slice<T: Zeroed>(len: usize) -> Box<[T]> {
    // SAFETY: `Zeroed` says zeros are a valid `T`. (The system hands out zeroed pages, so nothing is written here.)
    unsafe { Box::<[T]>::new_zeroed_slice(len).assume_init() }
}

/// An array in pieces of `1 << BITS` items, `pieces` at most.
pub struct Seg<T, const BITS: u32> {
    table: Box<[OnceLock<Box<[T]>>]>,
    next: AtomicU32,
}

impl<T: Zeroed, const BITS: u32> Seg<T, BITS> {
    pub fn new(pieces: usize) -> Self {
        Seg { table: (0..pieces).map(|_| OnceLock::new()).collect(), next: AtomicU32::new(0) }
    }

    /// Reserves `n` items in a row and returns the first one's index; `None` when the array is full.
    pub fn reserve(&self, n: u32) -> Option<u32> {
        let most = ((self.table.len() as u64) << BITS).min(u32::MAX as u64);
        let first = self.next.try_update(Relaxed, Relaxed, |v| (v as u64 + n as u64 <= most).then(|| v + n)).ok()?;
        if n > 0 {
            for p in first >> BITS..=(first + n - 1) >> BITS {
                self.piece(p);
            }
        }
        Some(first)
    }

    fn piece(&self, p: u32) -> &[T] {
        self.table[p as usize].get_or_init(|| zeroed_slice(1 << BITS))
    }

    /// Item `i`, which was reserved.
    #[inline]
    pub fn at(&self, i: u32) -> &T {
        let piece = self.table[(i >> BITS) as usize].get().expect("an index that was reserved");
        &piece[(i & ((1 << BITS) - 1)) as usize]
    }

    /// Item `i`, its piece made when it is not there yet; `None` past the end.
    #[inline]
    pub fn at_or_make(&self, i: u32) -> Option<&T> {
        ((i >> BITS) < self.table.len() as u32).then(|| &self.piece(i >> BITS)[(i & ((1 << BITS) - 1)) as usize])
    }

    pub fn len(&self) -> u32 {
        self.next.load(Relaxed)
    }

    pub fn memory(&self) -> usize {
        let pieces = self.table.iter().filter(|p| p.get().is_some()).count();
        (pieces << BITS) * size_of::<T>() + size_of_val(&*self.table)
    }
}

/// One bit per number (an NTFS file record): was it seen before? A few hundred KB for a whole drive.
pub struct Bits(Seg<AtomicU64, 14>);

impl Bits {
    pub fn new() -> Self {
        Bits(Seg::new(1 << 12))
    }

    /// Sets the bit and says whether it was clear.
    pub fn claim(&self, n: u32) -> bool {
        let bit = 1u64 << (n & 63);
        self.0.at_or_make(n >> 6).is_none_or(|w| w.fetch_or(bit, Relaxed) & bit == 0)
    }

    pub fn has(&self, n: u32) -> bool {
        self.0.at_or_make(n >> 6).is_some_and(|w| w.load(Relaxed) & (1u64 << (n & 63)) != 0)
    }

    pub fn memory(&self) -> usize {
        self.0.memory()
    }
}

const BLOCK_BITS: u32 = 16;
const BLOCK: usize = 1 << BLOCK_BITS;

/// The names, in blocks of 64 KB. A thread owns the block it writes to, so writing needs no lock; a name never crosses two blocks.
pub struct Names {
    table: Box<[OnceLock<Box<[UnsafeCell<u8>]>>]>,
    next: AtomicU32,
}

// SAFETY: a byte is written once, by the thread that owns its block (`NameWriter` is not shared), before the name's offset is
// published with release ordering (`Tree::add_listing`); it is only read after that.
unsafe impl Sync for Names {}
unsafe impl Send for Names {}

/// A thread's place in its own block. `Default` has none yet.
pub struct NameWriter {
    block: u32,
    used: usize,
}

impl Default for NameWriter {
    fn default() -> Self {
        NameWriter { block: 0, used: BLOCK }
    }
}

impl Names {
    pub fn new() -> Self {
        Names { table: (0..1usize << (32 - BLOCK_BITS)).map(|_| OnceLock::new()).collect(), next: AtomicU32::new(0) }
    }

    /// Stores `name` and returns its offset; `None` when 4 GB of names are held already (or the name is no file name).
    pub fn push(&self, w: &mut NameWriter, name: &[u8]) -> Option<u32> {
        if name.len() > BLOCK {
            return None;
        }
        if w.used + name.len() > BLOCK {
            let b = self.next.try_update(Relaxed, Relaxed, |v| ((v as usize) < self.table.len()).then_some(v + 1)).ok()?;
            self.table[b as usize].get_or_init(|| zeroed_slice(BLOCK));
            *w = NameWriter { block: b, used: 0 };
        }
        let cells = &self.table[w.block as usize].get()?[w.used..w.used + name.len()];
        // SAFETY: these bytes are this writer's alone and nobody knows their offset yet.
        unsafe { std::ptr::copy_nonoverlapping(name.as_ptr(), cells.as_ptr() as *mut u8, name.len()) };
        let off = (w.block << BLOCK_BITS) | w.used as u32;
        w.used += name.len();
        Some(off)
    }

    pub fn get(&self, off: u32, len: usize) -> &[u8] {
        let Some(block) = self.table[(off >> BLOCK_BITS) as usize].get() else { return &[] };
        let at = (off as usize) & (BLOCK - 1);
        let cells = &block[at..at + len];
        // SAFETY: the offset was published after the bytes were written, and they never change again.
        unsafe { std::slice::from_raw_parts(cells.as_ptr() as *const u8, len) }
    }

    pub fn memory(&self) -> usize {
        self.next.load(Relaxed) as usize * BLOCK + size_of_val(&*self.table)
    }
}

/// UTF-16 as UTF-8, a lone surrogate (NTFS allows one in a name) as the three bytes it would have (WTF-8): the exact name can be
/// opened again. `out` is emptied first.
pub fn to_wtf8(units: impl Iterator<Item = u16>, out: &mut Vec<u8>) {
    out.clear();
    for c in char::decode_utf16(units) {
        match c {
            Ok(c) if c.is_ascii() => out.push(c as u8),
            Ok(c) => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
            Err(e) => {
                let u = e.unpaired_surrogate();
                out.extend_from_slice(&[0xE0 | (u >> 12) as u8, 0x80 | ((u >> 6) & 0x3F) as u8, 0x80 | (u & 0x3F) as u8]);
            }
        }
    }
}

/// The exact UTF-16 of a name stored by [`to_wtf8`], added to `out`.
pub fn to_utf16(bytes: &[u8], out: &mut Vec<u16>) {
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        let (n, first) = match b {
            0..0x80 => (1, b as u32),
            0x80..0xE0 => (2, (b & 0x1F) as u32),
            0xE0..0xF0 => (3, (b & 0x0F) as u32),
            _ => (4, (b & 0x07) as u32),
        };
        let c = bytes[i + 1..(i + n).min(bytes.len())].iter().fold(first, |v, &b| (v << 6) | (b & 0x3F) as u32);
        if c >= 0x10000 {
            out.push(0xD800 + ((c - 0x10000) >> 10) as u16);
            out.push(0xDC00 + ((c - 0x10000) & 0x3FF) as u16);
        } else {
            out.push(c as u16);
        }
        i += n;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_comes_back_exactly() {
        let names: [&[u16]; 5] = [
            &"plik.txt".encode_utf16().collect::<Vec<_>>(),
            &"Zażółć gęślą jaźń".encode_utf16().collect::<Vec<_>>(),
            &"日本語 🦀.rs".encode_utf16().collect::<Vec<_>>(),
            &[0x61, 0xD800, 0x62],         // a lone high surrogate
            &[0xDC00, 0xD83E, 0xDD80, 0x2E], // a lone low one, then a real pair
        ];
        let (mut b, all, mut w) = (Vec::new(), Names::new(), NameWriter::default());
        let kept: Vec<_> = names.iter().map(|n| { to_wtf8(n.iter().copied(), &mut b); (all.push(&mut w, &b).unwrap(), b.len()) }).collect();
        for (n, (off, len)) in names.iter().zip(kept) {
            let mut back = Vec::new();
            to_utf16(all.get(off, len), &mut back);
            assert_eq!(&back, n);
        }
    }

    #[test]
    fn threads_reserve_without_overlap() {
        let seg: Seg<AtomicU64, 6> = Seg::new(1 << 10);
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    for n in 1..100 {
                        let first = seg.reserve(n).unwrap();
                        (first..first + n).for_each(|i| assert_eq!(seg.at(i).fetch_add(1, Relaxed), 0));
                    }
                });
            }
        });
        assert_eq!(seg.len(), 8 * 99 * 50);
        assert!((0..seg.len()).all(|i| seg.at(i).load(Relaxed) == 1));
        assert!(seg.reserve(u32::MAX - 5).is_none(), "a full array says so");
    }

    #[test]
    fn a_bit_is_claimed_once() {
        let b = Bits::new();
        assert!(b.claim(5) && !b.claim(5) && b.claim(6) && b.claim(5_000_000) && !b.claim(5_000_000));
        assert!(b.has(6) && !b.has(7));
    }
}
