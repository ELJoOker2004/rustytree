# Where parts of RustyTree come from

Parts are from or follow rustyfiles (https://github.com/gelenmedya/rustyfiles), MIT License, Copyright (c) 2026 Özer Güzel
(gelenmedya):
- in crates/rustytree-scan/src: the row layout in map.rs, the groups of file extensions and the words of `kind:` in kind.rs, the words
  of the filter in filter.rs, the rule for numbered files in frames.rs, the steps of the search for copies in dupes.rs, and in mft.rs the record format, with Boot::parse, fixup
  and runs;
- in crates/rustytree/src: the checks before a move to the Recycle Bin in recycle.rs, the languages' codes and names and how Windows'
  are matched to them in lang.rs, the names of the sizes in text.rs, the default colours in look.rs,
  and scrolling with the wheel held in wheel_pan.rs;
- 89 of the texts in crates/rustytree/locales.

The licence of these parts, with the notice above, is the MIT text in [LICENSE](LICENSE). The libraries in the program have licences
of their own: see [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).
