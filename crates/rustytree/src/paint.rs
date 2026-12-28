//! Drawing the map: some thousand rectangles and the names that fit, straight into the window (an element for each would be slow).

use std::collections::HashMap;
use std::rc::Rc;

use gpui::{App, Bounds, BorderStyle, Font, FontWeight, Hsla, Pixels, Rgba, ShapedLine, SharedString, TextAlign, TextRun, Window, hsla, point, px, quad, size};
use rustytree_scan::map::{Rect, Tile, What};
use rustytree_scan::{NodeId, Tree, stats};

use crate::flow::Flow;
use crate::look::Look;
use crate::model::{Model, strength};
use crate::settings::{Paint, Settings};
use crate::text;

/// Small to large, for [`Paint::Size`].
pub const HEAT: [u32; 5] = [0x1F6644, 0x4C8A3C, 0xA8982F, 0xD8762B, 0xE23131];

/// A file that takes this many percent of the whole scan, or more, stands out by a frame.
pub const FRAMED: u64 = 1;

/// Whether a tile has that frame. (One too small for it has none.)
pub fn is_framed(t: &Tile, tree: &Tree, m: &Model, s: &Settings) -> bool {
    s.mark && t.what == What::Leaf && t.rect.w > 12. && t.rect.h > 12. && !tree.is_dir(t.node) && m.totals.seen(tree, t.node).size >= (m.root.size / 100 * FRAMED).max(1)
}

/// How far the sheets of a stack stand out.
const STACK: f32 = 8.;

/// Whether a tile is drawn as a stack: numbered files, with room for it.
fn is_stack(t: &Tile, m: &Model) -> bool {
    t.what == What::Leaf && t.rect.w > 30. && t.rect.h > 30. && m.totals.pile(t.node).is_some()
}

/// The line around a tile of colour `c`, and how wide. On the light ground black lines look heavy: there a fine one, a little darker than the
/// tile, is the frame, and all others are lighter than their tile.
fn edge(look: &Look, t: &Tile, c: Hsla, framed: bool, hair: f32) -> (f32, Hsla) {
    let (black, white) = (hsla(0., 0., 0., 1.), hsla(0., 0., 1., 1.));
    match () {
        _ if framed && look.dark => (2., white.opacity(0.85)),
        _ if framed => (1., mix(c, black, 0.22)),
        _ if t.rect.w < 9. || t.rect.h < 9. => (0., c),
        _ if look.dark => (hair, mix(c, white, 0.17)),
        _ if matches!(t.what, What::Folder { .. }) => (hair, mix(c, black, 0.1)),
        _ => (hair, mix(c, white, 0.25)),
    }
}

/// The square that stands for a framed tile in the legend: how wide its line is, the line, and what is in it.
pub fn framed_square(look: &Look) -> (f32, Hsla, Hsla) {
    let inside = mix(ground(look), hsla(0., 0., 0., 1.), 0.2);
    if look.dark { (2., hsla(0., 0., 1., 0.85), hsla(0., 0., 0., 0.)) } else { (1., mix(inside, hsla(0., 0., 0., 1.), 0.5), inside) }
}

/// `a` with `t` of `b` in it.
pub fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let (a, b) = (Rgba::from(a), Rgba::from(b));
    let m = |x: f32, y: f32| x + (y - x) * t;
    Rgba { r: m(a.r, b.r), g: m(a.g, b.g), b: m(a.b, b.b), a: 1. }.into()
}

pub fn heat(t: f32) -> Hsla {
    let at = t.clamp(0., 1.) * 4.;
    let i = (at as usize).min(3);
    mix(gpui::rgb(HEAT[i]).into(), gpui::rgb(HEAT[i + 1]).into(), at - i as f32)
}

/// The same on the ground of the look: a little lighter on the light one.
pub fn heat_on(look: &Look, t: f32) -> Hsla {
    if look.dark { heat(t) } else { mix(heat(t), hsla(0., 0., 1., 1.), 0.08) }
}

pub fn level(look: &Look, depth: u8) -> Hsla {
    mix(ground(look), look.accent, [0.10, 0.17, 0.25, 0.34, 0.44, 0.55, 0.67, 0.80, 0.92][depth.min(8) as usize])
}

