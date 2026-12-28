//! What a filter's text asks of a file.
//!
//! The words are those of rustyfiles' search (its `crates/rf-core/src/{namefilter,entry}.rs`, `crates/rf-win/src/search/matcher.rs` and
//! `crates/rf-app/src/search_kinds.rs`, MIT, (c) 2026 Özer Güzel): a part of the name, or a pattern of the whole name when it holds `*`
//! or `?`; `ext:mp4,mov`, `-ext:zip`, `kind:video`. One thing differs: a word that is only `*.rar` means `ext:rar` here, so that
//! `*.rar *.zip` finds both and `report *.pdf` the PDFs with "report" anywhere in the name; there the whole text is one pattern of the
//! whole name, and `*.rar *.zip` finds nothing. That search has no word for size or date; here they are written as in Windows'
//! Explorer: `size:>1gb`, `size:10mb..1gb`, `date:<2025-12-28`, `date:2025`. A minus before any other word leaves out what has it in its
//! name.
//!
//! A word of the name also takes what lies in a folder of that name: `holidays` shows the folder "Holidays 2024" with all its pictures,
//! `-node_modules` leaves such folders out whole.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use crate::kind;

/// The start of a day, in seconds since 1970, by the clock of the one who types; `None` for a day there is not.
pub type Day<'a> = &'a dyn Fn(i32, u32, u32) -> Option<i64>;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filter {
    name: Word,
    not: Vec<Word>,
    exts: Vec<String>,
    not_exts: Vec<String>,
    /// First and last that pass; every one of them has to hold.
    sizes: Vec<Stretch<u64>>,
    times: Vec<Stretch<i64>>,
    /// Words like `size:big` that say nothing yet, or nothing at all: they ask for nothing, and the window can say so.
    pub odd: Vec<String>,
}

/// A part of a name, or a pattern; folded by [`fold`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Word {
    text: String,
    pattern: bool,
}

impl Word {
    fn new(s: &str) -> Word {
        Word { text: fold(s), pattern: s.contains(['*', '?']) }
    }

    /// `folded` keeps the name's folded form for the next word.
    fn is_in(&self, name: &[u8], folded: &mut Option<String>) -> bool {
        if name.is_ascii() {
            return self.text.is_ascii() && if self.pattern { like(self.text.as_bytes(), name) } else { has(name, self.text.as_bytes()) };
        }
        let name = folded.get_or_insert_with(|| fold(&String::from_utf8_lossy(name)));
        if self.pattern {
            let (p, n): (Vec<char>, Vec<char>) = (self.text.chars().collect(), name.chars().collect());
            like(&p, &n)
        } else {
            name.contains(&self.text)
        }
    }
}

/// Small letters, without what a keyboard may lack: "zdjecia" finds "Zdjęcia", also where the marks are characters of their own.
fn fold(s: &str) -> String {
    if s.is_ascii() {
        return s.to_ascii_lowercase();
    }
    s.chars().flat_map(char::to_lowercase).filter(|c| !matches!(c, '\u{300}'..='\u{36F}' | '\u{200C}'..='\u{200F}')).map(|c| match c {
        'à'..='å' | 'ą' | 'ă' | 'ā' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'ď' | 'đ' => 'd',
        'è'..='ë' | 'ę' | 'ě' | 'ē' | 'ė' => 'e',
        'ğ' => 'g',
        'ì'..='ï' | 'ı' | 'ī' | 'į' => 'i',
        'ł' | 'ľ' | 'ĺ' => 'l',
        'ñ' | 'ń' | 'ň' => 'n',
        'ò'..='ö' | 'ø' | 'ő' => 'o',
        'ř' | 'ŕ' => 'r',
        'ş' | 'ś' | 'š' | 'ș' => 's',
        'ţ' | 'ť' | 'ț' => 't',
        'ù'..='ü' | 'ů' | 'ű' | 'ū' | 'ų' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        // Arabic as people type it, and the Persian keyboard's yeh and kaf
        '\u{0623}' | '\u{0625}' | '\u{0622}' | '\u{0671}' => '\u{0627}',
        '\u{0624}' => '\u{0648}',
        '\u{0629}' => '\u{0647}',
        '\u{0649}' | '\u{0626}' | '\u{06CC}' => '\u{064A}',
        '\u{06A9}' => '\u{0643}',
        '\u{0660}'..='\u{0669}' => char::from(b'0' + (c as u32 - 0x0660) as u8),
        '\u{06F0}'..='\u{06F9}' => char::from(b'0' + (c as u32 - 0x06F0) as u8),
        c => c,
    }).collect()
}

