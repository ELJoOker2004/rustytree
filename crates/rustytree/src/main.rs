#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! RustyTree: where the space of a drive or a folder goes. A rustyfiles add-on, a program of its own.

mod age;
mod copies;
mod flow;
mod lang;
mod look;
mod model;
mod older;
mod paint;
mod preview;
mod ready;
mod recycle;
mod settings;
mod text;
mod view;
mod win;

use std::path::PathBuf;
use std::time::Duration;

use gpui::{AppContext, Bounds, WindowBounds, WindowOptions, point, px, size};

/// What the command line says. What is not known is passed over: a later rustyfiles may say more.
#[derive(Default, Debug, PartialEq)]
pub struct Args {
    pub folder: Option<PathBuf>,
    pub theme: Option<String>,
    pub lang: Option<String>,
    /// Read the drive's file table (the program was started as administrator for it).
    pub fast: bool,
    pub uninstall: bool,
}

fn args(list: impl Iterator<Item = std::ffi::OsString>) -> Args {
    let mut a = Args::default();
    let mut list = list.peekable();
    while let Some(x) = list.next() {
        match x.to_str() {
            Some("--theme") => a.theme = list.next().map(|v| v.to_string_lossy().into_owned()),
            Some("--lang") => a.lang = list.next().map(|v| v.to_string_lossy().into_owned()),
            Some("--fast") => a.fast = true,
            Some("--uninstall") => a.uninstall = true,
            Some(s) if s.starts_with("--") => {}
            // (`C:` alone would be the folder a program is in on that drive; `.` at the end comes from the menu entry)
            Some(s) if s.len() == 2 && s.ends_with(':') => a.folder = Some(format!("{s}\\").into()),
            _ => {
                let p: PathBuf = PathBuf::from(x).components().collect();
                // (a whole path stays as it is: Windows would cut a dot at its end)
                a.folder = Some(if p.is_absolute() { p } else { std::path::absolute(&p).unwrap_or(p) });
            }
        }
    }
    a
}

fn main() {
    win::remember_who_started_it();
    let a = args(std::env::args_os().skip(1));
    if a.uninstall {
        let ok = win::set_menu(false, "").is_ok();
        std::process::exit(!ok as i32);
    }
    gpui_platform::application().with_assets(rf_ui::IconAssets).run(move |cx| {
        let s = settings::Settings::load();
        let l = view::first_look(&a, cx);
        view::set_language(&s, &l);
        view::set_theme(&l, cx);
        rf_ui::init(cx, rf_ui::Interface::Viewer);
        let bounds = match s.window {
            Some([x, y, w, h]) => Bounds::new(point(px(x), px(y)), size(px(w.max(720.)), px(h.max(420.)))),
            None => Bounds::centered(None, size(px(1320.), px(820.)), cx),
        };
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(720.), px(420.))),
            window_background: l.material,
            ..rf_ui::title_bar::window_options()
        };
        let opened = rf_ui::root::open(options, cx, move |window, cx| {
            window.set_window_title("RustyTree");
            cx.new(|cx| view::View::new(a, s, window, cx))
        });
        if let Err(e) = opened {
            eprintln!("no window: {e:#}");
            cx.quit();
        }
        // (should the end below ever not be reached, the program ends all the same: nobody could see that it still runs)
        cx.on_window_closed(|cx, _| if cx.windows().is_empty() { recycle::end_after(Duration::from_secs(2)) }).detach();
        cx.activate(true);
    });
    recycle::wait_until_done();
    // The scan only reads, so nobody waits for its last folders. (Windows does: a program whose thread still waits for a busy hard disk
    // stays in the Task Manager, probably until that has answered: sixteen seconds at most in our trials. And only here is its window
    // sure to be gone: GPUI tells that a window is closed while it is still on the screen, and one ended there could stay as long.)
    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_line_is_read_and_the_unknown_passed_over() {
        let read = |l: &[&str]| args(l.iter().map(|s| s.into()));
        let a = read(&["--theme", "dark", "--lang", "pl", "--new-thing", r"D:\a b\."]);
        assert_eq!((a.theme.as_deref(), a.lang.as_deref(), a.folder), (Some("dark"), Some("pl"), Some(r"D:\a b".into())));
        assert_eq!(read(&["c:"]).folder, Some(r"c:\".into()));
        assert_eq!(read(&[r"C:\.", "--fast"]), Args { folder: Some(r"C:\".into()), fast: true, ..Default::default() });
        assert!(read(&["--uninstall"]).uninstall);
        let here = std::env::current_dir().unwrap();
        assert_eq!((read(&["a folder"]).folder, read(&["."]).folder), (Some(here.join("a folder")), Some(here)));
    }
}