/// In a map that shows where something is: `Some(true)` stands out, `Some(false)` less, and the rest is grey.
pub fn shade(look: &Look, mark: Option<bool>) -> Hsla {
    match mark {
        Some(true) => mix(ground(look), look.accent, 0.9),
        Some(false) => mix(ground(look), look.accent, 0.4),
        None => mix(ground(look), hsla(0., 0., if look.dark { 1. } else { 0. }, 1.), 0.13),
    }
}

/// What the tiles lie on, never see-through: the text on them is chosen by their colour.
fn ground(look: &Look) -> Hsla {
    gpui::rgb(if look.dark { 0x171717 } else { 0xF4F4F4 }).into()
}

/// White on all it can be read on, so that the tiles of one type do not mix black and white; else black.
pub fn ink(c: Hsla) -> Hsla {
    let l = |v: f32| if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    let c = Rgba::from(c);
    if 0.2126 * l(c.r) + 0.7152 * l(c.g) + 0.0722 * l(c.b) > 0.3 { hsla(0., 0., 0., 0.88) } else { hsla(0., 0., 1., 0.95) }
}

pub struct Map {
    pub model: Rc<Model>,
    pub tree: std::sync::Arc<Tree>,
    pub settings: Settings,
    pub look: Look,
    pub font: Font,
    pub flow: Option<Rc<Flow>>,
    /// With these the map only shows where they are: `true` stands out, `false` less, and the rest is grey.
    pub shades: Option<Rc<HashMap<NodeId, bool>>>,
}

struct Pen<'a> {
    font: &'a Font,
    size: Pixels,
}

impl Pen<'_> {
    fn line(&self, s: SharedString, bold: bool, color: Hsla, window: &Window) -> ShapedLine {
        let font = Font { weight: if bold { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }, ..self.font.clone() };
        let run = TextRun { len: s.len(), font, color, background_color: None, underline: None, strikethrough: None };
        window.text_system().shape_line(s, self.size, &[run], None)
    }

    /// The text, cut with an ellipsis when it is wider than `room`; `None` when not even two letters fit.
    fn fit(&self, s: &str, bold: bool, color: Hsla, room: f32, window: &Window) -> Option<ShapedLine> {
        // (a name can hold a line break or an endless run of letters: neither may reach the shaper)
        let s: String = s.chars().take(200).map(|c| if c.is_control() { ' ' } else { c }).collect();
        let whole = self.line(s.clone().into(), bold, color, window);
        if f32::from(whole.width) <= room {
            return Some(whole);
        }
        let dots = f32::from(self.line("…".into(), bold, color, window).width);
        let mut end = whole.closest_index_for_x(px((room - dots).max(0.))).min(s.len());
        loop {
            while !s.is_char_boundary(end) {
                end -= 1;
            }
            if s[..end].chars().count() < 2 {
                return None;
            }
            let cut = self.line(format!("{}…", s[..end].trim_end()).into(), bold, color, window);
            if f32::from(cut.width) <= room {
                return Some(cut);
            }
            end -= 1;
        }
    }
}

pub fn bounds(origin: gpui::Point<Pixels>, r: &Rect) -> Bounds<Pixels> {
    Bounds::new(point(origin.x + px(r.x), origin.y + px(r.y)), size(px(r.w), px(r.h)))
}

impl Map {
    fn color(&self, t: &Tile, largest: u64) -> Hsla {
        let (look, s) = (&self.look, &self.settings);
        let white = hsla(0., 0., if look.dark { 1. } else { 0. }, 1.);
        if let Some(shades) = self.shades.as_ref().filter(|_| !matches!(t.what, What::Folder { .. })) {
            // (or it lies in a folder that is one of them)
            let found = std::iter::successors(Some(t.node), |&n| self.tree.parent(n)).find_map(|n| shades.get(&n));
            return shade(look, found.copied());
        }
        match t.what {
            What::Rest { .. } if s.paint == Paint::Size => mix(ground(look), heat(0.), 0.6),
            What::Rest { .. } => mix(ground(look), white, 0.14),
            _ if s.paint == Paint::Level => level(look, t.depth),
            What::Folder { .. } if !look.dark => mix(ground(look), white, 0.035 + 0.012 * t.depth.min(6) as f32),
            What::Folder { .. } => mix(ground(look), white, 0.05 + 0.022 * t.depth.min(6) as f32),
            What::Leaf => {
                // (a folder too small to open is as strong as the largest file in it)
                let by = strength(self.model.totals.pile(t.node).map_or_else(|| self.tree.total(t.node, &self.model.totals).largest, |p| p.total.size), largest);
                match s.paint {
                    Paint::Size => heat_on(look, by.powf(1.7)),
                    _ => mix(ground(look), s.color(self.kind(t.node)), match () { _ if !s.mark => 0.9, _ if look.dark => 0.5 + 0.5 * by, _ => 0.62 + 0.33 * by }),
                }
            }
        }
    }

