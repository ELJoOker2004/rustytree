//! The scan without administrator rights: every folder listed, many at once.
//!
//! A listing (`NtQueryDirectoryFile`, class FileIdExtdDirectoryInformation) says all the tree needs, so no file is opened. A folder is
//! opened by its name inside its already open parent. The threads take the newest folder first, so the number of open parents stays
//! near the depth of the tree times the threads.

use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};

use crate::kind::Kind;
use crate::scan::Progress;
use crate::seg::{to_utf16, to_wtf8};
use crate::sys::{self, Handle};
use crate::tree::{AWAY, CLOUD, DIR, Entry, LINK, POINTS, State, Tree, Worker};

/// A thread's buffers, kept from folder to folder.
struct Lane {
    w: Worker,
    list: Vec<u64>,
    entries: Vec<Entry>,
    name: Vec<u8>,
    wide: Vec<u16>,
}

struct Walk<'a> {
    tree: &'a Tree,
    progress: &'a Progress,
    lanes: Vec<Mutex<Lane>>,
    /// File ids are NTFS record numbers.
    ntfs: bool,
    cluster: u64,
}

/// Walks the tree's root on `pool`. `Err` only when the root itself cannot be opened.
pub(crate) fn run(tree: &Tree, progress: &Progress, pool: &rayon::ThreadPool) -> std::io::Result<()> {
    let root = Arc::new(sys::open_root(tree.root())?);
    let vol = sys::volume(tree.root());
    tree.volume.store(sys::serial(&root), Relaxed);
    let lane = || Mutex::new(Lane { w: Worker::default(), list: vec![0; 8 * 1024], entries: Vec::new(), name: Vec::new(), wide: Vec::new() });
    let walk = Walk { tree, progress, lanes: (0..pool.current_num_threads()).map(|_| lane()).collect(), ntfs: vol.local && vol.fs == "NTFS", cluster: vol.cluster };
    pool.scope(|sc| walk.list(sc, root, 0));
    let workers = walk.lanes.into_iter().map(|l| l.into_inner().unwrap_or_else(|e| e.into_inner()).w).collect();
    pool.install(|| tree.settle_links(workers, ask));
    Ok(())
}

/// The size of a file as it is now, asked of the file.
fn ask(p: &Path) -> Option<(u64, u64)> {
    let size = std::fs::metadata(p).ok()?.len();
    Some((size, sys::size_on_disk(p).unwrap_or(size)))
}

impl<'a> Walk<'a> {
    fn open(&'a self, sc: &rayon::Scope<'a>, parent: Arc<Handle>, place: u32, node: u32) {
        if self.tree.cancel.load(Relaxed) {
            return;
        }
        let opened = {
            let mut lane = self.lane();
            lane.wide.clear();
            to_utf16(self.tree.name_bytes(node), &mut lane.wide);
            sys::open_child(&parent, &mut lane.wide)
        };
        drop(parent);
        match opened {
            Ok(h) => self.list(sc, Arc::new(h), place),
            Err(s) => self.tree.set_state(place, if s == sys::STATUS_ACCESS_DENIED { State::Denied } else { State::Failed }),
        }
    }

    /// (never waited for: a lane belongs to one thread, and nothing inside waits for another task)
    fn lane(&self) -> std::sync::MutexGuard<'_, Lane> {
        self.lanes[rayon::current_thread_index().unwrap_or(0)].lock().unwrap_or_else(|e| e.into_inner())
    }

    fn list(&'a self, sc: &rayon::Scope<'a>, dir: Arc<Handle>, place: u32) {
        let mut lane = self.lane();
        let Lane { w, list, entries, name, .. } = &mut *lane;
        entries.clear();
        let (mut bytes, mut counted) = (0u64, 0usize);
        let r = sys::list(&dir, list, |f| {
            to_wtf8(f.name.as_chunks::<2>().0.iter().map(|&c| u16::from_le_bytes(c)), name);
            let Some(off) = self.tree.names.push(&mut w.names, name) else { return false };
            let mut e = Entry { name: off, len: name.len() as u16, mtime: sys::unix(f.written), ..Default::default() };
            let folder = f.attrs & sys::FILE_ATTRIBUTE_DIRECTORY != 0;
            if folder {
                e.flags |= DIR;
            }
            if self.ntfs {
                (e.record, e.seq) = (u32::try_from(f.id & 0xFFFF_FFFF_FFFF).unwrap_or(0), (f.id >> 48) as u16);
            }
            if f.attrs & sys::CLOUD_ATTRS != 0 {
                e.flags |= CLOUD;
            }
            if f.attrs & sys::FILE_ATTRIBUTE_REPARSE_POINT != 0 && sys::is_link_tag(f.tag) {
                e.flags |= POINTS;
            } else if !folder {
                (e.size, e.alloc) = (f.size, f.alloc);
                e.kind = Kind::of(name) as u8;
                if !self.tree.claim(e.record) {
                    e.flags |= LINK;
                } else {
                    bytes += e.size;
                }
            } else if f.attrs & sys::FILE_ATTRIBUTE_RECALL_ON_OPEN != 0 {
                // listing it would download it
                e.flags |= AWAY;
            }
            entries.push(e);
            // a folder with a million files must not look like a scan that hangs
            if entries.len() - counted >= 4096 {
                self.progress.add((entries.len() - counted) as u64, std::mem::take(&mut bytes));
                counted = entries.len();
            }
            !self.tree.cancel.load(Relaxed)
        });
        self.progress.add((entries.len() - counted) as u64, bytes);
        // A file packed by Windows (CompactOS) lists 0 bytes on disk, its data lies in a stream of its own: that one is asked for. Not
        // a cloud file, which must not be opened, nor a further name of a file that was asked for already.
        if entries.iter().any(|e| e.alloc == 0 && e.size > 0 && e.flags & (CLOUD | LINK) == 0) {
            let folder = self.tree.path_of_place(place);
            for e in entries.iter_mut().filter(|e| e.alloc == 0 && e.size > 0 && e.flags & (CLOUD | LINK) == 0) {
                let n = String::from_utf8_lossy(self.tree.names.get(e.name, e.len as usize));
                e.alloc = sys::size_on_disk(&folder.join(&*n)).map_or(0, |a| a.next_multiple_of(self.cluster.max(1)));
            }
        }
        let state = match r {
            _ if self.tree.cancel.load(Relaxed) => State::Waiting,
            Ok(()) => State::Listed,
            Err(sys::STATUS_ACCESS_DENIED) => State::Denied,
            Err(_) => State::Failed,
        };
        if state == State::Waiting {
            // half a listing would look like a whole one
            return;
        }
        let first = self.tree.add_listing(w, place, entries, state);
        let Some(first) = first else { return };
        let mut child = first.dirs;
        for (k, e) in entries.iter().enumerate().filter(|(_, e)| e.flags & (DIR | POINTS) == DIR) {
            if e.flags & AWAY != 0 {
                self.tree.set_state(child, State::Offline);
            } else {
                let (dir, node, place) = (dir.clone(), first.nodes + k as u32, child);
                sc.spawn(move |sc| self.open(sc, dir, place, node));
            }
            child += 1;
        }
    }
}