/// Is `part`, in small letters, somewhere in `name`?
fn has(name: &[u8], part: &[u8]) -> bool {
    let Some((&first, rest)) = part.split_first() else { return true };
    let Some(last) = name.len().checked_sub(part.len()) else { return false };
    let upper = first.to_ascii_uppercase();
    (0..=last).any(|i| (name[i] == first || name[i] == upper) && name[i + 1..i + 1 + rest.len()].eq_ignore_ascii_case(rest))
}

/// One character of a pattern or a name.
trait Mark: Copy + PartialEq {
    fn low(self) -> Self;
    fn is(self, c: u8) -> bool;
}

impl Mark for u8 {
    fn low(self) -> u8 {
        self.to_ascii_lowercase()
    }
    fn is(self, c: u8) -> bool {
        self == c
    }
}

impl Mark for char {
    fn low(self) -> char {
        self
    }
    fn is(self, c: u8) -> bool {
        self == c as char
    }
}

/// Is the whole of `n` like the pattern `p`? `*` is any run, also none; `?` is one character.
fn like<T: Mark>(p: &[T], n: &[T]) -> bool {
    let (mut pi, mut ni, mut star) = (0, 0, None);
    while ni < n.len() {
        if pi < p.len() && p[pi].is(b'*') {
            star = Some((pi, ni));
            pi += 1;
        } else if pi < p.len() && (p[pi].is(b'?') || p[pi] == n[ni].low()) {
            (pi, ni) = (pi + 1, ni + 1);
        } else if let Some((s, from)) = star {
            star = Some((s, from + 1));
            (pi, ni) = (s + 1, from + 1);
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|c| c.is(b'*'))
}

/// "kind" in the languages rustyfiles' search knows it in.
const KINDS: [&str; 14] = ["kind", "type", "tür", "tur", "art", "typ", "tipo", "clase", "genre", "soort", "rodzaj", "вид", "тип", "نوع"];

/// The extensions of a word like `*.rar` or `*.rar;*.zip`; none when any part of it is something else.
fn ends_asked(word: &str) -> Vec<String> {
    let parts = word.split([',', ';']).filter(|p| !p.is_empty());
    parts.map(|p| p.strip_prefix("*.").filter(|e| !e.is_empty() && !e.contains(['*', '?'])).map(str::to_lowercase)).collect::<Option<_>>().unwrap_or_default()
}

impl Filter {
    pub fn parse(text: &str, day: Day) -> Filter {
        let mut f = Filter::default();
        let mut name = Vec::new();
        for word in text.split_whitespace() {
            let (out, bare) = match word.strip_prefix('-') {
                Some(w) if !w.is_empty() => (true, w),
                _ => (false, word),
            };
            let (key, value) = bare.split_once(':').unwrap_or(("", bare));
            let exts = match &*key.to_lowercase() {
                // ("ext:=pdf" too: Windows' own search writes its filters with "=")
                "ext" => value.trim_start_matches('=').split([',', ';']).map(|e| e.trim_start_matches(['*', '.']).to_lowercase()).filter(|e| !e.is_empty()).collect(),
                "size" => {
                    match Stretch::read(value, size) {
                        Some(r) => f.sizes.push(Stretch { out, ..r }),
                        None => f.odd.push(word.to_string()),
                    }
                    continue;
                }
                "date" | "modified" | "datemodified" => {
                    match Stretch::read(value, |v| period(v, day)) {
                        Some(r) => f.times.push(Stretch { out, ..r }),
                        None => f.odd.push(word.to_string()),
                    }
                    continue;
                }
                k if KINDS.contains(&k) => {
                    let words: Vec<_> = value.trim_start_matches('=').to_lowercase().split([',', ';']).map(kind::named).collect();
                    // (`kind:` with a word nobody knows is a name, all of it)
                    if words.iter().any(|w| w.is_empty()) { Vec::new() } else { words.concat().iter().map(|e| e.to_string()).collect() }
                }
                _ => ends_asked(bare),
            };
            match (exts.is_empty(), out) {
                (false, false) => f.exts.extend(exts),
                (false, true) => f.not_exts.extend(exts),
                (true, true) => f.not.push(Word::new(bare)),
                (true, false) => name.push(word),
            }
        }
        f.name = Word::new(&name.join(" "));
        f
    }

    /// Asks for nothing: everything passes.
    pub fn is_empty(&self) -> bool {
        *self == Filter { odd: self.odd.clone(), ..Default::default() }
    }

    /// What the name of a folder says of all that lies in it: whether it is wanted, and whether it is left out.
    pub(crate) fn folder(&self, name: &[u8]) -> (bool, bool) {
        let mut folded = None;
        (!self.name.text.is_empty() && self.name.is_in(name, &mut folded), self.not.iter().any(|w| w.is_in(name, &mut folded)))
    }

    /// `wanted`: a folder around it has the name asked for.
    pub(crate) fn file(&self, name: &[u8], size: u64, time: u32, wanted: bool) -> bool {
        let mut folded = None;
        self.sizes.iter().all(|r| r.has(size))
            // (a file without a date is neither old nor new)
            && self.times.iter().all(|r| time != 0 && r.has(time as i64))
            && (self.exts.is_empty() || self.exts.iter().any(|e| ends(name, e)))
            && !self.not_exts.iter().any(|e| ends(name, e))
            && (wanted || self.name.text.is_empty() || self.name.is_in(name, &mut folded))
            && !self.not.iter().any(|w| w.is_in(name, &mut folded))
    }
}

/// Does `name` end in `.` and `ext` (small letters), with something before that?
fn ends(name: &[u8], ext: &str) -> bool {
    if !ext.is_ascii() {
        // (its capital letters can take another number of bytes)
        let low = String::from_utf8_lossy(name).to_lowercase();
        return low.strip_suffix(ext).and_then(|r| r.strip_suffix('.')).is_some_and(|r| !r.is_empty());
    }
    let Some(dot) = name.len().checked_sub(ext.len() + 1) else { return false };
    dot > 0 && name[dot] == b'.' && name[dot + 1..].eq_ignore_ascii_case(ext.as_bytes())
}

/// From the first to the last, both included, or with `out` all that is not in it. `None` is no end on that side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stretch<T> {
    first: Option<T>,
    last: Option<T>,
    out: bool,
}

