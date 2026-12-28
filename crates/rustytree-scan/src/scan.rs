//! A scan in the background: start, look at it while it runs, stop it.

use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::tree::Tree;
use crate::{mft, sys, walk};

/// How to read the folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Method {
    /// List the folders. Works everywhere, no administrator rights.
    #[default]
    Walk,
    /// Read the NTFS file table. Needs administrator rights and a local NTFS drive.
    FileTable,
    /// The file table where it can be read, otherwise the walk. Never asks for rights: it only uses the ones the program has.
    Auto,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    pub method: Method,
    /// Threads; `None` for one per logical processor, 4 to 16.
    pub threads: Option<usize>,
    /// Below-normal priority, for a scan nobody waits for.
    pub background: bool,
}

/// How a scan ended.
#[derive(Debug, Clone, Default)]
pub struct Outcome {
    pub time: Duration,
    pub cancelled: bool,
    /// Set when the file table was read.
    pub table: Option<mft::Stats>,
    /// Why the file table was not used, when [`Method::Auto`] fell back to the walk.
    pub fell_back: Option<String>,
}

#[derive(Default)]
pub struct Progress {
    entries: AtomicU64,
    bytes: AtomicU64,
    /// Bytes of the file table read, and all of them (0 for a walk).
    pub(crate) table_done: AtomicU64,
    pub(crate) table_all: AtomicU64,
}

impl Progress {
    pub(crate) fn add(&self, entries: u64, bytes: u64) {
        self.entries.fetch_add(entries, Relaxed);
        self.bytes.fetch_add(bytes, Relaxed);
    }

    pub fn entries(&self) -> u64 {
        self.entries.load(Relaxed)
    }

    pub fn bytes(&self) -> u64 {
        self.bytes.load(Relaxed)
    }

    /// The part of the file table that is read, 0 to 1; `None` for a walk (compare [`Progress::bytes`] with the drive's used space).
    pub fn table(&self) -> Option<f32> {
        let all = self.table_all.load(Relaxed);
        (all > 0).then(|| self.table_done.load(Relaxed) as f32 / all as f32)
    }
}

/// A running or finished scan. Dropping it stops it.
pub struct Scan {
    pub tree: Arc<Tree>,
    pub progress: Arc<Progress>,
    result: Arc<Mutex<Option<io::Result<Outcome>>>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Scan {
    pub fn start(root: impl Into<PathBuf>, options: Options) -> Scan {
        Scan::with(root.into(), move |t, p| run(t, p, options))
    }

    fn with(root: PathBuf, work: impl FnOnce(&Tree, &Progress) -> io::Result<Outcome> + Send + 'static) -> Scan {
        let tree = Arc::new(Tree::new(&root));
        let (progress, result) = (Arc::new(Progress::default()), Arc::new(Mutex::new(None)));
        let (t, p, r) = (tree.clone(), progress.clone(), result.clone());
        let thread = std::thread::Builder::new().name("rustytree-scan".into()).spawn(move || {
            let out = work(&t, &p);
            *r.lock().unwrap_or_else(|e| e.into_inner()) = Some(out);
        });
        if let Err(e) = &thread {
            *result.lock().unwrap_or_else(|e| e.into_inner()) = Some(Err(io::Error::new(e.kind(), e.to_string())));
        }
        Scan { tree, progress, result, thread: thread.ok() }
    }

    /// Stops the scan within a listing or two. What was found stays in the tree; the folders not reached stay
    /// [`Waiting`](crate::State::Waiting).
    pub fn cancel(&self) {
        self.tree.cancel.store(true, Relaxed);
    }

    /// Also true when its thread fell: [`Scan::wait`] then has the error.
    pub fn is_done(&self) -> bool {
        self.thread.as_ref().is_none_or(|t| t.is_finished()) || self.result.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    /// Waits for the end. An error means the folder could not be read at all.
    pub fn wait(mut self) -> io::Result<(Arc<Tree>, Outcome)> {
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        let r = self.result.lock().unwrap_or_else(|e| e.into_inner()).take();
        Ok((self.tree.clone(), r.unwrap_or_else(|| Err(io::Error::other("the scan ended unexpectedly")))?))
    }
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn run(tree: &Tree, progress: &Progress, o: Options) -> io::Result<Outcome> {
    let started = Instant::now();
    let threads = o.threads.unwrap_or_else(|| std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(4, 16));
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads.max(1))
        .thread_name(|i| format!("rustytree-{i}"))
        .start_handler(move |_| if o.background { sys::lower_priority() })
        .build()
        .map_err(io::Error::other)?;
    let mut out = Outcome::default();
    if o.method != Method::Walk {
        match mft::scan_volume(tree, progress, &pool) {
            Ok(s) => out.table = Some(s),
            Err(_) if tree.cancel.load(Relaxed) => {}
            Err(e) if o.method == Method::Auto => out.fell_back = Some(e.to_string()),
            Err(e) => return Err(e),
        }
        progress.table_all.store(0, Relaxed);
    }
    if out.table.is_none() && !tree.cancel.load(Relaxed) {
        walk::run(tree, progress, &pool)?;
    }
    out.time = started.elapsed();
    out.cancelled = tree.cancel.load(Relaxed);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scan_whose_thread_fell_ends_with_an_error() {
        let s = Scan::with(r"X:\".into(), |_, _| panic!("made by the test"));
        let from = Instant::now();
        while !s.is_done() {
            assert!(from.elapsed() < Duration::from_secs(10), "it never ends");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(s.wait().is_err_and(|e| e.to_string().contains("unexpectedly")));
    }
}
