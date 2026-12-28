//! The window: the bar, the tree, the map and the lists, the settings and the questions asked over them.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{AnyElement, App, Bounds, ClickEvent, ClipboardItem, Context, Div, DragMoveEvent, Entity, FocusHandle, FontWeight, Hsla, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, NavigationDirection, Pixels,
    Point, ScrollHandle, ScrollStrategy, SharedString, Stateful, UniformListScrollHandle, Window, WindowBackgroundAppearance, canvas, div, px, relative, uniform_list};
use rf_ui::input::{Input, InputEvent, InputState};
use rf_ui::scrollbar::{Scrollbar, ScrollbarMode};
use rf_ui::title_bar::{Labels, Surface, TitleBar};
use rf_ui::{Icon, IconName as I, h_flex, v_flex};
use rustytree_scan::dupes::Step;
use rustytree_scan::map::{self, What};
use rustytree_scan::piles::{Numbered, Pile};
use rustytree_scan::same::Same;
use rustytree_scan::watch::Watch;
use rustytree_scan::{Filter, Kind, Method, NodeId, Options, Outcome, Scan, State, Tree};

use crate::age::Age;
use crate::copies::{self, Copies, Line, Moving};
use crate::flow::{Drawn, Flow};
use crate::lang::{self, LANGS, say};
use crate::look::{self, Look};
use crate::model::{self, Ask, Model, Row, Tab};
use crate::older::{self, Older};
use crate::paint::{self, Map};
use crate::preview::{Preview, Told};
use crate::ready;
use crate::recycle::{self, Checked, No};
use crate::settings::{By, COLORS, Column, Paint, Settings};
use crate::text;
use crate::win::{self, Drive};
use crate::Args;

const ROW: f32 = 30.;

/// Why an entry has no box.
fn needed() -> &'static str {
    say("Windows, a program or your account needs this, so it stays.")
}

/// The columns after the name, in their order, and how wide they are.
const COLUMNS: [(Column, f32); 6] = [(Column::Share, 118.), (Column::Size, 76.), (Column::Disk, 76.), (Column::Files, 78.), (Column::Folders, 70.), (Column::Date, 88.)];
/// More colours for the types than the ones they start with.
const SWATCHES: [&str; 14] = ["#B02839", "#E0533D", "#C67B02", "#C9B22C", "#6FAF7A", "#2E8B57", "#1FA39A", "#00A1D9", "#3B7DD8", "#5665F9", "#9E50AB", "#D65C9E", "#8A6D5A", "#65656D"];

/// The look before the first frame: rustyfiles' file, else Windows' light or dark.
pub fn first_look(a: &Args, cx: &App) -> Look {
    let read = look::file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| Look::parse(&t));
    let mut l = read.unwrap_or_else(|| {
        Look::plain(match a.theme.as_deref() {
            Some("light") => false,
            Some("dark" | "black") => true,
            _ => rf_ui::theme::dark(cx.window_appearance()),
        })
    });
    if let Some(code) = a.lang.clone().filter(|c| c != "system") {
        l.language = code;
    }
    l
}

/// The language chosen in this window's settings, else the look's. It decides too from which side the window is laid out.
pub fn set_language(s: &Settings, l: &Look) {
    lang::set(if s.language.is_empty() { &l.language } else { &s.language });
    gpui::set_layout_rtl(lang::now().is_rtl());
}

/// What the edge a line begins at is called in the window's coordinates: a place given with `left` or `right` is not mirrored.
fn at_start(d: Div, v: impl Into<Pixels>) -> Div {
    let v: Pixels = v.into();
    if gpui::layout_rtl() { d.right(v) } else { d.left(v) }
}

fn at_end(d: Div, v: impl Into<Pixels>) -> Div {
    let v: Pixels = v.into();
    if gpui::layout_rtl() { d.left(v) } else { d.right(v) }
}

/// The files with a frame on the map, in words.
fn framed_words() -> String {
    say("Framed: files that take {n}% of the whole or more").replace("{n}", &paint::FRAMED.to_string())
}

/// What is free on a drive.
fn free_words(d: &Drive) -> String {
    format!("{}: {} / {}", say("Free space"), text::size(d.free), text::size(d.all))
}

/// The same colours for rustyfiles' controls (its tooltips and scroll bars).
pub fn set_theme(l: &Look, cx: &mut App) {
    let font_family = l.font.clone().map_or_else(|| rf_ui::theme::system_font(cx), SharedString::from);
    cx.set_global(rf_ui::Theme { dark: l.dark, material: rf_ui::look::Material::Automatic, card: l.card, text: l.ink, text_secondary: l.ink2, border: l.border, accent: l.accent, font_family, animations: || true });
}

/// What is asked over the window.
#[derive(Clone)]
enum Over {
    Drives,
    Settings,
    /// The ready-made filters, under the field.
    Filters,
    /// `alone`: the file itself, where it also stands for numbered ones.
    Menu { node: NodeId, alone: bool, at: Point<Pixels>, in_map: bool },
    /// It is being looked at whether the Recycle Bin takes it; `alone` as above.
    Check(NodeId, bool),
    /// `true`: asked again, because it changed since the first question.
    Delete(NodeId, Rc<Checked>, bool),
    /// Whether all these numbered files go to the bin.
    DeleteNumbered(Rc<Going>),
    /// A folder that is not moved: the filter hides so many files in it, of that size.
    Hidden(NodeId, u64, u64),
    /// Whether the marked copies go to the bin: how many, and what that frees.
    DeleteCopies(u64, u64),
    /// It is being looked at whether the bin takes the marked older versions, and then whether they go.
    CheckOlder,
    DeleteOlder(Rc<GoingOlder>),
    Problem(SharedString),
    /// Asked once, at the first start: whether to add the entry to the menu of folders.
    First,
}

/// Numbered files a question is about: exactly these go, whatever is shown by then.
struct Going {
    name: String,
    folder: PathBuf,
    files: Vec<(NodeId, Checked)>,
    size: u64,
    /// So many more of them the filter hides; they stay.
    hidden: u64,
}

/// Older versions a question is about: exactly these go.
struct GoingOlder {
    files: Vec<(NodeId, Checked)>,
    /// For each of them, the versions beside it that stay.
    stay: Vec<copies::Stays>,
    versions: u64,
    /// What does not fit in their groups.
    doubts: Vec<String>,
}

fn away_words() -> &'static str {
    say("This file is only in the cloud. A preview would download it.")
}

fn hwnd(window: &Window) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

/// Puts what the look names behind the window: Windows' material, or HyperGlass. True when the glass was started.
fn lay_material(l: &Look, window: &Window) -> bool {
    let h = hwnd(window);
    let glass = l.glass.is_some_and(|[frost, tint, refraction, saturation]| {
        // (a value the file does not name is not a number, which the glass takes as its default)
        rf_glass::set_look(rf_glass::LookParams { frost, tint, refraction, saturation }.clamped());
        rf_glass::attach(h, l.dark)
    });
    if !glass {
        rf_glass::detach(h);
    }
    window.set_background_appearance(if glass { WindowBackgroundAppearance::Transparent } else { l.material });
    glass
}