/// One value as it is written: a day has many seconds, a size is one number.
struct Value<T> {
    first: T,
    last: T,
    before: Option<T>,
    after: Option<T>,
}

impl<T: Copy + PartialOrd> Stretch<T> {
    /// `>10`, `<=10`, `10..20`, `=10`. A size without a mark means "from here on", a date means that day, month or year.
    fn read(text: &str, value: impl Fn(&str) -> Option<(Value<T>, bool)>) -> Option<Stretch<T>> {
        let s = |first, last| Some(Stretch { first, last, out: false });
        let of = |v: &str| value(v).map(|v| v.0);
        if let Some((a, b)) = text.split_once("..") {
            return s(Some(of(a)?.first), Some(of(b)?.last));
        }
        if let Some(v) = text.strip_prefix(">=") {
            return s(Some(of(v)?.first), None);
        }
        if let Some(v) = text.strip_prefix("<=") {
            return s(None, Some(of(v)?.last));
        }
        if let Some(v) = text.strip_prefix('>') {
            return s(Some(of(v)?.after?), None);
        }
        if let Some(v) = text.strip_prefix('<') {
            return s(None, Some(of(v)?.before?));
        }
        if let Some(v) = text.strip_prefix('=') {
            let v = of(v)?;
            return s(Some(v.first), Some(v.last));
        }
        let (v, open) = value(text)?;
        s(Some(v.first), (!open).then_some(v.last))
    }

