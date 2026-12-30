//! What a file is by its extension, in the few groups the map colours.
//!
//! The extensions are rustyfiles' own (crates/rf-app/src/icons.rs, `category_for_ext`, MIT, (c) 2026 Özer Güzel), joined into fewer
//! groups because twelve colours cannot be told apart on a map, and a few big ones added (.pak, .vmdk, .blend...).

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Kind {
    Other = 0,
    Media,
    Image,
    Archive,
    Document,
    Code,
    Program,
}

impl Kind {
    pub const ALL: [Kind; 7] = [Kind::Media, Kind::Image, Kind::Archive, Kind::Document, Kind::Code, Kind::Program, Kind::Other];

    pub fn from_u8(v: u8) -> Kind {
        Kind::ALL.into_iter().find(|k| *k as u8 == v).unwrap_or(Kind::Other)
    }

    /// The group of a file name (as bytes: a name need not be valid text).
    pub fn of(name: &[u8]) -> Kind {
        let Some(ext) = extension(name) else { return Kind::Other };
        let mut low = [0u8; 8];
        let Some(low) = low.get_mut(..ext.len()) else { return Kind::Other };
        low.copy_from_slice(ext);
        low.make_ascii_lowercase();
        match &*low {
            b"mp4" | b"mov" | b"mkv" | b"avi" | b"wmv" | b"webm" | b"m4v" | b"mpg" | b"mpeg" | b"flv" | b"mxf" | b"braw" | b"r3d" | b"m2ts"
            | b"mts" | b"3gp" | b"prproj" | b"aep" | b"drp" | b"mp3" | b"wav" | b"flac" | b"aac" | b"ogg" | b"m4a" | b"wma" | b"opus"
            | b"aiff" | b"aif" | b"mid" => Kind::Media,
            b"png" | b"jpg" | b"jpeg" | b"gif" | b"bmp" | b"webp" | b"tif" | b"tiff" | b"ico" | b"heic" | b"heif" | b"avif" | b"svg" | b"psd"
            | b"psb" | b"raw" | b"cr2" | b"cr3" | b"nef" | b"arw" | b"dng" | b"jfif" | b"exr" | b"hdr" | b"tga" | b"dds" | b"jxl" | b"jxr"
            | b"wdp" => Kind::Image,
            b"zip" | b"7z" | b"rar" | b"tar" | b"gz" | b"tgz" | b"bz2" | b"xz" | b"zst" | b"cab" | b"iso" | b"img" | b"vhd" | b"vhdx" | b"vmdk"
            | b"vdi" | b"qcow2" | b"wim" | b"esd" | b"pak" | b"whl" | b"jar" | b"apk" => Kind::Archive,
            b"doc" | b"docx" | b"odt" | b"rtf" | b"udf" | b"pages" | b"ppt" | b"pptx" | b"key" | b"odp" | b"xls" | b"xlsx" | b"csv" | b"ods"
            | b"numbers" | b"pdf" | b"epub" | b"txt" | b"md" | b"log" | b"nfo" | b"srt" | b"vtt" => Kind::Document,
            b"rs" | b"c" | b"h" | b"cpp" | b"hpp" | b"cs" | b"js" | b"jsx" | b"ts" | b"tsx" | b"py" | b"pyc" | b"go" | b"java" | b"kt" | b"swift"
            | b"rb" | b"php" | b"html" | b"htm" | b"css" | b"scss" | b"json" | b"toml" | b"yaml" | b"yml" | b"xml" | b"sh" | b"ps1" | b"bat"
            | b"cmd" | b"lua" | b"sql" | b"vue" | b"svelte" | b"dart" | b"zig" | b"mjs" | b"cjs" | b"ini" | b"cfg" | b"lock" | b"db" | b"sqlite"
            | b"rlib" | b"rmeta" | b"o" | b"obj" | b"lib" | b"pdb" | b"map" => Kind::Code,
            b"exe" | b"msi" | b"msp" | b"appx" | b"msix" | b"dll" | b"sys" | b"lnk" | b"url" | b"com" | b"scr" | b"ocx" | b"pyd" | b"node"
            | b"so" => Kind::Program,
            _ => Kind::Other,
        }
    }
}

/// What follows the last dot; none for `.gitignore` or a name that ends with a dot.
pub fn extension(name: &[u8]) -> Option<&[u8]> {
    let dot = name.iter().rposition(|&b| b == b'.')?;
    (dot > 0 && dot + 1 < name.len()).then(|| &name[dot + 1..])
}

