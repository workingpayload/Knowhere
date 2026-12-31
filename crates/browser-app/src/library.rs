//! History, bookmarks and preferences on their way to the disk. One worker
//! thread owns the databases, so no CEF thread waits for them.

use super::{
    browse, commands, data, downloads, panel, shield, state,
    theme::{self, Role},
    ui,
};
use browser_core::{TabId, WebAddress};
use browser_storage::{Bookmark, Library};
use cef::*;
use std::{
    cell::RefCell,
    collections::HashMap,
    path::PathBuf,
    sync::mpsc::{Sender, channel},
    thread::JoinHandle,
    time::{SystemTime, UNIX_EPOCH},
};

const HOUR: i64 = 60 * 60;
const KEEP: i64 = 90 * 24 * HOUR;
const NOT_SAVED: &str = "The change could not be saved.";

type Job = Box<dyn FnOnce(&mut Library) + Send>;

#[derive(Default)]
struct Pages {
    worker: Option<(Sender<Job>, JoinHandle<()>)>,
    /// The address each tab added to the history last.
    recorded: HashMap<TabId, String>,
    /// The address that the star button shows, and whether it is bookmarked.
    star: (String, bool),
}
thread_local! {
    static PAGES: RefCell<Pages> = RefCell::default();
}
fn pages<T>(f: impl FnOnce(&mut Pages) -> T) -> T {
    PAGES.with_borrow_mut(f)
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

pub fn start(profile: PathBuf) -> bool {
    let (jobs, inbox) = channel::<Job>();
    let worker = std::thread::Builder::new()
        .name("library".into())
        .spawn(move || {
            let (mut library, _) = Library::open(&profile);
            let _ = library.forget_before(now() - KEEP);
            let list = library.downloads().unwrap_or_default();
            ui::later(move || downloads::restore(list));
            for job in inbox {
                job(&mut library);
            }
        });
    let Ok(worker) = worker else { return false };
    // Tabs of the last session return without another visit.
    let restored = state(|s| {
        let tabs = s.tabs.items.iter().filter(|t| !t.private);
        tabs.filter_map(|t| match &t.destination {
            browser_core::Destination::Web(url) => Some((t.id, url.as_str().to_owned())),
            browser_core::Destination::StartPage => None,
        })
        .collect()
    });
    pages(|p| {
        p.worker = Some((jobs, worker));
        p.recorded = restored;
    });
    true
}

/// Wait for all jobs. Call while CEF still accepts tasks.
pub fn stop() {
    if let Some((jobs, worker)) = pages(|p| p.worker.take()) {
        drop(jobs);
        let _ = worker.join();
    }
}

pub fn run(job: impl FnOnce(&mut Library) + Send + 'static) {
    pages(|p| {
        if let Some((jobs, _)) = &p.worker {
            let _ = jobs.send(Box::new(job));
        }
    });
}

/// Tell the user in the active tab. Callable from the worker.
pub fn report(text: String) {
    ui::later(move || {
        if let Some(tab) = state(|s| s.tabs.active) {
            panel::tell(tab, text, None);
        }
    });
}

fn check<T, E>(result: Result<T, E>) -> Option<T> {
    if result.is_err() {
        report(NOT_SAVED.into());
    }
    result.ok()
}

pub fn save_preferences() {
    let (prefs, profile) = state(|s| (s.prefs.clone(), s.profile.clone()));
    run(move |_| {
        check(prefs.save(&profile));
    });
}

// ---- History ----

/// A regular tab finished a page, moved inside it, or learned its title.
pub fn seen(id: TabId, titled: bool) {
    let page = state(|s| {
        let tab = s.tabs.get(id)?;
        let page = &tab.page;
        let keep = !tab.private
            && !s.wiping
            && s.prefs.save_history
            && !page.loading
            && page.error_code.is_none()
            && WebAddress::parse(&page.address).is_ok();
        keep.then(|| (page.address.clone(), page.title.clone()))
    });
    let Some((url, title)) = page else { return };
    let known = pages(|p| p.recorded.get(&id) == Some(&url));
    if known && titled {
        run(move |l| drop(l.retitle(&url, &title)));
    } else if !known && !titled {
        pages(|p| p.recorded.insert(id, url.clone()));
        run(move |l| drop(l.visit(&url, &title, now())));
    }
}

pub fn closed(id: TabId) {
    pages(|p| p.recorded.remove(&id));
}

fn forget(what: impl FnOnce(&Library) -> bool + Send + 'static, done: &'static str) {
    data::forget_use();
    // Its hosts tell which kinds of pages were visited.
    shield::reset_counts(false);
    run(move |l| {
        let text = if what(l) {
            done
        } else {
            "The data could not be deleted."
        };
        report(text.into());
        ui::later(browse::reload);
    });
}

pub fn forget_hour() {
    forget(
        |l| l.forget_since(now() - HOUR).is_ok(),
        "The history of the last hour was deleted.",
    );
}

pub fn forget_all() {
    forget(
        |l| l.forget_since(i64::MIN).is_ok(),
        "The history was deleted.",
    );
}

pub fn forget_page(url: String) {
    run(move |l| {
        check(l.forget(&url));
        ui::later(browse::reload);
    });
}

pub fn toggle_saving() {
    let on = state(|s| {
        s.prefs.save_history = !s.prefs.save_history;
        s.prefs.save_history
    });
    save_preferences();
    report(
        if on {
            "New pages and downloads are saved again."
        } else {
            "New pages and downloads are not saved. Earlier entries stay until you delete them."
        }
        .into(),
    );
}

// ---- Bookmarks ----

/// The active page, if it can be bookmarked.
fn page() -> Option<(String, String)> {
    state(|s| {
        let page = &s.tabs.get(s.tabs.active?)?.page;
        WebAddress::parse(&page.address).ok()?;
        Some((page.address.clone(), page.title.clone()))
    })
}

pub fn show_star(w: &Window) {
    let url = page().map(|p| p.0).unwrap_or_default();
    if pages(|p| p.star.0 != url) {
        pages(|p| p.star = (url.clone(), false));
        if !url.is_empty() {
            run(move |l| {
                let on = l.is_bookmarked(&url).unwrap_or_default();
                ui::later(move || {
                    if pages(|p| {
                        let same = p.star.0 == url;
                        if same {
                            p.star.1 = on;
                        }
                        same
                    }) {
                        paint();
                    }
                });
            });
        }
    }
    paint_on(w);
}

fn paint() {
    if let Some(w) = state(|s| s.window.clone()) {
        paint_on(&w);
    }
}

fn paint_on(w: &Window) {
    let Some(b) = ui::label(w, commands::STAR) else {
        return;
    };
    let (enabled, on) = pages(|p| (!p.star.0.is_empty(), p.star.1));
    let name = if on {
        "Remove this bookmark"
    } else {
        "Bookmark this page"
    };
    b.set_enabled(enabled.into());
    b.set_text(Some(&CefString::from(if on {
        "\u{2605}"
    } else {
        "\u{2606}"
    })));
    b.set_enabled_text_colors(theme::color(if on { Role::Warning } else { Role::Text }));
    b.set_tooltip_text(Some(&CefString::from(name)));
    b.set_accessible_name(Some(&CefString::from(name)));
}

fn bookmarks_changed() {
    pages(|p| p.star = Default::default());
    if let Some(w) = state(|s| s.window.clone()) {
        show_star(&w);
    }
    browse::reload();
}

pub fn toggle_bookmark() {
    let Some((url, title)) = page() else { return };
    run(move |l| {
        let done = match l.is_bookmarked(&url) {
            Ok(true) => l.remove_bookmark(&url, None),
            Ok(false) => {
                let title = if title.is_empty() { url.clone() } else { title };
                l.add_bookmarks(&[Bookmark {
                    url,
                    title,
                    folder: Vec::new(),
                    added: now(),
                }])
                .map(|_| ())
            }
            Err(e) => Err(e),
        };
        check(done);
        ui::later(bookmarks_changed);
    });
}

pub fn remove_bookmark(bookmark: Bookmark) {
    run(move |l| {
        check(l.remove_bookmark(&bookmark.url, Some(&bookmark.folder)));
        ui::later(bookmarks_changed);
    });
}

/// Choose the file to import from or to export to.
pub fn choose_file(import: bool) {
    let Some(host) = ui::viewport()
        .and_then(|v| v.browser())
        .and_then(|b| b.host())
    else {
        return;
    };
    let mut kinds = CefStringList::new();
    kinds.append(".html");
    kinds.append(".htm");
    let (mode, title, name) = if import {
        (FileDialogMode::OPEN, "Import bookmarks", "")
    } else {
        (FileDialogMode::SAVE, "Export bookmarks", "bookmarks.html")
    };
    host.run_file_dialog(
        mode,
        Some(&CefString::from(title)),
        Some(&CefString::from(name)),
        Some(&mut kinds),
        Some(&mut Chosen::new(import)),
    );
}

wrap_run_file_dialog_callback! {
    struct Chosen { import: bool }
    impl RunFileDialogCallback {
        fn on_file_dialog_dismissed(&self, paths: Option<&mut CefStringList>) {
            let paths = paths.map(std::mem::take).into_iter().flatten();
            let Some(file) = paths.map(PathBuf::from).next() else {
                return;
            };
            if self.import {
                run(move |l| import(l, file));
            } else {
                run(move |l| export(l, file));
            }
        }
    }
}

fn import(library: &mut Library, file: PathBuf) {
    let Ok(found) = browser_storage::import_bookmarks(&file) else {
        return report("The file could not be read as bookmarks. Nothing was changed.".into());
    };
    let Some(added) = check(library.add_bookmarks(&found.bookmarks)) else {
        return;
    };
    let mut text = format!("Imported bookmarks: {added}.");
    let known = found.bookmarks.len() - added;
    if known > 0 {
        text.push_str(&format!(" Already there: {known}."));
    }
    if found.skipped > 0 {
        text.push_str(&format!(
            " Skipped, because they are not web addresses: {}.",
            found.skipped
        ));
    }
    report(text);
    ui::later(bookmarks_changed);
}

fn export(library: &mut Library, file: PathBuf) {
    let done = library
        .bookmarks("", usize::from(u16::MAX) * 16)
        .ok()
        .filter(|all| browser_storage::export_bookmarks(&file, all).is_ok());
    report(match done {
        Some(all) => format!("Exported bookmarks: {}.", all.len()),
        None => "The bookmarks could not be exported.".into(),
    });
}
