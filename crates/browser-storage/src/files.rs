//! Names and places for downloaded files.

use std::path::{Path, PathBuf};

const MAX_NAME: usize = 120;
const RESERVED: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];

/// A name proposed by a server, reduced to one plain Windows file name. It
/// cannot leave its folder, name a device or a file stream, or hide its type.
pub fn safe_name(proposed: &str) -> String {
    let last = proposed.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = browser_core::label(last, usize::MAX)
        .chars()
        .map(|c| if "<>:\"|?*".contains(c) { '_' } else { c })
        .collect();
    let clean = clean.trim().trim_end_matches(['.', ' ']);
    // Windows treats "NUL.txt" like "NUL".
    let stem = clean.split('.').next().unwrap_or_default().trim_end();
    let upper = stem.to_uppercase();
    let numbered = ["COM", "LPT"].iter().any(|port| {
        upper
            .strip_prefix(port)
            .is_some_and(|n| n.chars().count() == 1 && n.chars().all(char::is_numeric))
    });
    let mut name = if clean.is_empty() {
        "download".to_owned()
    } else if numbered || RESERVED.contains(&upper.as_str()) {
        format!("_{clean}")
    } else {
        clean.to_owned()
    };
    let length = name.chars().count();
    if length > MAX_NAME {
        let (stem, extension) = split(&name);
        let extension: String = extension.chars().take(20).collect();
        let keep = MAX_NAME - extension.chars().count();
        let stem: String = stem.chars().take(keep).collect();
        name = format!("{}{extension}", stem.trim_end());
        // Windows drops these, which would uncover another type.
        name.truncate(name.trim_end_matches(['.', ' ']).len());
    }
    name
}

/// Files that Windows runs, installs or mounts when they are opened, that
/// connect to another computer, or that can contain programs.
const PROGRAMS: &str = " accda accdb accde ade adp appcontent-ms appinstaller application appref-ms \
    appx appxbundle bat chm cmd com cpl deskthemepack diagcab dll docm dotm exe gadget hlp hta img \
    inf iqy iso jar jnlp js jse library-ms lnk mda mdb mde msc msi msix msixbundle msp mst msu odc \
    one onepkg osdx pif potm ppam ppkg ppsm pptm ps1 ps1xml psc1 psd1 psm1 py pyw pyz rdp reg rqy \
    scf scr sct search-ms searchconnector-ms settingcontent-ms sldm slk sys theme themepack url vb \
    vbe vbs vhd vhdx vsto wbk website wim ws wsb wsc wsf wsh xbap xla xlam xll xlm xlsb xlsm xltm ";

pub fn is_program(name: &str) -> bool {
    let extension = name.rsplit_once('.').map_or("", |n| n.1);
    let extension = extension.trim_end().to_lowercase();
    !extension.is_empty() && PROGRAMS.contains(&format!(" {extension} "))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Video,
    Audio,
    Picture,
    Document,
    Archive,
    Program,
    Other,
}

impl FileKind {
    pub const ALL: [Self; 7] = [
        Self::Video,
        Self::Audio,
        Self::Picture,
        Self::Document,
        Self::Archive,
        Self::Program,
        Self::Other,
    ];

    /// Only to sort a list. Whether a file is dangerous is up to `is_program`.
    pub fn of(name: &str) -> Self {
        let extension = name.rsplit_once('.').map_or("", |n| n.1);
        match extension.trim_end().to_lowercase().as_str() {
            "mp4" | "m4v" | "mkv" | "webm" | "mov" | "avi" | "wmv" | "mpg" | "mpeg" | "ogv"
            | "3gp" | "flv" => Self::Video,
            "mp3" | "m4a" | "aac" | "flac" | "wav" | "ogg" | "oga" | "opus" | "wma" | "mid" => {
                Self::Audio
            }
            "jpg" | "jpeg" | "png" | "gif" | "webp" | "avif" | "bmp" | "svg" | "tif" | "tiff"
            | "heic" | "ico" | "psd" => Self::Picture,
            "pdf" | "txt" | "md" | "rtf" | "csv" | "epub" | "doc" | "docx" | "docm" | "odt"
            | "xls" | "xlsx" | "xlsm" | "ods" | "ppt" | "pptx" | "pptm" | "odp" => Self::Document,
            "zip" | "7z" | "rar" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst" | "cab" => {
                Self::Archive
            }
            _ if is_program(name) => Self::Program,
            _ => Self::Other,
        }
    }
}

