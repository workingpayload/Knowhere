//! The bookmark file format that all major browsers read and write.

use super::library::{Bookmark, MAX_TITLE, MAX_URL};
use browser_core::{WebAddress, label};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::Path,
};

const LIMIT: u64 = 32 * 1024 * 1024;
const MAX_BOOKMARKS: usize = 100_000;
const MAX_DEPTH: usize = 32;
/// Every bookmark has its own copy of its folder names.
const MAX_FOLDERS: usize = 64 * 1024 * 1024;
/// What a file may make us read again because of unclosed quotes.
const MAX_AGAIN: usize = LIMIT as usize;

#[derive(Default)]
pub struct Imported {
    pub bookmarks: Vec<Bookmark>,
    /// Entries that are not web addresses, such as scripts and local files.
    pub skipped: usize,
}

fn invalid(text: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, text)
}

pub fn import_bookmarks(file: &Path) -> io::Result<Imported> {
    let mut bytes = Vec::new();
    File::open(file)?.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(invalid("bookmark file too large"));
    }
    parse(&String::from_utf8_lossy(&bytes))
}

/// The text up to the next tag, then the tag without its brackets. Quoted
/// attribute values may contain brackets.
fn next_tag<'a>(rest: &mut &'a str, again: &mut usize) -> Option<(&'a str, &'a str)> {
    let start = rest.find('<')?;
    let text = &rest[..start];
    let tail = &rest[start + 1..];
    if let Some(comment) = tail.strip_prefix("!--") {
        let end = comment.find("-->").map_or(comment.len(), |i| i + 3);
        *rest = &comment[end..];
        return Some((text, ""));
    }
    let mut quote = None;
    let end = tail.char_indices().find_map(|(i, c)| {
        match quote {
            Some(q) if c == q => quote = None,
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '>' => return Some(i),
            _ => (),
        }
        None
    });
    // An unclosed quote must not swallow the rest of the file.
    let end = end.or_else(|| {
        *again += tail.len();
        tail.find('>')
    })?;
    *rest = &tail[end + 1..];
    Some((text, &tail[..end]))
}

fn attribute(tag: &str, wanted: &str) -> Option<String> {
    let mut rest = tag.split_once(char::is_whitespace)?.1;
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            return None;
        }
        let end = rest
            .find(|c: char| c == '=' || c.is_whitespace())
            .unwrap_or(rest.len());
        let name = &rest[..end];
        rest = rest[end..].trim_start();
        let mut value = "";
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''));
            (value, rest) = match quote {
                Some(q) => after[1..].split_once(q).unwrap_or((&after[1..], "")),
                None => after.split_once(char::is_whitespace).unwrap_or((after, "")),
            };
        }
        if name.eq_ignore_ascii_case(wanted) {
            return Some(decode(value));
        }
    }
}

fn decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.bytes().take(11).position(|b| b == b';');
        let entity = end.and_then(|end| {
            let name = &rest[1..end];
            let c = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => ' ',
                _ => {
                    let number = name.strip_prefix('#')?;
                    let code = match number.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16),
                        None => number.parse(),
                    };
                    char::from_u32(code.ok()?)?
                }
            };
            Some((c, end + 1))
        });
        let (c, used) = entity.unwrap_or(('&', 1));
        out.push(c);
        rest = &rest[used..];
    }
    out.push_str(rest);
    out
}

