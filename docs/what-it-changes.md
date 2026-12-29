# What it changes on your computer

[Back to the README](../README.md)


- Its settings, in `%APPDATA%\rustytree\settings.json`. They stay when you remove the add-on; delete the folder if you do not want them.
- "Scan with RustyTree" in the menu of folders and drives, only if you turn it on. Removing the add-on removes it; `rustytree.exe --uninstall` does the same. In an installed rustyfiles from 1.3.5-beta.2 on, the entry leads to the installed version by itself. In a portable or older one it works again after an update once you have opened RustyTree. An entry that still names another RustyTree on the computer is set to the add-on the next time the add-on starts; one started by itself, from any folder, leaves it alone.
- Nothing else, and it sends nothing over the network.

The fast scan opens a window with administrator rights. That window only shows things: it cannot delete, open or save.