    fn kind(&self, node: u32) -> rustytree_scan::Kind {
        if self.tree.is_dir(node) { stats::main_kind(&self.tree, &self.model.totals, node) } else { self.tree.kind(node) }
    }

    pub fn paint(&self, area: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let (s, m) = (&self.settings, &*self.model);
        let begun = std::time::Instant::now();
        // (on the way each tile is drawn between its old place and its new one)
        let way = self.flow.as_deref().and_then(|f| f.at(begun).map(|at| (f, at)));
        let place = |i: usize, t: &Tile| way.map_or((t.rect, 1.), |(f, at)| f.tile(i, t, at));
        let drawn = |i: usize| way.is_none_or(|(f, _)| f.draws(i));
        // (the tiles' edges are on whole pixels from here on)
        let area = Bounds::new(window.pixel_snap_point(area.origin), area.size);
        let hair = 1. / window.scale_factor();
        let largest = m.root.largest;
        let pen = Pen { font: &self.font, size: px(12. * self.look.text) };
        let high = 16. * self.look.text;
        let line = px(high);
        // every rectangle first, then every text: the renderer draws each kind in one go
        let mut colors = Vec::with_capacity(m.tiles.len());
        {
            let gone = |above: bool, window: &mut Window| {
                let Some((f, at)) = way.filter(|(f, _)| f.gone_above() == above) else { return };
                let largest = f.largest();
                for (t, seen) in f.gone(at) {
                    let r = &t.rect;
                    // (a map that grows is mostly outside)
                    if seen <= 0. || r.x + r.w <= 0. || r.y + r.h <= 0. || r.x >= f32::from(area.size.width) || r.y >= f32::from(area.size.height) {
                        continue;
                    }
                    let round = s.round.min(r.w * 0.13).min(r.h * 0.13);
                    let c = self.color(&t, largest.unwrap_or(m.root.largest));
                    let (edge, line) = if largest.is_some() { edge(&self.look, &t, c, is_framed(&t, &self.tree, m, s), hair) } else { (0., c) };
                    window.paint_quad(quad(bounds(area.origin, r), px(round), c.opacity(seen), px(edge), line.opacity(seen), BorderStyle::Solid));
                }
            };
            gone(false, window);
            for (i, t) in m.tiles.iter().enumerate() {
                let c = self.color(t, largest);
                colors.push(c);
                if !drawn(i) {
                    continue;
                }
                let (rect, seen) = place(i, t);
                let round = s.round.min(rect.w * 0.13).min(rect.h * 0.13);
                // (a fine edge on every tile that has room for one; on the smallest it would be a net over the map)
                let (edge, line) = edge(&self.look, t, c, is_framed(t, &self.tree, m, s), hair);
                // (the sheets below are darker on the dark ground, and lighter on the light one)
                let (away, behind, between, lines) = if self.look.dark {
                    (hsla(0., 0., 0., 1.), 0.35, 0.18, mix(c, hsla(0., 0., 1., 1.), 0.45))
                } else {
                    (hsla(0., 0., 1., 1.), 0.45, 0.25, mix(line, c, 0.35))
                };
                let back = if is_stack(t, m) { mix(c, away, behind) } else { c };
                window.paint_quad(quad(bounds(area.origin, &rect), px(round), back.opacity(seen), px(edge), line.opacity(seen), BorderStyle::Solid));
                if is_stack(t, m) {
                    // (sheets over one another, the front one with the words on it)
                    let from = if edge > hair { edge } else { 0. };
                    for (out, shade) in [(STACK / 2., between), (STACK, 0.)] {
                        let sheet = Rect::new(rect.x + from, rect.y + from, rect.w - 2. * from - out, rect.h - 2. * from - out);
                        window.paint_quad(quad(bounds(area.origin, &sheet), px(round), mix(c, away, shade).opacity(seen), px(hair), lines.opacity(seen), BorderStyle::Solid));
                    }
                }
            }
            gone(true, window);
        }
        let words = way.map_or(1., |(f, at)| f.words(at));
        for (i, (t, c)) in m.tiles.iter().zip(colors).enumerate() {
            if !drawn(i) || words <= 0. {
                continue;
            }
            // (the words are those of the new place, so that they are cut once and not in every frame; they are there once they fit)
            let r = &t.rect;
            let (now, seen) = place(i, t);
            let ink = ink(c).opacity(seen * words);
            let at = |dx: f32, dy: f32| point(area.origin.x + px(now.x + dx), area.origin.y + px(now.y + dy));
            let mut put = |l: ShapedLine, dx: f32, dy: f32, window: &mut Window| {
                if way.is_none() || dx + f32::from(l.width) <= now.w && dy + high <= now.h {
                    let _ = l.paint(at(dx, dy), line, TextAlign::Left, None, window, cx);
                }
            };
            let (total, pile) = (m.totals.seen(&self.tree, t.node), m.totals.pile(t.node));
            let of = self.tree.parent(t.node).map_or(m.shown, |p| self.tree.total(p, &m.totals));
            let folder = matches!(t.what, What::Folder { .. });
            if let What::Rest { entries } = t.what {
                if r.w > 90. && r.h > high + 6. && let Some(l) = pen.fit(&format!("+ {}", text::count(entries as u64)), false, ink.opacity(0.75), r.w - 12., window) {
                    put(l, 6., 3., window);
                }
                continue;
            }
            let roomy = match t.what {
                What::Folder { header } => header,
                _ => r.w > 46. && r.h > high + 3.,
            };
            if !roomy {
                continue;
            }
            // the figures, the last ones dropped until they fit beside the name
            let mut parts = Vec::new();
            // (a tile as large as its number of files says that number, not a size that does not fit what is seen)
            let many = pile.is_some() || self.tree.is_dir(t.node);
            let counted = s.by == crate::settings::By::Files && many;
            if s.sizes {
                parts.push(match s.by {
                    _ if counted => text::files(total.files as u64),
                    crate::settings::By::OnDisk => text::size(total.alloc),
                    _ => text::size(total.size),
                });
            }
            if s.shares {
                parts.push(text::percent(s.by.metric().of(&total), s.by.metric().of(&of)));
            }
            if (s.counts && many || pile.is_some()) && !(counted && s.sizes) {
                parts.push(text::files(total.files as u64));
            }
            let room = r.w - if folder { 14. } else { 12. } - if is_stack(t, m) { STACK } else { 0. };
            let mut figures = None;
            while !parts.is_empty() {
                let l = pen.line(parts.join(" · ").into(), false, ink.opacity(if folder { 0.68 } else { 0.95 }), window);
                if f32::from(l.width) <= room - if folder && s.names { 52. } else { 0. } {
                    figures = Some(l);
                    break;
                }
                parts.pop();
            }
            let name = || if s.full_paths { m.path(&self.tree, t.node, false).to_string_lossy().into_owned() } else { m.name(&self.tree, t.node, false) };
            if folder {
                let y = 2.;
                let taken = figures.as_ref().map_or(0., |f| f32::from(f.width) + 8.);
                let name = if s.names { pen.fit(&name(), true, ink, room - taken, window) } else { None };
                let mut x = 7.;
                if let Some(n) = name {
                    x += f32::from(n.width) + 8.;
                    put(n, 7., y, window);
                }
                if let Some(f) = figures {
                    put(f, x, y, window);
                }
            } else {
                // the size, and the name under it; with room for one, the name
                let two = r.h > 2. * high + 4.;
                let name = if s.names { pen.fit(&name(), false, ink.opacity(if two { 0.8 } else { 0.95 }), room, window) } else { None };
                let mut y = 2.;
                if let Some(f) = figures.filter(|_| two || name.is_none()) {
                    put(f, 6., y, window);
                    y += high;
                }
                if let Some(n) = name {
                    put(n, 6., y, window);
                }
            }
        }
        if let Some((f, _)) = way {
            f.took(begun.elapsed());
        }
        crate::flow::note(begun, m.tiles.len(), way.is_some());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_read_on_every_colour() {
        assert!(ink(gpui::black()).l > 0.5 && ink(gpui::white()).l < 0.5 && ink(heat(0.5)).l < 0.5 && ink(heat(0.)).l > 0.5);
        assert_eq!((crate::look::hex(heat(0.)), crate::look::hex(heat(1.))), ("#1F6644".into(), "#E23131".into()));
        assert_eq!(crate::look::hex(mix(gpui::black(), gpui::white(), 0.5)), "#808080");
    }
}