fn parse(text: &str) -> io::Result<Imported> {
    let head: String = text.chars().take(1000).collect();
    if !head.to_ascii_uppercase().contains("NETSCAPE-BOOKMARK-FILE") {
        return Err(invalid("not a bookmark file"));
    }
    let mut found = Imported::default();
    let mut rest = text;
    // Each list belongs to the heading before it. The outermost has none.
    let mut folders: Vec<Option<String>> = Vec::new();
    let mut heading: Option<String> = None;
    let mut link: Option<(Option<String>, i64)> = None;
    let mut title = String::new();
    let (mut again, mut copied) = (0, 0);
    while let Some((text, tag)) = next_tag(&mut rest, &mut again) {
        if again > MAX_AGAIN {
            return Err(invalid("damaged bookmark file"));
        }
        title.push_str(text);
        let name = tag
            .split(|c: char| c.is_whitespace())
            .next()
            .unwrap_or_default();
        match name.to_ascii_uppercase().as_str() {
            "A" => {
                let added = attribute(tag, "ADD_DATE").and_then(|d| d.parse().ok());
                link = Some((attribute(tag, "HREF"), added.unwrap_or(0)));
                title.clear();
            }
            "/A" => {
                let Some((url, added)) = link.take() else {
                    continue;
                };
                let url = url
                    .and_then(|u| WebAddress::parse(u.trim()).ok())
                    .filter(|u| u.as_str().len() <= MAX_URL);
                let names = folders.iter().flatten();
                let size: usize = names.map(|n| n.len() + size_of::<String>()).sum();
                match url {
                    Some(url)
                        if found.bookmarks.len() < MAX_BOOKMARKS
                            && copied + size <= MAX_FOLDERS =>
                    {
                        copied += size;
                        found.bookmarks.push(Bookmark {
                            url: url.as_str().into(),
                            title: label(decode(&title).trim(), MAX_TITLE),
                            folder: folders.iter().flatten().cloned().collect(),
                            added,
                        });
                    }
                    _ => found.skipped += 1,
                }
            }
            "H3" => title.clear(),
            "/H3" => {
                heading = Some(label(decode(&title).trim(), MAX_TITLE));
                title.clear();
            }
            "DL" => {
                if folders.len() >= MAX_DEPTH {
                    return Err(invalid("bookmark folders nested too deeply"));
                }
                folders.push(heading.take().filter(|h| !h.is_empty()));
            }
            "/DL" => {
                folders.pop();
            }
            _ => (),
        }
    }
    Ok(found)
}

