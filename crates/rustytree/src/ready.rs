//! The ready-made filters of the list under the filter's field. Each is one word of the text in the field: a click writes it there or takes
//! it out, so the text always says all that is asked for, and what is written by hand stays.

use rustytree_scan::Kind;

use crate::lang::say;
use crate::text;

/// What it is called, and its word.
pub fn list((year, month, day): (i32, u32, u32)) -> Vec<(String, String)> {
    // (there is no 29th of February a year ago)
    let day = if (month, day) == (2, 29) { 28 } else { day };
    let plain = |name: &str, word: &str| (name.to_string(), word.to_string());
    vec![
        plain(say("Videos"), "kind:video"),
        plain(say("Music"), "kind:music"),
        plain(say("Pictures"), "kind:image"),
        plain(say("Documents"), "kind:document"),
        plain(say("Archives"), "kind:archive"),
        (say("Larger than {size}").replace("{size}", &text::gigabyte()), "size:>1gb".into()),
        (say("Older than a year").into(), format!("date:<{:04}-{month:02}-{day:02}", year - 1)),
        plain(say("Without ZIP files"), "-ext:zip"),
    ]
}

pub fn is_on(text: &str, word: &str) -> bool {
    text.split_whitespace().any(|w| w.eq_ignore_ascii_case(word))
}

pub fn switch(text: &str, word: &str) -> String {
    let mut words: Vec<&str> = text.split_whitespace().filter(|w| !w.eq_ignore_ascii_case(word)).collect();
    if !is_on(text, word) {
        words.push(word);
    }
    words.join(" ")
}

/// The word for a group of the list of types; none for what belongs to no group.
pub fn of_kind(k: Kind) -> Option<&'static str> {
    Some(match k {
        Kind::Media => "kind:video,music",
        Kind::Image => "kind:image",
        Kind::Archive => "kind:archive",
        Kind::Document => "kind:document",
        Kind::Code => "kind:code",
        Kind::Program => "kind:program",
        Kind::Other => return None,
    })
}

/// The word for an ending in that list; none for files without one, or where the filter would read something else in it.
pub fn of_ending(e: &str) -> Option<String> {
    (!e.is_empty() && !e.contains(|c: char| c.is_whitespace() || c.is_control() || ",;*=".contains(c))).then(|| format!("ext:{e}"))
}

/// The word alone of its sort: another type that was asked for goes, for two of them would show both. A second time it goes itself.
pub fn only(text: &str, word: &str) -> String {
    if is_on(text, word) {
        return switch(text, word);
    }
    let is_type = |w: &str| ["kind:", "ext:"].iter().any(|k| w.get(..k.len()).is_some_and(|s| s.eq_ignore_ascii_case(k)));
    let rest: Vec<&str> = text.split_whitespace().filter(|w| !is_type(w)).chain([word]).collect();
    rest.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustytree_scan::Filter;

    #[test]
    fn a_type_that_is_pressed_is_asked_for_and_the_second_time_no_more() {
        assert_eq!([only("", "ext:exr"), only("shot kind:image size:>1gb -ext:zip", "ext:exr"), only("shot EXT:exr", "ext:exr")], ["ext:exr", "shot size:>1gb -ext:zip ext:exr", "shot"]);
        let finds = |word: &str, name: &str| Filter::parse(word, &crate::win::day_start).file(name.as_bytes(), 1, 0, false);
        for (k, name) in [(Kind::Media, "a.mov"), (Kind::Media, "a.wav"), (Kind::Image, "a.tga"), (Kind::Archive, "a.vmdk"), (Kind::Document, "a.epub"), (Kind::Code, "a.rlib"), (Kind::Program, "a.dll")] {
            assert_eq!(Kind::ALL.iter().filter(|o| of_kind(**o).is_some_and(|w| finds(w, name))).collect::<Vec<_>>(), [&k], "{name}");
        }
        assert!(finds(&of_ending("exr").unwrap(), "a.EXR") && !finds("ext:exr", "a.exr2"));
        assert_eq!([of_ending(""), of_ending("a b"), of_ending("x,y")], [None, None, None]);
        assert_eq!(of_kind(Kind::Other), None);
    }

    #[test]
    fn a_ready_filter_is_a_word_that_comes_and_goes() {
        assert_eq!(switch("", "kind:video"), "kind:video");
        assert_eq!(switch("kind:video", "kind:image"), "kind:video kind:image");
        assert_eq!(switch(" holiday  KIND:video size:>1gb", "kind:video"), "holiday size:>1gb");
        assert!(is_on("a kind:video", "kind:video") && !is_on("kind:videos", "kind:video") && !is_on("", "-ext:zip"));
    }

    #[test]
    fn every_ready_filter_asks_for_something() {
        for today in [(2026, 12, 28), (2028, 2, 29), (2027, 1, 1)] {
            for (name, word) in list(today) {
                let f = Filter::parse(&word, &crate::win::day_start);
                assert!(!f.is_empty() && f.odd.is_empty() && !name.contains('{'), "{name}: {word}");
            }
        }
        assert!(list((2028, 2, 29)).iter().any(|r| r.1 == "date:<2027-02-28"));
    }
}
