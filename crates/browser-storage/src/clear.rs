use std::{
    fs::{self, File},
    io::{self, ErrorKind},
    os::windows::fs::OpenOptionsExt,
    path::Path,
    thread,
    time::{Duration, Instant},
};

const MARKER: &str = "clear-pending";
/// Chromium's data folder, and the file it keeps locked while running.
const ENGINE: &str = "CEF";
const LOCK: &str = "lockfile";
/// Chromium keeps its log open until the process ends. Logging is off, so the
/// file is empty and may stay.
const LOG: &str = "chrome_debug.log";
/// A public word list to rate passwords. Chromium downloads it and uses it until
/// the process ends, so the next start has to delete it.
const WORDS: &str = "ZxcvbnData";
const SESSION: &str = "session.json";
/// History and the download list, and what SQLite can leave next to them.
/// Bookmarks are in a file of their own and stay.
const HISTORY: [&str; 2] = ["history.sqlite", "history.sqlite-journal"];
const FILE_SHARE_DELETE: u32 = 4;
const PATIENCE: Duration = Duration::from_secs(10);

/// Ask for all browsing data to be deleted once the browser has stopped. The
/// marker makes the next start finish the work if this one is interrupted.
pub fn request_clear(profile: &Path) -> io::Result<()> {
    File::create(profile.join(MARKER))?.sync_all()
}

fn running(profile: &Path) -> bool {
    match File::open(profile.join(ENGINE).join(LOCK)) {
        // A lock file that opens was left behind by a crash.
        Ok(_) => false,
        Err(e) => e.kind() != ErrorKind::NotFound,
    }
}

fn gone(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Deletes what it can. Returns whether the word list is still in use.
fn remove_engine(dir: &Path) -> io::Result<bool> {
    let mut in_use = false;
    let mut failure = None;
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.ends_with(LOG) && fs::metadata(&path)?.len() == 0 {
            continue;
        }
        let removed = if fs::symlink_metadata(&path)?.is_dir() {
            fs::remove_dir_all(&path)
        } else {
            fs::remove_file(&path)
        };
        match removed {
            Err(_) if path.ends_with(WORDS) => in_use = true,
            Err(e) => failure = Some(e),
            Ok(()) => {}
        }
    }
    if let Some(e) = failure {
        return Err(e);
    }
    if !in_use {
        // Fails while the empty log is open.
        let _ = fs::remove_dir_all(dir);
    }
    Ok(in_use)
}

/// Retry while another process still has a file open.
fn patiently<T>(start: Instant, mut f: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    loop {
        match f() {
            Err(e) if e.kind() != ErrorKind::NotFound && start.elapsed() < PATIENCE => {
                thread::sleep(Duration::from_millis(100));
            }
            other => return other,
        }
    }
}

/// Delete cookies, site data, caches, history and the saved session if that was asked
/// for. Does nothing while a browser uses the profile. Call when the engine is
/// not running in this process.
pub fn finish_clear(profile: &Path) -> io::Result<()> {
    let marker = profile.join(MARKER);
    if !marker.try_exists()? || running(profile) {
        return Ok(());
    }
    let start = Instant::now();
    // Only one process at a time can hold the marker, so a browser that starts
    // now waits instead of losing its new data.
    let held = patiently(start, || {
        File::options()
            .read(true)
            .share_mode(FILE_SHARE_DELETE)
            .open(&marker)
    });
    let held = match held {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        other => other?,
    };
    patiently(start, || gone(fs::remove_file(profile.join(SESSION))))?;
    for file in HISTORY {
        patiently(start, || gone(fs::remove_file(profile.join(file))))?;
    }
    let in_use = patiently(start, || match remove_engine(&profile.join(ENGINE)) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        other => other,
    })?;
    if !in_use {
        fs::remove_file(marker)?;
    }
    drop(held);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clearing_waits_for_the_browser_and_keeps_other_files() {
        let dir = std::env::temp_dir().join(format!("browser-clear-{}", std::process::id()));
        let engine = dir.join(ENGINE);
        fs::create_dir_all(engine.join("Regular")).unwrap();
        for file in [
            "CEF/Regular/Cookies",
            "CEF/lockfile",
            SESSION,
            "history.sqlite",
            "history.sqlite-journal",
            "bookmarks.sqlite",
            "preferences.json",
        ] {
            fs::write(dir.join(file), "x").unwrap();
        }
        finish_clear(&dir).unwrap();
        assert!(engine.exists(), "nothing was asked for");

        request_clear(&dir).unwrap();
        let lock = File::options()
            .write(true)
            .share_mode(0)
            .open(engine.join(LOCK))
            .unwrap();
        finish_clear(&dir).unwrap();
        assert!(engine.exists() && dir.join(MARKER).exists());
        drop(lock);

        let log = File::options()
            .create_new(true)
            .write(true)
            .share_mode(1)
            .open(engine.join(LOG))
            .unwrap();
        finish_clear(&dir).unwrap();
        let left: Vec<_> = fs::read_dir(&engine)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, [LOG], "only the open, empty log may stay");
        drop(log);

        request_clear(&dir).unwrap();
        finish_clear(&dir).unwrap();
        let left: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, ["bookmarks.sqlite", "preferences.json"]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_word_list_in_use_is_left_for_the_next_start() {
        let dir = std::env::temp_dir().join(format!("browser-words-{}", std::process::id()));
        let words = dir.join(ENGINE).join(WORDS);
        let visited = dir.join(ENGINE).join("zz-visited");
        fs::create_dir_all(&words).unwrap();
        fs::write(&visited, "x").unwrap();
        let list = words.join("list");
        fs::write(&list, "x").unwrap();
        let open = File::options()
            .read(true)
            .share_mode(0)
            .open(&list)
            .unwrap();
        request_clear(&dir).unwrap();
        finish_clear(&dir).unwrap();
        assert!(!visited.exists() && list.exists() && dir.join(MARKER).exists());
        drop(open);
        finish_clear(&dir).unwrap();
        assert!(!words.exists() && !dir.join(MARKER).exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
