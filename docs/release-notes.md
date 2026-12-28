Look at a file before you delete it: press Space.

- **Preview with Space.** The chosen file opens in the preview of rustyfiles: pictures, films, PDFs, texts, the contents of an archive. It works in the tree, on the map and in the lists of the largest files, of the copies and of the older versions.
- **The arrows go on** to the next file of the same list. Space or Esc closes the preview.
- **Delete in the preview** asks the same question as in RustyTree, and goes to the Recycle Bin only.
- A file that is only in the cloud is not opened, because that would download it.
- **The filter takes `*.rar *.zip`** now, the same as `ext:rar,zip`. Before, `*.rar` on its own worked and two of them found nothing.
- **"Keep the newest" and "Keep the oldest" leave programs alone.** They no longer mark libraries and other parts of programs (`.dll`, `.exe`, `AppData`, `node_modules`, Python environments): every program needs its own copy. Please update before you clean up duplicates on a whole drive.
- **The map no longer flickers** when the pointer goes from file to file. A folder lights up only on its name, and a click takes exactly what is lit.
- **The light theme is calmer:** thin frames a little darker than their tile, instead of thick black ones.
- 4 new texts in the 49 languages, translated by machine.

**Good to know:** the preview needs rustyfiles 1.3.3 or later on the computer. Without it, Space says so, and the rest works as before.

**Not checked yet:** the preview was tried on a hidden desktop, not on a real one, and not with a file that really is only in the cloud. The rest is in the list in the [README](https://github.com/gad-ass/rustytree#not-checked-yet).

The zips are built by this repository's own workflow from the tag. The programs are not signed, so Windows may warn before the first start.
