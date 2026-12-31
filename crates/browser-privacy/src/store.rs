use crate::Filters;
use std::{
    fs::{self, File},
    io::{self, ErrorKind, Read, Write},
    panic,
    path::Path,
    time::SystemTime,
};

pub const CUSTOM: &str = "custom.txt";
const MARK: &str = "! saved ";
/// Largest accepted filter list download.
pub const MAX_LIST: usize = 16 * 1024 * 1024;
const MAX_CUSTOM: usize = 1024 * 1024;
const MAX_CACHE: usize = 128 * 1024 * 1024;

/// The two downloaded lists. Custom rules apply to both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    Ads,
    /// Used for network requests only.
    Trackers,
}

impl List {
    pub const ALL: [Self; 2] = [Self::Ads, Self::Trackers];

    fn current(self) -> &'static str {
        match self {
            Self::Ads => "list.txt",
            Self::Trackers => "trackers.txt",
        }
    }
    fn previous(self) -> &'static str {
        match self {
            Self::Ads => "list.previous.txt",
            Self::Trackers => "trackers.previous.txt",
        }
    }
    fn cache(self) -> &'static str {
        match self {
            Self::Ads => "engine.dat",
            Self::Trackers => "trackers.dat",
        }
    }
    fn pages(self) -> bool {
        self == Self::Ads
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    /// No usable list. Only custom rules apply.
    #[default]
    Missing,
    Current,
    /// The current list was damaged, so the last good one is in use.
    Previous,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub source: Source,
    pub rules: usize,
    pub updated: Option<SystemTime>,
    pub custom_rules: usize,
    /// The custom rules file exists but could not be used.
    pub custom_failed: bool,
    pub cached: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejected {
    TooLarge,
    NotAList,
    /// Much smaller than the list in use, so probably truncated.
    TooFewRules,
    Unusable,
    NotSaved,
}

/// FNV-1a. Detects damaged or changed files; it is not a security check.
fn hash(parts: &[&[u8]]) -> u64 {
    let mut value = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for byte in part.iter().chain(&[0xff]) {
            value = (value ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3);
        }
    }
    value
}

fn read(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(io::Error::new(ErrorKind::InvalidData, "file too large"));
    }
    Ok(bytes)
}

pub(crate) fn write(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let staging = dir.join(format!(".{name}-{}.tmp", std::process::id()));
    let mut file = File::create(&staging)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let result = written.and_then(|()| fs::rename(&staging, dir.join(name)));
    if result.is_err() {
        let _ = fs::remove_file(staging);
    }
    result
}

fn count(text: &str) -> usize {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with(['!', '[']))
        .count()
}

struct Saved {
    text: String,
    url: String,
    updated: Option<SystemTime>,
}

/// Saved lists start with a line holding their checksum and source address.
fn load_list(path: &Path) -> Option<Saved> {
    let mut text = String::from_utf8(read(path, MAX_LIST + 16 * 1024).ok()?).ok()?;
    let (head, body) = text.split_once('\n')?;
    let (sum, url) = head.strip_prefix(MARK)?.split_once(' ')?;
    if u64::from_str_radix(sum, 16).ok()? != hash(&[body.as_bytes()]) {
        return None;
    }
    let url = url.to_owned();
    text.drain(..head.len() + 1);
    Some(Saved {
        text,
        url,
        updated: fs::metadata(path).and_then(|m| m.modified()).ok(),
    })
}

fn compile(list: &str, custom: &str, pages: bool) -> Option<Filters> {
    panic::catch_unwind(|| Filters::compile(list, custom, pages)).ok()
}

