//! The treemap: folders inside folders, as deep as there is something to see.
//!
//! The row layout is squarified (Bruls, Huizing, van Wijk), as in rustyfiles' `crates/rf-core/src/treemap.rs` (MIT, (c) 2026 Özer
//! Güzel), without the inner loop over a row: the weights come sorted, so a row's largest and smallest are its ends.
//!
//! A drive has millions of files and a map some thousand visible tiles. A folder's entries are therefore looked at once, those too
//! small to be seen are joined into one tile ([`What::Rest`]) before anything is sorted, and a folder that is drawn as a plain tile is
//! never opened. The number of tiles is bounded by the map's area, not by the drive.

use crate::tree::{Metric, NodeId, Totals, Tree};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    pub fn area(&self) -> f32 {
        self.w * self.h
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }

    /// Smaller by `left`, `top`, `right`, `bottom`, never below nothing.
    fn less(&self, l: f32, t: f32, r: f32, b: f32) -> Rect {
        Rect { x: self.x + l, y: self.y + t, w: (self.w - l - r).max(0.), h: (self.h - t - b).max(0.) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    /// A file, the numbered files it stands for ([`Totals::pile`]), or a folder too small to show what is in it.
    Leaf,
    /// A folder with its contents drawn inside; `header` when there is a strip for its name.
    Folder { header: bool },
    /// The entries of the folder `node` that are too small to be drawn alone.
    Rest { entries: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tile {
    pub node: NodeId,
    pub rect: Rect,
    /// 1 for what lies directly in the folder the map shows.
    pub depth: u8,
    pub what: What,
}

/// Sizes in pixels.
#[derive(Debug, Clone, Copy)]
pub struct Look {
    /// The smallest tile, on a side.
    pub least: f32,
    /// A folder's name strip, and how large the folder must be to have one.
    pub header: f32,
    pub header_from: (f32, f32),
    /// How large a folder must be to show its contents.
    pub open_from: (f32, f32),
    pub deepest: u8,
    /// The space between tiles: 1 is the usual one, 0 none.
    pub gaps: f32,
    /// One pixel of the screen: 0.8 at 125%. All edges lie on whole ones, or some of the lines between tiles would be lost.
    pub pixel: f32,
}

impl Default for Look {
    fn default() -> Self {
        Look { least: 3., header: 20., header_from: (54., 44.), open_from: (34., 24.), deepest: 40, gaps: 1., pixel: 1. }
    }
}

/// The space around a tile: wide between the outer folders, a hair line deep inside.
fn gap(depth: u8) -> f32 {
    match depth {
        0 | 1 => 1.5,
        2 | 3 => 1.,
        _ => 0.5,
    }
}

/// `gap` on both sides of a line, in whole pixels of the screen: what the tile before it gives and what the one after it. All lines of
/// a depth are equally wide, and any gap at all is at least one pixel.
fn apart(gap: f32, pixel: f32) -> (f32, f32) {
    if gap <= 0. {
        return (0., 0.);
    }
    let all = (2. * gap / pixel).round().max(1.);
    let after = (all / 2.).floor();
    ((all - after) * pixel, after * pixel)
}

/// Lays out what is in `folder`. The tiles come outside in: a folder before its contents, so drawing them in order is right, and the
/// last one under a point is the one that is seen there ([`hit`]).
pub fn layout(tree: &Tree, totals: &Totals, folder: NodeId, area: Rect, metric: Metric, look: &Look) -> Vec<Tile> {
    let mut l = Layout { tree, totals, metric, look, tiles: Vec::new(), pool: Vec::new() };
    l.fill(folder, area, 1);
    l.tiles
}

/// All files below `folder` side by side, largest first, whatever folder they are in; those too small to be seen are one tile, last.
pub fn layout_files(tree: &Tree, totals: &Totals, folder: NodeId, area: Rect, metric: Metric, look: &Look) -> Vec<Tile> {
    let whole = tree.weight(folder, totals, metric);
    if whole == 0 || area.area() <= 0. {
        return Vec::new();
    }
    let small = (whole as f64 * (look.least * look.least) as f64 / area.area() as f64).ceil() as u64;
    let (mut items, mut rest, mut few, mut open) = (Vec::new(), 0u64, 0u32, vec![folder]);
    while let Some(f) = open.pop() {
        for id in tree.children(f) {
            // (a folder with less in it than one visible tile has nothing to show: it is counted whole)
            match totals.weight(tree, id, metric) {
                0 => {}
                w if w < small => (rest, few) = (rest + w, few + totals.pile(id).map_or_else(|| tree.total(id, totals), |p| p.total).files),
                _ if tree.is_dir(id) => open.push(id),
                w => items.push((w, id)),
            }
        }
    }
    items.sort_unstable_by(|a, b| b.cmp(a));
    let joined = items.len();
    if few > 0 {
        items.push((rest, folder));
    }
    let mut tiles = Vec::with_capacity(items.len());
    let (before, after) = apart(look.gaps, look.pixel);
    squarify(&items, area, look.pixel, |k, r| {
        let r = r.less(after, after, before, before);
        if r.w >= 1. && r.h >= 1. {
            let what = if k == joined { What::Rest { entries: few } } else { What::Leaf };
            tiles.push(Tile { node: items[k].1, rect: r, depth: depth(tree, items[k].1, folder), what });
        }
    });
    tiles
}

/// How deep an entry lies below `folder`: 1 for what is directly in it, and for the folder's own joined tile.
fn depth(tree: &Tree, id: NodeId, folder: NodeId) -> u8 {
    let (mut n, mut d) = (id, 0u8);
    while n != folder {
        d = d.saturating_add(1);
        match tree.parent(n) {
            Some(p) => n = p,
            None => break,
        }
    }
    d.max(1)
}

/// The tile seen at a point.
pub fn hit(tiles: &[Tile], x: f32, y: f32) -> Option<&Tile> {
    tiles.iter().rev().find(|t| t.rect.contains(x, y))
}

struct Layout<'a> {
    tree: &'a Tree,
    totals: &'a Totals,
    metric: Metric,
    look: &'a Look,
    tiles: Vec<Tile>,
    /// Buffers of folders that are done, for the next ones.
    pool: Vec<Vec<(u64, NodeId)>>,
}

impl Layout<'_> {
    fn fill(&mut self, folder: NodeId, area: Rect, depth: u8) {
        let least = self.look.least;
        let whole = self.tree.weight(folder, self.totals, self.metric);
        if whole == 0 || area.w < least || area.h < least {
            return;
        }
        // what gets less than the smallest tile's area is joined
        let small = (whole as f64 * (least * least) as f64 / area.area() as f64).ceil() as u64;
        let mut items = self.pool.pop().unwrap_or_default();
        items.clear();
        let (mut rest, mut few) = (0u64, 0u32);
        for id in self.tree.children(folder) {
            match self.totals.weight(self.tree, id, self.metric) {
                0 => {}
                w if w < small => (rest, few) = (rest + w, few + 1),
                w => items.push((w, id)),
            }
        }
        items.sort_unstable_by(|a, b| b.cmp(a));
        let joined = items.len();
        if few > 0 {
            // (last, whatever its weight: it is the part nobody looks for)
            items.push((rest, folder));
        }
        let (before, after) = apart(gap(depth) * self.look.gaps, self.look.pixel);
        squarify(&items, area, self.look.pixel, |k, r| {
            let r = r.less(after, after, before, before);
            if r.w < 1. || r.h < 1. {
                return;
            }
            let (_, id) = items[k];
            if k == joined {
                self.tiles.push(Tile { node: folder, rect: r, depth, what: What::Rest { entries: few } });
                return;
            }
            let open = depth < self.look.deepest && r.w >= self.look.open_from.0 && r.h >= self.look.open_from.1 && !self.tree.children(id).is_empty();
            if !open {
                self.tiles.push(Tile { node: id, rect: r, depth, what: What::Leaf });
                return;
            }
            let header = r.w >= self.look.header_from.0 && r.h >= self.look.header_from.1;
            self.tiles.push(Tile { node: id, rect: r, depth, what: What::Folder { header } });
            let side = if depth < 3 { 3. } else { 2. };
            self.fill(id, r.less(side, if header { self.look.header } else { side }, side, side), depth + 1);
        });
        self.pool.push(items);
    }
}

/// Gives every weight (largest first) its rectangle in `area`, areas in proportion, shapes near squares. The rectangles fill the area,
/// with their edges on whole pixels (0: wherever they fall).
fn squarify(items: &[(u64, NodeId)], area: Rect, pixel: f32, mut out: impl FnMut(usize, Rect)) {
    let sum: f64 = items.iter().map(|i| i.0 as f64).sum();
    if sum <= 0. || area.w <= 0. || area.h <= 0. {
        return;
    }
    // (f64: a long row of small tiles must not drift)
    let scale = area.w as f64 * area.h as f64 / sum;
    let (mut x, mut y, mut w, mut h) = (area.x as f64, area.y as f64, area.w as f64, area.h as f64);
    // (one edge is worked out the same way for both tiles at it, so it lands on the same pixel)
    let pixel = pixel as f64;
    let snap = |v: f64| if pixel > 0. { (v / pixel).round() * pixel } else { v };
    let mut i = 0;
    while i < items.len() {
        let side = w.min(h);
        // how far from a square the worst tile of a row is
        let worst = |sum: f64, max: f64, min: f64| (side * side * max / (sum * sum)).max(sum * sum / (side * side * min));
        let max = items[i].0 as f64 * scale;
        let (mut row, mut min, mut j) = (max, max, i + 1);
        while let Some(next) = items.get(j).map(|n| n.0 as f64 * scale) {
            // (the joined small ones come last and may be larger than the row's first)
            let (top, low) = (max.max(next), min.min(next));
            if worst(row + next, top, low) > worst(row, max, min) {
                break;
            }
            (row, min, j) = (row + next, low, j + 1);
        }
        let last = j == items.len();
        let across = w >= h;
        let (long, short) = if across { (h, w) } else { (w, h) };
        let thick = if last { short } else { (row / long).min(short) };
        let mut at = 0.;
        for (k, item) in items[i..j].iter().enumerate() {
            let len = if i + k + 1 == j { (long - at).max(0.) } else { item.0 as f64 * scale / row * long };
            let end = at + len;
            let (l, t, r, b) = if across { (x, y + at, x + thick, y + end) } else { (x + at, y, x + end, y + thick) };
            let (l, t, r, b) = (snap(l), snap(t), snap(r), snap(b));
            out(i + k, Rect::new(l as f32, t as f32, (r - l) as f32, (b - t) as f32));
            at = end;
        }
        if across {
            (x, w) = (x + thick, (w - thick).max(0.));
        } else {
            (y, h) = (y + thick, (h - thick).max(0.));
        }
        i = j;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rects(w: &[u64], a: Rect) -> Vec<Rect> {
        let items: Vec<_> = w.iter().map(|&w| (w, 0)).collect();
        let mut out = vec![Rect::default(); w.len()];
        squarify(&items, a, 0., |k, r| out[k] = r);
        out
    }

    #[test]
    fn the_rectangles_fill_the_area_in_proportion() {
        let many: Vec<u64> = (1..=700).rev().collect();
        for (w, a) in [(&[6, 6, 4, 3, 2, 2, 1][..], Rect::new(0., 0., 600., 400.)), (&[1], Rect::new(5., 5., 50., 80.)), (&many, Rect::new(0., 0., 1000., 600.)),
            (&[9, 5, 1, 40], Rect::new(10., 20., 300., 700.))] {
            let r = rects(w, a);
            let sum: u64 = w.iter().sum();
            for (r, &w) in r.iter().zip(w) {
                let want = a.area() * w as f32 / sum as f32;
                assert!((r.area() - want).abs() <= want * 0.002 + 0.1, "{r:?} should have {want}");
                assert!(r.x >= a.x - 0.01 && r.y >= a.y - 0.01 && r.x + r.w <= a.x + a.w + 0.02 && r.y + r.h <= a.y + a.h + 0.02);
            }
            for (i, p) in r.iter().enumerate() {
                for q in &r[i + 1..] {
                    let (ow, oh) = ((p.x + p.w).min(q.x + q.w) - p.x.max(q.x), (p.y + p.h).min(q.y + q.h) - p.y.max(q.y));
                    assert!(ow <= 0.01 || oh <= 0.01, "{p:?} over {q:?}");
                }
            }
        }
        assert!(rects(&[6, 6, 4, 3, 2, 2, 1], Rect::new(0., 0., 600., 400.)).iter().all(|r| (r.w / r.h).max(r.h / r.w) < 4.));
        assert_eq!(rects(&[1, 2], Rect::new(0., 0., 0., 9.)), [Rect::default(); 2]);
    }
}