struct SplitDrag;
struct Nothing;
impl Render for Nothing {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

pub struct View {
    /// This window has administrator rights, for reading the file table. It only shows things: what it deleted, opened or saved would be
    /// done with those rights, and maybe for another account.
    admin: bool,
    /// The entry in the menu of folders is there.
    menu: bool,
    look: Look,
    /// HyperGlass lies behind the window.
    glass: bool,
    look_time: Option<std::time::SystemTime>,
    lang: Option<String>,
    settings: Settings,
    /// The settings before each change made in this window, for taking it back.
    before: Vec<Settings>,
    drives: Vec<Drive>,
    /// The folder scanned, and by the file table?
    root: Option<PathBuf>,
    fast: bool,
    scan: Option<Scan>,
    tree: Option<Arc<Tree>>,
    outcome: Option<Result<Outcome, String>>,
    /// Counts scans, so that what an older one still sends is not taken.
    number: u32,
    started: std::time::Instant,
    model: Rc<Model>,
    /// The map's size the model was worked out for.
    model_area: (f32, f32),
    /// The tiles are on their way to the model's places.
    flow: Option<Rc<Flow>>,
    /// The folder that `model` shows.
    model_view: NodeId,
    asking: bool,
    again: bool,
    /// How often the model was asked for: whether something was chosen while a refresh was on its way.
    asks: u64,
    /// Says that something changed in the folder since the scan.
    watch: Option<Watch>,
    /// Its count when it was last looked at, and the count that the scan shown has in it.
    changes: (u64, u64),
    /// Since when a change waits for its refresh.
    waits: Option<std::time::Instant>,
    refreshing: bool,
    refreshed: std::time::Instant,
    age: Age,
    /// Something changed, and it is for the user to scan again.
    stale: bool,
    view: NodeId,
    history: Vec<NodeId>,
    open: HashSet<NodeId>,
    open_files: HashSet<NodeId>,
    /// The numbered files found in this scan so far.
    numbered: Arc<std::sync::Mutex<Numbered>>,
    selected: Option<NodeId>,
    /// It was chosen in the list on the right: with the preview open the arrows go through that list, not the tree.
    in_list: bool,
    preview: Preview,
    /// The chosen file is meant itself, not the numbered ones it stands for; the same for the one under the pointer.
    alone: bool,
    hover: Option<NodeId>,
    hover_alone: bool,
    /// The one under the pointer is on the map, and not a line of the tree; and it is the tile of the small things in that folder.
    hover_map: bool,
    hover_rest: bool,
    pointer: Point<Pixels>,
    /// A row to bring into sight once it is there.
    seek: Option<NodeId>,
    tab: Tab,
    /// Where the filter is written, what stands there, and whether it is being written.
    field: Entity<InputState>,
    wanted: String,
    typing: bool,
    /// The word in the empty field.
    named: &'static str,
    /// What it asks for; `None` when that is nothing.
    filter: Option<Arc<Filter>>,
    /// Its words that nobody can make sense of.
    odd: Vec<String>,
    /// The window's width, and where the field is in it.
    wide: f32,
    field_at: Bounds<Pixels>,
    area: Bounds<Pixels>,
    /// Pixels of the screen for each one here: 1.25 at 125%.
    scale: f32,
    over: Option<Over>,
    picking: Option<Kind>,
    /// The list of languages is open in the settings.
    naming: bool,
    deleting: bool,
    copies: Copies,
    older: Older,
    /// How often older versions were searched for: only the last answer counts.
    older_asked: u64,
    /// The boxes the pointer is drawn over get this mark, and the one it began at.
    sweep: Option<bool>,
    anchor: Option<(usize, bool)>,
    rows: UniformListScrollHandle,
    options_at: ScrollHandle,
    list: UniformListScrollHandle,
    copies_list: UniformListScrollHandle,
    older_list: UniformListScrollHandle,
    focus: FocusHandle,
}

impl View {
    pub fn new(a: Args, settings: Settings, window: &mut Window, cx: &mut Context<Self>) -> View {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let look = first_look(&a, cx);
        let glass = lay_material(&look, window);
        let field = cx.new(|cx| {
            let mut f = InputState::new(window, cx);
            f.set_context_menu_enabled(false);
            f
        });
        cx.subscribe_in(&field, window, |v, field, e: &InputEvent, _, cx| {
            match e {
                InputEvent::Change => {
                    let text = field.read(cx).value().to_string();
                    // (written by hand: the list would only lie over what it finds)
                    if text != v.wanted && matches!(v.over, Some(Over::Filters)) {
                        v.over = None;
                    }
                    v.filter_by(text, cx);
                }
                InputEvent::Focus => {
                    v.typing = true;
                    if v.over.is_none() {
                        v.over = Some(Over::Filters);
                    }
                }
                InputEvent::Blur => v.typing = false,
                InputEvent::PressEnter { .. } => {}
            }
            cx.notify();
        }).detach();
        let (preview, mut told) = Preview::new();
        let mut v = View {
            admin: win::is_admin(),
            menu: false,
            look,
            glass,
            look_time: look::file().and_then(|f| look::changed(&f)),
            lang: a.lang.clone().filter(|c| c != "system"),
            settings,
            before: Vec::new(),
            drives: Vec::new(),
            root: None,
            fast: a.fast,
            scan: None,
            tree: None,
            outcome: None,
            number: 0,
            started: std::time::Instant::now(),
            model: Rc::default(),
            model_area: (0., 0.),
            flow: None,
            model_view: 0,
            asking: false,
            again: false,
            asks: 0,
            watch: None,
            changes: (0, 0),
            waits: None,
            refreshing: false,
            refreshed: std::time::Instant::now(),
            age: Age::default(),
            stale: false,
            view: 0,
            history: Vec::new(),
            open: HashSet::new(),
            open_files: HashSet::new(),
            numbered: Arc::default(),
            alone: false,
            hover_alone: false,
            hover_map: false,
            hover_rest: false,
            selected: None,
            in_list: false,
            preview,
            hover: None,
            pointer: Point::default(),
            seek: None,
            tab: Tab::Map,
            field,
            wanted: String::new(),
            typing: false,
            named: "",
            filter: None,
            odd: Vec::new(),
            wide: 1320.,
            field_at: Bounds::default(),
            area: Bounds::default(),
            scale: window.scale_factor(),
            over: None,
            picking: None,
            naming: false,
            deleting: false,
            copies: Copies::default(),
            older: Older::default(),
            older_asked: 0,
            sweep: None,
            anchor: None,
            rows: UniformListScrollHandle::new(),
            options_at: ScrollHandle::new(),
            list: UniformListScrollHandle::new(),
            copies_list: UniformListScrollHandle::new(),
            older_list: UniformListScrollHandle::new(),
            focus,
        };
        v.read_drives(cx);
        v.read_menu(cx);
        if let Some(f) = a.folder {
            v.start(f, cx);
        }
        window.on_window_should_close(cx, {
            let me = cx.weak_entity();
            move |window, cx| {
                rf_glass::detach(hwnd(window));
                let b = window.window_bounds().get_bounds();
                let _ = me.update(cx, |v, _| {
                    // (the program ends now: Windows takes back a large tree at once, entry by entry it takes seconds)
                    v.scan.iter().for_each(|s| s.cancel());
                    std::mem::forget(v.tree.clone());
                    // (what is on its way to the bin is finished first, one file at most)
                    v.copies.moving.iter().for_each(|m| m.stop());
                    if v.admin {
                        return;
                    }
                    v.settings.window = Some([b.origin.x, b.origin.y, b.size.width, b.size.height].map(f32::from));
                    // (beside the window's thread: the settings may lie on a busy hard disk)
                    let (s, busy) = (v.settings.chosen_now(), recycle::Busy::new());
                    std::thread::spawn(move || {
                        s.save();
                        drop(busy);
                    });
                });
                true
            }
        });
        // (once it is open: the message comes back into the window)
        if std::env::var_os("RUSTYTREE_DPI").is_some() {
            let h = hwnd(window);
            cx.spawn(async move |_, cx| {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                win::trial_scale(h);
            }).detach();
        }
        cx.spawn_in(window, async move |this, cx| {
            while let Some(t) = futures::StreamExt::next(&mut told).await {
                if this.update_in(cx, |v, window, cx| v.preview_told(t, window, cx)).is_err() {
                    return;
                }
            }
        }).detach();
        // rustyfiles writes its look anew when it changes: looked at now and then, off this thread
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let now = this.update_in(cx, |v, window, cx| {
                    v.look_for_changes(cx);
                    if v.glass && matches!(rf_glass::state(hwnd(window)), rf_glass::GlassState::Failed(_)) {
                        // (no graphics card for it, or it was lost)
                        v.glass = false;
                        rf_glass::detach(hwnd(window));
                        window.set_background_appearance(v.look.material);
                    }
                    v.look_time
                });
                let Ok(old) = now else { return };
                let read = cx.background_spawn(async move {
                    let f = look::file()?;
                    let t = look::changed(&f)?;
                    (Some(t) != old).then(|| std::fs::read_to_string(&f).ok().and_then(|s| Look::parse(&s)).map(|l| (t, l))).flatten()
                }).await;
                let Some((time, mut l)) = read else { continue };
                let done = this.update_in(cx, |v, window, cx| {
                    if let Some(code) = &v.lang {
                        l.language = code.clone();
                    }
                    set_language(&v.settings, &l);
                    set_theme(&l, cx);
                    v.glass = lay_material(&l, window);
                    (v.look, v.look_time) = (l, Some(time));
                    window.refresh();
                });
                if done.is_err() {
                    return;
                }
            }
        }).detach();
        v
    }

    fn read_menu(&self, cx: &mut Context<Self>) {
        let label = say("Scan with RustyTree");
        cx.spawn(async move |this, cx| {
            let on = cx.background_spawn(async move {
                // (the first question about a path asks Windows for its folders: done here, before a menu needs it)
                let _ = recycle::kept(Path::new("C:\\"));
                win::menu_is_on(label)
            }).await;
            let _ = this.update(cx, |v, cx| {
                v.menu = on;
                // (there already: nothing to ask. Something else is open: at the next start)
                if !v.admin && !v.settings.menu_asked {
                    if on {
                        v.menu_answered(cx);
                    } else if v.over.is_none() {
                        v.over = Some(Over::First);
                    }
                }
                cx.notify();
            });
        }).detach();
    }

    fn change_menu(&mut self, cx: &mut Context<Self>) {
        let on = !self.menu;
        self.menu_answered(cx);
        self.do_menu(cx, move |label| win::set_menu(on, label));
    }

    fn menu_answered(&mut self, cx: &mut Context<Self>) {
        if !self.settings.menu_asked {
            self.settings.menu_asked = true;
            self.save(cx);
        }
    }

    /// Closes what lies over the window. The first question closed without an answer is "not now": it does not come again.
    fn close_over(&mut self, cx: &mut Context<Self>) {
        if matches!(self.over.take(), Some(Over::First)) {
            self.menu_answered(cx);
        }
        cx.notify();
    }

    fn do_menu(&mut self, cx: &mut Context<Self>, what: impl FnOnce(&'static str) -> std::io::Result<()> + Send + 'static) {
        let label = say("Scan with RustyTree");
        cx.spawn(async move |this, cx| {
            let (r, now) = cx.background_spawn(async move { (what(label), win::menu_is_on(label)) }).await;
            let _ = this.update(cx, |v, cx| {
                v.menu = now;
                if let Err(e) = r {
                    v.over = Some(Over::Problem(format!("{}\n{e}", say("Error")).into()));
                }
                cx.notify();
            });
        }).detach();
    }

    fn read_drives(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            // the computer's own first: they do not wait for a network drive that is away
            for network in [false, true] {
                let d = cx.background_spawn(async move { win::drives(network) }).await;
                let _ = this.update(cx, |v, cx| {
                    // (a network drive found before stays in the list until this look at them is done)
                    let kept = v.drives.iter().filter(|o| o.network && !network).cloned();
                    v.drives = kept.chain(d).collect();
                    v.drives.sort_by(|a, b| a.root.cmp(&b.root));
                    cx.notify();
                });
            }
        }).detach();
    }

    // ---- scanning

    fn start(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        // (for a single folder the walk is the quicker one)
        let method = if (self.fast || self.admin) && folder.parent().is_none() { Method::Auto } else { Method::Walk };
        let scan = Scan::start(&folder, Options { method, ..Default::default() });
        self.settings.remember(&folder);
        self.save(cx);
        self.tree = Some(scan.tree.clone());
        // (the old scan stops as it is dropped)
        self.scan = Some(scan);
        self.root = Some(folder);
        (self.outcome, self.started) = (None, std::time::Instant::now());
        (self.view, self.selected, self.hover, self.seek, self.over) = (0, None, None, None, None);
        self.history.clear();
        self.open = HashSet::from([0]);
        self.open_files.clear();
        self.numbered = Arc::default();
        (self.model, self.flow) = (Rc::default(), None);
        // (a search in the old scan stops; copies on their way to the bin go on, as their question said)
        self.copies.reset();
        (self.older, self.anchor) = (Older::default(), None);
        self.number += 1;
        self.age.place();
        let number = self.number;
        // (from the start on: what changes while the scan runs may have been read already)
        (self.watch, self.changes, self.waits, self.stale, self.refreshing) = (None, (0, 0), None, false, false);
        let watched = self.root.clone();
        cx.spawn(async move |this, cx| {
            let w = cx.background_spawn(async move { watched.filter(|r| !win::is_on_a_stick(r)).and_then(|r| Watch::start(&r)) }).await;
            let _ = this.update(cx, |v, _| if v.number == number { v.watch = w });
        }).detach();
        self.ask(cx);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(160)).await;
                let ended = this.update(cx, |v, cx| {
                    if v.number != number {
                        return Some(None);
                    }
                    v.ask(cx);
                    cx.notify();
                    let done = v.scan.as_ref().is_none_or(|s| s.is_done());
                    done.then(|| v.scan.take())
                });
                match ended {
                    Ok(None) => {}
                    Ok(Some(Some(scan))) => {
                        let r = cx.background_spawn(async move { scan.wait() }).await;
                        let _ = this.update(cx, |v, cx| {
                            if v.number == number {
                                v.outcome = Some(r.map(|r| r.1).map_err(|e| e.to_string()));
                                v.find_older(cx);
                                v.ask(cx);
                                cx.notify();
                            }
                        });
                        return;
                    }
                    _ => return,
                }
            }
        }).detach();
        cx.notify();
    }

    fn scan_again(&mut self, cx: &mut Context<Self>) {
        if let Some(r) = self.root.clone() {
            self.start(r, cx);
        }
    }

    fn pick_folder(&mut self, cx: &mut Context<Self>) {
        self.over = None;
        let picked = cx.prompt_for_paths(gpui::PathPromptOptions { files: false, directories: true, multiple: false, prompt: None });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(p))) = picked.await && let Some(p) = p.into_iter().next() {
                let _ = this.update(cx, |v, cx| v.start(p, cx));
            }
        }).detach();
    }

    // ---- what is shown

    /// Works out anew what is shown. One at a time; asked meanwhile, once more after it.
    fn ask(&mut self, cx: &mut Context<Self>) {
        self.asks += 1;
        if self.asking {
            self.again = true;
            return;
        }
        let Some((ask, area)) = self.question_now() else { return };
        self.asking = true;
        let (number, view) = (self.number, ask.view);
        cx.spawn(async move |this, cx| {
            let m = cx.background_spawn(async move { ask.answer() }).await;
            let _ = this.update(cx, |v, cx| {
                v.asking = false;
                if v.number == number {
                    let drawn = v.drawn();
                    v.show(m, view, area, drawn);
                    if let Some(i) = v.seek.and_then(|n| v.model.rows.iter().position(|r| v.is_row_of(r, n))) {
                        v.seek = None;
                        v.rows.scroll_to_item(i, ScrollStrategy::Center);
                    }
                }
                if std::mem::take(&mut v.again) {
                    v.ask(cx);
                }
                cx.notify();
            });
        }).detach();
    }

    /// What is to be worked out for the window as it is, and the map's size it is for.
    fn question_now(&self) -> Option<(Ask, (f32, f32))> {
        let tree = self.tree.clone()?;
        let s = &self.settings;
        let text = self.look.text;
        let look = map::Look { header: 20. * text, deepest: s.depth, gaps: s.gaps, pixel: 1. / self.scale, ..Default::default() };
        let area = (f32::from(self.area.size.width), f32::from(self.area.size.height));
        let ask = Ask { tree, view: self.view, open: self.open.clone(), open_files: self.open_files.clone(), sort: s.sort, descending: s.descending, metric: s.by.metric(), flat: s.files_alone(), area, look, tab: self.tab, filter: self.filter.clone(), as_one: s.numbered, numbered: self.numbered.clone() };
        Some((ask, area))
    }

    /// The new model, of the folder `view`, takes the place of the one shown; the map's tiles start from `drawn`.
    fn show(&mut self, m: Model, view: NodeId, area: (f32, f32), drawn: Vec<Drawn>) {
        // (a map of another size is there at once, or it would lag behind the window's edge)
        let moves = self.settings.motion && self.model_area == area && win::animates();
        let now = std::time::Instant::now();
        let into = |drawn: Vec<Drawn>| Flow::zoom(drawn, &m.tiles, (self.model_view, view), self.tree.as_ref()?, (area, 20. * self.look.text), self.model.root.largest, now);
        // (into a folder and out of it that folder grows or shrinks; for anything else the tiles go to their new places)
        self.flow = if moves { into(drawn.clone()).or_else(|| Flow::new(drawn, &m.tiles, now)) } else { None }.map(Rc::new);
        (self.model_area, self.model, self.model_view) = (area, Rc::new(m), view);
        // (tiles move while it scans: under a pointer that rests the frame stays on its tile, or goes; it does not jump from one to the next)
        if self.hover_map && self.hover.is_some() && self.aimed(self.pointer) != self.lit() {
            self.hover = None;
        }
        self.sift_copies();
        self.lay_older();
    }

    // ---- the filter

    /// Takes the text of the field.
    fn filter_by(&mut self, text: String, cx: &mut Context<Self>) {
        if self.wanted == text {
            return;
        }
        let f = Filter::parse(&text, &win::day_start);
        (self.wanted, self.odd) = (text, f.odd.clone());
        let now = (!f.is_empty()).then(|| Arc::new(f));
        if self.filter != now {
            self.filter = now;
            self.hover = None;
            self.rows.scroll_to_item(0, ScrollStrategy::Top);
            self.list.scroll_to_item(0, ScrollStrategy::Top);
            self.copies_list.scroll_to_item(0, ScrollStrategy::Top);
            self.ask(cx);
        }
        cx.notify();
    }

    fn write_filter(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |f, cx| f.set_value(text.clone(), window, cx));
        self.filter_by(text, cx);
    }

    fn show_everything(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.write_filter(String::new(), window, cx);
        window.focus(&self.focus, cx);
    }

    fn sift_copies(&mut self) {
        if let Some(t) = self.tree.clone() {
            let m = self.model.clone();
            self.copies.sift(|n| m.totals.shows(&t, n));
        }
    }

    /// The files in a folder that the filter hides, and their size: they would go to the bin with it, unseen.
    fn hidden_in(&self, n: NodeId) -> Option<(u64, u64)> {
        let t = self.tree.as_ref().filter(|t| t.is_dir(n))?;
        Some(t.hidden_in(n, &self.model.totals)).filter(|h| h.0 > 0)
    }

    fn is_none_found(&self) -> bool {
        self.model.whole.is_some_and(|w| w.files > 0) && self.model.shown.files == 0 && self.scan.is_none()
    }

    // ---- changes from outside

    /// Once a second. A small scan is made anew by itself once the changes pause; of a large one it is only said that it is old.
    fn look_for_changes(&mut self, cx: &mut Context<Self>) {
        let Some(w) = self.watch.as_ref().filter(|_| self.scan.is_none()) else { return };
        let (count, over) = (w.changes(), w.has_ended());
        let calm = count == self.changes.0;
        self.changes.0 = count;
        if count == self.changes.1 {
            return;
        }
        let took = match &self.outcome {
            Some(Ok(o)) if !o.cancelled => o.time,
            _ => return,
        };
        let small = took < Duration::from_secs(2) && self.tree.as_ref().is_some_and(|t| t.len() < 300_000);
        // (found copies belong to the scan they were found in, so that one stays; and a window with administrator rights does nothing by itself)
        if !small || over || self.admin || !matches!(self.copies.state, copies::State::Before) || self.is_choosing_older() {
            if !small || over {
                self.watch = None;
            }
            if !self.stale {
                self.stale = true;
                cx.notify();
            }
            return;
        }
        let since = *self.waits.get_or_insert_with(std::time::Instant::now);
        // (where something is written all the time: not more than a tenth of the time goes into scans)
        let rested = self.refreshed.elapsed() > (took * 10).max(Duration::from_secs(2));
        if (calm || since.elapsed() > Duration::from_secs(5)) && rested && !self.refreshing && self.may_refresh() {
            self.refresh(count, cx);
        }
    }

    /// Scans the folder again out of sight, and puts the new scan in the old one's place with the same folder, rows and choice.
    fn refresh(&mut self, count: u64, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else { return };
        self.refreshing = true;
        let (number, begun) = (self.number, self.age.now());
        cx.spawn(async move |this, cx| {
            let scanned = cx.background_spawn(async move { Scan::start(&root, Options { method: Method::Walk, background: true, ..Default::default() }).wait() }).await;
            let Ok((new, outcome)) = scanned else {
                // (the folder is gone, or cannot be read now)
                let _ = this.update(cx, |v, cx| if v.number == number {
                    (v.refreshing, v.stale, v.watch) = (false, true, None);
                    cx.notify();
                });
                return;
            };
            // the window is asked what it shows, and asked again when something was chosen meanwhile
            for _ in 0..20 {
                let new = new.clone();
                let now = this.update(cx, |v, _| {
                    let free = v.number == number && v.may_refresh();
                    let q = v.question_now().filter(|_| free)?;
                    Some((q, v.tree.clone()?, v.history.clone(), v.drawn(), v.asks))
                });
                let Ok(now) = now else { return };
                let Some(((mut ask, area), old, history, drawn, asks)) = now else {
                    cx.background_executor().timer(Duration::from_millis(500)).await;
                    continue;
                };
                let (ask, m, history, drawn, new, old) = cx.background_spawn(async move {
                    let mut same = Same::new(&old, &new);
                    ask.view = same.of_or_around(ask.view);
                    ask.open = ask.open.iter().filter_map(|&n| same.of(n)).chain([ask.view]).collect();
                    ask.open_files = ask.open_files.iter().filter_map(|&n| same.of(n)).collect();
                    let history: Vec<_> = history.into_iter().filter_map(|n| same.of(n)).collect();
                    let drawn: Vec<Drawn> = drawn.into_iter().filter_map(|(t, seen)| Some((map::Tile { node: same.of(t.node)?, ..t }, seen))).collect();
                    drop(same);
                    ask.tree = new.clone();
                    ask.numbered = Arc::default();
                    let m = ask.answer();
                    (ask, m, history, drawn, new, old)
                }).await;
                let done = this.update(cx, |v, cx| {
                    if v.number != number {
                        return true;
                    }
                    if !v.age.takes_scan(begun) {
                        // (something was deleted meanwhile: the next look scans once more)
                        v.refreshing = false;
                        return true;
                    }
                    if v.asks != asks || !v.may_refresh() {
                        return false;
                    }
                    let mut same = Same::new(&old, &new);
                    // (never another item that has its name now: the next key could be the one that deletes)
                    v.selected = v.selected.and_then(|n| same.of_itself(n));
                    v.hover = v.hover.and_then(|n| same.of_itself(n));
                    drop(same);
                    v.seek = None;
                    (v.view, v.open, v.open_files, v.history, v.numbered) = (ask.view, ask.open, ask.open_files, history, ask.numbered);
                    v.tree = Some(new);
                    v.age.place();
                    // (the numbers of the folders are other ones now)
                    v.model_view = v.view;
                    v.outcome = Some(Ok(outcome.clone()));
                    v.show(m, v.view, area, drawn);
                    v.find_older(cx);
                    (v.changes.1, v.waits, v.refreshing, v.stale, v.refreshed) = (count, None, false, false, std::time::Instant::now());
                    v.read_drives(cx);
                    cx.notify();
                    true
                });
                if !matches!(done, Ok(false)) {
                    return;
                }
            }
            // (the window was busy all the time: the next look begins anew)
            let _ = this.update(cx, |v, _| if v.number == number { v.refreshing = false });
        }).detach();
    }

    /// Nothing may move while a question is open, a menu names a file, or something is on its way to the bin.
    fn may_refresh(&self) -> bool {
        self.over.is_none() && !self.is_choosing_older() && !self.deleting && self.copies.moving.is_none() && !self.asking && self.scan.is_none() && matches!(self.copies.state, copies::State::Before)
    }

    /// The map's tiles as they are drawn at this moment.
    fn drawn(&self) -> Vec<Drawn> {
        let on_way = self.flow.as_ref().and_then(|f| f.at(std::time::Instant::now()).map(|at| f.drawn(&self.model.tiles, at)));
        on_way.unwrap_or_else(|| self.model.tiles.iter().map(|t| (*t, 1.)).collect())
    }

    fn save(&self, cx: &mut Context<Self>) {
        if self.admin {
            return;
        }
        let s = self.settings.chosen_now();
        cx.background_spawn(async move { s.save() }).detach();
    }

    fn set(&mut self, change: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        let old = self.settings.clone();
        change(&mut self.settings);
        // (chosen what was chosen already: nothing to take back)
        if self.settings != old {
            if self.before.len() == 100 {
                self.before.remove(0);
            }
            self.before.push(old);
        }
        self.settings_changed(cx);
    }

    /// Takes back the last change of the settings, one at a time.
    fn undo(&mut self, cx: &mut Context<Self>) {
        if let Some(old) = self.before.pop() {
            self.settings.choose_as(old);
            self.settings_changed(cx);
        }
    }

    fn settings_changed(&mut self, cx: &mut Context<Self>) {
        set_language(&self.settings, &self.look);
        self.save(cx);
        self.ask(cx);
        cx.notify();
    }

    fn within(&self, mut n: NodeId, folder: NodeId) -> bool {
        let Some(t) = &self.tree else { return false };
        while n != folder {
            match t.parent(n) {
                Some(p) => n = p,
                None => return false,
            }
        }
        true
    }

    /// Whether this row is the one of `n`, the entry chosen: the numbered files, or the one of them that stands for all.
    fn is_row_of(&self, r: &Row, n: NodeId) -> bool {
        !r.files && r.node == n && r.pile == self.model.pile(n, self.alone).is_some()
    }

    fn open_menu(&mut self, node: NodeId, alone: bool, at: Point<Pixels>, in_map: bool, cx: &mut Context<Self>) {
        if self.age.takes_clicks() {
            (self.selected, self.alone, self.in_list, self.over) = (Some(node), alone, false, Some(Over::Menu { node, alone, at, in_map }));
            cx.notify();
        }
    }

    /// Opens the tree down to an entry and marks it.
    fn reveal(&mut self, node: NodeId, alone: bool, cx: &mut Context<Self>) {
        let Some(t) = self.tree.clone().filter(|_| self.age.takes_clicks()) else { return };
        if !self.within(node, self.view) {
            self.view = 0;
        }
        let mut n = node;
        while let Some(p) = t.parent(n) {
            self.open.insert(p);
            n = p;
        }
        if let Some(p) = t.parent(node).filter(|_| !t.is_dir(node)) {
            self.open_files.insert(p);
        }
        // (one of the numbered files is seen once they are opened)
        let piles = self.model.totals.piles();
        if let Some(first) = piles.around(&t, node).or_else(|| piles.of(node).filter(|_| alone).map(|_| node)) {
            self.open.insert(first);
        }
        (self.selected, self.alone, self.in_list, self.seek) = (Some(node), alone, false, Some(node));
        self.ask(cx);
        cx.notify();
    }

    /// The same for a line of the list on the right.
    fn pick(&mut self, node: NodeId, alone: bool, cx: &mut Context<Self>) {
        if self.age.takes_clicks() {
            self.reveal(node, alone, cx);
            self.in_list = true;
        }
    }

    // ---- the preview

    /// Space: a look at what is chosen, in rustyfiles' preview; with one open it is closed.
    fn look_inside(&mut self, cx: &mut Context<Self>) {
        let Some((n, t)) = self.selected.zip(self.tree.clone()).filter(|(n, t)| !t.is_gone(*n)) else { return };
        let path = t.path(n);
        // (a program started from here would have this one's rights)
        let no = if self.admin {
            Some(say("There is no preview in a window with administrator rights.").to_string())
        } else if recycle::odd_name(&path) {
            Some(No::Name.why())
        } else if t.is_cloud(n) {
            Some(away_words().to_string())
        } else {
            None
        };
        match no {
            Some(why) => self.over = Some(Over::Problem(why.into())),
            None => self.preview.space(path),
        }
        cx.notify();
    }

    /// The open preview goes on to what is chosen now, and closes when that has none. It closes for a question too: it would lie over it,
    /// also when it opens a moment later (Space and then Delete at once).
    fn preview_follows(&mut self) {
        if !matches!(self.over, None | Some(Over::Menu { .. } | Over::Filters | Over::Drives | Over::Settings)) {
            return self.preview.end();
        }
        let Some(shown) = self.preview.shown() else { return };
        let now = self.selected.zip(self.tree.as_ref()).filter(|(n, t)| !t.is_gone(*n) && !t.is_cloud(*n)).map(|(n, t)| t.path(n)).filter(|p| !recycle::odd_name(p));
        match now {
            Some(p) if p == shown => {}
            Some(p) => self.preview.follow(p),
            None => self.preview.end(),
        }
    }

    fn preview_told(&mut self, t: Told, window: &mut Window, cx: &mut Context<Self>) {
        // (as if pressed here: the same rows, the same question before the bin, and nothing under a question)
        let press = |v: &mut Self, key: &str, window: &mut Window, cx: &mut Context<Self>| {
            if v.over.is_none() {
                window.focus(&v.focus, cx);
                v.typing = false;
                v.key(&KeyDownEvent { keystroke: gpui::Keystroke { key: key.into(), ..Default::default() }, is_held: false, prefer_character_input: false }, window, cx);
            }
        };
        match t {
            Told::Closed => self.preview.end(),
            Told::Step(on) => press(self, if on { "down" } else { "up" }, window, cx),
            Told::Delete(p) => {
                // (only what it shows and what is chosen here: a late answer must not mean the next file)
                let chosen = self.selected.zip(self.tree.as_ref()).map(|(n, t)| t.path(n));
                if self.preview.shown() == Some(&p) && chosen == Some(p) {
                    window.activate_window();
                    press(self, "delete", window, cx);
                }
            }
            Told::Open(p) => if self.preview.shown() == Some(&p) {
                cx.background_spawn(async move { win::show(&p, false) }).detach();
            },
            Told::NoProgram | Told::Away => {
                // (the arrows pass over such a file without a word)
                let asked = self.preview.just_opened();
                self.preview.end();
                if self.over.is_none() && (asked || t == Told::NoProgram) {
                    self.over = Some(Over::Problem(if t == Told::Away { away_words() } else { say("The preview needs rustyfiles 1.3.3 or later, and it was not found. Install or update rustyfiles, or start RustyTree from it.") }.into()));
                }
            }
        }
        cx.notify();
    }

    /// The entries of the list on the right: the line of each, and whether it is meant alone.
    fn listed(&self) -> Vec<(usize, NodeId, bool)> {
        match self.tab {
            Tab::Largest => self.model.largest.iter().enumerate().map(|(i, x)| (i, x.0, false)).collect(),
            Tab::Copies => {
                let Some(found) = self.copies.found() else { return Vec::new() };
                let node = |l: &Line| match *l { Line::File(g, i) => Some(found.groups.get(g)?.files.get(i)?.node), Line::Head(_) => None };
                self.copies.lines.iter().enumerate().filter_map(|(i, l)| Some((i, node(l)?, true))).collect()
            }
            Tab::Older => self.older.lines.iter().enumerate().filter_map(|(i, l)| {
                let older::Line::Version(g, v) = *l else { return None };
                let ids = &self.older.group(g)?.versions.get(v)?.ids;
                Some((i, *ids.first()?, ids.len() == 1))
            }).collect(),
            Tab::Map | Tab::Types => Vec::new(),
        }
    }

    /// An arrow with the preview open on something of the list: its next line. False when the arrow is for the tree.
    fn step_in_list(&mut self, on: bool, cx: &mut Context<Self>) -> bool {
        if !self.in_list || self.preview.shown().is_none() {
            return false;
        }
        let all = self.listed();
        let Some(at) = all.iter().position(|x| Some(x.1) == self.selected) else { return false };
        if let Some(&(line, n, alone)) = if on { all.get(at + 1) } else { at.checked_sub(1).and_then(|i| all.get(i)) } {
            self.pick(n, alone, cx);
            let list = match self.tab { Tab::Largest => &self.list, Tab::Copies => &self.copies_list, _ => &self.older_list };
            list.scroll_to_item(line, ScrollStrategy::Nearest);
        }
        true
    }

    /// Shows one folder alone: the tree, the map and the lists are about it.
    fn enter(&mut self, node: NodeId, cx: &mut Context<Self>) {
        let Some(t) = self.tree.clone().filter(|_| self.age.takes_clicks()) else { return };
        let node = if t.is_dir(node) { node } else { t.parent(node).unwrap_or(0) };
        if node == self.view {
            return;
        }
        self.history.push(self.view);
        self.go(node, cx);
    }

    fn go(&mut self, node: NodeId, cx: &mut Context<Self>) {
        (self.view, self.selected, self.hover, self.over) = (node, None, None, None);
        self.open.insert(node);
        self.rows.scroll_to_item(0, ScrollStrategy::Top);
        self.ask(cx);
        cx.notify();
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        if let Some(n) = self.history.pop() {
            self.go(n, cx);
        }
    }

    fn up(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.tree.as_ref().and_then(|t| t.parent(self.view)) {
            self.enter(p, cx);
        }
    }

    fn toggle(&mut self, r: &Row, cx: &mut Context<Self>) {
        if !self.age.takes_clicks() {
            return;
        }
        let set = if r.files { &mut self.open_files } else { &mut self.open };
        if !set.remove(&r.node) {
            set.insert(r.node);
        }
        self.ask(cx);
        cx.notify();
    }

    // ---- deleting

    /// Whether this window deletes anything just now.
    fn may_delete(&self) -> bool {
        recycle::DELETING && !self.admin && self.scan.is_none() && !self.deleting
    }

    fn can_delete(&self, n: NodeId) -> bool {
        self.may_delete() && n != 0 && self.tree.as_ref().is_some_and(|t| !t.is_gone(n) && recycle::kept(&t.path(n)).is_none())
    }

    /// Looks whether the Recycle Bin takes it, and then asks the user, or says why not.
    fn ask_delete(&mut self, n: NodeId, alone: bool, cx: &mut Context<Self>) {
        let Some(t) = self.tree.clone().filter(|_| self.can_delete(n)) else { return };
        if let Some(p) = self.model.pile(n, alone).cloned() {
            return self.ask_delete_numbered(n, p, t, cx);
        }
        if let Some((files, size)) = self.hidden_in(n) {
            self.over = Some(Over::Hidden(n, files, size));
            return cx.notify();
        }
        self.over = Some(Over::Check(n, true));
        let (path, id, dir, asked) = (t.path(n), t.file_id(n), t.is_dir(n), self.age.now());
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { recycle::check(&path, id, dir) }).await;
            let _ = this.update(cx, |v, cx| {
                // (closed meanwhile, or something else is looked at, which in a newer scan can have the same number)
                if v.age.takes_answer(asked) && matches!(v.over, Some(Over::Check(m, true)) if m == n) {
                    v.over = Some(match r {
                        Ok(c) => Over::Delete(n, Rc::new(c), false),
                        Err(no) => Over::Problem(no.words().into()),
                    });
                    cx.notify();
                }
            });
        }).detach();
        cx.notify();
    }

    /// The same for numbered files: every one of them is looked at.
    fn ask_delete_numbered(&mut self, n: NodeId, p: Pile, t: Arc<Tree>, cx: &mut Context<Self>) {
        self.over = Some(Over::Check(n, false));
        let asked = self.age.now();
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move {
                let files: Vec<_> = p.files.iter().map(|&f| (t.path(f), t.file_id(f), false)).collect();
                let folder = files[0].0.parent().map(PathBuf::from).unwrap_or_default();
                match recycle::check_all(&files) {
                    Ok(c) => Ok(Going { size: c.iter().map(|c| c.size).sum(), files: p.files.iter().copied().zip(c).collect(), name: p.name, folder, hidden: p.hidden }),
                    Err((i, no)) => Err((t.name(p.files[i]).replace(char::is_control, " "), no)),
                }
            }).await;
            let _ = this.update(cx, |v, cx| {
                if v.age.takes_answer(asked) && matches!(v.over, Some(Over::Check(m, false)) if m == n) {
                    v.over = Some(match r {
                        Ok(g) => Over::DeleteNumbered(Rc::new(g)),
                        Err((name, no)) => Over::Problem(format!("{name}\n{}", no.words()).into()),
                    });
                    cx.notify();
                }
            });
        }).detach();
        cx.notify();
    }

    fn delete_numbered(&mut self, g: &Going, cx: &mut Context<Self>) {
        self.send_off(g.files.clone(), copies::move_each, cx);
    }

    /// Moves what a question was about, off the interface thread, and then takes it out of the window.
    fn send_off(&mut self, list: Vec<(NodeId, Checked)>, send: impl FnOnce(&[(NodeId, Checked)], &Moving) -> copies::Moved + Send + 'static, cx: &mut Context<Self>) {
        let Some(tree) = self.tree.clone().filter(|_| self.may_delete()) else { return };
        let (moving, number) = (Arc::new(Moving::of(list.len() as u64)), self.number);
        self.age.send();
        for (n, _) in &list {
            self.watch.iter().for_each(|w| w.is_own(&tree.path(*n)));
        }
        let (busy, how, preview) = (recycle::Busy::new(), moving.clone(), self.preview.let_go());
        cx.spawn(async move |this, cx| {
            let (list, r) = cx.background_spawn(async move {
                let _busy = busy;
                preview.wait();
                let r = send(&list, &how);
                (list, r)
            }).await;
            let _ = this.update(cx, |v, cx| {
                // (after "stop" the rest was not touched)
                let gone: HashSet<NodeId> = r.gone.iter().copied().collect();
                let left: Vec<PathBuf> = list.iter().filter(|(n, _)| !gone.contains(n)).map(|(n, _)| tree.path(*n)).collect();
                v.watch.iter().for_each(|w| w.are_not_own(&left));
                v.moved(&tree, &r);
                if v.number == number {
                    v.copies.drop_gone(&tree);
                    // (what was shown or chosen can have lain in a folder that went)
                    let is_gone = |n: NodeId| std::iter::successors(Some(n), |&n| tree.parent(n)).any(|n| gone.contains(&n));
                    if let Some(up) = std::iter::successors(Some(v.view), |&n| tree.parent(n)).filter(|n| gone.contains(n)).last() {
                        v.view = tree.parent(up).unwrap_or(0);
                    }
                    v.history.retain(|&h| !is_gone(h));
                    v.selected = v.selected.filter(|&n| !is_gone(n));
                    v.hover = None;
                    v.find_older(cx);
                }
                v.ask(cx);
                cx.notify();
            });
        }).detach();
        self.show_moving(moving, cx);
    }

    /// From now on files are on their way to the bin: the window says how far it is.
    fn show_moving(&mut self, moving: Arc<Moving>, cx: &mut Context<Self>) {
        (self.deleting, self.over, self.copies.moving) = (true, None, Some(moving.clone()));
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(160)).await;
                let on = this.update(cx, |v, cx| {
                    cx.notify();
                    v.copies.moving.as_ref().is_some_and(|m| Arc::ptr_eq(m, &moving))
                });
                if !on.unwrap_or(false) {
                    return;
                }
            }
        }).detach();
        cx.notify();
    }

    /// They are there: what is gone leaves the scan, and what stayed is said.
    fn moved(&mut self, t: &Tree, r: &copies::Moved) {
        (self.deleting, self.copies.moving) = (false, None);
        r.gone.iter().for_each(|&n| t.forget(n));
        if !r.left.is_empty() {
            let some: Vec<_> = r.left.iter().take(4).map(|(n, no)| format!("{}\n{}", t.name(*n).replace(char::is_control, " "), no.why())).collect();
            let head = say("Moved: {n}. Not moved: {m}.").replace("{n}", &text::count(r.gone.len() as u64)).replace("{m}", &text::count(r.left.len() as u64));
            self.over = Some(Over::Problem(format!("{head}\n\n{}{}", some.join("\n\n"), if r.left.len() > 4 { "\n\n…" } else { "" }).into()));
        }
    }

    fn delete(&mut self, n: NodeId, what: &Checked, cx: &mut Context<Self>) {
        let Some(t) = self.tree.clone().filter(|_| self.can_delete(n)) else { return };
        // (the filter can have changed under the question)
        if let Some((files, size)) = self.hidden_in(n) {
            self.over = Some(Over::Hidden(n, files, size));
            return cx.notify();
        }
        (self.deleting, self.over) = (true, None);
        let (what, number) = (what.clone(), self.number);
        let path = t.path(n);
        self.age.send();
        self.watch.iter().for_each(|w| w.is_own(&path));
        let (busy, preview) = (recycle::Busy::new(), self.preview.let_go());
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move {
                let _busy = busy;
                preview.wait();
                recycle::recycle(&what)
            }).await;
            let _ = this.update(cx, |v, cx| {
                v.deleting = false;
                if matches!(r, Ok(()) | Err(No::Unsure)) {
                    t.forget(n);
                    if v.number == number {
                        v.find_older(cx);
                        v.copies.drop_gone(&t);
                        if v.within(v.view, n) {
                            v.view = t.parent(n).unwrap_or(0);
                        }
                        let kept = v.history.iter().copied().filter(|&h| !v.within(h, n)).collect();
                        v.history = kept;
                        v.selected = t.parent(n).filter(|&p| p != v.view);
                        v.hover = None;
                    }
                } else {
                    v.watch.iter().for_each(|w| w.are_not_own(std::slice::from_ref(&path)));
                }
                match r {
                    Ok(()) => {}
                    Err(No::Grown(now)) if v.number == number => v.over = Some(Over::Delete(n, Rc::new(*now), true)),
                    Err(no) => v.over = Some(Over::Problem(no.words().into())),
                }
                v.ask(cx);
                cx.notify();
            });
        }).detach();
        cx.notify();
    }

    // ---- files with the same content

    fn find_copies(&mut self, cx: &mut Context<Self>) {
        let Some(tree) = self.tree.clone().filter(|_| self.scan.is_none() && !self.deleting) else { return };
        self.copies.search(tree, self.view, (self.settings.copies_from as u64) << 20);
        self.copies_list.scroll_to_item(0, ScrollStrategy::Top);
        let number = self.number;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(160)).await;
                let ended = this.update(cx, |v, cx| {
                    cx.notify();
                    if v.number != number {
                        return true;
                    }
                    let ended = v.copies.look();
                    if ended {
                        v.sift_copies();
                    }
                    if ended && v.copies.found().is_none_or(|f| f.cancelled) {
                        v.copies.note = Some(say("The search was stopped.").into());
                    }
                    ended
                });
                if ended.unwrap_or(true) {
                    return;
                }
            }
        }).detach();
        cx.notify();
    }

    /// Whether the box in a line of the list shown is ticked; `None` where there is none.
    fn tick_at(&self, at: usize) -> Option<bool> {
        match self.tab {
            Tab::Older => match *self.older.lines.get(at)? {
                older::Line::Version(g, v) if !self.older.is_kept(g, v) => Some(self.older.is_marked(g, v)),
                _ => None,
            },
            _ => match *self.copies.lines.get(at)? {
                Line::File(g, i) => self.copies.found()?.groups.get(g)?.files.get(i).filter(|c| !c.stays()).map(|c| self.copies.is_marked(c)),
                Line::Head(_) => None,
            },
        }
    }

    fn set_tick(&mut self, at: usize, on: bool) {
        if self.tick_at(at).is_none_or(|is| is == on) {
            return;
        }
        if self.tab == Tab::Older {
            if let Some(&older::Line::Version(g, v)) = self.older.lines.get(at) {
                let last = !self.older.set(g, v, on);
                self.older.note = last.then(|| say("One version of each stays: the last one can't be ticked.").into());
            }
        } else if let Some(&Line::File(g, i)) = self.copies.lines.get(at) {
            let last = !self.copies.set(g, i, on);
            self.copies.note = last.then(|| say("One copy of each file stays: the last one can't be ticked.").into());
        }
    }

    fn is_newest_version(&self, at: usize) -> bool {
        self.tab == Tab::Older && matches!(self.older.lines.get(at), Some(&older::Line::Version(g, v)) if self.older.is_newest(g, v))
    }

    /// The same for a box that was drawn over, or lies between two pressed with Shift; `from`: the box it began at. More than one box is
    /// meant now, so a newest version that it began at loses its mark again.
    fn sweep_over(&mut self, from: usize, at: usize, on: bool) {
        if on && from != at && self.is_newest_version(from) {
            self.set_tick(from, false);
        }
        if !(on && self.is_newest_version(at)) {
            self.set_tick(at, on);
        }
    }

    /// A box is pressed. With Shift all from the one pressed before get its mark; drawn on over others, they get this one's.
    fn press_tick(&mut self, at: usize, range: bool, cx: &mut Context<Self>) {
        let Some(is) = self.tick_at(at).filter(|_| self.age.takes_clicks()) else { return };
        match self.anchor.filter(|_| range) {
            Some((from, on)) => (from.min(at)..=from.max(at)).for_each(|i| self.sweep_over(from, i, on)),
            None => {
                self.set_tick(at, !is);
                (self.sweep, self.anchor) = (Some(!is), Some((at, !is)));
            }
        }
        cx.notify();
    }

    fn sweep_tick(&mut self, at: usize, pressed: bool, cx: &mut Context<Self>) {
        match self.sweep.filter(|_| pressed) {
            Some(on) if self.tick_at(at) == Some(!on) => {
                self.sweep_over(self.anchor.map_or(at, |a| a.0), at, on);
                cx.notify();
            }
            Some(_) => {}
            None => self.sweep = None,
        }
    }

    /// The box at the start of a line.
    fn tick(&self, id: &'static str, at: usize, stays: Option<fn() -> &'static str>, on: bool, cx: &Context<Self>) -> Stateful<Div> {
        let l = &self.look;
        let tick = div().id((id, at)).size(self.px(17.)).flex_shrink_0().flex().items_center().justify_center();
        if let Some(why) = stays {
            return tick.child(Icon::new(I::Lock).size(self.px(14.)).text_color(l.ink3)).tooltip(Self::tip(why()));
        }
        tick.rounded(px(4.)).border_1().border_color(if on { l.accent } else { l.ink3 }).when(on, |d| d.bg(l.accent).child(Icon::new(I::Check).size(self.px(12.)).text_color(l.on_accent)))
            .on_mouse_down(MouseButton::Left, cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                v.press_tick(at, e.modifiers.shift, cx);
            }))
            .on_click(|_, _, cx| cx.stop_propagation())
            .on_mouse_move(cx.listener(move |v, e: &MouseMoveEvent, _, cx| v.sweep_tick(at, e.pressed_button == Some(MouseButton::Left), cx)))
    }

    // ---- older versions

    /// Something is being chosen in the list of older versions: it must not change by itself meanwhile.
    fn is_choosing_older(&self) -> bool {
        self.tab == Tab::Older || self.older.has_marks()
    }

    /// Searches the scan for them, off the interface thread. What was marked stays so where it is still there.
    fn find_older(&mut self, cx: &mut Context<Self>) {
        let Some(tree) = self.tree.clone().filter(|_| self.scan.is_none()) else { return };
        self.older_asked += 1;
        let (number, asked) = (self.older_asked, self.age.now());
        cx.spawn(async move |this, cx| {
            let found = cx.background_spawn(async move { older::search(&tree) }).await;
            let _ = this.update(cx, |v, cx| {
                if v.older_asked == number && v.age.takes_answer(asked) {
                    v.older.take(found);
                    v.lay_older();
                    cx.notify();
                }
            });
        }).detach();
    }

    /// Lists those in the folder shown; with a filter the groups with something that passes, whole.
    fn lay_older(&mut self) {
        let Some(t) = self.tree.clone() else { return };
        let (m, view) = (self.model.clone(), self.view);
        let within = |n: NodeId| std::iter::successors(Some(n), |&n| t.parent(n)).any(|n| n == view);
        let lines = std::mem::take(&mut self.older.lines);
        self.older.lay(self.settings.keep_newest as usize, |g| within(g.folder) && g.versions.iter().flat_map(|v| &v.ids).any(|&n| m.totals.shows(&t, n)));
        if self.older.lines != lines {
            // (the line it stands for is another one now)
            (self.anchor, self.sweep) = (None, None);
        }
    }

    /// With something marked the marks follow the number; else it only changes what is listed.
    fn keep_newest(&mut self, n: u32, cx: &mut Context<Self>) {
        let marked = self.older.has_marks();
        self.set(|s| s.keep_newest = n, cx);
        self.lay_older();
        if marked {
            self.older.mark_all(n as usize);
        }
        self.older.note = None;
        cx.notify();
    }

    fn mark_older(&mut self, cx: &mut Context<Self>) {
        self.older.mark_all(self.settings.keep_newest as usize);
        self.older.note = None;
        cx.notify();
    }

    fn ask_delete_older(&mut self, cx: &mut Context<Self>) {
        let Some(t) = self.tree.clone().filter(|_| self.may_delete() && self.older.has_marks()) else { return };
        let going = self.older.to_move(&t);
        // (a list shows them whole, but what the filter hides was not seen)
        for g in &going {
            let hidden = if g.is_dir { self.hidden_in(g.ids[0]) } else {
                let left: Vec<NodeId> = g.ids.iter().copied().filter(|&n| !self.model.totals.shows(&t, n)).collect();
                (!left.is_empty()).then(|| (left.len() as u64, left.iter().map(|&n| t.total(n, &self.model.totals).size).sum()))
            };
            if let Some((files, size)) = hidden {
                self.over = Some(Over::Hidden(g.ids[0], files, size));
                return cx.notify();
            }
        }
        self.over = Some(Over::CheckOlder);
        let (doubts, asked) = (self.older.doubts(), self.age.now());
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move {
                let (mut ids, mut files, mut stay) = (Vec::new(), Vec::new(), Vec::new());
                let versions = going.len() as u64;
                for g in going {
                    let s: copies::Stays = Arc::new(g.stay);
                    for n in g.ids {
                        ids.push(n);
                        files.push((t.path(n), t.file_id(n), g.is_dir));
                        stay.push(s.clone());
                    }
                }
                match recycle::check_all(&files) {
                    Ok(c) => Ok(GoingOlder { files: ids.into_iter().zip(c).collect(), stay, versions, doubts }),
                    Err((i, no)) => Err((ids[i], files[i].0.display().to_string(), no)),
                }
            }).await;
            let _ = this.update(cx, |v, cx| {
                if v.age.takes_answer(asked) && matches!(v.over, Some(Over::CheckOlder)) {
                    v.over = Some(match r {
                        Ok(g) => Over::DeleteOlder(Rc::new(g)),
                        Err((n, path, no)) => {
                            // (the others can go without it; a full bin is none of its own fault)
                            if !matches!(no, No::BinFull { .. }) {
                                v.older.unmark(n);
                            }
                            Over::Problem(format!("{path}\n{}", no.words()).into())
                        }
                    });
                    cx.notify();
                }
            });
        }).detach();
        cx.notify();
    }

    fn mark_copies(&mut self, newest: bool, cx: &mut Context<Self>) {
        // (what is not marked needs a word, or the button seems to do nothing)
        let parts = self.copies.mark_all(newest);
        self.copies.note = (parts > 0).then(|| format!("{} {}", say("Windows, a program or your account needs this, so it stays."), text::files(parts)));
        cx.notify();
    }

    fn move_copies(&mut self, cx: &mut Context<Self>) {
        let Some(tree) = self.tree.clone().filter(|_| self.may_delete()) else { return };
        let list = self.copies.to_move();
        let moving = Arc::new(Moving::of(list.iter().map(|l| l.1.len() as u64).sum()));
        self.copies.note = None;
        let (number, how) = (self.number, moving.clone());
        self.age.send();
        for n in list.iter().flat_map(|l| &l.1) {
            self.watch.iter().for_each(|w| w.is_own(&tree.path(*n)));
        }
        let (busy, preview) = (recycle::Busy::new(), self.preview.let_go());
        cx.spawn(async move |this, cx| {
            let (t, r) = cx.background_spawn(async move {
                let _busy = busy;
                preview.wait();
                let r = copies::move_marked(&tree, &list, &how);
                (tree, r)
            }).await;
            let _ = this.update(cx, |v, cx| {
                v.copies_moved(&t, r, v.number == number);
                if v.number == number {
                    v.find_older(cx);
                }
                v.ask(cx);
                cx.notify();
            });
        }).detach();
        self.show_moving(moving, cx);
    }

    fn copies_moved(&mut self, t: &Tree, r: copies::Moved, same_scan: bool) {
        let left: Vec<PathBuf> = r.left.iter().map(|(n, _)| t.path(*n)).collect();
        self.watch.iter().for_each(|w| w.are_not_own(&left));
        self.moved(t, &r);
        if !same_scan {
            return;
        }
        self.copies.moved |= !r.gone.is_empty();
        self.copies.drop_gone(t);
        // (with nothing left to list the heading says it)
        if !r.gone.is_empty() && !self.copies.lines.is_empty() {
            self.copies.note = Some(format!("{} {} · {}", say("The copies were moved to the Recycle Bin."), text::files(r.gone.len() as u64), text::size(r.freed)));
        }
        self.selected = self.selected.filter(|n| !r.gone.contains(n));
        self.hover = None;
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        if k.key == "f" && k.modifiers.control && !k.modifiers.alt && !k.modifiers.shift && self.tree.is_some() && matches!(self.over, None | Some(Over::Filters)) {
            return self.field.update(cx, |f, cx| {
                f.focus(window, cx);
                f.select_all(window, cx);
            });
        }
        // (what is typed in the field is none of the window's keys)
        if self.typing {
            match k.key.as_str() {
                "escape" | "f5" => {}
                "enter" | "down" => {
                    if matches!(self.over, Some(Over::Filters)) {
                        self.over = None;
                    }
                    window.focus(&self.focus, cx);
                    if k.key == "enter" {
                        return cx.notify();
                    }
                }
                _ => return,
            }
        }
        // (also while the settings are open, where most of them are changed; not under a question)
        if k.key == "z" && k.modifiers.control && !k.modifiers.alt && !k.modifiers.shift && matches!(self.over, None | Some(Over::Settings)) {
            return self.undo(cx);
        }
        if self.over.is_some() {
            match (k.key.as_str(), self.over.clone()) {
                ("escape", _) | ("enter", Some(Over::Problem(_))) => return self.close_over(cx),
                _ => return,
            }
        }
        let at = self.selected.and_then(|n| self.model.rows.iter().position(|r| self.is_row_of(r, n)));
        let row = at.map(|i| self.model.rows[i]);
        let dir = |v: &Self, n| v.tree.as_ref().is_some_and(|t| t.is_dir(n));
        // (the arrow that opens a folder points the way the window is read)
        let key = match k.key.as_str() {
            "left" if gpui::layout_rtl() && !k.modifiers.alt => "right",
            "right" if gpui::layout_rtl() && !k.modifiers.alt => "left",
            key => key,
        };
        // (whoever goes on with the arrows means what they choose, not what the pointer happens to rest on)
        if self.hover_map && matches!(key, "up" | "down" | "left" | "right") {
            self.hover = None;
        }
        match key {
            "f5" => return self.scan_again(cx),
            "escape" if self.typing || !self.wanted.is_empty() => return self.show_everything(window, cx),
            "backspace" => return self.back(cx),
            "left" if k.modifiers.alt => return self.back(cx),
            "up" if k.modifiers.alt => return self.up(cx),
            "space" if !e.is_held && !k.modifiers.modified() => {
                // (with the pointer on the map: what is lit there, as a click would take it)
                if let Some((n, _)) = self.lit().filter(|k| self.preview.shown().is_none() && self.selected != Some(k.0)) {
                    self.reveal(n, false, cx);
                }
                return self.look_inside(cx);
            }
            "down" | "up" if self.step_in_list(k.key == "down", cx) => return,
            "down" | "up" => {
                let first = (-f32::from(self.rows.0.borrow().base_handle.offset().y) / f32::from(self.px(ROW))).ceil().max(0.) as usize;
                // (what is marked can lie in a folder that is closed: then it goes on from that folder)
                let around = || {
                    let mut n = self.selected.filter(|_| at.is_none());
                    while let Some(id) = n {
                        if let Some(i) = self.model.rows.iter().position(|r| r.node == id && !r.files) {
                            return Some(i);
                        }
                        n = self.tree.as_ref().and_then(|t| self.model.totals.piles().around(t, id).or_else(|| t.parent(id)));
                    }
                    None
                };
                let Some(i) = around().or_else(|| model::step(&self.model.rows, at, k.key == "down", first)) else { return };
                let Some(r) = self.model.rows.get(i) else { return };
                (self.selected, self.alone, self.in_list) = (Some(r.node), !r.pile, false);
                self.rows.scroll_to_item(i, ScrollStrategy::Nearest);
            }
            "right" if row.is_some_and(|r| (r.pile || dir(self, r.node)) && !self.open.contains(&r.node)) => return row.iter().for_each(|r| self.toggle(r, cx)),
            "left" => match row {
                Some(r) if self.open.contains(&r.node) && (r.pile || dir(self, r.node)) => return self.toggle(&r, cx),
                Some(r) if r.node != self.view => {
                    let piles = self.model.totals.piles();
                    let first = self.tree.as_ref().and_then(|t| piles.around(t, r.node)).or_else(|| piles.of(r.node).filter(|_| !r.pile).map(|_| r.node));
                    return first.or_else(|| self.tree.as_ref()?.parent(r.node)).into_iter().for_each(|p| self.reveal(p, false, cx));
                }
                _ => return,
            },
            "enter" => return self.selected.into_iter().for_each(|n| self.enter(n, cx)),
            "delete" => match (self.selected, self.tree.clone()) {
                _ if !recycle::DELETING => return,
                (Some(_), _) if self.admin => self.over = Some(Over::Problem(No::Admin.words().into())),
                (Some(n), _) if self.can_delete(n) => return self.ask_delete(n, self.alone, cx),
                (Some(n), Some(t)) if !t.is_gone(n) => match recycle::kept(&t.path(n)) {
                    Some(no) => self.over = Some(Over::Problem(no.words().into())),
                    None => return,
                },
                _ => return,
            },
            _ => return,
        }
        cx.notify();
    }

    // ---- small parts

    fn px(&self, v: f32) -> Pixels {
        px(v * self.look.text)
    }

    /// A choice of a few, side by side.
    fn choice<T: Copy + PartialEq + 'static>(&self, id: &'static str, items: &[(T, &'static str)], now: T, set: fn(&mut Self, T, &mut Context<Self>), cx: &Context<Self>) -> Div {
        self.choice_but(id, items, now, None, set, cx)
    }

    /// The same, with one of them that cannot be chosen now, and why.
    fn choice_but<T: Copy + PartialEq + 'static>(&self, id: &'static str, items: &[(T, &'static str)], now: T, off: Option<(T, &'static str)>, set: fn(&mut Self, T, &mut Context<Self>), cx: &Context<Self>) -> Div {
        let l = &self.look;
        h_flex().flex_shrink_0().p(px(2.)).gap(px(2.)).rounded(px(7.)).bg(l.hover).border_1().border_color(l.divider).children(items.iter().enumerate().map(|(i, &(v, name))| {
            let on = v == now;
            let item = div().id((id, i)).px(px(10.)).h(self.px(24.)).flex().items_center().rounded(px(5.)).whitespace_nowrap().child(name);
            if let Some((_, why)) = off.filter(|o| o.0 == v) {
                return item.text_color(l.ink3).tooltip(Self::tip(why));
            }
            item.text_color(if on { l.ink } else { l.ink2 }).when(on, |d| d.bg(l.pressed)).when(!on, |d| d.hover(|s| s.bg(l.hover)))
                .on_click(cx.listener(move |v2, _, _, cx| set(v2, v, cx)))
        }))
    }

    fn button(&self, id: &'static str, icon: Option<I>, name: &'static str, on: bool) -> Stateful<Div> {
        let l = &self.look;
        let ink = if on { l.ink } else { l.ink3 };
        h_flex().id(id).flex_shrink_0().h(self.px(30.)).px(px(if name.is_empty() { 7. } else { 10. })).gap(px(7.)).rounded(px(6.)).whitespace_nowrap().text_color(ink)
            .when(on, |d| d.hover(|s| s.bg(l.hover)).active(|s| s.bg(l.pressed)))
            .when_some(icon, |d, i| d.child(Icon::new(i).size(self.px(16.)).text_color(ink)))
            .when(!name.is_empty(), |d| d.child(name))
    }

    fn strong_button(&self, id: &'static str, name: impl Into<SharedString>) -> Stateful<Div> {
        let l = &self.look;
        h_flex().id(id).h(self.px(32.)).px(px(16.)).rounded(px(6.)).bg(l.accent).text_color(l.on_accent).hover(|s| s.opacity(0.9)).whitespace_nowrap().child(name.into())
    }

    fn bar(&self, part: f32, color: Hsla) -> Div {
        div().h(px(4.)).flex_1().rounded_full().bg(self.look.pressed).child(div().h_full().rounded_full().bg(color).w(relative(part.clamp(0., 1.))))
    }

    fn tip(name: impl Into<SharedString> + 'static) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView + 'static {
        let name = name.into();
        move |_, cx| rf_ui::tooltip::text(name.clone(), cx)
    }

    // ---- the bar

    fn top(&self, cx: &Context<Self>) -> Div {
        let l = &self.look;
        let s = &self.settings;
        let Some(tree) = &self.tree else { return div() };
        let mut path = Vec::new();
        let mut n = Some(self.view);
        while let Some(i) = n {
            path.insert(0, i);
            n = tree.parent(i);
        }
        let drive = self.root.as_deref().and_then(Path::components_drive).unwrap_or_default();
        let deep = path.len();
        // (the first and the last ones say where this is; what lies between them has room only in a short path)
        let skip = deep.saturating_sub(5);
        let crumbs = path.into_iter().enumerate().filter(|(i, _)| *i == 0 || *i > skip).map(|(i, n)| {
            let last = i + 1 == deep;
            let name: SharedString = if n == 0 { self.root_name().into() } else { tree.name(n).into_owned().into() };
            h_flex().min_w_0().when(last, |d| d.flex_shrink_0()).when(i > 0, |d| d.child(Icon::new(I::ChevronRight.along_reading(gpui::layout_rtl())).size(px(13.)).text_color(l.ink3)))
                .when(i == skip + 1 && skip > 0, |d| d.child(div().px(px(4.)).text_color(l.ink3).child("…")))
                .child(div().id(("crumb", i)).min_w_0().px(px(5.)).py(px(2.)).rounded(px(5.)).whitespace_nowrap().text_ellipsis().overflow_hidden().max_w(px(320.)).text_color(if last { l.ink } else { l.ink2 })
                    .when(last, |d| d.font_weight(FontWeight::SEMIBOLD)).when(!last, |d| d.hover(|s| s.bg(l.hover)).on_click(cx.listener(move |v, _, _, cx| v.enter(n, cx)))).child(name))
        });
        let (shown, whole, room) = (&self.model.shown, &self.model.whole, self.wide / l.text);
        let part = |s: String| div().when(whole.is_some(), |d| d.text_color(l.accent)).child(s);
        let sums = h_flex().gap(px(4.))
            .when(room >= 860., |d| d.child(part(whole.map_or_else(|| text::size(shown.size), |w| text::part_of(&text::size(shown.size), &text::size(w.size))))))
            .when(room >= 1100., |d| d.child("·").child(whole.map_or_else(|| text::files(shown.files as u64), |w| text::files_of(shown.files as u64, w.files as u64))));
        h_flex().flex_shrink_0().h(self.px(46.)).px(px(10.)).gap(px(4.))
            .child(self.button("back", Some(I::ArrowLeft.along_reading(gpui::layout_rtl())), "", !self.history.is_empty()).tooltip(Self::tip(say("Back"))).on_click(cx.listener(|v, _, _, cx| v.back(cx))))
            .child(self.button("up", Some(I::ArrowUp), "", self.view != 0).tooltip(Self::tip(say("Up to the parent folder"))).on_click(cx.listener(|v, _, _, cx| v.up(cx))))
            .child(self.button("drives", Some(I::HardDrive), "", true).child(SharedString::from(drive)).child(Icon::new(I::ChevronDown).size(px(13.)).text_color(l.ink3))
                .tooltip(Self::tip(say("What to scan")))
                .on_click(cx.listener(|v, _, _, cx| {
                    v.over = if matches!(v.over, Some(Over::Drives)) { None } else { Some(Over::Drives) };
                    v.read_drives(cx);
                    cx.notify();
                })))
            .child(h_flex().flex_1().min_w_0().h(self.px(32.)).px(px(8.)).rounded(px(7.)).bg(l.hover).border_1().border_color(l.divider).overflow_hidden()
                .child(h_flex().flex_1().min_w_0().overflow_hidden().children(crumbs))
                .child(div().flex_shrink_0().pl(px(10.)).pr(px(4.)).text_color(l.ink3).whitespace_nowrap().child(sums)))
            .child(self.filter_field(cx))
            .child(if self.scan.is_some() {
                self.button("stop", Some(I::CircleX), say("Stop"), true).on_click(cx.listener(|v, _, _, cx| {
                    v.scan.iter().for_each(|s| s.cancel());
                    cx.notify();
                }))
            } else {
                // (in a narrow window the word goes first)
                self.button("again", Some(I::RefreshCw), if room >= 1000. { say("Scan again") } else { "" }, true).when(room < 1000., |d| d.tooltip(Self::tip(say("Scan again")))).on_click(cx.listener(|v, _, _, cx| v.scan_again(cx)))
            })
            .child(self.button("settings", Some(I::Settings), "", true).tooltip(Self::tip(say("Settings"))).on_click(cx.listener(|v, _, _, cx| {
                v.over = if matches!(v.over, Some(Over::Settings)) { None } else { Some(Over::Settings) };
                cx.notify();
            })))
            .child(self.choice("by", &[(By::Size, say("Size")), (By::OnDisk, say("On disk")), (By::Files, say("Files"))], s.by, |v, x, cx| v.set(|s| s.by = x, cx), cx))
    }

    fn filter_field(&self, cx: &Context<Self>) -> Div {
        let l = &self.look;
        let room = self.wide / l.text;
        let ink = if self.filter.is_some() { l.accent } else { l.ink3 };
        let wide = if room >= 1150. { 270. } else if room >= 900. { 200. } else { 140. };
        let this = cx.entity();
        let probe = canvas(move |b, _, cx| this.update(cx, |v, _| v.field_at = b), |_, _, _, _| {}).absolute().size_full();
        h_flex().relative().flex_shrink_0().w(self.px(wide)).h(self.px(32.)).rounded(px(7.)).bg(l.hover).border_1().border_color(if self.typing || self.filter.is_some() { l.accent } else { l.divider }).overflow_hidden().child(probe)
            .child(h_flex().id("filters").flex_shrink_0().h_full().pl(px(8.)).pr(px(2.)).gap(px(2.)).hover(|s| s.bg(l.hover)).tooltip(Self::tip(say("Ready-made filters")))
                .child(Icon::new(I::ListFilter).size(self.px(15.)).text_color(ink)).child(Icon::new(I::ChevronDown).size(px(11.)).text_color(l.ink3))
                // (the caret stays in the field)
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_click(cx.listener(|v, _, _, cx| {
                    v.over = if matches!(v.over, Some(Over::Filters)) { None } else { Some(Over::Filters) };
                    cx.notify();
                })))
            .child(div().flex_1().min_w_0().child(Input::new(&self.field, |_, _, _, _| {}).appearance(false).clear_button(say("Clear")).px(px(4.)).text_size(self.px(13.))))
    }

    /// The ready-made filters: several can be on, and the list stays open.
    fn filters(&self, cx: &Context<Self>) -> Div {
        let l = &self.look;
        self.panel().w(self.px(300.)).p(px(5.)).child(div().px(px(10.)).pt(px(6.)).pb(px(4.)).text_color(l.ink3).text_size(self.px(12.)).child(say("Ready-made filters")))
            .children(ready::list(win::today()).into_iter().enumerate().map(|(i, (name, word))| {
                let on = ready::is_on(&self.wanted, &word);
                h_flex().id(("ready", i)).w_full().h(self.px(30.)).px(px(10.)).gap(px(10.)).rounded(px(6.)).whitespace_nowrap().hover(|s| s.bg(l.hover))
                    .child(div().size(self.px(17.)).flex_shrink_0().flex().items_center().justify_center().rounded(px(4.)).border_1().border_color(if on { l.accent } else { l.ink3 })
                        .when(on, |d| d.bg(l.accent).child(Icon::new(I::Check).size(self.px(12.)).text_color(l.on_accent))))
                    .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().child(name))
                    .child(div().flex_shrink_0().text_color(l.ink3).text_size(self.px(11.5)).child(word.clone()))
                    .on_click(cx.listener(move |v, _, window, cx| v.write_filter(ready::switch(&v.wanted, &word), window, cx)))
            }))
    }

    /// Under the tree while a filter is on: that this is not all, and the way back.
    fn filter_note(&self, cx: &Context<Self>) -> Option<Div> {
        let l = &self.look;
        let odd = (!self.odd.is_empty()).then(|| say("Not understood: {words}").replace("{words}", &self.odd.join(" ")));
        if odd.is_none() && self.filter.is_none() {
            return None;
        }
        let what = if self.is_none_found() { say("No items match the filter.") } else { say("Only what matches the filter is shown.") };
        Some(h_flex().flex_shrink_0().flex_wrap().px(px(12.)).py(px(6.)).gap_x(px(8.)).border_t_1().border_color(l.divider).text_color(l.ink2)
            .children(odd.map(|s| div().text_color(l.ink).child(s)))
            .when(self.filter.is_some(), |d| d.child(what)
                .child(div().id("all-note").text_color(l.accent).hover(|s| s.opacity(0.8)).child(format!("{} (Esc)", say("Show everything"))).on_click(cx.listener(|v, _, window, cx| v.show_everything(window, cx))))))
    }

    fn root_name(&self) -> String {
        let Some(r) = &self.root else { return String::new() };
        match self.drives.iter().find(|d| d.root == *r) {
            Some(d) if !d.label.is_empty() => format!("{} ({})", d.label, d.root.to_string_lossy().trim_end_matches('\\')),
            _ => r.file_name().unwrap_or(r.as_os_str()).to_string_lossy().trim_end_matches('\\').to_string(),
        }
    }

    // ---- the tree

    /// The columns there is room for beside a name that can be read.
    fn columns(&self, width: f32) -> Vec<(Column, f32)> {
        let s = &self.settings;
        let wanted = |c: Column| match c {
            Column::Name => true,
            Column::Share => s.share,
            Column::Size => s.size,
            Column::Disk => s.disk,
            Column::Files => s.files,
            Column::Folders => s.folders,
            Column::Date => s.date,
        };
        // (written out, as in Arabic, a unit takes twice the room)
        let more = if text::size(888 << 30).chars().count() > 8 { 32. } else { 0. };
        let wide = |c: Column, w: f32| if matches!(c, Column::Size | Column::Disk) { w + more } else { w };
        let mut left = width - 290. * self.look.text;
        // (the size is the last to go, then the share; the rest from the right)
        let mut order = COLUMNS;
        order.swap(0, 1);
        let kept: Vec<Column> = order.into_iter().filter(|c| wanted(c.0)).take_while(|c| {
            left -= wide(c.0, c.1) * self.look.text;
            left >= 0.
        }).map(|c| c.0).collect();
        COLUMNS.into_iter().filter(|c| kept.contains(&c.0)).map(|c| (c.0, wide(c.0, c.1) * self.look.text)).collect()
    }

    fn heads(&self, columns: &[(Column, f32)], cx: &Context<Self>) -> Div {
        let l = &self.look;
        let head = |c: Column, name: &'static str| {
            let on = self.settings.sort == c;
            h_flex().id(("head", c as usize)).h_full().gap(px(3.)).whitespace_nowrap().text_color(if on { l.ink } else { l.ink2 }).hover(|s| s.text_color(l.ink)).child(div().min_w_0().overflow_hidden().text_ellipsis().child(name))
                .when(on, |d| d.child(Icon::new(if self.settings.descending { I::ArrowDown } else { I::ArrowUp }).size(px(12.)).text_color(l.ink)))
                .on_click(cx.listener(move |v, _, _, cx| v.set(|s| {
                    // (a new column starts with the largest, the names with A)
                    s.descending = if s.sort == c { !s.descending } else { c != Column::Name };
                    s.sort = c;
                }, cx)))
        };
        let name = |c: Column| match c {
            Column::Name => say("Name"),
            Column::Share => say("Share"),
            Column::Size => say("Size"),
            Column::Disk => say("On disk"),
            Column::Files => say("Files"),
            Column::Folders => say("Folders"),
            Column::Date => say("Modified"),
        };
        h_flex().flex_shrink_0().h(self.px(32.)).pl(px(34.)).pr(px(16.)).border_b_1().border_color(l.divider)
            .child(head(Column::Name, name(Column::Name)).flex_1().min_w_0())
            .children(columns.iter().map(|&(c, w)| head(c, name(c)).w(px(w)).pl(px(10.)).flex_shrink_0().justify_end()))
    }

    fn row(&self, i: usize, r: Row, columns: &[(Column, f32)], cx: &Context<Self>) -> Stateful<Div> {
        let l = &self.look;
        let Some(tree) = &self.tree else { return div().id(i) };
        let dir = !r.files && tree.is_dir(r.node);
        // (a whole drive, or one folder of it)
        let whole = self.root.as_ref().is_some_and(|p| p.parent().is_none());
        let open = if r.files { self.open_files.contains(&r.node) } else { self.open.contains(&r.node) };
        let selected = self.selected.is_some_and(|n| self.is_row_of(&r, n));
        // the row of what is under the pointer on the map, or of the folder around it that can be seen
        let pile = self.model.totals.pile(r.node);
        let lit = !r.files && self.hover == Some(r.node) && !(self.hover_map && self.hover_rest) && (r.pile || pile.is_none());
        let pile = pile.filter(|_| r.pile);
        let state = tree.state(r.node).filter(|_| dir);
        let denied = matches!(state, Some(State::Denied | State::Failed | State::Offline));
        let name: SharedString = if r.files { text::files(r.total.files as u64).into() } else if r.node == 0 { self.root_name().into() } else { self.model.name(tree, r.node, !r.pile).replace(char::is_control, " ").into() };
        let icon = if r.files || r.pile { I::Files } else if r.node == 0 && whole { I::HardDrive } else if tree.is_link(r.node) { I::Link } else if dir { I::Folder } else { I::File };
        let folder_ink = gpui::rgb(if l.dark { 0xE8A33D } else { 0xC27C0E }).into();
        let cell = |c: Column, w: f32| {
            let d = h_flex().w(px(w)).flex_shrink_0().justify_end().whitespace_nowrap().text_color(l.ink2);
            let t = &r.total;
            match c {
                Column::Name => d,
                Column::Share => d.pl(px(14.)).gap(px(8.)).child(self.bar(if r.of > 0 { r.weight as f32 / r.of as f32 } else { 0. }, l.accent)).child(div().w(self.px(44.)).text_right().child(text::percent(r.weight, r.of))),
                Column::Size => d.text_color(l.ink).child(text::size(t.size)),
                Column::Disk => d.child(text::size(t.alloc)),
                Column::Files => d.when(dir || r.files || r.pile, |d| d.child(text::count(t.files as u64))),
                Column::Folders => d.when(dir, |d| d.child(text::count(t.dirs as u64))),
                Column::Date => d.text_color(l.ink3).child(text::date(t.mtime)),
            }
        };
        h_flex().id(("row", i)).relative().w_full().h(self.px(ROW)).pl(px(8. + 18. * (r.depth.min(24)) as f32)).pr(px(12.)).rounded(px(5.))
            .when(selected, |d| d.bg(l.selection).child(at_start(div().absolute(), px(0.)).top(self.px(7.)).bottom(self.px(7.)).w(px(3.)).rounded_full().bg(l.accent)))
            .when(lit && !selected, |d| d.bg(l.hover)).hover(|s| s.bg(l.hover))
            .child(div().id(("twist", i)).w(px(20.)).h_full().flex().items_center().justify_center().flex_shrink_0().when(dir || r.files || r.pile, |d| {
                d.child(Icon::new(if open { I::ChevronDown } else { I::ChevronRight.along_reading(gpui::layout_rtl()) }).size(px(14.)).text_color(l.ink3)).on_click(cx.listener(move |v, _, _, cx| {
                    cx.stop_propagation();
                    v.toggle(&r, cx);
                }))
            }))
            .child(Icon::new(icon).size(self.px(16.)).text_color(if dir && !(r.node == 0 && whole) { folder_ink } else { l.ink2 }))
            .child(div().when(pile.is_none(), |d| d.flex_1()).min_w_0().pl(px(8.)).pr(px(6.)).overflow_hidden().text_ellipsis().whitespace_nowrap().text_color(if denied || r.files { l.ink3 } else { l.ink }).child(name))
            .children(pile.map(|p| self.numbered_words(p).flex_1().min_w(px(0.)).pr(px(6.)).overflow_hidden().text_ellipsis()))
            .when(denied, |d| d.child(Icon::new(I::Lock).size(px(13.)).text_color(l.ink3)))
            .children(columns.iter().map(|&(c, w)| cell(c, w)))
            .on_hover(cx.listener(move |v, on: &bool, _, cx| {
                let want = (*on && !r.files).then_some(r.node);
                v.hover_alone = !r.pile;
                if v.tab == Tab::Map && v.hover != want && (*on || v.hover == Some(r.node)) {
                    (v.hover, v.hover_map, v.hover_rest) = (want, false, false);
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |v, e: &ClickEvent, _, cx| {
                if r.files {
                    return v.toggle(&r, cx);
                }
                if !v.age.takes_clicks() {
                    return;
                }
                (v.selected, v.alone, v.in_list) = (Some(r.node), !r.pile, false);
                if e.click_count() == 2 { v.enter(r.node, cx) }
                cx.notify();
            }))
            .when(!r.files, |d| d.on_mouse_down(MouseButton::Right, cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                v.open_menu(r.node, !r.pile, e.position, false, cx);
            })))
    }

    fn tree(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let columns = Rc::new(self.columns(width));
        let list = uniform_list("rows", self.model.rows.len(), cx.processor({
            let columns = columns.clone();
            move |v, range: std::ops::Range<usize>, _, cx| {
                let m = v.model.clone();
                range.filter_map(|i| m.rows.get(i).map(|r| v.row(i, *r, &columns, cx))).collect::<Vec<_>>()
            }
        })).size_full().px(px(4.)).track_scroll(&self.rows);
        v_flex().size_full().child(self.heads(&columns, cx))
            .child(div().relative().flex_1().min_h_0().py(px(4.)).child(list).child(Scrollbar::list("rows-bar", &self.rows, ScrollbarMode::Scrolling)))
            .children(self.filter_note(cx))
    }

    // ---- the right side

    fn right(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let l = &self.look;
        let s = &self.settings;
        // (the last one leads to the list used last)
        let tidy = match self.tab {
            Tab::Copies | Tab::Older => self.tab,
            _ if s.older_last && !self.older.is_empty() => Tab::Older,
            _ => Tab::Copies,
        };
        let tabs = [(Tab::Map, say("Map")), (Tab::Largest, say("Largest")), (Tab::Types, say("File types")), (tidy, say("Clean up"))];
        let head = h_flex().flex_shrink_0().flex_wrap().min_h(self.px(42.)).py(px(6.)).px(px(10.)).gap(px(8.))
            .child(self.choice("tab", &tabs, self.tab, Self::go_to, cx))
            .when(self.tab == tidy, |d| {
                let none = self.older.is_empty().then(|| (Tab::Older, say("No older versions.")));
                d.child(self.choice_but("tidy", &[(Tab::Copies, say("Duplicates")), (Tab::Older, say("Older versions"))], self.tab, none, Self::go_to, cx))
            })
            .child(div().flex_1())
            .when(self.tab == Tab::Map, |d| {
                let equal = (s.by == By::Files).then(|| (true, say("When files are counted, every tile here would have the same size.")));
                d.child(self.choice_but("flat", &[(false, say("Folders")), (true, say("Files only"))], s.files_alone(), equal, |v, x, cx| v.set(|s| s.flat = x, cx), cx))
                    // ("Size" stands in the bar above too, for what is measured: the word, or in a narrow window the hint, tells them apart)
                    .child(h_flex().id("paint-by").gap(px(8.)).tooltip(Self::tip(say("Colours")))
                        .when(f32::from(self.area.size.width) >= 620. * l.text, |d| d.child(div().text_color(l.ink3).whitespace_nowrap().child(say("Colours"))))
                        .child(self.choice("paint", &self.paints(), s.paint, |v, x, cx| v.set(|s| s.paint = x, cx), cx)))
            });
        let body = match self.tab {
            t if t != Tab::Copies && self.is_none_found() => v_flex().flex_1().min_h_0().items_center().justify_center().gap(px(10.)).px(px(24.)).child(say("No items match the filter."))
                .child(self.button("all-none", None, say("Show everything"), true).border_1().border_color(l.border).on_click(cx.listener(|v, _, window, cx| v.show_everything(window, cx)))),
            Tab::Map => v_flex().flex_1().min_h_0().child(self.map(window, cx)).when(!self.is_bare(), |d| d.child(self.legend())),
            Tab::Largest => self.largest(cx),
            Tab::Types => self.types(),
            Tab::Copies => self.copies(cx),
            Tab::Older => self.older_versions(window, cx),
        };
        v_flex().size_full().bg(l.content).child(head).child(body)
    }

    fn go_to(&mut self, t: Tab, cx: &mut Context<Self>) {
        (self.tab, self.hover, self.anchor, self.sweep) = (t, None, None, None);
        if matches!(t, Tab::Copies | Tab::Older) && self.settings.older_last != (t == Tab::Older) {
            self.settings.older_last = t == Tab::Older;
            self.save(cx);
        }
        self.ask(cx);
        cx.notify();
    }

    fn paints(&self) -> [(Paint, &'static str); 3] {
        [(Paint::Kind, say("Type")), (Paint::Size, say("Size")), (Paint::Level, say("Depth"))]
    }

    fn map(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let l = &self.look;
        let this = cx.entity();
        let probe = canvas(move |b, window, cx| {
            let scale = window.scale_factor();
            this.update(cx, |v, cx| {
                let resized = v.area.size != b.size || v.scale != scale;
                (v.area, v.scale) = (b, scale);
                if resized {
                    v.ask(cx);
                }
            });
        }, |_, _, _, _| {}).absolute().size_full();
        let holder = div().flex_1().min_h_0().px(px(10.));
        let Some(tree) = self.tree.clone() else { return holder };
        let shades = (self.tab == Tab::Older).then(|| Rc::new(self.older.shades(self.settings.keep_newest as usize)));
        let settings = Settings { mark: self.settings.mark && shades.is_none(), ..self.settings.clone() };
        let map = Map { model: self.model.clone(), tree: tree.clone(), settings, look: self.look.clone(), font: window.text_style().font(), flow: self.flow.clone(), shades };
        let way = self.flow.as_ref().and_then(|f| f.at(std::time::Instant::now()).map(|at| (f, at)));
        let frame = |n: Option<NodeId>, rest: bool, calm: bool, c: Hsla| {
            // (one of the numbered files has no tile of its own)
            let n = n.map(|n| self.model.totals.piles().around(&tree, n).unwrap_or(n));
            let (i, t) = self.model.tiles.iter().enumerate().find(|(_, t)| Some(t.node) == n && matches!(t.what, What::Rest { .. }) == rest)?;
            let (rect, seen) = way.map_or((t.rect, 1.), |(f, at)| f.tile(i, t, at));
            if seen < 0.5 {
                return None;
            }
            let d = div().absolute().left(px(rect.x)).top(px(rect.y)).w(px(rect.w)).h(px(rect.h)).rounded(px(self.settings.round.min(rect.w * 0.13).min(rect.h * 0.13)));
            // (a folder is large: a fine line is enough)
            if calm && matches!(t.what, What::Folder { .. }) {
                return Some(d.border_1().border_color(c.opacity(0.6)));
            }
            Some(d.border_2().border_color(c)
                // (a dark line inside it: the frame is seen on a tile of its own colour too)
                .child(div().size_full().border_1().border_color(gpui::hsla(0., 0., 0., 0.75))))
        };
        let white = gpui::hsla(0., 0., if l.dark { 1. } else { 0. }, 0.95);
        let chosen = if self.settings.paint == Paint::Size { white } else { l.accent };
        holder.child(div().id("map").relative().size_full().overflow_hidden().child(probe)
            .child(canvas(|_, _, _| {}, move |b, _, window, cx| map.paint(b, window, cx)).absolute().size_full())
            .when(self.is_bare(), |d| d.child(div().absolute().size_full().flex().items_center().justify_center().child(div().max_w(self.px(360.)).text_center().text_color(l.ink2)
                .child(say("Nothing here takes up space on the disk. Choose “{name}” to see the map.").replace("{name}", say("Size"))))))
            .children(frame(self.selected, false, false, chosen))
            .children(frame(self.hover, self.hover_map && self.hover_rest, true, white))
            .children(self.map_tip(&tree))
            .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| {
                // (Windows sends one also when nothing moved)
                if !v.hover_map || v.pointer != e.position {
                    v.point(e.position);
                    cx.notify();
                }
            }))
            .on_hover(cx.listener(|v, on: &bool, _, cx| {
                if !on {
                    (v.hover, v.hover_map) = (None, false);
                    cx.notify();
                }
            }))
            .on_click(cx.listener(|v, e: &ClickEvent, _, cx| {
                let Some(n) = v.taken(e.position()) else { return };
                if e.click_count() == 2 { v.enter(n, cx) } else { v.reveal(n, false, cx) }
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(|v, e: &MouseDownEvent, _, cx| {
                let Some(n) = v.taken(e.position) else { return };
                v.open_menu(n, false, e.position, true, cx);
            })))
    }

    /// For what somebody should look at.
    fn warning_ink(&self) -> Hsla {
        gpui::rgb(if self.look.dark { 0xE9C46A } else { 0x8A5A00 }).into()
    }

    /// How many numbered files there are; in another colour when some are missing.
    fn numbered_words(&self, p: &Pile) -> Div {
        let l = &self.look;
        let n = p.files.len() as u64;
        let words = if p.missing > 0 { text::part_of(&text::count(n), &text::count(n.saturating_add(p.missing + p.hidden))) } else { text::numbered(p) };
        div().whitespace_nowrap().text_color(if p.missing > 0 { self.warning_ink() } else { l.ink3 }).child(words)
    }

    /// The tile with the frame of the pointer.
    fn lit(&self) -> Option<map::Key> {
        self.hover.filter(|_| self.hover_map).map(|n| (n, self.hover_rest))
    }

    /// The tile the pointer means at `p`, coming from the one that is lit.
    fn aimed(&self, p: Point<Pixels>) -> Option<map::Key> {
        let (x, y) = (f32::from(p.x - self.area.origin.x), f32::from(p.y - self.area.origin.y));
        map::aim(&self.model.tiles, x, y, 20. * self.look.text, self.lit()).map(map::Tile::key)
    }

    fn point(&mut self, p: Point<Pixels>) {
        // (until a new scan is on the screen, what was lit stays)
        if self.age.takes_clicks() {
            let now = self.aimed(p);
            (self.hover, self.hover_rest, self.hover_alone) = (now.map(|k| k.0), now.is_some_and(|k| k.1), false);
        }
        (self.hover_map, self.pointer) = (true, p);
    }

    /// What a click there means: exactly what is lit. (With nothing lit, what the pointer would light there.)
    fn taken(&mut self, p: Point<Pixels>) -> Option<NodeId> {
        if self.lit().is_none() || self.pointer != p {
            self.point(p);
        }
        self.hover.filter(|_| self.age.takes_clicks())
    }

    /// Files kept in the cloud, or empty inside, take nothing on the disk: an empty map alone looks like a mistake.
    fn is_bare(&self) -> bool {
        self.settings.by == By::OnDisk && self.scan.is_none() && self.model.tiles.is_empty() && self.model.shown.files > 0
    }

    /// What is under the pointer, beside it.
    fn map_tip(&self, tree: &Tree) -> Option<Div> {
        let l = &self.look;
        let (n, rest) = self.lit().filter(|_| self.over.is_none())?;
        let (x, y) = (f32::from(self.pointer.x - self.area.origin.x), f32::from(self.pointer.y - self.area.origin.y));
        let (w, h) = (f32::from(self.area.size.width), f32::from(self.area.size.height));
        if x < 0. || y < 0. || x > w || y > h {
            return None;
        }
        let (t, pile) = (self.model.totals.seen(tree, n), self.model.pile(n, false));
        let up = tree.parent(n).map(|p| (tree.name(p).into_owned(), tree.total(p, &self.model.totals)));
        let m = self.settings.by.metric();
        let second = [Some(text::size(t.size)), up.map(|(_, u)| text::percent(m.of(&t), m.of(&u))), tree.is_dir(n).then(|| text::files(t.files as u64)).or_else(|| pile.map(text::numbered)), Some(text::date(t.mtime))];
        let second = second.into_iter().flatten().filter(|s| !s.is_empty()).enumerate().map(|(i, s)| h_flex().gap(px(4.)).when(i > 0, |d| d.child("·")).child(s));
        let small = self.model.tiles.iter().find_map(|t| match t.what { What::Rest { entries } if rest && t.node == n => Some(entries), _ => None });
        let framed = small.is_none() && self.model.tiles.iter().any(|t| t.node == n && paint::is_framed(t, tree, &self.model, &self.settings));
        let wide = 300. * l.text;
        let d = v_flex().absolute().max_w(px(wide)).px(px(10.)).py(px(6.)).rounded(px(7.)).bg(opaque(l)).border_1().border_color(l.border).shadow_lg()
            // (the small things in a folder: how many, and in which)
            .children(small.map(|k| div().font_weight(FontWeight::SEMIBOLD).child(format!("+ {}", text::count(k as u64)))))
            .child(div().when(small.is_none(), |d| d.font_weight(FontWeight::SEMIBOLD)).overflow_hidden().text_ellipsis().whitespace_nowrap().child(self.model.name(tree, n, false).replace(char::is_control, " ")))
            .when(small.is_none(), |d| d.child(h_flex().gap(px(4.)).text_color(l.ink2).whitespace_nowrap().children(second)))
            .when(framed, |d| d.child(div().text_color(l.ink3).child(framed_words())));
        let d = if x + 16. + wide > w { d.right(px(w - x + 10.)) } else { d.left(px(x + 16.)) };
        Some(if y + if framed { 105. } else { 70. } > h { d.bottom(px(h - y + 8.)) } else { d.top(px(y + 18.)) })
    }

    fn legend(&self) -> Div {
        let l = &self.look;
        let dot = |c: Hsla| div().size(px(10.)).flex_shrink_0().rounded(px(3.)).bg(c);
        let row = h_flex().flex_shrink_0().flex_wrap().min_h(self.px(34.)).py(px(6.)).px(px(12.)).gap_x(px(16.)).gap_y(px(2.)).whitespace_nowrap().text_color(l.ink2);
        let ramp = |row: Div, from: String, to: String, colors: Vec<Hsla>| row.child(h_flex().gap(px(4.)).child(div().pr(px(4.)).child(from)).children(colors.into_iter().map(|c| div().w(px(24.)).h(px(9.)).rounded(px(3.)).bg(c))).child(div().pl(px(4.)).child(to)));
        let row = match self.settings.paint {
            Paint::Kind => row.children(Kind::ALL.map(|k| h_flex().gap(px(6.)).child(dot(self.settings.color(k))).child(kind_name(k)))),
            Paint::Size => ramp(row, say("Small").into(), format!("{} ({})", say("Large"), text::size(self.model.root.largest)), (0..5).map(|i| paint::heat_on(l, i as f32 / 4.)).collect()),
            Paint::Level => ramp(row, "1".into(), "9+".into(), (0..9).map(|i| paint::level(l, i)).collect()),
        };
        let framed = self.tree.as_ref().is_some_and(|tree| self.model.tiles.iter().any(|t| paint::is_framed(t, tree, &self.model, &self.settings)));
        let (wide, line, inside) = paint::framed_square(l);
        row.when(framed, |d| d.child(h_flex().gap(px(6.)).child(div().size(px(11.)).flex_shrink_0().rounded(px(3.)).map(|d| if wide > 1. { d.border_2() } else { d.border_1() }).border_color(line).bg(inside))
            .child(framed_words())))
    }

    fn largest(&self, cx: &mut Context<Self>) -> Div {
        let l = &self.look;
        let (size, date) = (self.px(84.), self.px(96.));
        let head = h_flex().flex_shrink_0().h(self.px(30.)).px(px(16.)).gap(px(10.)).text_color(l.ink2).border_b_1().border_color(l.divider)
            .child(div().w(px(10.))).child(div().flex_1().min_w_0().child(say("Name"))).child(div().flex_1().min_w_0().child(say("Folder")))
            .child(div().w(size).text_right().child(say("Size"))).child(div().w(date).text_right().child(say("Modified")));
        let list = uniform_list("largest", self.model.largest.len(), cx.processor(move |v, range: std::ops::Range<usize>, _, cx| {
            let (l, m) = (v.look.clone(), v.model.clone());
            let Some(tree) = v.tree.clone() else { return Vec::new() };
            range.filter_map(|i| {
                let &(n, w) = m.largest.get(i)?;
                // (from the scanned folder on: what lies before it is the same in every row)
                let folder = tree.parent(n).map(|p| tree.path(p)).map(|p| p.strip_prefix(tree.root()).unwrap_or(&p).to_string_lossy().into_owned()).unwrap_or_default();
                let cut = |d: Div| d.flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap();
                Some(h_flex().id(("big", i)).w_full().h(v.px(ROW)).px(px(12.)).gap(px(10.)).rounded(px(5.)).hover(|s| s.bg(l.hover)).when(v.selected == Some(n), |d| d.bg(l.selection))
                    .child(div().size(px(10.)).flex_shrink_0().rounded(px(3.)).bg(v.settings.color(tree.kind(n))))
                    .child(match m.pile(n, false) {
                        None => cut(div()).child(tree.name(n).into_owned().replace(char::is_control, " ")),
                        Some(p) => h_flex().flex_1().min_w_0().gap(px(8.)).child(div().flex_shrink_0().max_w_full().overflow_hidden().text_ellipsis().whitespace_nowrap().child(p.name.replace(char::is_control, " "))).child(v.numbered_words(p).flex_1().min_w(px(0.)).overflow_hidden().text_ellipsis()),
                    })
                    .child(cut(div()).text_color(l.ink3).child(folder))
                    .child(div().w(size).flex_shrink_0().text_right().whitespace_nowrap().child(text::size(w)))
                    .child(div().w(date).flex_shrink_0().text_right().whitespace_nowrap().text_color(l.ink3).child(text::date(m.totals.seen(&tree, n).mtime)))
                    .on_click(cx.listener(move |v, _, _, cx| v.pick(n, false, cx)))
                    .on_mouse_down(MouseButton::Right, cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                        v.open_menu(n, false, e.position, true, cx);
                        v.in_list = true;
                    })))
            }).collect::<Vec<_>>()
        })).size_full().px(px(4.)).track_scroll(&self.list);
        v_flex().flex_1().min_h_0().child(head).child(div().relative().flex_1().min_h_0().py(px(4.)).child(list).child(Scrollbar::list("list-bar", &self.list, ScrollbarMode::Scrolling)))
    }

    fn types(&self) -> Div {
        let l = &self.look;
        let whole = self.model.shown.size.max(1);
        let most = self.model.types.first().map_or(1, |t| t.1.size).max(1);
        let line = |name: AnyElement, s: &rustytree_scan::stats::Sum, c: Hsla, sub: bool| {
            let ink = if sub { l.ink2 } else { l.ink };
            h_flex().h(self.px(if sub { 24. } else { ROW })).px(px(16.)).gap(px(10.)).text_color(ink)
                .child(div().size(px(10.)).flex_shrink_0().rounded(px(3.)).when(!sub, |d| d.bg(c))).child(div().w(self.px(150.)).flex_shrink_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(name))
                .child(self.bar(s.size as f32 / most as f32, if sub { c.opacity(0.55) } else { c }))
                .child(div().w(self.px(76.)).text_right().whitespace_nowrap().child(text::size(s.size)))
                .child(div().w(self.px(54.)).text_right().text_color(l.ink3).child(text::percent(s.size, whole)))
                .child(div().w(self.px(76.)).text_right().text_color(l.ink3).whitespace_nowrap().child(text::count(s.files)))
        };
        v_flex().flex_1().min_h_0().child(div().id("types").size_full().overflow_y_scroll().child(v_flex().py(px(4.)).children(self.model.types.iter().flat_map(|(k, sum, ext)| {
            let c = self.settings.color(*k);
            let subs = ext.iter().take(5).map(move |(e, s)| (e.clone(), *s));
            let mut rows = vec![line(kind_name(*k).into_any_element(), sum, c, false)];
            rows.extend(subs.map(|(e, s)| line(if e.is_empty() { say("no extension").to_string() } else { format!(".{e}") }.into_any_element(), &s, c, true)));
            rows
        }))))
    }

    /// The tab of files with the same content: before the search, while it runs, what it found, and while copies are moved.
    fn copies(&self, cx: &mut Context<Self>) -> Div {
        let l = &self.look;
        let whole = v_flex().flex_1().min_h_0();
        let Some(tree) = &self.tree else { return whole };
        let small = |s: String| div().text_center().text_color(l.ink3).child(s);
        let middle = || v_flex().flex_1().min_h_0().items_center().justify_center().gap(px(10.)).px(px(24.));
        let place = |n: NodeId| tree.path(n).to_string_lossy().replace(char::is_control, " ");
        let line = |part: f32| h_flex().w(self.px(320.)).child(self.bar(part, l.accent));
        if let Some(m) = &self.copies.moving {
            return whole.child(middle().child(format!("{} {} / {}", say("Moving to Recycle Bin:"), text::count(m.done()), text::count(m.all))).child(line(m.done() as f32 / m.all.max(1) as f32))
                .child(self.button("copies-hold", Some(I::CircleX), say("Stop"), true).on_click(cx.listener(|v, _, _, _| v.copies.moving.iter().for_each(|m| m.stop())))));
        }
        let note = self.copies.note.clone();
        let found = match &self.copies.state {
            copies::State::Before => {
                let find = if self.scan.is_none() && !self.deleting {
                    self.strong_button("copies-find", say("Find duplicates")).on_click(cx.listener(|v, _, _, cx| v.find_copies(cx)))
                } else {
                    div().id("copies-wait").text_color(l.ink3).child(say("Scanning files…"))
                };
                return whole.child(middle().child(div().text_size(self.px(16.)).font_weight(FontWeight::SEMIBOLD).text_center().child(say("Find files with the same content")))
                    .child(small(place(self.view)))
                    .child(small(say("The files are read to compare them: on a big drive this takes a while.").into()))
                    .child(self.copies_from(cx)).children(note.map(small)).child(find));
            }
            copies::State::Searching(r, since) => {
                let ((files, all), (bytes, all_bytes)) = (r.progress.files(), r.progress.bytes());
                let what = match r.progress.step() {
                    Step::Sizes => say("Comparing sizes…"),
                    Step::Edges => say("Reading the start of {n} files…"),
                    Step::Whole => say("Reading {n} files whole…"),
                };
                let how = format!("{} / {} · {} / {} · {} s", text::count(files), text::count(all), text::size(bytes), text::size(all_bytes), since.elapsed().as_secs());
                return whole.child(middle().child(what.replace("{n}", &text::count(all))).child(small(place(self.copies.folder))).child(line(bytes as f32 / all_bytes.max(1) as f32)).child(small(how))
                    .child(self.button("copies-stop", Some(I::CircleX), say("Stop"), true).on_click(cx.listener(|v, _, _, _| if let copies::State::Searching(r, _) = &v.copies.state { r.stop() }))));
            }
            copies::State::Done(f) => f,
        };
        let (listed, wasted) = self.copies.groups().fold((0, 0), |a, (_, g)| (a.0 + 1, a.1 + g.wasted()));
        let has = listed > 0;
        let title = match listed {
            0 if !found.groups.is_empty() => say("No items match the filter."),
            0 if self.copies.moved => say("The copies were moved to the Recycle Bin."),
            0 => say("No duplicates found."),
            1 => say("1 file with copies · {size} could be freed"),
            _ => say("{groups} files with copies · {size} could be freed"),
        };
        let title = title.replace("{groups}", &text::count(listed)).replace("{size}", &text::size(wasted));
        let skipped = match found.skipped {
            0 => None,
            1 => Some(say("1 file could not be read (in use, no access, online only, or changed)")),
            _ => Some(say("{n} files could not be read (in use, no access, online only, or changed)")),
        };
        let skipped = skipped.map(|s| s.replace("{n}", &text::count(found.skipped as u64)));
        let head = v_flex().flex_shrink_0().px(px(14.)).pt(px(6.)).pb(px(8.)).gap(px(6.)).border_b_1().border_color(l.divider)
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(div().text_color(l.ink3).overflow_hidden().text_ellipsis().whitespace_nowrap().child(place(self.copies.folder)))
            .children(skipped.into_iter().chain(note).map(|s| div().text_color(l.ink2).child(s)))
            .child(h_flex().flex_wrap().gap(px(6.)).child(self.copies_from(cx))
                .child(self.button("copies-again", Some(I::RefreshCw), say("Search again"), true).on_click(cx.listener(|v, _, _, cx| v.find_copies(cx)))))
            .when(has && recycle::DELETING && !self.admin, |d| d.child(self.copies_marks(cx)));
        let list = uniform_list("copies", self.copies.lines.len(), cx.processor(|v, range: std::ops::Range<usize>, _, cx| {
            range.filter_map(|i| v.copies_line(i, cx)).collect::<Vec<_>>()
        })).size_full().px(px(4.)).track_scroll(&self.copies_list);
        whole.child(head).child(div().relative().flex_1().min_h_0().py(px(4.)).child(list).child(Scrollbar::list("copies-bar", &self.copies_list, ScrollbarMode::Scrolling)))
    }

    /// The smallest file the search looks at.
    fn copies_from(&self, cx: &Context<Self>) -> Div {
        self.choice("copies-from", &[(0, say("Any size")), (1, "1 MB+"), (10, "10 MB+"), (100, "100 MB+")], self.settings.copies_from, |v, x, cx| v.set(|s| s.copies_from = x, cx), cx)
    }

    /// The buttons that mark copies, and the one that moves the marked ones.
    fn copies_marks(&self, cx: &Context<Self>) -> Div {
        let l = &self.look;
        let (marked, frees) = self.copies.marked();
        let mark = |id: &'static str, name: &'static str, newest: bool| {
            self.button(id, None, name, true).border_1().border_color(l.border).on_click(cx.listener(move |v, _, _, cx| v.mark_copies(newest, cx)))
        };
        let go = say("Move {n} to the Recycle Bin ({size})").replace("{n}", &text::count(marked)).replace("{size}", &text::size(frees));
        h_flex().flex_wrap().gap(px(6.)).child(mark("copies-newest", say("Keep the newest"), true)).child(mark("copies-oldest", say("Keep the oldest"), false))
            .when(marked > 0, |d| d
                .child(self.button("copies-clear", None, say("Clear selection"), true).on_click(cx.listener(|v, _, _, cx| {
                    v.copies.clear();
                    v.copies.note = None;
                    cx.notify();
                })))
                .child(self.strong_button("copies-go", go).on_click(cx.listener(|v, _, _, cx| {
                    if v.may_delete() {
                        let (n, frees) = v.copies.marked();
                        v.over = Some(Over::DeleteCopies(n, frees));
                        cx.notify();
                    }
                }))))
    }

    fn copies_line(&self, at: usize, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let l = &self.look;
        let (tree, found) = (self.tree.as_ref()?, self.copies.found()?);
        let row = h_flex().id(("copy", at)).w_full().h(self.px(ROW)).px(px(12.)).gap(px(10.)).whitespace_nowrap();
        let (group, file) = match *self.copies.lines.get(at)? {
            Line::Head(g) => {
                let g = found.groups.get(g)?;
                return Some(row.child(div().font_weight(FontWeight::SEMIBOLD).child(format!("{} × {}", text::size(g.size), text::count(g.files.len() as u64))))
                    .child(div().text_color(l.ink3).child(say("{size} could be freed").replace("{size}", &text::size(g.wasted())))));
            }
            Line::File(g, i) => (g, i),
        };
        let c = found.groups.get(group)?.files.get(file)?;
        let (n, on) = (c.node, self.copies.is_marked(c));
        let folder = tree.parent(n).map(|p| tree.path(p)).map(|p| p.strip_prefix(tree.root()).unwrap_or(&p).to_string_lossy().into_owned()).unwrap_or_default();
        let cut = |d: Div| d.flex_1().min_w_0().overflow_hidden().text_ellipsis();
        let links = match c.names {
            0 | 1 => None,
            2 => Some(say("+1 hard link").to_string()),
            n => Some(say("+{n} hard links").replace("{n}", &text::count(n as u64 - 1))),
        };
        let why: Option<fn() -> &'static str> = if c.kept { Some(needed) } else { c.in_run.then_some(|| say("A frame of a numbered sequence: it stays, or the sequence would have a gap.")) };
        let tick = self.tick("tick", at, why, on, cx);
        Some(row.rounded(px(5.)).hover(|s| s.bg(l.hover)).when(self.selected == Some(n), |d| d.bg(l.selection))
            .when(!self.admin, |d| d.child(tick))
            .child(cut(div()).child(copies::name_of(tree, c).replace(char::is_control, " ")))
            .child(cut(div()).text_color(l.ink3).child(folder.replace(char::is_control, " ")))
            .children(links.map(|s| div().flex_shrink_0().text_color(l.ink3).child(s)))
            .child(div().w(self.px(88.)).flex_shrink_0().text_right().text_color(l.ink3).child(text::date(tree.total(n, &self.model.totals).mtime)))
            .on_click(cx.listener(move |v, _, _, cx| v.pick(n, true, cx)))
            .on_mouse_down(MouseButton::Right, cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                v.open_menu(n, true, e.position, true, cx);
                v.in_list = true;
            })))
    }

    /// The tab of the older versions: the list, and under it the map that shows where they are.
    fn older_versions(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let l = &self.look;
        let whole = v_flex().flex_1().min_h_0();
        let middle = |s: String| v_flex().flex_1().min_h_0().items_center().justify_center().px(px(24.)).text_color(l.ink2).child(s);
        let Some(tree) = &self.tree else { return whole };
        if !self.older.done {
            return whole.child(middle(say("Scanning files…").into()));
        }
        let keep = self.settings.keep_newest as usize;
        let (groups, (sure, check)) = (self.older.groups(), self.older.frees(keep));
        let title = match groups {
            0 => say("No older versions.").to_string(),
            _ => [(sure, say("{size} could be freed")), (check, say("{size} to be checked"))].into_iter().filter(|x| x.0 > 0).map(|(n, s)| s.replace("{size}", &text::size(n))).collect::<Vec<_>>().join(" · "),
        };
        let (marked, _, size) = self.older.marked();
        let head = v_flex().flex_shrink_0().px(px(14.)).pt(px(6.)).pb(px(8.)).gap(px(6.)).border_b_1().border_color(l.divider)
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(div().text_color(l.ink3).overflow_hidden().text_ellipsis().whitespace_nowrap().child(tree.path(self.view).to_string_lossy().replace(char::is_control, " ")))
            .children(self.older.note.clone().map(|s| div().text_color(l.ink2).child(s)))
            .child(h_flex().min_h(self.px(32.)).flex_wrap().gap(px(6.)).child(div().text_color(l.ink2).whitespace_nowrap().child(say("Newest versions to keep")))
                .child(self.choice("keep", &[(1, "1"), (2, "2"), (3, "3")], self.settings.keep_newest, |v, n, cx| v.keep_newest(n, cx), cx))
                .when(marked == 0 && !self.admin && self.older.can_mark(keep), |d| d.child(self.button("older-mark", None, say("Select the older ones"), true).border_1().border_color(l.border)
                    .on_click(cx.listener(|v, _, _, cx| v.mark_older(cx)))))
                .when(marked > 0, |d| d.child(self.button("older-clear", None, say("Clear selection"), true).on_click(cx.listener(|v, _, _, cx| {
                    v.older.clear();
                    v.older.note = None;
                    cx.notify();
                }))))
                .when(marked > 0 && recycle::DELETING && !self.admin, |d| {
                    let go = say("Move {n} to the Recycle Bin ({size})").replace("{n}", &text::count(marked)).replace("{size}", &text::size(size));
                    d.child(self.strong_button("older-go", go).on_click(cx.listener(|v, _, _, cx| v.ask_delete_older(cx))))
                }));
        let list = uniform_list("older", self.older.lines.len(), cx.processor(|v, range: std::ops::Range<usize>, _, cx| {
            range.filter_map(|i| v.older_line(i, cx)).collect::<Vec<_>>()
        })).size_full().px(px(4.)).track_scroll(&self.older_list);
        let dot = |mark: Option<bool>, name: &'static str| h_flex().gap(px(6.)).child(div().size(px(10.)).flex_shrink_0().rounded(px(3.)).bg(paint::shade(l, mark))).child(name);
        let legend = h_flex().flex_shrink_0().flex_wrap().min_h(self.px(34.)).px(px(12.)).gap_x(px(16.)).whitespace_nowrap().text_color(l.ink2)
            .child(dot(Some(true), say("Marked"))).child(dot(Some(false), say("Older, not marked"))).child(dot(None, say("Everything else")));
        whole.child(head).child(div().relative().flex_1().min_h_0().py(px(4.)).child(list).child(Scrollbar::list("older-bar", &self.older_list, ScrollbarMode::Scrolling)))
            .child(v_flex().flex_shrink_0().h(relative(0.38)).pt(px(8.)).border_t_1().border_color(l.divider).child(self.map(window, cx)).child(legend))
    }

    fn older_line(&self, at: usize, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let l = &self.look;
        let tree = self.tree.as_ref()?;
        let row = h_flex().id(("older", at)).w_full().h(self.px(ROW)).px(px(12.)).gap(px(10.)).whitespace_nowrap();
        let warn: Hsla = self.warning_ink();
        let clean = |s: &str| s.replace(char::is_control, " ");
        let (g, i) = match *self.older.lines.get(at)? {
            older::Line::ToCheck(n) => return Some(row.font_weight(FontWeight::SEMIBOLD).text_color(warn).child(say("To be checked ({n})").replace("{n}", &text::count(n as u64)))),
            older::Line::Quiet(n) => return Some(row.text_color(l.ink3).child(say("With nothing older than that: {n}").replace("{n}", &text::count(n as u64)))),
            older::Line::LeftOut => return Some(row.text_color(l.ink3).child(div().min_w_0().overflow_hidden().text_ellipsis().child(say("Windows, programs and their code are left out here.")))),
            older::Line::Head(g) => {
                let group = self.older.group(g)?;
                let frees = group.older(self.settings.keep_newest as usize).iter().map(|v| v.size).sum();
                // (folders are often called by their number alone: then the folder around them says what it is)
                let around = group.versions.first().is_some_and(|v| v.is_dir).then(|| if group.folder == 0 { self.root_name() } else { tree.name(group.folder).into_owned() });
                let name = match around { Some(a) => format!("{a} › {}", group.title), None => group.title.clone() };
                return Some(row.child(div().min_w_0().overflow_hidden().text_ellipsis().font_weight(FontWeight::SEMIBOLD).child(format!("{} · {}", clean(&name), text::versions(group.versions.len() as u64))))
                    .child(div().flex_shrink_0().text_color(l.ink3).child(say("{size} could be freed").replace("{size}", &text::size(frees)))));
            }
            older::Line::Warning(g, w) => {
                let w = self.older.group(g)?.warnings.get(w)?;
                let words = clean(&older::words(w));
                // (a number that is not there is only said)
                return Some(if w.blocks() {
                    row.text_color(warn).child(Icon::new(I::TriangleAlert).size(self.px(15.)).text_color(warn)).child(div().min_w_0().overflow_hidden().text_ellipsis().child(words.clone())).tooltip(Self::tip(words))
                } else {
                    row.text_color(l.ink3).child(words)
                });
            }
            older::Line::Version(g, i) => (g, i),
        };
        let group = self.older.group(g)?;
        let v = group.versions.get(i)?;
        let (n, alone) = (*v.ids.first()?, v.ids.len() == 1);
        let folder = tree.path(group.folder);
        let folder = folder.strip_prefix(tree.root()).unwrap_or(&folder).to_string_lossy().into_owned();
        let is_newest = group.versions.first().is_some_and(|f| f.number == v.number);
        Some(row.rounded(px(5.)).hover(|s| s.bg(l.hover)).when(self.selected == Some(n), |d| d.bg(l.selection))
            .when(!self.admin, |d| d.child(self.tick("old", at, self.older.is_kept(g, i).then_some(needed), self.older.is_marked(g, i), cx)))
            .child(h_flex().flex_1().min_w_0().gap(px(8.)).child(div().min_w_0().overflow_hidden().text_ellipsis().child(clean(&v.name)))
                .when(is_newest, |d| d.child(div().flex_shrink_0().text_color(l.ink3).child(say("newest")))))
            .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().text_color(l.ink3).child(clean(&folder)))
            .child(div().w(self.px(88.)).flex_shrink_0().text_right().text_color(l.ink3).child(text::date(v.mtime)))
            .child(div().w(self.px(76.)).flex_shrink_0().text_right().child(text::size(v.size)))
            .on_click(cx.listener(move |v, _, _, cx| v.pick(n, alone, cx)))
            .on_mouse_down(MouseButton::Right, cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                v.open_menu(n, alone, e.position, true, cx);
                v.in_list = true;
            })))
    }

    // ---- below

    fn foot(&self, cx: &Context<Self>) -> Div {
        let l = &self.look;
        let row = h_flex().flex_shrink_0().h(self.px(28.)).px(px(12.)).gap(px(16.)).border_t_1().border_color(l.divider).text_color(l.ink2).text_size(self.px(12.)).whitespace_nowrap();
        let Some(tree) = &self.tree else { return row };
        let m = &self.model;
        let left = if let Some(s) = &self.scan {
            let p = &s.progress;
            div().min_w_0().overflow_hidden().text_ellipsis().child(format!("{} {} · {} · {:.0} s", say("Scanning files…"), text::count(p.entries()), text::size(p.bytes()), self.started.elapsed().as_secs_f32()))
        } else {
            let (n, alone) = self.hover.map(|n| (n, self.hover_alone)).or(self.selected.map(|n| (n, self.alone))).filter(|x| m.totals.shows(tree, x.0)).unwrap_or((self.view, true));
            let pile = m.pile(n, alone);
            let t = pile.map_or_else(|| tree.total(n, &m.totals), |p| p.total);
            // (a path reads from left to right in every language: beside words that do not, in one text, it would take their numbers along)
            let path = m.path(tree, n, alone).to_string_lossy().replace(char::is_control, " ");
            let path = if gpui::layout_rtl() { format!("\u{200e}{path}\u{200e}") } else { path };
            let rest = [Some(text::size(t.size)), tree.is_dir(n).then(|| text::files(t.files as u64)).or_else(|| pile.map(text::numbered))];
            h_flex().min_w_0().gap(px(4.)).child(div().min_w_0().overflow_hidden().text_ellipsis().child(path))
                .children(rest.into_iter().flatten().map(|s| h_flex().flex_shrink_0().gap(px(4.)).child("·").child(s)))
        };
        let took = match &self.outcome {
            Some(Ok(o)) if o.cancelled => Some(say("Stopped, not everything was counted").to_string()),
            // (it was asked for, with administrator rights: so the reason is said)
            Some(Ok(Outcome { fell_back: Some(why), .. })) => Some(format!("{} ({why})", say("The file table could not be read, so every folder was scanned"))),
            Some(Ok(o)) => Some(text::scan_time(o.time)),
            Some(Err(e)) => Some(e.clone()),
            None => None,
        };
        let drive = self.root.as_ref().and_then(|r| self.drives.iter().find(|d| r.starts_with(&d.root)));
        row.child(h_flex().flex_1().min_w_0().overflow_hidden().child(left))
            .when(m.root.unread > 0 && self.scan.is_none(), |d| d.child(h_flex().gap(px(5.)).child(Icon::new(I::Lock).size(px(12.)).text_color(l.ink3)).child(if m.root.unread == 1 { say("1 folder could not be read").to_string() } else { say("{n} folders could not be read").replace("{n}", &text::count(m.root.unread as u64)) })))
            .when(self.admin, |d| d.child(h_flex().gap(px(5.)).child(Icon::new(I::ShieldCheck).size(px(12.)).text_color(l.ink3)).child(say("Administrator rights"))))
            .when(self.stale && self.scan.is_none(), |d| d.child(h_flex().id("stale").gap(px(5.)).px(px(6.)).rounded(px(5.)).text_color(l.accent).hover(|s| s.bg(l.hover))
                .child(Icon::new(I::RefreshCw).size(px(12.)).text_color(l.accent)).child(say("It has changed since the scan. Scan again.")).on_click(cx.listener(|v, _, _, cx| v.scan_again(cx)))))
            .when(self.deleting, |d| match &self.copies.moving {
                None => d.child(format!("{} …", say("Moving to Recycle Bin:"))),
                Some(m) => d.child(format!("{} {} / {}", say("Moving to Recycle Bin:"), text::count(m.done()), text::count(m.all)))
                    .child(div().id("hold").px(px(6.)).rounded(px(5.)).text_color(l.accent).hover(|s| s.bg(l.hover)).child(say("Stop")).on_click(cx.listener(|v, _, _, _| v.copies.moving.iter().for_each(|m| m.stop())))),
            })
            .children(took)
            .children(drive.map(free_words))
    }

    /// How far the scan is, along the top: known for a drive, whose used space is known.
    fn progress(&self) -> Div {
        let line = div().flex_shrink_0().h(px(2.)).w_full().bg(self.look.divider);
        let Some(s) = &self.scan else { return line };
        let part = s.progress.table().or_else(|| {
            let d = self.drives.iter().find(|d| Some(&d.root) == self.root.as_ref())?;
            Some((s.progress.bytes() as f64 / d.all.saturating_sub(d.free).max(1) as f64) as f32)
        });
        line.when_some(part, |d, p| d.child(div().h_full().bg(self.look.accent).w(relative(p.clamp(0.01, 1.)))))
    }

    // ---- over the window

    fn panel(&self) -> Div {
        let l = &self.look;
        v_flex().occlude().rounded(px(10.)).bg(opaque(l)).border_1().border_color(l.border).shadow_lg()
    }

    fn places(&self, cx: &Context<Self>) -> Div {
        let l = &self.look;
        let title = |s: &'static str| div().px(px(10.)).pt(px(8.)).pb(px(4.)).text_color(l.ink3).text_size(self.px(12.)).child(s);
        let line = |id: (&'static str, usize)| h_flex().id(id).w_full().px(px(10.)).py(px(7.)).gap(px(12.)).rounded(px(7.)).hover(|s| s.bg(l.hover));
        let is_fast = |d: &win::Drive| d.fixed && d.fs == "NTFS" && !self.admin;
        let shields = self.drives.iter().any(is_fast);
        let drives = self.drives.iter().enumerate().map(|(i, d)| {
            let used = d.all.saturating_sub(d.free);
            let letter = d.root.to_string_lossy().trim_end_matches('\\').to_string();
            let name = if d.label.is_empty() { letter } else { format!("{} ({letter})", d.label) };
            let sizes = free_words(d);
            let (root, fast) = (d.root.clone(), is_fast(d));
            line(("drive", i)).child(Icon::new(if d.network { I::Network } else { I::HardDrive }).size(self.px(20.)).text_color(l.ink2))
                .child(v_flex().flex_1().min_w_0().gap(px(5.))
                    .child(h_flex().justify_between().gap(px(12.)).child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(name)).child(div().flex_shrink_0().text_color(l.ink2).child(sizes)))
                    .child(h_flex().child(self.bar(used as f32 / d.all.max(1) as f32, l.accent))))
                // (the place of the shield stays free, so that all bars are equally long)
                .when(shields && !fast, |row| row.child(div().flex_shrink_0().w(self.px(16.) + px(14.)).h(self.px(30.))))
                .when(fast, |row| {
                    let root = d.root.clone();
                    row.child(self.button("fast", Some(I::ShieldCheck), "", true).tooltip(Self::tip(say("Faster: reads the drive's file table. Windows asks for administrator rights."))).on_click(cx.listener(move |v, _, _, cx| {
                        cx.stop_propagation();
                        v.over = None;
                        let root = root.clone();
                        cx.spawn(async move |_, cx| {
                            // (the new window takes over; this one stays when the user says no)
                            if cx.background_spawn(async move { win::restart_as_admin(&root) }).await {
                                let _ = cx.update(|cx| cx.quit());
                            }
                        }).detach();
                        cx.notify();
                    })))
                })
                .on_click(cx.listener(move |v, _, _, cx| v.start(root.clone(), cx)))
        });
        let recent: Vec<_> = self.settings.recent.iter().filter(|r| !self.drives.iter().any(|d| d.root == **r)).take(4).cloned().collect();
        v_flex().w_full().p(px(6.)).child(title(say("What to scan"))).children(drives)
            .when(!self.admin, |d| d.child(line(("folder", 0)).child(Icon::new(I::FolderOpen).size(self.px(20.)).text_color(l.ink2)).child(say("Choose a folder…")).on_click(cx.listener(|v, _, _, cx| v.pick_folder(cx)))))
            .when(!recent.is_empty(), |d| d.child(title(say("Recent"))).children(recent.into_iter().enumerate().map(|(i, r)| {
                line(("recent", i)).child(Icon::new(I::Folder).size(self.px(20.)).text_color(l.ink2)).child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(r.to_string_lossy().into_owned()))
                    .on_click(cx.listener(move |v, _, _, cx| v.start(r.clone(), cx)))
            })))
    }

    fn switch(&self, id: &'static str, name: &'static str, on: bool, cx: &Context<Self>, change: fn(&mut Settings)) -> Stateful<Div> {
        self.switch_row(id, name, on).on_click(cx.listener(move |v, _, _, cx| v.set(change, cx)))
    }

    fn switch_row(&self, id: &'static str, name: &'static str, on: bool) -> Stateful<Div> {
        let l = &self.look;
        h_flex().id(id).w_full().flex_shrink_0().h(self.px(30.)).justify_between().gap(px(10.)).child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(name))
            .child(h_flex().w(px(36.)).h(px(20.)).p(px(3.)).rounded_full().when(on, |d| d.justify_end().bg(l.accent)).when(!on, |d| d.border_1().p(px(2.)).border_color(l.ink3)).child(div().size(px(14.)).rounded_full().bg(if on { l.on_accent } else { l.ink2 })))
    }

    fn step(&self, id: &'static str, name: &'static str, now: String, cx: &Context<Self>, change: fn(&mut Settings, f32)) -> Div {
        let l = &self.look;
        let b = |k: usize, i: I, by: f32| h_flex().id((id, k)).size(self.px(24.)).justify_center().rounded(px(5.)).bg(l.hover).hover(|s| s.bg(l.pressed)).child(Icon::new(i).size(px(13.)).text_color(l.ink)).on_click(cx.listener(move |v, _, _, cx| v.set(|s| change(s, by), cx)));
        h_flex().flex_shrink_0().h(self.px(30.)).justify_between().child(name).child(h_flex().gap(px(4.)).child(b(0, I::Minus, -1.)).child(div().w(self.px(34.)).text_center().child(now)).child(b(1, I::Plus, 1.)))
    }

    fn options(&self, cx: &Context<Self>) -> Stateful<Div> {
        let l = &self.look;
        let s = &self.settings;
        let title = |t: &'static str| div().pt(px(10.)).pb(px(2.)).text_color(l.ink3).text_size(self.px(12.)).child(t);
        let two = |a: Stateful<Div>, b: Option<Stateful<Div>>| h_flex().gap(px(24.)).child(div().flex_1().child(a)).child(div().flex_1().children(b));
        let side = h_flex().h(self.px(34.)).justify_between().child(say("Folder tree")).child(self.choice("side", &if gpui::layout_rtl() { [(false, say("Right")), (true, say("Left"))] } else { [(false, say("Left")), (true, say("Right"))] }, s.tree_right, |v, x, cx| v.set(|s| s.tree_right = x, cx), cx));
        let colors = h_flex().flex_wrap().gap_y(px(6.)).children(Kind::ALL.map(|k| {
            h_flex().id(("kind", k as usize)).w(relative(0.5)).gap(px(8.)).child(div().size(px(18.)).rounded(px(5.)).bg(s.color(k)).when(self.picking == Some(k), |d| d.border_2().border_color(l.ink))).child(kind_name(k))
                .on_click(cx.listener(move |v, _, _, cx| {
                    v.picking = if v.picking == Some(k) { None } else { Some(k) };
                    cx.notify();
                }))
        }));
        let own = LANGS.iter().find(|l| l.code == s.language);
        let line = |i: usize, name: &'static str, on: bool, code: &'static str| h_flex().id(("lang", i)).w(relative(0.5)).h(self.px(26.)).px(px(6.)).rounded(px(5.)).whitespace_nowrap().hover(|s| s.bg(l.hover))
            .when(on, |d| d.bg(l.selection)).child(name).on_click(cx.listener(move |v, _, _, cx| v.set(|s| s.language = code.into(), cx)));
        let languages = v_flex().child(self.button("language", Some(I::ChevronDown), own.map_or_else(|| say("Automatic"), |l| l.name), true).on_click(cx.listener(|v, _, _, cx| {
            v.naming = !v.naming;
            cx.notify();
        }))).when(self.naming, |d| d.child(h_flex().flex_wrap().child(line(LANGS.len(), say("Automatic"), own.is_none(), ""))
            .children(LANGS.iter().enumerate().map(|(i, l)| line(i, l.name, own.is_some_and(|o| o.code == l.code), l.code)))));
        let all = v_flex().flex_none().px(px(16.)).pb(px(14.))
            .child(title(say("Layout"))).child(side)
            .child(self.switch("s-numbered", say("Show numbered files as one"), s.numbered, cx, |s| s.numbered = !s.numbered))
            .child(title(say("Shown on the map")))
            .child(two(self.switch("s-names", say("Name"), s.names, cx, |s| s.names = !s.names), Some(self.switch("s-sizes", say("Size"), s.sizes, cx, |s| s.sizes = !s.sizes))))
            .child(two(self.switch("s-shares", say("Share"), s.shares, cx, |s| s.shares = !s.shares), Some(self.switch("s-counts", say("Files"), s.counts, cx, |s| s.counts = !s.counts))))
            .child(two(self.switch("s-full", say("Full path"), s.full_paths, cx, |s| s.full_paths = !s.full_paths), None))
            .child(title(say("Columns")))
            .child(two(self.switch("c-share", say("Share"), s.share, cx, |s| s.share = !s.share), Some(self.switch("c-size", say("Size"), s.size, cx, |s| s.size = !s.size))))
            .child(two(self.switch("c-disk", say("On disk"), s.disk, cx, |s| s.disk = !s.disk), Some(self.switch("c-files", say("Files"), s.files, cx, |s| s.files = !s.files))))
            .child(two(self.switch("c-folders", say("Folders"), s.folders, cx, |s| s.folders = !s.folders), Some(self.switch("c-date", say("Modified"), s.date, cx, |s| s.date = !s.date))))
            .child(title(say("Map")))
            .child(self.switch("s-mark", say("Highlight the largest files"), s.mark, cx, |s| s.mark = !s.mark))
            .child(self.switch("s-motion", say("Animations"), s.motion, cx, |s| s.motion = !s.motion))
            .child(self.step("round", say("Corner roundness"), format!("{:.0}", s.round), cx, |s, d| s.round = (s.round + d).clamp(0., 12.)))
            .child(self.step("gaps", say("Spacing"), format!("{:.0}%", s.gaps * 100.), cx, |s, d| s.gaps = (s.gaps + d * 0.25).clamp(0., 3.)))
            .child(self.step("depth", say("Depth"), s.depth.to_string(), cx, |s, d| s.depth = (s.depth as f32 + d).clamp(1., 40.) as u8))
            .child(title(say("File types"))).child(colors)
            .when_some(self.picking, |d, k| d.child(h_flex().pt(px(8.)).gap(px(5.)).flex_wrap().children(SWATCHES.iter().chain([&COLORS[k as usize]]).enumerate().take(14).map(|(i, c)| {
                div().id(("swatch", i)).size(px(20.)).rounded(px(5.)).bg(look::color(c).unwrap_or_default()).when(s.colors[k as usize] == **c, |d| d.border_2().border_color(l.ink)).on_click(cx.listener(move |v, _, _, cx| v.set(|s| s.colors[k as usize] = c.to_string(), cx)))
            }))))
            .child(title(say("Language"))).child(languages)
            .when(!self.admin, |d| d.child(title(say("Context menu")))
                .child(self.switch_row("menu", say("Scan with RustyTree"), self.menu).on_click(cx.listener(|v, _, _, cx| v.change_menu(cx)))))
            .child(h_flex().pt(px(8.)).flex_wrap().justify_between()
                .child(self.button("defaults", Some(I::RotateCcw), say("Reset to defaults"), true).on_click(cx.listener(|v, _, _, cx| v.set(|s| s.choose_as(Settings::default()), cx))))
                .child(self.button("undo", Some(I::Undo2), say("Undo"), !self.before.is_empty())
                    .tooltip(Self::tip(format!("{} (Ctrl+Z)", say("Undo")))).on_click(cx.listener(|v, _, _, cx| v.undo(cx)))))
            .child(div().pt(px(10.)).text_color(l.ink3).text_size(self.px(12.)).child(concat!("RustyTree ", env!("CARGO_PKG_VERSION"))));
        // (the bar says that there is more below)
        self.panel().id("options").relative().w(self.px(420.)).max_h(relative(0.94))
            .child(v_flex().id("options-rows").min_h_0().overflow_y_scroll().track_scroll(&self.options_at).child(all))
            .child(Scrollbar::vertical("options-bar", &self.options_at, ScrollbarMode::Always))
    }

    fn menu(&self, node: NodeId, alone: bool, in_map: bool, cx: &Context<Self>) -> Div {
        let l = &self.look;
        let Some(tree) = self.tree.clone() else { return div() };
        let dir = tree.is_dir(node);
        let path = tree.path(node);
        let line = |id: &'static str, icon: I, name: SharedString| h_flex().id(id).w_full().h(self.px(32.)).px(px(10.)).gap(px(10.)).rounded(px(6.)).whitespace_nowrap().hover(|s| s.bg(l.hover)).child(Icon::new(icon).size(self.px(16.)).text_color(l.ink2)).child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().child(name));
        let (p1, p2) = (path.clone(), path);
        // (a list that was cut is not called whole)
        let listed = self.model.largest.len();
        let copy_all = if listed < model::LARGEST { say("Copy the whole list").to_string() } else { say("Copy the {n} shown").replace("{n}", &text::count(listed as u64)) };
        self.panel().p(px(5.)).w(self.px(270.))
            .when(in_map, |d| d.child(line("m-tree", I::ListTree, say("Show in the tree").into()).on_click(cx.listener(move |v, _, _, cx| {
                v.over = None;
                v.reveal(node, alone, cx);
            }))))
            .when(dir && node != self.view, |d| d.child(line("m-only", I::ScanEye, say("Show only this folder").into()).on_click(cx.listener(move |v, _, _, cx| v.enter(node, cx)))))
            .when(!self.admin, |d| d.child(line("m-look", I::Eye, say("Preview (Space)").into()).on_click(cx.listener(|v, _, _, cx| {
                v.over = None;
                v.look_inside(cx);
            }))))
            .when(!self.admin, |d| d.child(line("m-open", I::FolderOpen, say("Show in folder").into()).on_click(cx.listener(move |v, _, _, cx| {
                v.over = None;
                let p = p1.clone();
                cx.background_spawn(async move { win::show(&p, dir) }).detach();
                cx.notify();
            }))))
            .child(line("m-copy", I::Copy, say("Copy path").into()).on_click(cx.listener(move |v, _, _, cx| {
                v.over = None;
                cx.write_to_clipboard(ClipboardItem::new_string(p2.to_string_lossy().into_owned()));
                cx.notify();
            })))
            .when(self.tab == Tab::Largest && in_map, |d| d.child(line("m-list", I::Copy, copy_all.into()).on_click(cx.listener(|v, _, _, cx| {
                v.over = None;
                if let Some(t) = &v.tree {
                    cx.write_to_clipboard(ClipboardItem::new_string(as_table(t, &v.model)));
                }
                cx.notify();
            }))))
            .when(self.can_delete(node), |d| d.child(div().my(px(4.)).h(px(1.)).bg(l.divider)).child(line("m-del", I::Trash, say("Move to the Recycle Bin").into()).on_click(cx.listener(move |v, _, _, cx| v.ask_delete(node, alone, cx)))))
    }

    fn question(&self, title: String, body: String, buttons: Vec<Stateful<Div>>) -> Div {
        let l = &self.look;
        self.panel().w(self.px(460.)).p(px(20.)).gap(px(10.)).child(div().text_size(self.px(16.)).font_weight(FontWeight::SEMIBOLD).child(title))
            .child(div().text_color(l.ink2).child(body)).child(h_flex().pt(px(8.)).gap(px(8.)).flex_wrap().justify_end().children(buttons))
    }

    fn close(&self, id: &'static str, name: &'static str, cx: &Context<Self>) -> Stateful<Div> {
        self.button(id, None, name, true).h(self.px(32.)).border_1().border_color(self.look.border).on_click(cx.listener(|v, _, _, cx| v.close_over(cx)))
    }

    fn overlay(&self, window: &Window, cx: &Context<Self>) -> Option<Div> {
        let over = self.over.clone()?;
        let whole = div().absolute().inset_0().occlude().on_mouse_down(MouseButton::Left, cx.listener(|v, _, _, cx| v.close_over(cx)));
        let shade = |d: Div| d.bg(gpui::hsla(0., 0., 0., 0.45)).flex().items_center().justify_center();
        // (a press on the panel is not one beside it)
        let held = |d: Div| d.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let below = px(rf_ui_bar() + 44. * self.look.text);
        Some(match over {
            Over::Drives => whole.child(held(at_start(div().absolute(), px(76.)).top(below)).child(self.panel().w(self.px(440.)).child(self.places(cx)))),
            // (it begins under the bar: the field can be written in while the list is open)
            Over::Filters => div().absolute().left_0().right_0().bottom_0().top(below).occlude().on_mouse_down(MouseButton::Left, cx.listener(|v, _, _, cx| v.close_over(cx)))
                .child(held(div().absolute().left(self.field_at.origin.x.min(window.viewport_size().width - self.px(312.)).max(px(4.))).top(px(0.))).child(self.filters(cx))),
            Over::Settings => whole.child(held(at_end(div().absolute(), px(12.)).top(below).bottom(px(12.))).child(self.options(cx))),
            Over::Menu { node, alone, at, in_map } => {
                let size = window.viewport_size();
                let x = at.x.min(size.width - self.px(282.)).max(px(4.));
                let y = at.y.min(size.height - self.px(232.)).max(px(4.));
                whole.child(held(div().absolute().left(x).top(y)).child(self.menu(node, alone, in_map, cx)))
            }
            Over::Check(n, alone) => {
                let name = self.model.path(self.tree.as_ref()?, n, alone).display().to_string();
                shade(whole).child(held(div()).child(self.question(say("Checking the Recycle Bin…").into(), name, vec![self.close("c-no", say("Cancel"), cx)])))
            }
            Over::Delete(n, c, again) => {
                let name = self.tree.as_ref()?.name(n).into_owned();
                // (as it lies there now, not as it was scanned)
                let what = format!("{}\n{}{}", c.path.display(), text::size(c.size), if c.dir { format!(" · {}", text::files(c.files)) } else { String::new() });
                let after = say("It can be put back from there. The space is free only once the bin is emptied.");
                let title = say("Move {items} to the Recycle Bin?").replace("{items}", &format!("“{name}”"));
                shade(whole).child(held(div()).child(self.question(title, format!("{what}{}\n\n{after}", if again { format!("\n{}", say("Changed since it was planned")) } else { String::new() }), vec![
                    self.close("d-no", say("Cancel"), cx),
                    self.strong_button("d-yes", say("Move to the Recycle Bin")).on_click(cx.listener(move |v, e: &ClickEvent, _, cx| {
                        // (the second click of a double one was meant for what lay here before)
                        if e.click_count() == 1 {
                            v.delete(n, &c, cx);
                        }
                    })),
                ])))
            }
            Over::DeleteNumbered(g) => {
                let n = g.files.len() as u64;
                let stay = if g.hidden > 0 { format!("\n{}", say("The filter hides more of them ({items}): those stay.").replace("{items}", &text::files(g.hidden))) } else { String::new() };
                let what = format!("{}\n{}\n{} · {}{stay}", g.name.replace(char::is_control, " "), g.folder.display(), text::files(n), text::size(g.size));
                let after = say("It can be put back from there. The space is free only once the bin is emptied.");
                let title = say("Move {items} to the Recycle Bin?").replace("{items}", &text::files(n));
                shade(whole).child(held(div()).child(self.question(title, format!("{what}\n\n{after}"), vec![
                    self.close("dn-no", say("Cancel"), cx),
                    self.strong_button("dn-yes", say("Move to the Recycle Bin")).on_click(cx.listener(move |v, e: &ClickEvent, _, cx| {
                        if e.click_count() == 1 {
                            v.delete_numbered(&g, cx);
                        }
                    })),
                ])))
            }
            Over::Hidden(n, files, size) => {
                let name = self.tree.as_ref()?.name(n).into_owned().replace(char::is_control, " ");
                let what = say("“{name}” also holds {items} ({size}) that the filter hides. They would go with it. Show everything first, then delete.")
                    .replace("{items}", &text::files(files)).replace("{size}", &text::size(size)).replace("{name}", &name);
                shade(whole).child(held(div()).child(self.question(say("This folder holds more than you see").into(), what, vec![
                    self.close("h-no", say("Cancel"), cx),
                    self.strong_button("h-all", say("Show everything")).on_click(cx.listener(|v, _, window, cx| {
                        v.over = None;
                        v.show_everything(window, cx);
                    })),
                ])))
            }
            Over::CheckOlder => shade(whole).child(held(div()).child(self.question(say("Checking the Recycle Bin…").into(), String::new(), vec![self.close("co-no", say("Cancel"), cx)]))),
            Over::DeleteOlder(g) => {
                let (files, size) = g.files.iter().fold((0, 0), |a, (_, c)| (a.0 + if c.dir { c.files } else { 1 }, a.1 + c.size));
                let what = format!("{} · {} · {}", text::versions(g.versions), text::files(files), text::size(size));
                // (what the list warned of is said once more here)
                let mut doubts: Vec<String> = g.doubts.iter().take(4).map(|d| d.replace(char::is_control, " ")).collect();
                if g.doubts.len() > 4 {
                    doubts.push("…".into());
                }
                let doubts = if doubts.is_empty() { String::new() } else { format!("\n\n{}", doubts.join("\n")) };
                let after = say("It can be put back from there. The space is free only once the bin is emptied.");
                shade(whole).child(held(div()).child(self.question(say("Move the older versions to the Recycle Bin?").into(), format!("{what}{doubts}\n\n{after}"), vec![
                    self.close("do-no", say("Cancel"), cx),
                    self.strong_button("do-yes", say("Move to the Recycle Bin")).on_click(cx.listener(move |v, e: &ClickEvent, _, cx| {
                        if e.click_count() == 1 {
                            let stay = g.stay.clone();
                            v.send_off(g.files.clone(), move |list, m| copies::move_older(list, &stay, m), cx);
                        }
                    })),
                ])))
            }
            Over::DeleteCopies(n, frees) => {
                let what = say("{items} ({size}) will be moved to the Recycle Bin. One copy of each file stays where it is.").replace("{items}", &text::files(n)).replace("{size}", &text::size(frees));
                let how = say("Right before each move it is checked that the file and a copy that stays are unchanged.");
                let after = say("It can be put back from there. The space is free only once the bin is emptied.");
                shade(whole).child(held(div()).child(self.question(say("Move the copies to the Recycle Bin?").into(), format!("{what}\n\n{how}\n\n{after}"), vec![
                    self.close("dc-no", say("Cancel"), cx),
                    self.strong_button("dc-yes", say("Move to the Recycle Bin")).on_click(cx.listener(|v, e: &ClickEvent, _, cx| {
                        if e.click_count() == 1 {
                            v.move_copies(cx);
                        }
                    })),
                ])))
            }
            Over::First => shade(whole).child(held(div()).child(self.question(
                say("Add RustyTree to the menu of folders?").into(),
                format!("{}\n\n{}", say("A right click on a folder or a drive in Explorer then offers “{name}”. In Windows 11: Shift + right click.").replace("{name}", say("Scan with RustyTree")), say("You can change this in the settings at any time.")),
                vec![
                    self.close("f-no", say("Not now"), cx),
                    self.strong_button("f-yes", say("Yes, turn it on")).on_click(cx.listener(|v, _, _, cx| {
                        v.close_over(cx);
                        v.do_menu(cx, |label| win::answer_menu(true, label));
                    })),
                ]))),
            Over::Problem(p) => shade(whole).child(held(div()).child(self.question("RustyTree".into(), p.to_string(), vec![self.close("p-ok", "OK", cx)]))),
        })
    }
}