pub fn load(dir: &Path, which: List) -> (Filters, Status) {
    let pages = which.pages();
    let mut status = Status::default();
    let custom = match read(&dir.join(CUSTOM), MAX_CUSTOM).map(String::from_utf8) {
        Ok(Ok(text)) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
        _ => {
            status.custom_failed = true;
            String::new()
        }
    };
    for (name, source) in [
        (which.current(), Source::Current),
        (which.previous(), Source::Previous),
    ] {
        let Some(list) = load_list(&dir.join(name)) else {
            continue;
        };
        let key = hash(&[b"adblock 0.14.0", list.text.as_bytes(), custom.as_bytes()]).to_le_bytes();
        let cached = read(&dir.join(which.cache()), MAX_CACHE)
            .ok()
            .and_then(|bytes| {
                Filters::from_cache(bytes.strip_prefix(&key)?, &list.text, &custom, pages)
            });
        status.cached = cached.is_some();
        let Some(filters) = cached.or_else(|| compile(&list.text, &custom, pages)) else {
            continue;
        };
        if !status.cached {
            // Without a cache the next start only takes longer.
            let _ = write(
                dir,
                which.cache(),
                &[&key, filters.to_cache().as_slice()].concat(),
            );
        }
        status.source = source;
        status.rules = count(&list.text);
        status.updated = list.updated;
        status.custom_rules = count(&custom);
        return (filters, status);
    }
    match compile("", &custom, pages) {
        Some(filters) => {
            status.custom_rules = count(&custom);
            (filters, status)
        }
        None => {
            status.custom_failed = true;
            (Filters::compile("", "", pages), status)
        }
    }
}