/// The extension includes its dot.
fn split(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(at) if at > 0 => name.split_at(at),
        _ => (name, ""),
    }
}

/// A path in `folder` that no file and no other download uses.
pub fn free_path(folder: &Path, name: &str, taken: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let (stem, extension) = split(name);
    (0..1000).find_map(|n| {
        let path = folder.join(match n {
            0 => name.to_owned(),
            n => format!("{stem} ({n}){extension}"),
        });
        // A link to a missing file counts as used.
        let free = path.symlink_metadata().is_err() && !taken(&path);
        free.then_some(path)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proposed_names_stay_in_the_folder() {
        for (proposed, expected) in [
            ("report.pdf", "report.pdf"),
            ("..\\..\\Startup\\run.bat", "run.bat"),
            ("../../etc/passwd", "passwd"),
            ("C:\\Windows\\a.dll", "a.dll"),
            ("C:evil.txt", "C_evil.txt"),
            ("file.txt:Zone.Identifier", "file.txt_Zone.Identifier"),
            ("nul", "_nul"),
            ("NUL .txt", "_NUL .txt"),
            ("com1.log", "_com1.log"),
            ("COM\u{b9}.log", "_COM\u{b9}.log"),
            ("common.log", "common.log"),
            ("photo\u{202e}gpj.exe", "photogpj.exe"),
            ("setup.exe. . ", "setup.exe"),
            ("a\nb.txt", "a b.txt"),
            ("..", "download"),
            ("", "download"),
            (".gitignore", ".gitignore"),
        ] {
            assert_eq!(safe_name(proposed), expected, "{proposed:?}");
        }
        let long = safe_name(&format!("{}.pdf", "\u{e9}".repeat(400)));
        assert_eq!(long.chars().count(), MAX_NAME);
        assert!(long.ends_with(".pdf"));
        let hidden = format!("invoice.exe{}{}", " ".repeat(16), "x".repeat(120));
        assert_eq!(safe_name(&hidden), "invoice.exe");
        assert!(is_program("invoice.exe  "));
    }

    #[test]
    fn programs_are_recognised_by_their_last_extension() {
        for name in [
            "a.exe",
            "invoice.pdf.EXE",
            "x.ps1",
            "disk.iso",
            ".exe",
            "a.library-ms",
            "a.docm",
        ] {
            assert!(is_program(&safe_name(name)), "{name}");
        }
        for name in ["a.pdf", "exe", "exe.txt", "a b.zip"] {
            assert!(!is_program(name), "{name}");
        }
    }

    #[test]
    fn files_are_sorted_by_their_last_extension() {
        for (name, kind) in [
            ("film.zip.MP4", FileKind::Video),
            ("report.docm", FileKind::Document),
            ("a.tar.gz", FileKind::Archive),
            ("setup.exe  ", FileKind::Program),
            ("pdf", FileKind::Other),
        ] {
            assert_eq!(FileKind::of(name), kind, "{name}");
        }
    }

    #[test]
    fn existing_and_pending_files_are_never_reused() {
        let dir = std::env::temp_dir().join(format!("browser-free-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.tar.gz"), "x").unwrap();
        let pending = dir.join("a.tar (1).gz");
        assert_eq!(
            free_path(&dir, "a.tar.gz", |p| p == pending).unwrap(),
            dir.join("a.tar (2).gz")
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
