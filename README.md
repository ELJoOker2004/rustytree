# RustyTree

**See what takes up the space on a drive: a folder tree beside a map of tiles.** An add-on for [rustyfiles](https://github.com/gelenmedya/rustyfiles), in its look. It also runs on its own.

![The map leads to a file in the tree, a folder grows to the whole map and shrinks back, and the colours show size or file type](docs/pictures/anim.gif)

*A real recording. The pointer is drawn in afterwards, at the places of the real clicks, and the demo folder holds files with pretended sizes. It was recorded before the filter and the tab "Clean up" came.*

## Why

I kept a separate program just to find out what had filled my drive. I wanted that in the look of the file manager I use, with the tree and the map side by side, and with a delete that says no when the Recycle Bin would not keep the file.

rustyfiles already has Disk usage, with a list, a treemap and a duplicate finder. If that is enough for you, you do not need this. RustyTree is a window of its own with the whole folder tree, a deeper map, and more ways to colour it.

## What it does

- **Tree and map together.** The bigger the file, the bigger the tile. Click a tile and the tree opens at that file. Double-click to look at one folder alone.
- **You watch it while it scans**, and can stop at any time. No administrator rights needed.
- **Filter.** Type `ext:zip`, `kind:video`, `size:>1gb`, `date:<2024`, `*.rar *.zip` or a part of a name, or pick from a list of ready ones. The map, the tree and the lists then show and count only what matches. Two file types mean "or"; different conditions mean "and". A folder that holds more than the filter shows is not deleted.
- **Look before you delete.** Space shows what is under the pointer, without a click, in the preview of rustyfiles: pictures, films, PDFs, texts, what is inside an archive. Hold it and move, and the preview follows. The arrows go on to the next one in the list, Space or Esc closes it, and Delete there asks the same question as in RustyTree. It needs rustyfiles 1.3.3 or later: the one that started RustyTree, an installed one, or one that is running.
- **Numbered files as one.** Pictures such as `storm_0001.jpg` to `storm_0240.jpg` are one row and one tile, drawn as a stack. The row opens to the single files, and numbers that are missing are said ("238 of 240"). The photos of a camera stay single. A switch in the settings turns it off.
- **Colours** by depth, by file type, by size (green to red) or by how much of its folder a file takes. Small files can be drawn one by one or as one tile.
- **Lists** of the largest files and of the file types.
- **Copies.** Finds files with the same content, by the whole content and not by name. The map beside the list shows where they are: the duplicates keep their full colour and the rest is dimmed. Nothing is marked for you, and one copy of each file always stays. The frames of an image sequence are never copies of each other: only a whole sequence can be one.
- **Older versions.** Lists what was saved again under a higher number (`film_v1`, `film_v2`, `film_v3`: files, whole folders and numbered pictures), the newest first. You choose whether the newest one, two or three stay. Where something does not fit together, for example a newest version that looks unfinished, it says what and marks nothing there by itself. A version that is a folder can be unfolded to its largest files. RustyTree does not know whether an older file is still used by some project: that is for you to say.
- **It notices changes.** A small scan is made anew by itself; for a larger one a line says that it is old and what changed first. "Scan again" keeps what you marked, as far as the files are still the same.
- **Careful deleting.** Only to the Recycle Bin, and only after asking. It first checks that the bin has room for the item. On network drives, memory sticks and anything else it cannot be sure about, it refuses and tells you why. Windows' own folders are never offered. While files go, the tree, the map and the lists follow, and Stop leaves the rest where it is.
- **Your look.** It follows rustyfiles' theme, accent colour, font, text size and glass.
- **49 languages**, the ones of rustyfiles, also from right to left. 89 of the 219 texts are rustyfiles' own; the other 130 were translated by machine and not checked by speakers. Corrections are welcome.

![The same folder, coloured by file type](docs/pictures/map-by-type.png)

![Two sets of numbered pictures: closed they are one row and one tile, open they show the single files](docs/pictures/numbered.png)

![The filter with its list, set to videos and pictures](docs/pictures/filter.png)

![Space shows the chosen file in the preview of rustyfiles (two windows, put side by side)](docs/pictures/preview.png)

![Older versions: a line for each group with what it could free. The marked files have a white frame on the map, the group under the pointer one in the accent colour](docs/pictures/older-versions.png)

![The settings](docs/pictures/settings.png)

## Install

**From rustyfiles:** Settings → Add-ons → RustyTree → Install.

**Updates** come through rustyfiles: a new version shows in the same list, with an Update button. It also works while RustyTree is open; the open window stays the old version until you close it. The version you have is at the bottom of RustyTree's settings, with "What's new" beside it: the list of changes, also in [CHANGELOG.md](CHANGELOG.md).

![A new version in the add-on list of rustyfiles](docs/pictures/update.png)

**On its own**, without rustyfiles:

1. Download `rustytree-<version>-x64.zip` from the [newest release](https://github.com/gad-ass/rustytree/releases/latest) (`arm64` for a PC with an ARM processor).
2. Unpack it into a folder of your choice.
3. Run `rustytree.exe`.

Windows may warn before the first start, because the program is not signed. When it opens for the first time, it asks whether folders and drives should get "Scan with RustyTree" in their right-click menu; later the same switch is at the bottom of the settings.

The other files of a release are not needed for this: each `.sha256` file holds the checksum of its zip, to check the download with, and `rustytree-256.png` is the program's picture for the add-on list.

## How it compares

From the makers' own pages, read on 27 December 2026. "Not stated" means I did not find it there, not that it is missing. Speed is not compared here.

| | RustyTree | [WizTree](https://diskanalyzer.com/about) 4.35 | [TreeSize Free](https://www.jam-software.com/treesize/features.shtml) 4.8.1 | [WinDirStat](https://github.com/windirstat/windirstat/blob/release/v2.9.3/README.md) 2.9.3 | [SpaceSniffer](https://www.uderzo.it/main_products/space_sniffer/features.html) 2.2.0.27 |
|---|---|---|---|---|---|
| Treemap | yes | yes | yes | yes, and other charts | yes |
| Shows the result while scanning | yes | not stated | not stated | not stated | yes |
| Notices changes on the drive | yes, not on memory sticks | [deleted files](https://diskanalyzer.com/download) | not stated | yes | yes |
| Fast NTFS scan (administrator) | yes, if you choose it | [yes](https://diskanalyzer.com/faq) | yes | yes | not stated |
| Finds duplicates | yes, by content | yes | not stated | yes | not stated |
| Search or filters | a filter | yes | yes | yes | yes |
| Saves the result to a file | no | yes | yes | yes | yes |
| Languages | 49, partly by machine | [29](https://diskanalyzer.com/download) | [more than 20](https://manuals.jam-software.com/treesize_free/EN/tips__annotations.html) | many | not stated |
| Open source | MIT | not stated | not stated | GPL v3 or later | no |
| Use at work | free | [paid licence](https://diskanalyzer.com/donate) | [private use, says its page](https://www.jam-software.com/treesize_free); the licence that comes with it allows work too | free | [free](https://www.uderzo.it/main_products/space_sniffer/donate.html) |

**Pick another one** if you need to save or export the result. WizTree is built around the fast scan of whole drives. WinDirStat is open source too and does far more.

## What it changes on your computer

- Its settings, in `%APPDATA%\rustytree\settings.json`. They stay when you remove the add-on; delete the folder if you do not want them.
- "Scan with RustyTree" in the menu of folders and drives, only if you turn it on. Removing the add-on removes it; `rustytree.exe --uninstall` does the same. In an installed rustyfiles from 1.3.5-beta.2 on, the entry leads to the installed version by itself. In a portable or older one it works again after an update once you have opened RustyTree. An entry that still names another RustyTree on the computer is set to the add-on the next time the add-on starts; one started by itself, from any folder, leaves it alone.
- Nothing else, and it sends nothing over the network.

The fast scan opens a window with administrator rights. That window only shows things: it cannot delete, open or save.

## Not checked yet

- Windows 10, and Windows on ARM.
- Deleting on a real memory stick or network drive (it should refuse).
- The fast scan of a whole real drive.
- The menu entry in the real menu of folders: turning it on, and its going when the add-on is removed, were tried with a registry key of our own only.
- Installing, updating and removing in a normally installed rustyfiles. It was tried in a copy with its own settings folder and a list on the disk; updating also in a portable copy. The lasting path that keeps the menu entry working right after an update was made by our test script there, not by rustyfiles.
- Moving a whole set of numbered files to the Recycle Bin. The question before it was seen, and its parts were tested with a pretended move; a single file was really moved. How long thousands of files take is not known, and the line that says how far it is, with its Stop, was seen only with a pretended move.
- Moving an older version to the Recycle Bin. It goes the same way as a copy found under "Duplicates", but it was never really moved, only in tests with a pretended move.
- The preview on a real desktop, and with a file that really is only in the cloud. It was tried on a hidden desktop with messages sent to its own windows, with a copy of rustyfiles 1.3.5 and with a file only marked as one in the cloud.
- Closing the window while a file is on its way to the Recycle Bin (tried with a pretended move only).
- Most of the 49 languages on the screen: seen were English, Polish, German, Finnish and Arabic.

**Good to know:** RustyTree moves things to the Recycle Bin but does not put them back. That is done in Windows, from the bin itself.

**Known limit:** closed during the scan of a busy hard disk, the window goes at once, but the program can stay in the Task Manager for some seconds (up to 16 in our trials), probably until Windows has its answer from the disk.

If something looks wrong, please open an issue and say which Windows you have.

## In detail

- The scan shows itself while it runs and can be stopped at any time. It needs no administrator rights.
- A drive with NTFS can be read faster, from its file table: that takes administrator rights, and Windows asks for them only when you
  choose it (the shield beside the drive).
- Tiles are coloured by depth (as at first), by file type, by size (green to red) or by how much of its folder a file takes; files of 1% of the
  scan or more have a frame, which can be switched off.
- The window with administrator rights only shows things: it deletes, opens and saves nothing. Where every program has those rights (User
  Account Control turned off, or Windows' built-in Administrator account) this is so in every window.
- A file or folder can be moved to the Recycle Bin, after a question. Before it, and again before the move, RustyTree looks whether the bin
  of that drive is on and has room, and whether the item is still the one that was scanned. It refuses, and says why, on network drives and
  memory sticks, on drives that are not NTFS, for what the bin has no room for (Windows can have a
  smaller limit for Downloads or Documents; then that one counts), for what is only in the cloud, and when the item or anything
  in it has a path too long for the bin or a name Windows could take for another. Afterwards it looks whether the bin has that very item; when
  that cannot be seen it says so.
- Numbered files shown as one go to the bin together, after one question with their number. Every one of them is looked at before the
  question, with the room for all of them, and once more before its own move; if one cannot go, none does, and it is said which and why.
  With a filter only those shown go. A single file of the set can be moved alone.
- What the filter takes: parts of a name (`*` and `?` too), `ext:`, `kind:`, `size:`, `date:`, and `-` in front for "not". `*.rar *.zip` (also
  with `;` or `,` between them) means the same as `ext:rar,zip`, and `report *.pdf` finds the PDFs with "report" in the name. rustyfiles' own search takes such a
  text as one pattern of the whole name.
- The preview (Space, or the menu of an entry) is DirectLook of rustyfiles 1.3.3 or later (the one that started RustyTree, else the portable
  one around it, else the installed one, else one of yours that is running from any other folder, with the same rights as RustyTree), started for
  RustyTree alone and ended with it. It works in the tree, on the map and in the lists of the largest files, of the copies and of the older versions; the arrows
  follow the list it was opened from. Of numbered files it shows the first, of a version that is a folder its first frame, its largest film
  or its largest picture, of any other folder its size and what it holds. Delete in it only
  leads to the question of RustyTree, and the preview closes when a question opens. What is only in the cloud is not shown, because that would download it.
  In the window with administrator rights there is no preview. The preview lies over the window of RustyTree, also after a click in that.
  Space or Esc in either of the two closes it, and so does letting go of a Space that was held for 0.4 seconds, unless that is switched off in
  the DirectLook settings of that rustyfiles.
- Pointing at a row of the tree, a tile or a line of a list lights the same thing in the other two. What is not to be seen there is shown by the
  nearest folder around it; nothing is opened or scrolled for it.
- With the wheel held, moving the mouse scrolls the tree and the lists, as rustyfiles can do it too.
- Windows, Program Files, ProgramData, the profile folders themselves and other people's files are never offered.
- Files with the same content can be searched for (the tab "Clean up", then "Duplicates"): first their sizes are compared, then the start and the end of
  those of one size, then all of what is still alike. Two names of one file are no copies, and what lies only in the cloud is not
  downloaded; what lies in a Recycle Bin is no copy either. Nothing is marked for you, and one copy of each file always stays. The buttons
  "Keep the newest" and "Keep the oldest" always leave one of your own, also when Windows or a program has one more.
- The smallest size can be changed after the search. A larger one only hides the smaller files; for a smaller one the files not read yet are read, and
  what was read in this scan is taken as it was, as long as the file has the same size and the same time. "Search again" reads everything anew.
- What is part of a program (libraries such as `.dll`, `.exe` and `.pyd`, and all in folders such as `AppData`, `node_modules`, `site-packages`,
  `steamapps` or one whose name starts with a dot) is searched apart, because every program needs its own copy. At first these files are only
  counted by their sizes, in one line under the list, and not read; a click reads and lists them. No button marks them, and they can only be marked
  by hand while they are listed. So a picture of yours that a program keeps too is not called a duplicate.
- The frames of a numbered sequence (`shot.0001.exr` and on, three images or more) belong together: no button marks one of them, and none can be
  marked by hand in the list of the duplicates. A whole sequence is listed as one copy when another one has the same numbers and, frame by frame,
  the same content, and it goes whole. Of a picture that is a frame and lies somewhere else on its own too, only the one on its own can go.
  The same goes for the numbered files of simulations and scenes (`fire.0001.vdb`; `.bgeo`, `.bgeo.sc`, `.bgeo.gz`, `.geo`, `.sim`, `.abc`, `.ass`, `.rs`,
  `.vrscene`, `.usd`, `.usda`, `.usdc`, `.obj`, `.ply`, `.bin.gz`), though the map and the lists show each of them singly. Numbered files of other
  formats are not seen as a sequence.
- Beside the duplicates and the older versions what is marked has a white frame and its full colour, and the rest is a little dimmed. While the search runs it shows the files that are still being compared. A click on a tile
  opens its group in the list, and the tree has a column with what the duplicates in each folder take. In a narrow window the map is above the list.
- Older versions are found by their names (the tab "Clean up", then "Older versions"): the same name with `v`, `ver`, `version` or `rev` and another number, in the
  same folder. What is inside the folders of versions is compared too. Something has to be checked first when files inside have another
  number, when the names in one version are not those of the others, when the newest one is empty, much smaller or has gaps, when an older one was
  changed later, when all were saved at the same time, when one number is there twice, or when a folder could not be read. Such groups stand folded at the end of the list and are only marked by hand, and
  the question before the move says once more what does not fit. Drawing the pointer over the boxes, or Shift,
  marks many at once but never a newest version; with Shift a click on a line does the same for all from the line clicked before. One version of each always stays, and right before each move it is looked whether one is still there.
  Windows, programs and their code are left out here, and so are folders whose name starts with a dot.
- Right before each move it is looked whether a copy that stays is there and unchanged: by its id on the drive, its size and the time it
  was last written, not by reading it once more. A program that changes a file and sets the old time again would not be noticed.
- Links (junctions, symbolic links) are shown, not followed, and never deleted.
- The bin is Windows' own: what Windows does with it later, and what another program changes during the move, is not in RustyTree's hands.
- What changes in the folder meanwhile is noticed. A small scan (under two seconds) is made anew by itself, with the same folder and
  choice on the screen, but never while a question is open; of a larger one a line below says that it is old, and a click scans again.
  Memory sticks are not watched, so that they can be ejected, and some network drives do not report changes: there it is F5.
- It sends nothing over the network.
- The window speaks the 49 languages of rustyfiles: the one rustyfiles is set to, else the one of Windows, or one chosen in the settings.
  Arabic, Hebrew and Persian are laid out from right to left.

## Translations

A language is one file, `crates/rustytree/locales/<code>.json`: the English text, then the translation. 89 of the 219 texts are
rustyfiles' own translations. The other 130 were translated by machine and not checked by people who speak the language, so mistakes are
likely: correct the text in the file, keep the `{…}` marks, and `cargo test -p rustytree` says whether a text or a mark is missing.

## Building

    cargo build --release -p rustytree
    cargo test

The usual tests leave your Recycle Bin alone. `cargo test -- --ignored` runs six more that put small files of their own into it.

A program for others is built by CI, or with `clean-paths.ps1 cargo build --release -p rustytree`: otherwise it names the folders of the
computer it was built on.

## Licence

MIT, see [LICENSE](LICENSE). Parts come from rustyfiles: see [NOTICE.md](NOTICE.md). The libraries in the program and their licences are in
[THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt), which `python notices.py` writes anew when a library has changed.
