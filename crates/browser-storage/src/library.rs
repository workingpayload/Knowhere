//! History, bookmarks and the download list in SQLite.
//!
//! History and downloads share one file and bookmarks have another, so deleting
//! all browsing data can remove the first file as a whole.

use rusqlite::{Connection, Error, OptionalExtension, Result, params, params_from_iter};
use std::{path::Path, time::Duration};

/// Each entry brings a database one version further. Never change an entry
/// that was released; add another one.
const HISTORY: &[&str] = &[
    "CREATE TABLE pages (
        url TEXT PRIMARY KEY,
        title TEXT NOT NULL,
        visits INTEGER NOT NULL,
        last INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX pages_last ON pages (last);",
    "CREATE TABLE downloads (
        id INTEGER PRIMARY KEY,
        url TEXT NOT NULL,
        path TEXT NOT NULL,
        state INTEGER NOT NULL,
        bytes INTEGER NOT NULL
    ) STRICT;",
];
const BOOKMARKS: &[&str] = &["CREATE TABLE bookmarks (
        id INTEGER PRIMARY KEY,
        url TEXT NOT NULL,
        title TEXT NOT NULL,
        folder TEXT NOT NULL,
        added INTEGER NOT NULL,
        UNIQUE (url, folder)
    ) STRICT;"];

pub(crate) const MAX_URL: usize = 8 * 1024;
pub(crate) const MAX_TITLE: usize = 300;
const MAX_DOWNLOADS: i64 = 200;
/// Between the names of nested folders. Labels never contain it.
const NESTED: char = '\u{1f}';