    fn has(&self, v: T) -> bool {
        (self.first.is_none_or(|f| v >= f) && self.last.is_none_or(|l| v <= l)) != self.out
    }
}

/// `1gb`, `1.5GB`, `1,5g`, `300`: bytes, 1024 to a KB, as the window writes them.
fn size(v: &str) -> Option<(Value<u64>, bool)> {
    let v = v.to_lowercase();
    let digits = v.trim_end_matches(char::is_alphabetic);
    let up = match &v[digits.len()..] {
        "" | "b" => 0,
        "k" | "kb" => 1,
        "m" | "mb" => 2,
        "g" | "gb" => 3,
        "t" | "tb" => 4,
        _ => return None,
    };
    if !digits.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let n: f64 = digits.replace(',', ".").parse().ok()?;
    let n = (n * 1024f64.powi(up)) as u64;
    Some((Value { first: n, last: n, before: n.checked_sub(1), after: n.checked_add(1) }, true))
}

/// `2025`, `2025-12`, `2025-12-28`, also with dots or slashes: its first and last second.
fn period(v: &str, day: Day) -> Option<(Value<i64>, bool)> {
    let parts: Vec<&str> = v.split(['-', '.', '/']).collect();
    if parts.len() > 3 || parts[0].len() != 4 || parts[1..].iter().any(|p| p.len() > 2) || parts.iter().any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    let year: i32 = parts[0].parse().ok()?;
    let part = |i: usize| parts.get(i).and_then(|p| p.parse::<u32>().ok());
    let (month, date) = (part(1), part(2));
    let from = day(year, month.unwrap_or(1), date.unwrap_or(1))?;
    let next_month = |m| if m == 12 { day(year + 1, 1, 1) } else { day(year, m + 1, 1) };
    let after = match (month, date) {
        (Some(m), Some(d)) => day(year, m, d + 1).or_else(|| next_month(m)),
        (Some(m), None) => next_month(m),
        _ => day(year + 1, 1, 1),
    }?;
    Some((Value { first: from, last: after - 1, before: Some(from - 1), after: Some(after) }, false))
}

/// The entries that pass, by their number; written by many threads.
pub(crate) struct Hits(Box<[AtomicU64]>);

impl Hits {
    pub fn new(n: u32) -> Hits {
        Hits((0..n.div_ceil(64)).map(|_| AtomicU64::new(0)).collect())
    }

    pub fn add(&self, id: u32) {
        if let Some(b) = self.0.get(id as usize / 64) {
            b.fetch_or(1 << (id % 64), Relaxed);
        }
    }

