//! The ready-made filters of the list under the filter's field. Each is one word of the text in the field: a click writes it there or takes
//! it out, so the text always says all that is asked for, and what is written by hand stays.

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

#[cfg(test)]
mod tests {
    use super::*;
    use rustytree_scan::Filter;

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