fn encode(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// `bookmarks` must be sorted by folder.
fn render(bookmarks: &[Bookmark]) -> String {
    let mut out = String::from(
        "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n\
         <META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n\
         <TITLE>Bookmarks</TITLE>\n<H1>Bookmarks</H1>\n<DL><p>\n",
    );
    let mut open: &[String] = &[];
    for b in bookmarks {
        let shared = open.iter().zip(&b.folder).take_while(|(a, b)| a == b);
        let shared = shared.count();
        out.push_str(&"</DL><p>\n".repeat(open.len() - shared));
        for name in &b.folder[shared..] {
            out.push_str(&format!("<DT><H3>{}</H3>\n<DL><p>\n", encode(name)));
        }
        open = &b.folder;
        out.push_str(&format!(
            "<DT><A HREF=\"{}\" ADD_DATE=\"{}\">{}</A>\n",
            encode(&b.url),
            b.added,
            encode(&b.title)
        ));
    }
    out.push_str(&"</DL><p>\n".repeat(open.len() + 1));
    out
}

/// Replace the file only once the new one is complete.
pub fn export_bookmarks(file: &Path, bookmarks: &[Bookmark]) -> io::Result<()> {
    let mut staging = file.as_os_str().to_owned();
    staging.push(format!(".{}.tmp", std::process::id()));
    let mut out = File::create_new(&staging)?;
    let written = out
        .write_all(render(bookmarks).as_bytes())
        .and_then(|()| out.sync_all());
    drop(out);
    let result = written.and_then(|()| fs::rename(&staging, file));
    if result.is_err() {
        let _ = fs::remove_file(staging);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_files_of_other_browsers() {
        let found = parse(
            r#"<!DOCTYPE NETSCAPE-Bookmark-file-1>
<!-- <A HREF="https://comment.example/">no</A> -->
<TITLE>Bookmarks</TITLE><H1>Bookmarks</H1>
<DL><p>
    <DT><H3 ADD_DATE="1" PERSONAL_TOOLBAR_FOLDER="true">Bar &amp; more</H3>
    <DL><p>
        <DT><A HREF="https://a.example/?x=1&amp;y=2" ADD_DATE="1700000000" ICON="data:a>b">A &lt;1&gt; &#x41;&#66;</A>
        <DT><H3>Inner</H3>
        <DL><p>
            <DT><a add_date='x' href='http://b.example/'><b>B</b> &unknown; & c</a>
        </DL><p>
    </DL><p>
    <DT><A HREF="javascript:alert(1)">Script</A>
    <DT><A HREF="file:///C:/secret.txt">File</A>
    <DT><A HREF="https://user:pw@c.example/">Login</A>
    <DT><A>None</A>
    <DT><A HREF="https://c.example/">C</A>
</DL>"#,
        )
        .unwrap();
        let rows: Vec<_> = found
            .bookmarks
            .iter()
            .map(|b| {
                (
                    b.url.as_str(),
                    b.title.as_str(),
                    b.folder.join("|"),
                    b.added,
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                (
                    "https://a.example/?x=1&y=2",
                    "A <1> AB",
                    "Bar & more".into(),
                    1700000000
                ),
                (
                    "http://b.example/",
                    "B &unknown; & c",
                    "Bar & more|Inner".into(),
                    0
                ),
                ("https://c.example/", "C", String::new(), 0),
            ]
        );
        assert_eq!(found.skipped, 4);
    }

    #[test]
    fn export_can_be_imported_again() {
        let mark = |url: &str, title: &str, folder: &[&str]| Bookmark {
            url: url.into(),
            title: title.into(),
            folder: folder.iter().map(|f| (*f).into()).collect(),
            added: 5,
        };
        let all = vec![
            mark("https://a.example/?a=1&amp=2", "\"<b>&lt;", &[]),
            mark("https://b.example/", "B", &["One", "x</DL>"]),
            mark("https://c.example/", "C", &["One", "y"]),
            mark("https://d.example/", "D", &["Two"]),
        ];
        let file = std::env::temp_dir().join(format!("bookmarks-{}.html", std::process::id()));
        fs::write(&file, "old").unwrap();
        export_bookmarks(&file, &all).unwrap();
        let read = import_bookmarks(&file).unwrap();
        assert_eq!((read.bookmarks, read.skipped), (all, 0));
        fs::remove_file(file).unwrap();
    }

    #[test]
    fn hostile_files_take_little_time_and_memory() {
        let head = "<!DOCTYPE NETSCAPE-Bookmark-file-1>";
        let quotes = "<\">\"<'".repeat(200_000);
        assert!(parse(&format!("{head}{quotes}")).is_err());
        let titles = format!("{}{}", "&".repeat(2_000_000), "</H3>".repeat(200_000));
        assert!(parse(&format!("{head}{titles}")).is_ok());

        let folder = format!("<H3>{}</H3><DL>", "x".repeat(MAX_TITLE));
        let link = "<A HREF=\"https://a.example/\">A</A>";
        let count = 2 * MAX_FOLDERS / (MAX_DEPTH * MAX_TITLE);
        let file = format!("{head}{}{}", folder.repeat(MAX_DEPTH), link.repeat(count));
        let found = parse(&file).unwrap();
        let bytes = found
            .bookmarks
            .iter()
            .flat_map(|b| &b.folder)
            .map(String::len);
        assert!(bytes.sum::<usize>() <= MAX_FOLDERS);
        assert!(!found.bookmarks.is_empty() && found.skipped > 0);
    }

    #[test]
    fn damaged_files_are_refused_or_read_in_part() {
        assert!(parse("<A HREF=\"https://a.example/\">A</A>").is_err());
        let head = "<!DOCTYPE NETSCAPE-Bookmark-file-1>";
        assert!(parse(&format!("{head}{}", "<DL>".repeat(MAX_DEPTH + 1))).is_err());
        for tail in ["<", "<A HREF=\"", "<A HREF=>x</A", "</A></DL></DL>", "<!--"] {
            assert!(
                parse(&format!("{head}{tail}"))
                    .unwrap()
                    .bookmarks
                    .is_empty()
            );
        }
    }
}
