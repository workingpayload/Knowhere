#![forbid(unsafe_code)]

//! Disk I/O for serialized settings in a trusted per-user profile directory.
//! Callers own schema validation and should keep disk I/O off the CEF threads.

mod bookmarks;
mod clear;
mod files;
mod library;
mod preferences;
mod profiles;
mod sessions;
pub use bookmarks::{Imported, export_bookmarks, import_bookmarks};
pub use clear::{finish_clear, request_clear};
pub use files::{FileKind, free_path, is_program, safe_name};
pub use library::{Bookmark, DownloadRecord, DownloadState, Library, Visit};
pub use preferences::{Engine, Preferences, Sleep, Theme};
pub use profiles::{adopt, profile_folder, profiles};
pub use sessions::{SessionWriter, load_session};

use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::path::Path;

const SETTINGS: &str = "preferences.json";
const LIMIT: usize = 64 * 1024;

fn check_size(text: &str) -> io::Result<()> {
    if text.len() > LIMIT || text.trim().is_empty() {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "invalid preferences size",
        ));
    }
    Ok(())
}

/// Only a missing file means first run. Do not reset settings on read errors.
pub fn read_preferences(profile: &Path) -> io::Result<Option<String>> {
    let file = match File::open(profile.join(SETTINGS)) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        other => other?,
    };
    let mut text = String::new();
    file.take((LIMIT + 1) as u64).read_to_string(&mut text)?;
    check_size(&text)?;
    Ok(Some(text))
}

/// Write a complete snapshot before replacing the previous file. Concurrent
/// processes use separate staging files. The last successful rename wins.
pub fn write_preferences(profile: &Path, text: &str) -> io::Result<()> {
    check_size(text)?;
    fs::create_dir_all(profile)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    let staging = profile.join(format!(".preferences-{}-{stamp}.tmp", std::process::id()));
    let mut file = File::create_new(&staging)?;
    let written = file
        .write_all(text.as_bytes())
        .and_then(|()| file.sync_all());
    drop(file);
    let result = written.and_then(|()| fs::rename(&staging, profile.join(SETTINGS)));
    if result.is_err() {
        let _ = fs::remove_file(staging);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, process};

    fn profile(name: &str) -> std::path::PathBuf {
        let path = env::temp_dir().join(format!("browser-test-{}-{name}", process::id()));
        fs::create_dir(&path).unwrap();
        path
    }

    #[test]
    fn reopen_after_writer_exit() -> io::Result<()> {
        const CHILD: &str = "BROWSER_STORAGE_TEST_PROFILE";
        const SNAPSHOT: &str =
            r#"{"width":1280,"home":"https://example.org/","search":"https://duckduckgo.com/"}"#;
        if env::var_os(CHILD).is_some() {
            let dir = profile("restart");
            assert_eq!(read_preferences(&dir)?, None);
            write_preferences(&dir, "{}")?;
            return write_preferences(&dir, SNAPSHOT);
        }
        let mut child = process::Command::new(env::current_exe()?)
            .args(["--exact", "tests::reopen_after_writer_exit"])
            .env(CHILD, "1")
            .spawn()?;
        let dir = env::temp_dir().join(format!("browser-test-{}-restart", child.id()));
        assert!(child.wait()?.success());
        assert_eq!(read_preferences(&dir)?.as_deref(), Some(SNAPSHOT));
        fs::remove_file(dir.join(SETTINGS))?;
        fs::remove_dir(dir)
    }

    #[test]
    fn bad_snapshots_do_not_reset_settings() -> io::Result<()> {
        let dir = profile("invalid");
        write_preferences(&dir, "{}")?;
        let oversized = "x".repeat(LIMIT + 1);
        for invalid in [" ", &oversized] {
            assert_eq!(
                write_preferences(&dir, invalid).unwrap_err().kind(),
                ErrorKind::InvalidData
            );
            assert_eq!(read_preferences(&dir)?.as_deref(), Some("{}"));
        }
        let path = dir.join(SETTINGS);
        for bytes in [b"".as_slice(), &[0xff], oversized.as_bytes()] {
            fs::write(&path, bytes)?;
            assert_eq!(
                read_preferences(&dir).unwrap_err().kind(),
                ErrorKind::InvalidData
            );
            assert_eq!(fs::read(&path)?, bytes);
        }
        fs::remove_file(path)?;
        fs::remove_dir(dir)
    }

    #[test]
    fn failed_replace_cleans_up_staging_file() -> io::Result<()> {
        let dir = profile("failure");
        let destination = dir.join(SETTINGS);
        fs::create_dir(&destination)?;
        assert!(write_preferences(&dir, "{}").is_err());
        fs::remove_dir(destination)?;
        fs::remove_dir(dir)
    }
}
