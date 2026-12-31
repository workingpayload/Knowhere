//! Profiles share nothing: each has a folder with all of its files, and the
//! browser runs once for each of them.

use super::safe_name;
use std::{
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

const FOLDER: &str = "Profiles";
const MAX_NAME: usize = 32;

fn valid(name: &str) -> bool {
    name.trim() == name
        && (1..=MAX_NAME).contains(&name.chars().count())
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
        && safe_name(name) == name
}

/// Before its first release the browser had another name. This moves the
/// profiles of that time to the new folder once. It fails while they are in
/// use, so nobody continues with an empty profile by mistake.
pub fn adopt(old: &Path, base: &Path) -> io::Result<()> {
    if base.try_exists()? {
        return Ok(());
    }
    let mut tries = 0;
    loop {
        match fs::rename(old, base) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            // A virus scanner can hold a file for a moment.
            Err(_) if tries < 20 => {
                tries += 1;
                thread::sleep(Duration::from_millis(100));
            }
            other => return other,
        }
    }
}

/// The folder of a profile. The first profile has no name and uses `base`, which
/// also contains the others. None if the name cannot be a folder.
pub fn profile_folder(base: &Path, name: Option<&str>) -> Option<PathBuf> {
    match name {
        None => Some(base.into()),
        Some(name) => valid(name).then(|| base.join(FOLDER).join(name)),
    }
}

/// The names of all profiles but the first.
pub fn profiles(base: &Path) -> io::Result<Vec<String>> {
    let entries = match fs::read_dir(base.join(FOLDER)) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        other => other?,
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry?;
        if entry.file_type()?.is_dir()
            && let Ok(name) = entry.file_name().into_string()
            && valid(&name)
        {
            names.push(name);
        }
    }
    names.sort_by_key(|name| name.to_lowercase());
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_old_folder_moves_once() {
        let dir = std::env::temp_dir().join(format!("browser-adopt-{}", std::process::id()));
        let (old, new) = (dir.join("old"), dir.join("new"));
        fs::create_dir_all(&dir).unwrap();
        adopt(&old, &new).unwrap();
        assert!(!new.exists());

        fs::create_dir(&old).unwrap();
        fs::write(old.join("file"), "first").unwrap();
        let open = fs::File::open(old.join("file")).unwrap();
        assert!(adopt(&old, &new).is_err());
        assert!(!new.exists());
        drop(open);
        adopt(&old, &new).unwrap();
        assert!(!old.exists());

        // A later folder with the old name never replaces the profiles.
        fs::create_dir(&old).unwrap();
        fs::write(old.join("file"), "second").unwrap();
        adopt(&old, &new).unwrap();
        assert_eq!(fs::read_to_string(new.join("file")).unwrap(), "first");
        assert!(old.join("file").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn names_stay_in_the_folder() {
        let base = std::env::temp_dir().join(format!("browser-profiles-{}", std::process::id()));
        assert_eq!(profile_folder(&base, None).unwrap(), base);
        assert!(profiles(&base).unwrap().is_empty());
        for name in ["Work", "a b-c_1", "B\u{fc}ro"] {
            let folder = profile_folder(&base, Some(name)).unwrap();
            assert_eq!(folder, base.join(FOLDER).join(name));
            fs::create_dir_all(folder).unwrap();
        }
        fs::write(base.join(FOLDER).join("file"), "x").unwrap();
        let long = "x".repeat(MAX_NAME + 1);
        for name in [
            "", " ", "..", "a/b", "a\\b", "C:x", "nul", "COM1", " a", "a ", "a.b", &long,
        ] {
            assert_eq!(profile_folder(&base, Some(name)), None, "{name}");
        }
        assert_eq!(profiles(&base).unwrap(), ["a b-c_1", "B\u{fc}ro", "Work"]);
        fs::remove_dir_all(base).unwrap();
    }
}
