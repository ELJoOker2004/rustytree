//! Files that are part of a program. Many programs bring the same library along, and each of them needs its own: such copies are no
//! waste. It is told by the name alone, so it can be wrong; what comes of it is only that a file is not marked without being asked for.

use std::path::{Component, Path};

/// Folders that programs fill, wherever they lie. (And every folder whose name starts with a dot: `.git`, `.venv`, `.cargo`.)
const FOLDERS: &[&str] = &[
    "appdata", "program files", "program files (x86)", "programdata", "windowsapps", "steamapps", "node_modules", "site-packages",
    "dist-packages", "venv", "virtualenv", "__pycache__", "miniconda3", "anaconda3",
];
/// The same, at the top of a drive only: a system on another one.
const AT_THE_TOP: &[&str] = &["windows", "windows.old"];
/// What programs are made of, and what they are built from.
const FILES: &[&str] = &["dll", "exe", "pyd", "whl", "sys", "ocx", "drv", "cpl", "mui", "node", "so", "jar", "pyc", "pdb", "lib", "rlib", "rmeta"];

/// Whether a file at this path is one.
pub fn is_part(p: &Path) -> bool {
    let is = |list: &[&str], s: &str| list.iter().any(|x| s.eq_ignore_ascii_case(x));
    if p.extension().and_then(|e| e.to_str()).is_some_and(|e| is(FILES, e)) {
        return true;
    }
    let folders = p.parent().into_iter().flat_map(Path::components).filter_map(|c| if let Component::Normal(n) = c { Some(n.to_string_lossy()) } else { None });
    folders.enumerate().any(|(i, f)| f.starts_with('.') || is(FOLDERS, &f) || i == 0 && is(AT_THE_TOP, &f))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn libraries_and_the_folders_of_programs_are_parts() {
        for p in [
            r"C:\Users\Anna\AppData\Local\Shop\cache\picture.png", r"D:\work\film\.venv\Lib\site-packages\torch\lib\big.bin", r"D:\work\web\Node_Modules\x\readme.md",
            r"D:\work\film\.git\objects\pack\a.pack", r"D:\Tools\Paint\core.DLL", r"D:\Tools\wheels\numpy.whl", r"D:\Program Files\Paint\brush.png", r"E:\Windows\Media\ding.wav",
            r"E:\Windows.old\a.txt", r"D:\Games\steamapps\common\x\sound.wav", r"D:\work\bin\tool.exe",
            // however the path is written
            "C:/Users/Anna/AppData/Local/x.png", "d:/WORK/Site-Packages/x/readme.txt", r"\\?\C:\Users\Anna\APPDATA\Roaming\x.png", r"\\?\D:\work\.VENV\cfg.txt", r"\\?\E:\WINDOWS\x.txt",
            r"\\server\share\web\NODE_MODULES\a.txt", r"\\?\UNC\server\share\Windows\a.txt", r"D:\work\CORE.PyD", r"node_modules\a.txt",
        ] {
            assert!(is_part(Path::new(p)), "{p}");
        }
        for p in [
            r"C:\Users\Anna\Videos\holiday.mp4", r"D:\work\film\shot_010.exr", r"D:\Photos\Windows\church.jpg", r"D:\work\film\sound.wav", r"D:\Downloads\archive.zip",
            "D:/Photos/church.jpg", r"\\?\D:\Photos\CHURCH.JPG", r"\\server\share\Photos\church.jpg", r"D:\my appdata\a.txt", r"D:\work\node_modules.txt",
            // (the folder counts, not the file's own name)
            r"D:\work\.notes", r"D:\work\appdata", r"D:\work\film..v2\a.mov",
        ] {
            assert!(!is_part(Path::new(p)), "{p}");
        }
    }
}