/// The list as a table for a spreadsheet or a letter: the path, the size in bytes and the day.
fn as_table(t: &Tree, m: &Model) -> String {
    m.largest.iter().map(|&(n, size)| format!("{}\t{size}\t{}\r\n", m.path(t, n, false).to_string_lossy().replace(char::is_control, " "), text::date(m.totals.seen(t, n).mtime))).collect()
}

fn rf_ui_bar() -> f32 {
    f32::from(rf_ui::tokens::caption::HEIGHT)
}

/// A panel's ground when the look's card lets something through.
fn opaque(l: &Look) -> Hsla {
    Look::plain(l.dark).card.blend(l.card)
}

fn kind_name(k: Kind) -> SharedString {
    let name = match k {
        Kind::Media => return format!("{} / {}", say("Videos"), say("Music")).into(),
        Kind::Image => say("Pictures"),
        Kind::Archive => say("Archives"),
        Kind::Document => say("Documents"),
        Kind::Code => say("Code"),
        Kind::Program => say("Programs"),
        Kind::Other => say("Other files"),
    };
    name.into()
}

trait DriveOf {
    fn components_drive(&self) -> Option<String>;
}
impl DriveOf for Path {
    /// `C:` of `C:\\x`.
    fn components_drive(&self) -> Option<String> {
        match self.components().next()? {
            std::path::Component::Prefix(p) => Some(p.as_os_str().to_string_lossy().into_owned()),
            _ => None,
        }
    }
}

