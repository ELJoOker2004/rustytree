//! What the user chose, in `%APPDATA%\rustytree\settings.json` (`RUSTYTREE_CONFIG_DIR` names another folder, for tests).

use std::path::{Path, PathBuf};

use rustytree_scan::{Kind, Metric};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Paint {
    /// What a file is.
    Kind,
    /// How large it is beside the largest one of the scan, green to red.
    Size,
    /// How deep it lies.
    Level,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Column {
    Name,
    Share,
    Size,
    Disk,
    Files,
    Folders,
    Date,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum By {
    Size,
    OnDisk,
    Files,
}

impl By {
    pub fn metric(self) -> Metric {
        match self {
            By::Size => Metric::Size,
            By::OnDisk => Metric::OnDisk,
            By::Files => Metric::Files,
        }
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub tree_right: bool,
    /// The tree's part of the window.
    pub split: f32,
    pub sort: Column,
    pub descending: bool,
    pub by: By,
    pub paint: Paint,
    /// The files alone, without the folders around them.
    pub flat: bool,
    pub names: bool,
    pub sizes: bool,
    pub shares: bool,
    pub counts: bool,
    pub full_paths: bool,
    /// Numbered files that belong together are one row and one tile.
    pub numbered: bool,
    /// A frame around the files that take 1% of the scan or more.
    pub mark: bool,
    /// The map moves to what it shows next (when Windows' own animations are on).
    pub motion: bool,
    pub round: f32,
    pub gaps: f32,
    pub depth: u8,
    pub share: bool,
    pub size: bool,
    pub disk: bool,
    pub files: bool,
    pub folders: bool,
    pub date: bool,
    /// By `Kind`'s number.
    pub colors: [String; 7],
    /// The smallest file looked at in the search for copies, in MB; 0 for every file.
    pub copies_from: u32,
    /// So many of the newest versions of a thing stay.
    pub keep_newest: u32,
    /// The list last looked at under "Clean up" was that of the older versions.
    pub older_last: bool,
    /// By rustyfiles' code; empty: as rustyfiles has it, else as Windows.
    pub language: String,
    pub recent: Vec<PathBuf>,
    pub window: Option<[f32; 4]>,
    /// The question about the menu of folders was answered: it comes once.
    pub menu_asked: bool,
    /// When this was chosen, in milliseconds since 1970: a slow write must not put it over something newer.
    pub at: u64,
}

/// Told apart also with the common kinds of colour blindness (checked).
pub const COLORS: [&str; 7] = ["#65656D", "#B02839", "#9E50AB", "#C67B02", "#6FAF7A", "#00A1D9", "#5665F9"];

impl Default for Settings {
    fn default() -> Self {
        Settings {
            tree_right: false,
            split: 0.5,
            sort: Column::Size,
            descending: true,
            by: By::Size,
            paint: Paint::Size,
            flat: false,
            names: true,
            sizes: true,
            shares: false,
            counts: false,
            full_paths: false,
            numbered: true,
            mark: true,
            motion: true,
            round: 4.,
            gaps: 1.,
            depth: 12,
            share: true,
            size: true,
            disk: true,
            files: true,
            folders: true,
            date: true,
            colors: COLORS.map(String::from),
            copies_from: 1,
            keep_newest: 2,
            older_last: false,
            language: String::new(),
            recent: Vec::new(),
            window: None,
            menu_asked: false,
            at: 0,
        }
    }
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn file() -> Option<PathBuf> {
    let dir = match std::env::var_os("RUSTYTREE_CONFIG_DIR") {
        Some(d) => PathBuf::from(d),
        None => PathBuf::from(std::env::var_os("APPDATA")?).join("rustytree"),
    };
    Some(dir.join("settings.json"))
}

impl Settings {
    pub fn load() -> Settings {
        // (a window closed a moment ago may still be writing them; not waited for long, the file is whole at any time)
        let _turn = crate::win::Turn::take(500);
        file().and_then(|f| Settings::read(&f)).unwrap_or_default()
    }

    fn read(f: &Path) -> Option<Settings> {
        std::fs::read_to_string(f).ok().and_then(|t| Settings::parse(&t))
    }

    /// As they are now, to be written off the interface thread.
    pub fn chosen_now(&self) -> Settings {
        Settings { at: now(), ..self.clone() }
    }

    pub fn parse(text: &str) -> Option<Settings> {
        let mut s: Settings = serde_json::from_str(text).ok()?;
        s.split = s.split.clamp(0.2, 0.8);
        s.round = s.round.clamp(0., 12.);
        s.gaps = s.gaps.clamp(0., 3.);
        s.depth = s.depth.clamp(1, 40);
        s.keep_newest = s.keep_newest.clamp(1, 3);
        Some(s)
    }

    pub fn save(&self) {
        if let Some(f) = file() {
            let _ = self.write(&f);
        }
    }

    /// One at a time, over all windows of the program, and never over what was chosen later.
    fn write(&self, f: &Path) -> std::io::Result<()> {
        use std::io::Write;
        let Some(_turn) = crate::win::Turn::take(30_000) else { return Err(std::io::ErrorKind::TimedOut.into()) };
        // (a time that is still to come is a clock that was set back: that would hold for ever)
        if Settings::read(f).is_some_and(|there| there.at > self.at && there.at <= now()) {
            return Ok(());
        }
        let text = serde_json::to_string_pretty(self)?;
        f.parent().map_or(Ok(()), std::fs::create_dir_all)?;
        // (whole or not at all: beside the old one, on the disk, and only then in its place)
        let new = f.with_extension("new");
        let mut file = std::fs::File::create(&new)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&new, f)
    }

    pub fn color(&self, k: Kind) -> gpui::Hsla {
        let i = k as usize;
        crate::look::color(&self.colors[i]).or_else(|| crate::look::color(COLORS[i])).unwrap_or_default()
    }

    /// Whether the map shows the files alone. Counted by files each one weighs the same, and a map of equal tiles says nothing: the
    /// folders are shown then, and the choice waits for the other measures.
    pub fn files_alone(&self) -> bool {
        self.flat && self.by != By::Files
    }

    /// The choices of `other`. What is no choice stays: the folders scanned before, the window's place and how it is divided, and
    /// that the first question was answered.
    pub fn choose_as(&mut self, other: Settings) {
        *self = Settings { recent: std::mem::take(&mut self.recent), split: self.split, window: self.window, menu_asked: self.menu_asked, ..other };
    }

    pub fn remember(&mut self, p: &std::path::Path) {
        self.recent.retain(|r| r != p);
        self.recent.insert(0, p.to_path_buf());
        self.recent.truncate(6);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_alone_waits_while_files_are_counted() {
        let mut s = Settings { flat: true, ..Default::default() };
        assert!(s.files_alone());
        s.by = By::Files;
        assert!(!s.files_alone());
        s.by = By::OnDisk;
        assert!(s.files_alone());
        s.flat = false;
        assert!(!s.files_alone());
    }

    #[test]
    fn a_new_window_shows_folders_coloured_by_size_and_a_saved_choice_stays() {
        let s = Settings::default();
        assert!(s.by == By::Size && s.paint == Paint::Size && !s.flat);
        assert_eq!(Settings::parse(r#"{"paint":"Kind"}"#).unwrap().paint, Paint::Kind);
    }

    #[test]
    fn choices_put_back_leave_the_window_and_the_folders_alone() {
        let mine = Settings { round: 0., paint: Paint::Level, names: false, ..Default::default() };
        let mut s = mine.clone();
        s.choose_as(Settings::default());
        assert_eq!(s, Settings::default());
        // (moved and scanned meanwhile)
        (s.split, s.window, s.menu_asked) = (0.3, Some([1., 2., 3., 4.]), true);
        s.remember(std::path::Path::new("C:\\x"));
        let now = s.clone();
        s.choose_as(mine.clone());
        assert_eq!(s, Settings { split: 0.3, window: now.window, recent: now.recent, menu_asked: true, ..mine });
        s.choose_as(Settings::default());
        assert!(s.menu_asked);
    }

    #[test]
    fn a_slow_write_does_not_undo_a_newer_one_and_no_half_file_is_read() {
        let d = std::env::temp_dir().join(format!("rustytree-settings-{}", std::process::id()));
        let f = d.join("settings.json");
        let with = |at: u64| Settings { at, split: 0.2 + at as f32 / 1000., ..Default::default() };
        with(5).write(&f).unwrap();
        with(3).write(&f).unwrap();
        assert_eq!(Settings::read(&f), Some(with(5)));
        // several windows at once, in any order, and one that starts and reads meanwhile
        std::thread::scope(|s| {
            for t in 0..4u64 {
                let (f, with) = (&f, &with);
                s.spawn(move || (0..10).for_each(|i| with(10 + (i * 7 + t * 11) % 40).write(f).unwrap()));
            }
            s.spawn(|| (0..200).for_each(|_| if let Ok(t) = std::fs::read_to_string(&f) { assert!(Settings::parse(&t).is_some(), "{t:?}") }));
        });
        let last = (0..4u64).flat_map(|t| (0..10u64).map(move |i| 10 + (i * 7 + t * 11) % 40)).max().unwrap();
        assert_eq!(Settings::read(&f), Some(with(last)));
        // a clock that was wrong once does not keep the settings for ever
        with(now() + 3_600_000).write(&f).unwrap();
        let mine = Settings::default().chosen_now();
        mine.write(&f).unwrap();
        assert_eq!(Settings::read(&f), Some(mine));
        assert!(!f.with_extension("new").exists());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn an_older_or_odd_file_still_loads() {
        let s = Settings::parse(r#"{"split":9.0,"depth":0,"tree_right":true,"unknown":1}"#).unwrap();
        assert!(s.tree_right && s.split == 0.8 && s.depth == 1 && s.sort == Column::Size && s.mark);
        assert!(Settings::parse("{").is_none());
        let mut s = Settings::default();
        (0..9).for_each(|i| s.remember(&PathBuf::from(format!("C:\\{}", i % 8))));
        assert_eq!((s.recent.len(), s.recent[0].clone(), s.recent[1].clone()), (6, "C:\\0".into(), "C:\\7".into()));
        assert_eq!(Settings::parse(&serde_json::to_string(&s).unwrap()).unwrap(), s);
    }
}
