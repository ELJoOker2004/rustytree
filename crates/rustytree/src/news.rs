//! What changed in each version, from the file in the repository.

const ALL: &str = include_str!("../../../CHANGELOG.md");

pub struct Version {
    pub number: &'static str,
    pub day: &'static str,
    /// "New", "Changed" and "Fixed", each with its lines.
    pub parts: Vec<(&'static str, Vec<String>)>,
}

/// The newest first.
pub fn versions() -> Vec<Version> {
    let mut all: Vec<Version> = Vec::new();
    for line in ALL.lines().map(str::trim_end) {
        if let Some(head) = line.strip_prefix("## ") {
            let (number, day) = head.split_once(" (").unwrap_or((head, ""));
            all.push(Version { number, day: day.trim_end_matches(')'), parts: Vec::new() });
        } else if let Some(v) = all.last_mut().filter(|_| !line.is_empty()) {
            match line.strip_prefix("- ") {
                // (the marks of a name or a command are for the page on GitHub)
                Some(s) => if let Some(p) = v.parts.last_mut() { p.1.push(s.replace('`', "")) },
                None => v.parts.push((line, Vec::new())),
            }
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A version without a word of what is new in it does not go out.
    #[test]
    fn this_version_is_the_newest_and_all_are_read() {
        let all = versions();
        assert_eq!(all[0].number, env!("CARGO_PKG_VERSION"));
        assert_eq!(all.len(), ALL.lines().filter(|l| l.starts_with("## ")).count());
        assert_eq!(all.iter().flat_map(|v| &v.parts).map(|p| p.1.len()).sum::<usize>(), ALL.lines().filter(|l| l.starts_with("- ")).count());
        assert!(all.iter().all(|v| !v.day.is_empty() && !v.parts.is_empty() && v.parts.iter().all(|p| ["New", "Changed", "Fixed"].contains(&p.0) && !p.1.is_empty())));
        // (as numbers: as a text the tenth of a day would come before the ninth)
        let of = |v: &Version| v.number.split('.').map(|n| n.parse::<u32>().unwrap()).collect::<Vec<_>>();
        assert!(all.windows(2).all(|v| of(&v[0]) > of(&v[1])));
    }
}