    /// (An entry found after the pass is not in it yet.)
    pub fn has(&self, id: u32) -> bool {
        self.0.get(id as usize / 64).is_some_and(|b| b.load(Relaxed) >> (id % 64) & 1 != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Days by the calendar, in UTC (Howard Hinnant's `days_from_civil`).
    fn utc(y: i32, m: u32, d: u32) -> Option<i64> {
        let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
        let last = *[31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31].get(m.checked_sub(1)? as usize)?;
        if d == 0 || d > last {
            return None;
        }
        let y = y as i64 - (m <= 2) as i64;
        let (era, doy) = (y.div_euclid(400), (153 * ((m as i64 + 9) % 12) + 2) / 5 + d as i64 - 1);
        let yoe = y - era * 400;
        Some((era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468) * 86_400)
    }

    fn passes(text: &str, name: &str, size: u64, time: i64) -> bool {
        Filter::parse(text, &utc).file(name.as_bytes(), size, time as u32, false)
    }

    fn named(text: &str, name: &str) -> bool {
        passes(text, name, 0, 0)
    }

    #[test]
    fn a_name_is_found_by_a_part_or_a_pattern() {
        assert!(named("rap", "Raport.docx") && named("RAPORT v", "raport v2.pdf") && !named("raport v", "v raport.pdf"));
        assert!(named("*.MP4", "film.mp4") && !named("*.mp4", "film.mp4.part") && named("film?.mp4", "film2.mp4") && !named("film?.mp4", "film.mp4"));
        assert!(named("zdjecia", "Zdjęcia z ŻAGLI.zip") && named("*zagli*", "Zdjęcia z ŻAGLI.zip") && named("cafe", "Cafe\u{301}.txt") && named("sarki", "Şarkı.mp3"));
        assert!(named("żagle", "zagle.txt") && named("zagle", "żagle.txt"));
        assert!(named("", "anything") && Filter::parse("  ", &utc).is_empty());
        assert!(like(b"*a*b*", b"xxaxxbxx") && !like(b"*a*b", b"xxaxxbxx") && like(b"**", b"") && !like(b"?", b""));
    }

    #[test]
    fn the_words_of_rustyfiles_search_mean_the_same() {
        assert!(named("ext:pdf,.JPG;*.png", "a.jpg") && named("ext:pdf ext:png", "a.PNG") && !named("ext:pdf", "pdf") && !named("ext:pdf", ".pdf"));
        assert!(named("ext:tar.gz", "Backup.TAR.GZ") && !named("ext:tar.gz", "notes.gz") && named("ext:=mp4", "a.mp4") && named("ext:ŻÓŁ", "a.żół"));
        assert!(!named("-ext:lnk,url", "site.URL") && named("-ext:lnk", "README") && !named("rap ext:pdf,docx -ext:docx", "raport.docx"));
        assert!(named("kind:video", "a.MOV") && !named("kind:video", "a.mp3") && named("kind:=music", "a.mp3") && named("typ:film", "a.mkv") && named("kind:document", "a.xlsx"));
        // several kinds at once, in one word or in two
        for t in ["kind:video,image", "kind:video kind:image"] {
            assert!(named(t, "a.mp4") && named(t, "a.jpg") && !named(t, "a.zip"), "{t}");
        }
        // not finished, or no such word: a name
        assert!(named("ext:", "ext: notes") && named("note: video", "a note: video") && named("kind:nothing", "kind:nothing"));
    }

    /// Two things a pattern found and this does not: a file that is called `.rar` and nothing else, and all that lies in a folder called
    /// `old.rar` (the RAR files in it are found).
    #[test]
    fn a_star_and_an_extension_are_an_extension() {
        for t in ["*.rar *.zip", "*.rar;*.zip", "*.rar,*.zip", "*.RAR; *.zip", "*.rar ext:zip"] {
            assert!(named(t, "a.rar") && named(t, "B.ZIP") && !named(t, "a.pdf") && !named(t, "a.rar.txt"), "{t}");
        }
        assert!(named("report *.pdf", "May Report.pdf") && named("report *.pdf", "report may.PDF") && !named("report *.pdf", "report.docx") && !named("report *.pdf", "may.pdf"));
        assert!(named("*.tar.gz", "Backup.TAR.GZ") && !named("*.tar.gz", "notes.gz") && named("*.żół", "a.ŻÓŁ"));
        assert!(!named("-*.tmp", "a.TMP") && named("-*.tmp", "a.txt") && !named("-*.tmp;*.bak", "a.bak") && !named("*.pdf -*.pdf", "a.pdf"));
        assert!(!named("*.rar", ".rar") && !Filter::parse("*.rar", &utc).folder(b"old.rar").0);
        // still patterns of the whole name
        assert!(named("a*.rar", "abc.rar") && !named("a*.rar", "b.rar") && named("*.r?r", "a.rar") && named("*.part*.rar", "x.part1.rar") && named("*.*", "a.b") && named("*.rar;x", "a.rar;x"));
    }

    #[test]
    fn a_minus_leaves_out() {
        assert!(!named("-kopia", "raport Kopia.txt") && named("-kopia", "raport.txt") && !named("rap -*.tmp", "raport.tmp") && !named("-kind:video", "a.mp4"));
        assert!(named("a - b", "a - b.txt") && named("-", "a-b"), "a minus alone is a part of the name");
    }

    #[test]
    fn sizes() {
        let s = |t: &str, n: u64| passes(t, "a", n, 0);
        let gb = 1u64 << 30;
        assert!(s("size:>1gb", gb + 1) && !s("size:>1gb", gb) && s("size:>=1GB", gb) && s("size:<1gb", gb - 1) && !s("size:<1gb", gb) && s("size:<=1gb", gb));
        assert!(s("size:1.5gb", 3 * gb / 2) && s("size:1,5g", 2 * gb) && !s("size:1,5g", gb) && s("size:=0", 0) && !s("size:=0", 1));
        assert!(s("size:10mb..1gb", 11 << 20) && !s("size:10mb..1gb", gb + 1) && s("size:>1mb size:<1gb", 5 << 20) && !s("size:>1mb size:<1gb", gb));
        assert!(!s("-size:>1gb", 2 * gb) && s("-size:>1gb", gb) && s("-size:10mb..20mb", 5) && s("-size:10mb..20mb", gb) && !s("-size:10mb..20mb", 11 << 20));
        assert!(s("size:<99999999tb", u64::MAX - 1), "too large is as large as there is");
        for odd in ["size:", "size:>", "size:big", "size:-5", "size:1xb", "size:<0", "size:nan", "size:inf", "size:1..", "-size:x"] {
            let f = Filter::parse(odd, &utc);
            assert!(f.is_empty() && f.odd == [odd], "{odd}: {f:?}");
        }
    }

    #[test]
    fn dates() {
        let at = |y, m, d| utc(y, m, d).unwrap();
        let t = |text: &str, time: i64| passes(text, "a", 0, time);
        assert_eq!(at(2025, 12, 28), 1_766_880_000);
        assert!(t("date:<2025-12-28", at(2025, 12, 28) - 1) && !t("date:<2025-12-28", at(2025, 12, 28)));
        assert!(t("date:>2025-12-28", at(2025, 12, 29)) && !t("date:>2025-12-28", at(2025, 12, 29) - 1) && t("date:<=2025-12-28", at(2025, 12, 29) - 1));
        assert!(t("date:2025", at(2025, 1, 1)) && t("date:2025", at(2026, 1, 1) - 1) && !t("date:2025", at(2026, 1, 1)) && !t("date:2025", at(2025, 1, 1) - 1));
        assert!(t("date:<2025", at(2025, 1, 1) - 1) && t("date:>2025", at(2026, 1, 1)) && !t("date:>2025", at(2025, 12, 31)) && !t("-date:2025", at(2025, 5, 5)));
        assert!(t("date:2024-02", at(2024, 2, 29)) && !t("date:2024-02", at(2024, 3, 1)) && t("date:2024-12", at(2024, 12, 31)) && t("date:2024.2.29", at(2024, 2, 29)));
        assert!(t("date:2023..2024", at(2024, 12, 31)) && !t("date:2023..2024", at(2025, 1, 1)) && t("modified:>=2024", at(2024, 1, 1)));
        assert!(!t("date:<2025", 0), "a file without a date is neither old nor new");
        for odd in ["date:", "date:<", "date:20", "date:2025-13", "date:2025-02-30", "date:2025-1-1-1", "date:yesterday", "date:2025-", "date:+025"] {
            assert_eq!(Filter::parse(odd, &utc).odd, [odd], "{odd}");
        }
    }

    #[test]
    fn no_text_makes_it_fall() {
        for t in ["-:", ":", "::", "-ext:", "size:..", "date:..", "ext:,;", "*", "?", "- -", "-*", "é:é", "kind:=", "size:>1é", "size:é", "date:ab-cd", "\u{202e}x", "date:9999-12-31", "date:0000"] {
            for n in ["", ".", "a", "é.é", "\u{FFFD}"] {
                Filter::parse(t, &utc).file(n.as_bytes(), 1, 1, false);
            }
        }
        // a name that is no valid text (half a surrogate pair)
        let broken = [0xED, 0xA0, 0x80, b'.', b'a'];
        assert!(!Filter::parse("x", &utc).file(&broken, 0, 0, false) && Filter::parse("ext:a", &utc).file(&broken, 0, 0, false));
    }
}