/// Accept a downloaded list only if it is complete and compiles. The list in
/// use becomes the fallback; a damaged one never replaces a good fallback.
pub fn install(dir: &Path, which: List, url: &str, bytes: Vec<u8>) -> Result<(), Rejected> {
    let (name, previous) = (which.current(), which.previous());
    if bytes.len() > MAX_LIST {
        return Err(Rejected::TooLarge);
    }
    let text = String::from_utf8(bytes).map_err(|_| Rejected::NotAList)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let rules = count(text);
    if !text.starts_with("[Adblock") || rules == 0 || url.contains(['\r', '\n']) {
        return Err(Rejected::NotAList);
    }
    let current = load_list(&dir.join(name));
    let known = current
        .as_ref()
        .map(|l| (l.url == url, count(&l.text)))
        .or_else(|| load_list(&dir.join(previous)).map(|l| (l.url == url, count(&l.text))));
    if known.is_some_and(|(same, before)| same && rules < before / 2) {
        return Err(Rejected::TooFewRules);
    }
    if compile(text, "", which.pages()).is_none() {
        return Err(Rejected::Unusable);
    }
    // An unchanged list keeps the older fallback useful.
    if current.is_some_and(|l| l.text != text) {
        fs::rename(dir.join(name), dir.join(previous)).map_err(|_| Rejected::NotSaved)?;
    }
    let head = format!("{MARK}{:016x} {url}\n", hash(&[text.as_bytes()]));
    write(dir, name, &[head.as_bytes(), text.as_bytes()].concat()).map_err(|_| Rejected::NotSaved)
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://lists.test/l.txt";

    fn dir(name: &str) -> std::path::PathBuf {
        let path =
            std::env::temp_dir().join(format!("browser-filters-{}-{name}", std::process::id()));
        fs::create_dir(&path).unwrap();
        path
    }
    fn list(hosts: &[&str]) -> Vec<u8> {
        let mut text = String::from("[Adblock Plus 2.0]\n! Title: test\n");
        for host in hosts {
            text += &format!("||{host}^\n");
        }
        text.into_bytes()
    }
    fn blocks(f: &Filters, host: &str) -> bool {
        let url = format!("https://{host}/");
        crate::WebRequest::new(&url, "https://news.test", "script", "GET")
            .is_some_and(|r| f.blocks(&r))
    }

    #[test]
    fn updates_cache_and_rollback() {
        let dir = dir("rollback");
        let (f, status) = load(&dir, List::Ads);
        assert_eq!(status, Status::default());
        assert!(!blocks(&f, "one.test"));

        install(&dir, List::Ads, URL, list(&["one.test", "both.test"])).unwrap();
        let (_, status) = load(&dir, List::Ads);
        assert_eq!(
            (status.source, status.rules, status.cached),
            (Source::Current, 2, false)
        );
        assert!(load(&dir, List::Ads).1.cached);

        install(&dir, List::Ads, URL, list(&["two.test", "both.test"])).unwrap();
        let (f, status) = load(&dir, List::Ads);
        assert!(!status.cached && blocks(&f, "two.test") && !blocks(&f, "one.test"));

        // A changed byte falls back to the last good list.
        let mut bytes = fs::read(dir.join(List::Ads.current())).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        fs::write(dir.join(List::Ads.current()), bytes).unwrap();
        let (f, status) = load(&dir, List::Ads);
        assert_eq!(status.source, Source::Previous);
        assert!(blocks(&f, "one.test") && !blocks(&f, "two.test"));

        // The next update repairs the list and keeps the good fallback.
        install(&dir, List::Ads, URL, list(&["three.test", "both.test"])).unwrap();
        assert_eq!(load(&dir, List::Ads).1.source, Source::Current);
        assert!(
            load_list(&dir.join(List::Ads.previous()))
                .unwrap()
                .text
                .contains("one.test")
        );

        // A damaged cache is rebuilt.
        fs::write(dir.join(List::Ads.cache()), b"damaged").unwrap();
        let (f, status) = load(&dir, List::Ads);
        assert!(!status.cached && blocks(&f, "three.test"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bad_updates_leave_the_list_in_use() {
        let dir = dir("reject");
        install(
            &dir,
            List::Ads,
            URL,
            list(&["a.test", "b.test", "c.test", "d.test"]),
        )
        .unwrap();
        let before = fs::read(dir.join(List::Ads.current())).unwrap();
        for (bytes, reason) in [
            (vec![b'x'; MAX_LIST + 1], Rejected::TooLarge),
            (b"<!doctype html><p>Sign in".to_vec(), Rejected::NotAList),
            (
                b"[Adblock Plus 2.0]\n! empty\n".to_vec(),
                Rejected::NotAList,
            ),
            (vec![0xff, 0xfe], Rejected::NotAList),
            (list(&["a.test"]), Rejected::TooFewRules),
        ] {
            assert_eq!(install(&dir, List::Ads, URL, bytes), Err(reason));
            assert_eq!(fs::read(dir.join(List::Ads.current())).unwrap(), before);
        }
        // Another source may be smaller.
        install(
            &dir,
            List::Ads,
            "https://other.test/l.txt",
            list(&["a.test"]),
        )
        .unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn custom_rules_apply_without_a_list_and_change_the_cache_key() {
        let dir = dir("custom");
        fs::write(dir.join(CUSTOM), "! mine\n||mine.test^\n").unwrap();
        let (f, status) = load(&dir, List::Ads);
        assert!(blocks(&f, "mine.test"));
        assert_eq!((status.source, status.custom_rules), (Source::Missing, 1));

        install(&dir, List::Ads, URL, list(&["one.test"])).unwrap();
        load(&dir, List::Ads);
        fs::write(dir.join(CUSTOM), "@@||one.test^\n").unwrap();
        let (f, status) = load(&dir, List::Ads);
        assert!(!status.cached && !blocks(&f, "one.test"));

        // The lists do not affect each other; custom exceptions apply to both.
        install(&dir, List::Trackers, URL, list(&["one.test", "spy.test"])).unwrap();
        let (f, status) = load(&dir, List::Trackers);
        assert_eq!((status.source, status.rules), (Source::Current, 2));
        assert!(blocks(&f, "spy.test") && !blocks(&f, "one.test"));
        assert!(!blocks(&load(&dir, List::Ads).0, "spy.test"));

        fs::write(dir.join(CUSTOM), [0xff]).unwrap();
        let (f, status) = load(&dir, List::Ads);
        assert!(status.custom_failed && blocks(&f, "one.test"));
        fs::remove_dir_all(dir).unwrap();
    }
}