impl Render for View {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let l = self.look.clone();
        self.age.paint();
        self.preview_follows();
        self.wide = f32::from(window.viewport_size().width);
        // (the language can change)
        let name = say("Filter");
        if self.named != name {
            self.named = name;
            self.field.update(cx, |f, cx| f.set_placeholder(name, window, cx));
        }
        // (frames follow one another only while the tiles are on their way)
        match &self.flow {
            Some(f) if f.at(std::time::Instant::now()).is_some() => window.request_animation_frame(),
            _ => self.flow = None,
        }
        let title = TitleBar {
            surface: Surface::Window { background: gpui::transparent_black(), text: l.ink, hover: l.hover, pressed: l.pressed },
            labels: Labels { minimize: say("Minimize"), maximize: say("Maximize"), restore: say("Restore"), close: say("Close") },
            height: rf_ui::tokens::caption::HEIGHT,
            content: h_flex().gap(px(9.)).child(mark(window.scale_factor())).child(div().text_color(l.ink2).child("RustyTree")).into_any_element(),
        };
        let mut all = v_flex().size_full().relative().bg(l.window).text_color(l.ink).text_size(self.px(13.)).line_height(relative(1.35))
            .track_focus(&self.focus).on_key_down(cx.listener(|v, e: &KeyDownEvent, window, cx| v.key(e, window, cx)))
            .on_mouse_down(MouseButton::Navigate(NavigationDirection::Back), cx.listener(|v, _, _, cx| v.back(cx)))
            .child(title);
        let failed = matches!(&self.outcome, Some(Err(_)));
        if self.tree.is_none() || failed {
            let problem = if let Some(Err(e)) = &self.outcome { Some(e.clone()) } else { None };
            all = all.child(div().flex_1().min_h_0().flex().items_center().justify_center().child(v_flex().w(self.px(480.)).gap(px(14.))
                .when_some(problem, |d, e| d.child(div().text_color(l.danger).child(format!("{}: {e}", self.root.as_deref().unwrap_or(Path::new("")).display()))))
                .child(div().rounded(px(10.)).bg(l.content).border_1().border_color(l.border).child(self.places(cx)))));
            return all.children(self.overlay(window, cx));
        }
        let wide = f32::from(window.viewport_size().width);
        let split = self.settings.split;
        let tree = div().w(relative(split)).h_full().flex_shrink_0().min_w_0().child(self.tree(wide * split, cx));
        let right = div().flex_1().min_w_0().h_full().child(self.right(window, cx));
        let edge = div().id("split").w(px(5.)).h_full().flex_shrink_0().cursor_col_resize().hover(|s| s.bg(l.accent.opacity(0.5))).child(div().w(px(1.)).h_full().bg(l.divider))
            .on_drag(SplitDrag, |_, _, _, cx| cx.new(|_| Nothing));
        let body = h_flex().flex_1().min_h_0().items_stretch()
            .on_drag_move(cx.listener(|v, e: &DragMoveEvent<SplitDrag>, _, cx| {
                let at = f32::from(e.event.position.x - e.bounds.left()) / f32::from(e.bounds.size.width).max(1.);
                v.settings.split = (if v.settings.tree_right != gpui::layout_rtl() { 1. - at } else { at }).clamp(0.2, 0.8);
                cx.notify();
            }))
            .on_drop(cx.listener(|v, _: &SplitDrag, _, cx| v.save(cx)));
        let body = if self.settings.tree_right { body.child(right).child(edge).child(tree) } else { body.child(tree).child(edge).child(right) };
        all.child(self.top(cx)).child(self.progress()).child(body).child(self.foot(cx)).children(self.overlay(window, cx))
    }
}

/// The program's sign, in the size the screen shows it in: one made smaller by the graphics card would be a blur.
fn mark(scale: f32) -> gpui::Img {
    static SIZES: std::sync::LazyLock<[(f32, Arc<gpui::Image>); 5]> = std::sync::LazyLock::new(|| {
        let png = |b: &[u8]| Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::PNG, b.to_vec()));
        [(16., png(include_bytes!("../assets/mark-16.png"))), (20., png(include_bytes!("../assets/mark-20.png"))), (24., png(include_bytes!("../assets/mark-24.png"))),
            (32., png(include_bytes!("../assets/mark-32.png"))), (48., png(include_bytes!("../assets/mark-48.png")))]
    });
    let fits = SIZES.iter().find(|s| s.0 >= 16. * scale - 0.5).unwrap_or(&SIZES[4]);
    gpui::img(fits.1.clone()).size(px(16.))
}