/// The extensions a word of a search names (`kind:video`): rustyfiles' own words and lists (its crates/rf-app/src/search_kinds.rs and
/// icons.rs), so that both find the same files. They are finer than the colours: here a song is no film.
pub fn named(word: &str) -> &'static [&'static str] {
    match word {
        "picture" | "pictures" | "image" | "images" | "photo" | "photos" | "pic" | "pics" | "resim" | "resimler" | "fotoğraf" | "fotograf"
        | "görüntü" | "görsel" | "bild" | "bilder" | "foto" | "fotos" | "imagen" | "imagem" | "immagine" | "afbeelding" | "obraz"
        | "изображение" | "фото" | "صورة" | "صور" => IMAGE,
        "video" | "videos" | "movie" | "movies" | "film" | "filme" | "vídeo" | "видео" | "wideo" | "فيديو" | "أفلام" | "افلام" => VIDEO,
        "music" | "audio" | "song" | "songs" | "sound" | "müzik" | "muzik" | "ses" | "şarkı" | "musik" | "música" | "musica" | "musique"
        | "muziek" | "muzyka" | "музыка" | "صوت" | "صوتيات" | "موسيقى" => AUDIO,
        "document" | "documents" | "doc" | "docs" | "belge" | "belgeler" | "doküman" | "dokument" | "dokumente" | "documento"
        | "documentos" | "документ" | "مستند" | "مستندات" | "وثيقة" | "وثائق" => PAPERS,
        "archive" | "archives" | "zip" | "compressed" | "arşiv" | "arsiv" | "archiv" | "archivo" | "arquivo" | "архив"
        | "أرشيف" | "ارشيف" | "مضغوط" => ARCHIVE,
        "program" | "programs" | "app" | "apps" | "exe" | "uygulama" | "programm" | "programme" | "programa" | "программа"
        | "تطبيق" | "تطبيقات" | "برنامج" | "برامج" => PROGRAM,
        "code" | "kod" | "código" | "codigo" | "код" | "كود" | "برمجة" | "شفرة" => CODE,
        "text" | "txt" | "metin" | "texto" | "texte" | "текст" | "نص" | "نصوص" => TEXT,
        "spreadsheet" | "spreadsheets" | "sheet" | "table" | "tablo" | "tabelle" | "جدول" | "جداول" => SHEET,
        "pdf" => &["pdf"],
        _ => &[],
    }
}

/// A picture or a film: something to look at. (Sounds and the projects of editing programs are of the films' kind too.)
pub fn is_seen(name: &[u8]) -> bool {
    let is_film = || extension(name).is_some_and(|e| VIDEO.iter().any(|v| e.eq_ignore_ascii_case(v.as_bytes())) && ![&b"prproj"[..], b"aep", b"drp"].iter().any(|p| e.eq_ignore_ascii_case(p)));
    Kind::of(name) == Kind::Image || is_film()
}

const IMAGE: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "bmp", "webp", "tif", "tiff", "ico", "heic", "heif", "hif", "avif", "svg", "psd", "psb", "pdd", "raw",
    "cr2", "cr3", "nef", "arw", "dng", "jfif", "exr", "jxl", "jxr", "wdp", "hdr", "tga", "dds",
];
const VIDEO: &[&str] = &[
    "mp4", "mov", "mkv", "avi", "wmv", "webm", "m4v", "mpg", "mpeg", "flv", "mxf", "braw", "r3d", "m2ts", "mts", "3gp", "prproj", "aep",
    "drp",
];
const AUDIO: &[&str] = &[
    "mp3", "wav", "flac", "aac", "ogg", "m4a", "wma", "opus", "aiff", "aif", "mid",
];
const ARCHIVE: &[&str] = &[
    "zip", "7z", "rar", "tar", "gz", "tgz", "bz2", "xz", "zst", "cab", "iso", "img", "vhd", "vhdx",
    "vmdk", "vdi", "qcow2", "wim", "esd", "pak", "whl", "jar", "apk",
];
const PROGRAM: &[&str] = &[
    "exe", "msi", "appx", "msix", "dll", "sys", "lnk", "url", "com", "scr", "msp", "ocx", "pyd", "node", "so",
];
const CODE: &[&str] = &[
    "rs", "c", "h", "cpp", "hpp", "cs", "js", "jsx", "ts", "tsx", "py", "go", "java", "kt", "swift", "rb", "php", "html", "htm", "css",
    "scss", "json", "toml", "yaml", "yml", "xml", "sh", "ps1", "bat", "cmd", "lua", "sql", "vue", "svelte", "dart", "zig", "mjs", "cjs",
    "ini", "cfg", "lock", "pyc", "db", "sqlite", "rlib", "rmeta", "o", "obj", "lib", "pdb", "map",
];
const TEXT: &[&str] = &[
    "txt", "md", "log", "nfo", "srt", "vtt",
];
const SHEET: &[&str] = &[
    "xls", "xlsx", "csv", "ods", "numbers",
];
const PAPERS: &[&str] = &[
    "doc", "docx", "odt", "rtf", "udf", "pages", "ppt", "pptx", "key", "odp", "xls", "xlsx", "csv", "ods", "numbers", "pdf", "txt", "md",
    "log", "nfo", "srt", "vtt", "epub",
];

#[cfg(test)]
mod tests {
    use super::*;

    /// A click on "Pictures" in the list of types asks for `kind:image`: all that the list counted there has to be found by it.
    #[test]
    fn the_words_of_a_search_find_all_that_the_groups_count() {
        let groups = include_str!("kind.rs").split("fn extension").next().unwrap();
        let all: Vec<&str> = groups.split('"').skip(1).step_by(2).collect();
        assert!(all.len() > 150);
        for e in all {
            let words: &[&str] = match Kind::of(format!("a.{e}").as_bytes()) {
                Kind::Media => &["video", "music"],
                Kind::Image => &["image"],
                Kind::Archive => &["archive"],
                Kind::Document => &["document"],
                Kind::Code => &["code"],
                Kind::Program => &["program"],
                Kind::Other => panic!("{e}"),
            };
            assert!(words.iter().any(|w| named(w).contains(&e)), "{e}");
        }
    }

    #[test]
    fn a_name_has_one_group() {
        for (n, k) in [("a.MP4", Kind::Media), ("b.tar.gz", Kind::Archive), ("x.Rs", Kind::Code), ("setup.exe", Kind::Program), (".gitignore", Kind::Other),
            ("brak", Kind::Other), ("kropka.", Kind::Other), ("a.averylongextension", Kind::Other), ("ż.jpg", Kind::Image)] {
            assert_eq!(Kind::of(n.as_bytes()), k, "{n}");
        }
        assert!(Kind::ALL.iter().all(|&k| Kind::from_u8(k as u8) == k));
    }
}