pub struct Library {
    history: Option<Connection>,
    bookmarks: Option<Connection>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Visit {
    pub url: String,
    pub title: String,
    /// Seconds since 1970, for the latest visit.
    pub last: i64,
    pub bookmarked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bookmark {
    pub url: String,
    pub title: String,
    /// From the outermost folder inwards.
    pub folder: Vec<String>,
    pub added: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadState {
    Running,
    Done,
    Cancelled,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadRecord {
    /// Microseconds since 1970 when it started.
    pub id: i64,
    pub url: String,
    pub path: String,
    pub state: DownloadState,
    pub bytes: i64,
}

fn migrate(db: &mut Connection, steps: &[&str]) -> Result<()> {
    let tx = db.transaction()?;
    let version = tx.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))?;
    let version = usize::try_from(version).unwrap_or(usize::MAX);
    if version > steps.len() {
        // Written by a newer browser. Leave it as it is.
        return Err(Error::InvalidQuery);
    }
    if version == steps.len() {
        return Ok(());
    }
    for step in &steps[version..] {
        tx.execute_batch(step)?;
    }
    tx.pragma_update(None, "user_version", steps.len() as i64)?;
    tx.commit()
}

fn open(file: &Path, steps: &[&str]) -> Result<Connection> {
    let mut db = Connection::open(file)?;
    db.busy_timeout(Duration::from_secs(2))?;
    // Deleted rows are overwritten, and no log keeps a copy of them.
    db.execute_batch(
        "PRAGMA secure_delete = ON;
         PRAGMA journal_mode = TRUNCATE;
         PRAGMA temp_store = MEMORY;
         PRAGMA trusted_schema = OFF;",
    )?;
    migrate(&mut db, steps)?;
    Ok(db)
}

/// Every word must occur in the address, without its scheme, or in the title.
fn words(query: &str) -> Vec<String> {
    query
        .split_whitespace()
        .take(8)
        .map(|word| {
            let word = word.split_once("://").map_or(word, |w| w.1);
            let word: String = word.chars().take(100).collect();
            let word = word
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_");
            format!("%{word}%")
        })
        .collect()
}

fn filter(count: usize) -> String {
    let word =
        "(substr(url, instr(url, '://') + 3) LIKE ? ESCAPE '\\' OR title LIKE ? ESCAPE '\\')";
    if count == 0 {
        return "1".into();
    }
    vec![word; count].join(" AND ")
}

fn twice(words: &[String]) -> impl Iterator<Item = &String> {
    words.iter().flat_map(|w| [w, w])
}

/// 0 when the host starts with the first word, as people type addresses.
fn rank(url: &str, query: &str) -> u8 {
    let rest = url.split_once("://").map_or(url, |u| u.1);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let query = query.trim().to_lowercase();
    let query = query.split_once("://").map_or(&*query, |q| q.1);
    let query = query.strip_prefix("www.").unwrap_or(query);
    u8::from(query.is_empty() || !rest.starts_with(query))
}

impl Library {
    /// The second value tells whether both files could be opened. A file that
    /// cannot be used is left alone, and only what it holds is unavailable.
    pub fn open(profile: &Path) -> (Self, bool) {
        let _ = std::fs::create_dir_all(profile);
        let history = open(&profile.join("history.sqlite"), HISTORY).ok();
        let bookmarks = open(&profile.join("bookmarks.sqlite"), BOOKMARKS).ok();
        let complete = history.is_some() && bookmarks.is_some();
        (Self { history, bookmarks }, complete)
    }

    fn history(&self) -> Result<&Connection> {
        self.history.as_ref().ok_or(Error::InvalidQuery)
    }

    fn marks(&self) -> Result<&Connection> {
        self.bookmarks.as_ref().ok_or(Error::InvalidQuery)
    }

    // ---- History ----

    pub fn visit(&self, url: &str, title: &str, now: i64) -> Result<()> {
        if url.len() > MAX_URL {
            return Ok(());
        }
        self.history()?
            .prepare(
                "INSERT INTO pages VALUES (?1, ?2, 1, ?3) ON CONFLICT (url) DO UPDATE SET
                 visits = visits + 1, last = ?3, title = iif(?2 = '', title, ?2)",
            )?
            .execute(params![url, browser_core::label(title, MAX_TITLE), now])?;
        Ok(())
    }

    /// Only for a page that is still in the history.
    pub fn retitle(&self, url: &str, title: &str) -> Result<()> {
        self.history()?
            .prepare("UPDATE pages SET title = ?2 WHERE url = ?1")?
            .execute(params![url, browser_core::label(title, MAX_TITLE)])?;
        Ok(())
    }

    /// The latest pages first.
    pub fn visits(&self, query: &str, limit: usize) -> Result<Vec<Visit>> {
        let words = words(query);
        let sql = format!(
            "SELECT url, title, last FROM pages WHERE {} ORDER BY last DESC, rowid DESC LIMIT {limit}",
            filter(words.len())
        );
        let mut statement = self.history()?.prepare(&sql)?;
        let rows = statement.query_map(params_from_iter(twice(&words)), |r| {
            Ok(Visit {
                url: r.get(0)?,
                title: r.get(1)?,
                last: r.get(2)?,
                bookmarked: false,
            })
        })?;
        rows.collect()
    }

    /// How many pages, listed downloads and bookmarks are stored. A count is
    /// missing when its file cannot be used.
    pub fn counts(&self) -> [Option<i64>; 3] {
        let count = |db: &Option<Connection>, table| {
            let sql = format!("SELECT count(*) FROM {table}");
            db.as_ref()?.query_row(&sql, [], |r| r.get(0)).ok()
        };
        [
            count(&self.history, "pages"),
            count(&self.history, "downloads"),
            count(&self.bookmarks, "bookmarks"),
        ]
    }

    pub fn forget(&self, url: &str) -> Result<()> {
        self.history()?
            .execute("DELETE FROM pages WHERE url = ?1", [url])?;
        Ok(())
    }

    /// Delete pages whose latest visit was at `since` or later.
    pub fn forget_since(&self, since: i64) -> Result<()> {
        self.history()?
            .execute("DELETE FROM pages WHERE last >= ?1", [since])?;
        Ok(())
    }

    pub fn forget_before(&self, time: i64) -> Result<()> {
        self.history()?
            .execute("DELETE FROM pages WHERE last < ?1", [time])?;
        Ok(())
    }

    // ---- Suggestions ----

    /// Local matches for what was typed: addresses that start with it, then
    /// bookmarks, then the pages visited most.
    pub fn suggest(&self, query: &str, limit: usize) -> Vec<Visit> {
        let words = words(query);
        if words.is_empty() {
            return Vec::new();
        }
        let rows = |db: Result<&Connection>, sql: String, bookmarked: bool| {
            let mut statement = db?.prepare(&sql)?;
            let rows = statement.query_map(params_from_iter(twice(&words)), |r| {
                let visit = Visit {
                    url: r.get(0)?,
                    title: r.get(1)?,
                    last: r.get(2)?,
                    bookmarked,
                };
                Ok((visit, r.get::<_, i64>(3)?))
            })?;
            rows.collect::<Result<Vec<_>>>()
        };
        let filter = filter(words.len());
        let mut found = rows(
            self.marks(),
            format!("SELECT url, title, added, 0 FROM bookmarks WHERE {filter} GROUP BY url"),
            true,
        )
        .unwrap_or_default();
        let visited = rows(
            self.history(),
            format!("SELECT url, title, last, visits FROM pages WHERE {filter}"),
            false,
        )
        .unwrap_or_default();
        let known: std::collections::HashSet<_> = found.iter().map(|f| f.0.url.clone()).collect();
        found.extend(visited.into_iter().filter(|v| !known.contains(&v.0.url)));
        found.sort_by_key(|(v, visits)| {
            let last = std::cmp::Reverse(v.last);
            (rank(&v.url, query), !v.bookmarked, -visits, last)
        });
        found.truncate(limit);
        found.into_iter().map(|f| f.0).collect()
    }

    // ---- Bookmarks ----

    pub fn is_bookmarked(&self, url: &str) -> Result<bool> {
        let found = self
            .marks()?
            .prepare("SELECT 1 FROM bookmarks WHERE url = ?1")?
            .query_row([url], |_| Ok(()))
            .optional()?;
        Ok(found.is_some())
    }

    /// Add all or nothing. Returns how many were new.
    pub fn add_bookmarks(&mut self, bookmarks: &[Bookmark]) -> Result<usize> {
        let tx = self
            .bookmarks
            .as_mut()
            .ok_or(Error::InvalidQuery)?
            .transaction()?;
        let mut added = 0;
        {
            let mut insert = tx.prepare(
                "INSERT INTO bookmarks (url, title, folder, added) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT DO NOTHING",
            )?;
            for b in bookmarks.iter().filter(|b| b.url.len() <= MAX_URL) {
                let folder = b.folder.join(&NESTED.to_string());
                let title = browser_core::label(&b.title, MAX_TITLE);
                added += insert.execute(params![b.url, title, folder, b.added])?;
            }
        }
        tx.commit()?;
        Ok(added)
    }

    /// Sorted by folder, then in the order they were added.
    pub fn bookmarks(&self, query: &str, limit: usize) -> Result<Vec<Bookmark>> {
        let words = words(query);
        let sql = format!(
            "SELECT url, title, folder, added FROM bookmarks WHERE {} ORDER BY folder, id LIMIT {limit}",
            filter(words.len())
        );
        let mut statement = self.marks()?.prepare(&sql)?;
        let rows = statement.query_map(params_from_iter(twice(&words)), |r| {
            let folder: String = r.get(2)?;
            Ok(Bookmark {
                url: r.get(0)?,
                title: r.get(1)?,
                folder: folder
                    .split(NESTED)
                    .filter(|f| !f.is_empty())
                    .map(str::to_owned)
                    .collect(),
                added: r.get(3)?,
            })
        })?;
        rows.collect()
    }

    /// From one folder, or from all of them.
    pub fn remove_bookmark(&self, url: &str, folder: Option<&[String]>) -> Result<()> {
        let folder = folder.map(|f| f.join(&NESTED.to_string()));
        self.marks()?.execute(
            "DELETE FROM bookmarks WHERE url = ?1 AND (?2 IS NULL OR folder = ?2)",
            params![url, folder],
        )?;
        Ok(())
    }

    pub fn clear_bookmarks(&self) -> Result<()> {
        self.marks()?.execute("DELETE FROM bookmarks", [])?;
        Ok(())
    }

    // ---- Downloads ----

    /// Add a download or replace what is known about it.
    pub fn save_download(&self, d: &DownloadRecord) -> Result<()> {
        // Long addresses are data: or carry one-time tokens.
        let url = if d.url.len() > MAX_URL { "" } else { &d.url };
        self.history()?.execute(
            "INSERT OR REPLACE INTO downloads VALUES (?1, ?2, ?3, ?4, ?5)",
            params![d.id, url, d.path, d.state as i64, d.bytes],
        )?;
        Ok(())
    }

    /// The latest first. A download that was running when the browser stopped
    /// has failed. Call before the first new download.
    pub fn downloads(&self) -> Result<Vec<DownloadRecord>> {
        let db = self.history()?;
        db.execute(
            "UPDATE downloads SET state = ?1 WHERE state = ?2",
            [DownloadState::Failed as i64, DownloadState::Running as i64],
        )?;
        db.execute(
            "DELETE FROM downloads WHERE id NOT IN
             (SELECT id FROM downloads ORDER BY id DESC LIMIT ?1)",
            [MAX_DOWNLOADS],
        )?;
        let mut statement = db.prepare("SELECT * FROM downloads ORDER BY id DESC")?;
        let rows = statement.query_map([], |r| {
            Ok(DownloadRecord {
                id: r.get(0)?,
                url: r.get(1)?,
                path: r.get(2)?,
                state: match r.get::<_, i64>(3)? {
                    1 => DownloadState::Done,
                    2 => DownloadState::Cancelled,
                    _ => DownloadState::Failed,
                },
                bytes: r.get(4)?,
            })
        })?;
        rows.collect()
    }

    pub fn remove_download(&self, id: i64) -> Result<()> {
        self.history()?
            .execute("DELETE FROM downloads WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Entries of running downloads stay.
    pub fn clear_downloads(&self) -> Result<()> {
        self.history()?.execute(
            "DELETE FROM downloads WHERE state <> ?1",
            [DownloadState::Running as i64],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::PathBuf};

    fn profile(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("library-{}-{name}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn urls(visits: &[Visit]) -> Vec<&str> {
        visits.iter().map(|v| v.url.as_str()).collect()
    }

    fn mark(url: &str, title: &str, folder: &[&str]) -> Bookmark {
        Bookmark {
            url: url.into(),
            title: title.into(),
            folder: folder.iter().map(|f| (*f).into()).collect(),
            added: 1,
        }
    }

    #[test]
    fn migrations_keep_data_and_refuse_newer_files() {
        let dir = profile("migrate");
        let file = dir.join("history.sqlite");
        let old = open(&file, &HISTORY[..1]).unwrap();
        old.execute(
            "INSERT INTO pages VALUES ('https://a.example/', 'A', 1, 5)",
            [],
        )
        .unwrap();
        drop(old);
        // A step that fails leaves the version and the content as they were.
        let broken = [HISTORY[0], "CREATE TABLE half (x); CREATE TABLE pages (x);"];
        assert!(open(&file, &broken).is_err());

        let (library, complete) = Library::open(&dir);
        assert!(complete);
        assert_eq!(library.visits("", 9).unwrap()[0].title, "A");
        assert!(library.downloads().unwrap().is_empty());
        let db = library.history().unwrap();
        let half = db.query_row(
            "SELECT count(*) FROM sqlite_master WHERE name = 'half'",
            [],
            |r| r.get::<_, i64>(0),
        );
        assert_eq!(half.unwrap(), 0);
        db.pragma_update(None, "user_version", 99).unwrap();
        drop(library);

        let before = fs::read(&file).unwrap();
        let (mut library, complete) = Library::open(&dir);
        assert!(!complete);
        assert!(library.visit("https://b.example/", "", 1).is_err());
        assert_eq!(
            library
                .add_bookmarks(&[mark("https://b.example/", "B", &[])])
                .unwrap(),
            1,
            "bookmarks do not depend on the history file"
        );
        assert_eq!(urls(&library.suggest("b.ex", 9)), ["https://b.example/"]);
        drop(library);
        assert_eq!(fs::read(&file).unwrap(), before);
        fs::write(&file, "not a database, but longer than a header would be").unwrap();
        assert!(!Library::open(&dir).1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn deleted_history_leaves_no_text_behind() {
        let dir = profile("delete");
        let (library, _) = Library::open(&dir);
        library.visit("https://old.example/", "Old", 10).unwrap();
        library.visit("https://new.example/", "New", 100).unwrap();
        library
            .visit("https://secretword.example/", "", 110)
            .unwrap();
        library
            .retitle("https://secretword.example/", "Hidden title")
            .unwrap();
        library
            .visit("https://secretword.example/", "", 120)
            .unwrap();
        let all = library.visits("", 9).unwrap();
        assert_eq!(all[0].title, "Hidden title");
        assert_eq!(all.len(), 3);
        assert_eq!(library.visits("hidden secretword", 9).unwrap().len(), 1);

        library.forget("https://secretword.example/").unwrap();
        library
            .retitle("https://secretword.example/", "Hidden title")
            .unwrap();
        library.forget_since(100).unwrap();
        assert_eq!(
            urls(&library.visits("", 9).unwrap()),
            ["https://old.example/"]
        );
        library.forget_before(11).unwrap();
        assert!(library.visits("", 9).unwrap().is_empty());
        drop(library);
        for entry in fs::read_dir(&dir).unwrap() {
            let bytes = fs::read(entry.unwrap().path()).unwrap();
            for word in ["secretword", "Hidden", "old.example"] {
                assert!(!bytes.windows(word.len()).any(|w| w == word.as_bytes()));
            }
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn suggestions_match_every_word_literally_and_are_ranked() {
        let dir = profile("suggest");
        let (mut library, _) = Library::open(&dir);
        for (url, title, visits) in [
            ("https://www.rust-lang.org/", "Rust", 1),
            ("https://blog.example/rust", "About rust", 9),
            ("https://other.example/100%25_done", "100% done", 1),
            ("https://http.example/", "Protocol", 1),
        ] {
            for now in 0..visits {
                library.visit(url, title, now).unwrap();
            }
        }
        let marked = mark("https://docs.example/rust", "Rust docs", &["Dev"]);
        assert_eq!(
            library
                .add_bookmarks(&[marked.clone(), marked.clone()])
                .unwrap(),
            1
        );
        library.visit(&marked.url, "Rust docs", 3).unwrap();
        let found = library.suggest("rust", 9);
        assert_eq!(
            urls(&found),
            [
                "https://www.rust-lang.org/",
                "https://docs.example/rust",
                "https://blog.example/rust"
            ]
        );
        assert!(found[1].bookmarked && !found[2].bookmarked);
        assert_eq!(library.suggest("rust", 2).len(), 2);
        assert_eq!(library.suggest("RUST about", 9).len(), 1);
        assert_eq!(library.suggest("https://www.rust-lang.org/", 9).len(), 1);
        assert_eq!(library.suggest("0%", 9).len(), 1);
        assert_eq!(library.suggest("http", 9).len(), 1, "the scheme is ignored");
        for none in ["", "  ", "%", "r_st", "' OR 1=1 --"] {
            let count = library.suggest(none, 9).len();
            assert_eq!(count, usize::from(none == "%"), "{none:?}");
        }
        drop(library);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bookmarks_persist_and_folders_are_separate() {
        let dir = profile("marks");
        let (mut library, _) = Library::open(&dir);
        let url = "https://a.example/";
        let all = [mark(url, "A", &[]), mark(url, "A", &["One", "Two"])];
        library.add_bookmarks(&all).unwrap();
        drop(library);
        let (library, _) = Library::open(&dir);
        assert_eq!(library.bookmarks("", 9).unwrap(), all);
        assert_eq!(library.counts(), [Some(0), Some(0), Some(all.len() as i64)]);
        library.remove_bookmark(url, Some(&[])).unwrap();
        assert_eq!(library.bookmarks("", 9).unwrap(), all[1..]);
        assert!(library.is_bookmarked(url).unwrap());
        library.remove_bookmark(url, None).unwrap();
        assert!(!library.is_bookmarked(url).unwrap());
        drop(library);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn interrupted_downloads_have_failed_after_a_restart() {
        let dir = profile("downloads");
        let (library, _) = Library::open(&dir);
        let mut record = DownloadRecord {
            id: 1,
            url: "https://a.example/a.zip".into(),
            path: "C:\\a.zip".into(),
            state: DownloadState::Running,
            bytes: 0,
        };
        library.save_download(&record).unwrap();
        library.clear_downloads().unwrap();
        record.id = 2;
        library.save_download(&record).unwrap();
        record.state = DownloadState::Done;
        record.bytes = 7;
        library.save_download(&record).unwrap();
        drop(library);
        let (library, _) = Library::open(&dir);
        let list = library.downloads().unwrap();
        assert_eq!(list[0], record);
        assert_eq!((list[1].id, list[1].state), (1, DownloadState::Failed));
        library.remove_download(2).unwrap();
        library.clear_downloads().unwrap();
        assert!(library.downloads().unwrap().is_empty());
        drop(library);
        fs::remove_dir_all(dir).unwrap();
    }
}
