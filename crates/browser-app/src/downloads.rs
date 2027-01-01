//! Downloads. Files go to the download folder under a safe, unused name.
//! Nothing is ever opened, and private entries are never written to the disk.

use super::{
    browse, commands, library, panel, shield, start_page, state, theme::Role, toolbar, ui,
};
use browser_core::{TabId, WebAddress};
use browser_privacy::Feature;
use browser_storage::{DownloadRecord, DownloadState, FileKind, free_path, is_program, safe_name};
use cef::*;
use std::{
    cell::RefCell,
    collections::HashSet,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{LazyLock, Mutex, PoisonError},
    time::{SystemTime, UNIX_EPOCH},
};

/// A page could otherwise fill the disk while nobody looks.
const MAX_RUNNING: usize = 20;

/// Chromium reports at once when it continues a download. If it does not, it
/// cannot.
const WAKE_MS: i64 = 10_000;

/// By then Chromium has closed a file that it was writing.
const RELEASE_MS: i64 = 1000;

/// Some drives cannot store the mark.
const UNMARKED: &str = ", but Windows will not warn before it opens the file";

/// Files that running downloads will use. The worker chooses, so that two
/// downloads never get the same one.
static TAKEN: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(Mutex::default);

#[derive(Clone)]
pub struct Pending {
    tab: TabId,
    private: bool,
    /// The ID of CEF, unique for one tab while the download runs.
    key: u32,
    url: String,
    name: String,
    total: i64,
    start: BeforeDownloadCallback,
}

/// What a download does that has not ended.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Active,
    /// Paused until another one ends.
    Queued,
    /// Paused by the user.
    Paused,
    /// The connection broke. Chromium keeps the part it has.
    Broken,
}

/// What the button of a download does.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Pause,
    Start,
    Resume,
    Reveal,
    Retry,
}

impl Step {
    pub fn text(self) -> &'static str {
        match self {
            Self::Pause => "Pause",
            Self::Start => "Start now",
            Self::Resume => "Resume",
            Self::Reveal => "Show in folder",
            Self::Retry => "Try again",
        }
    }
    pub fn ended(self) -> bool {
        matches!(self, Self::Reveal | Self::Retry)
    }
}

struct Entry {
    record: DownloadRecord,
    private: bool,
    name: String,
    /// While CEF reports about it.
    live: Option<(TabId, u32)>,
    waiting: Option<BeforeDownloadCallback>,
    control: Option<DownloadItemCallback>,
    total: i64,
    speed: i64,
    reason: &'static str,
    stage: Stage,
    /// How large the file was when the connection last broke.
    part: i64,
    /// It was asked to continue, and Chromium has not reported since.
    waking: bool,
}

impl Entry {
    fn is(&self, stage: Stage) -> bool {
        self.record.state == DownloadState::Running && self.stage == stage
    }

    fn step(&self) -> Step {
        match (self.record.state, self.stage) {
            (DownloadState::Running, Stage::Active) => Step::Pause,
            (DownloadState::Running, Stage::Queued) => Step::Start,
            (DownloadState::Running, _) => Step::Resume,
            (DownloadState::Done, _) => Step::Reveal,
            _ => Step::Retry,
        }
    }
}

#[derive(Default)]
struct Downloads {
    /// The latest first.
    entries: Vec<Entry>,
    stopped: bool,
}
thread_local! {
    static DOWNLOADS: RefCell<Downloads> = RefCell::default();
}
fn downloads<T>(f: impl FnOnce(&mut Downloads) -> T) -> T {
    DOWNLOADS.with_borrow_mut(f)
}
fn entry<T>(id: i64, f: impl FnOnce(&mut Entry) -> T) -> Option<T> {
    downloads(|d| d.entries.iter_mut().find(|e| e.record.id == id).map(f))
}

pub fn restore(records: Vec<DownloadRecord>) {
    downloads(|d| {
        d.entries.extend(records.into_iter().map(|record| {
            Entry {
                name: PathBuf::from(&record.path)
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into()),
                record,
                private: false,
                live: None,
                waiting: None,
                control: None,
                total: 0,
                speed: 0,
                reason: "",
                stage: Stage::Active,
                waking: false,
                part: 0,
            }
        }));
    });
    browse::downloads_changed();
}

/// Release what CEF owns. Later reports are ignored.
pub fn stop() {
    drop(downloads(|d| {
        d.stopped = true;
        std::mem::take(&mut d.entries)
    }));
}

fn save(id: i64) {
    if !state(|s| s.prefs.save_history && !s.wiping) {
        return;
    }
    if let Some(Some(record)) = entry(id, |e| (!e.private).then(|| e.record.clone())) {
        library::run(move |l| drop(l.save_download(&record)));
    }
}

fn changed() {
    browse::downloads_changed();
    if let Some(w) = state(|s| s.window.clone()) {
        toolbar::show_running(&w);
    }
}

/// How many have not ended, also those that are paused.
pub fn running() -> usize {
    count(|_| true)
}

fn count(which: impl Fn(&Entry) -> bool) -> usize {
    downloads(|d| {
        let running = |e: &&Entry| e.record.state == DownloadState::Running;
        d.entries
            .iter()
            .filter(running)
            .filter(|e| which(e))
            .count()
    })
}

pub fn running_in(tab: TabId) -> usize {
    count(|e| e.live.is_some_and(|l| l.0 == tab))
}

// ---- Start ----

wrap_download_handler! {
    pub struct Handler { id: TabId }
    impl DownloadHandler {
        fn can_download(
            &self,
            _browser: Option<&mut Browser>,
            _url: Option<&CefString>,
            _method: Option<&CefString>,
        ) -> i32 {
            1
        }
        fn on_before_download(
            &self,
            _browser: Option<&mut Browser>,
            item: Option<&mut DownloadItem>,
            name: Option<&CefString>,
            callback: Option<&mut BeforeDownloadCallback>,
        ) -> i32 {
            // CEF cancels a download whose callback is dropped.
            if let (Some(item), Some(callback)) = (item, callback)
                && !downloads(|d| d.stopped)
                && let Some(private) = state(|s| {
                    (!s.wiping).then(|| s.tabs.get(self.id).map(|t| t.private)).flatten()
                })
            {
                request(Pending {
                    tab: self.id,
                    private,
                    key: item.id(),
                    url: CefString::from(&item.url()).to_string(),
                    name: safe_name(&name.map(ToString::to_string).unwrap_or_default()),
                    total: item.total_bytes(),
                    start: callback.clone(),
                });
            }
            1
        }
        fn on_download_updated(
            &self,
            _browser: Option<&mut Browser>,
            item: Option<&mut DownloadItem>,
            callback: Option<&mut DownloadItemCallback>,
        ) {
            if let Some(item) = item
                && !downloads(|d| d.stopped)
            {
                update(self.id, item, callback);
            }
        }
    }
}

fn short(name: &str) -> String {
    let count = name.chars().count();
    if count <= 50 {
        return name.to_owned();
    }
    // The end tells the type of the file.
    let head: String = name.chars().take(30).collect();
    let tail: String = name.chars().skip(count - 19).collect();
    format!("{head}\u{2026}{tail}")
}

/// Chromium tries again by itself when a connection breaks, and asks once more
/// where the file goes.
fn resumed(pending: &Pending) -> bool {
    let live = Some((pending.tab, pending.key));
    let path = downloads(|d| {
        let e = d.entries.iter_mut().find(|e| e.live == live)?;
        if e.record.path.is_empty() {
            e.waiting = Some(pending.start.clone());
        }
        Some(e.record.path.clone())
    });
    if let Some(path) = path.as_ref().filter(|p| !p.is_empty()) {
        pending.start.cont(Some(&CefString::from(path.as_str())), 0);
    }
    path.is_some()
}

fn request(pending: Pending) {
    if resumed(&pending) {
        return;
    }
    let tab = pending.tab;
    let page = WebAddress::parse(&pending.url).ok();
    let from = page
        .as_ref()
        .map_or("this page".into(), |u| panel::short(u.host()));
    let open = page.is_some_and(|u| {
        u.upgraded().is_some() && shield::active(Feature::Https, u.host(), pending.private)
    });
    let name = short(&pending.name);
    if running() >= MAX_RUNNING {
        panel::tell(
            tab,
            format!("{name} was not downloaded: {MAX_RUNNING} others are not finished."),
            Some(panel::Act::Downloads),
        );
    } else if open {
        panel::tell(
            tab,
            format!("{name} comes without encryption. Others could have replaced it."),
            Some(panel::Act::Download(pending)),
        );
    } else if is_program(&pending.name) {
        panel::tell(
            tab,
            format!("{name} from {from} is a program and could harm this computer."),
            Some(panel::Act::Download(pending)),
        );
    } else {
        begin(pending);
    }
    // This tab was only opened for the download and has no page of its own.
    if state(|s| s.tabs.get(tab).is_some_and(|t| t.page.address.is_empty())) {
        ui::later(move || {
            let private = state(|s| s.tabs.get(tab).is_some_and(|t| t.private));
            let start = start_page(private);
            let view = state(|s| s.views.get(&tab).cloned());
            if let Some(frame) = view.and_then(|v| v.browser()).and_then(|b| b.main_frame()) {
                frame.load_url(Some(&CefString::from(start.as_str())));
            }
        });
    }
}

/// The user agreed, or nobody has to be asked.
pub fn begin(pending: Pending) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_micros() as i64);
    let folder = folder(pending.private);
    let name = pending.name.clone();
    let stage = if full() { Stage::Queued } else { Stage::Active };
    let id = downloads(|d| {
        let id = d
            .entries
            .iter()
            .map(|e| e.record.id + 1)
            .fold(now, i64::max);
        d.entries.insert(
            0,
            Entry {
                record: DownloadRecord {
                    id,
                    url: pending.url,
                    path: String::new(),
                    state: DownloadState::Running,
                    bytes: 0,
                },
                private: pending.private,
                name: pending.name,
                live: Some((pending.tab, pending.key)),
                waiting: Some(pending.start),
                control: None,
                total: pending.total,
                speed: 0,
                reason: "",
                stage,
                waking: false,
                part: 0,
            },
        );
        id
    });
    changed();
    library::run(move |_| {
        let path = folder.filter(|f| std::fs::create_dir_all(f).is_ok());
        let path = path.and_then(|folder| {
            let mut taken = TAKEN.lock().unwrap_or_else(PoisonError::into_inner);
            let path = free_path(&folder, &name, |p| taken.contains(p))?;
            taken.insert(path.clone());
            Some(path)
        });
        ui::later(move || ready(id, path));
    });
}

fn ready(id: i64, path: Option<PathBuf>) {
    let start = entry(id, |e| e.waiting.take()).flatten();
    let Some(path) = path else {
        return finish(
            id,
            DownloadState::Failed,
            "the download folder cannot be used",
        );
    };
    let (Some(start), Some(text)) = (start, path.to_str()) else {
        // Cancelled in the meantime.
        return release(path);
    };
    let Some((name, tab, waits)) = entry(id, |e| {
        e.record.path = text.to_owned();
        if let Some(name) = path.file_name() {
            e.name = name.to_string_lossy().into();
        }
        (short(&e.name), e.live.map(|l| l.0), e.is(Stage::Queued))
    }) else {
        return;
    };
    save(id);
    start.cont(Some(&CefString::from(text)), 0);
    tell(
        tab,
        if waits {
            format!("{name} waits until another download ends")
        } else {
            format!("Downloading {name}")
        },
        Some(panel::Act::Downloads),
    );
    changed();
}

fn release(path: PathBuf) {
    TAKEN
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&path);
}

/// The folder that Chromium knows as the download folder of this user.
fn folder(private: bool) -> Option<PathBuf> {
    let context = state(|s| {
        if private {
            s.private.clone()
        } else {
            s.regular.clone()
        }
    });
    let chosen = context
        .and_then(|c| c.preference(Some(&CefString::from("download.default_directory"))))
        .map(|v| PathBuf::from(CefString::from(&v.string()).to_string()))
        .filter(|p| p.is_absolute());
    chosen.or_else(|| Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join("Downloads")))
}

/// In the tab of the download, or in the active one when that is gone. An open
/// question stays: replacing it would cancel what it asks about.
fn tell(tab: Option<TabId>, text: String, act: Option<panel::Act>) {
    let tab = state(|s| tab.filter(|t| s.tabs.get(*t).is_some()).or(s.tabs.active));
    if let Some(tab) = tab.filter(|t| !panel::asks(*t)) {
        panel::tell(tab, text, act);
    }
}

// ---- Progress ----

fn describe(reason: i32) -> &'static str {
    match reason {
        3 => "the disk is full",
        2 => "Windows denied access to the folder",
        7 | 11 | 12 => "Windows or a security program blocked it",
        1..=19 => "the file could not be written",
        20..=29 => "the connection was lost",
        30..=39 => "the server did not deliver it",
        _ => "it was interrupted",
    }
}

/// Whether Chromium can go on where it stopped.
fn can_continue(reason: i32) -> bool {
    matches!(reason, 3 | 20..=23 | 30 | 37)
}

fn update(tab: TabId, item: &DownloadItem, callback: Option<&mut DownloadItemCallback>) {
    let live = Some((tab, item.id()));
    let Some((id, hold)) = downloads(|d| {
        let e = d.entries.iter_mut().find(|e| e.live == live)?;
        let mut hold = None;
        if item.is_in_progress() != 0 {
            e.waking = false;
            if e.stage == Stage::Broken {
                e.stage = Stage::Active;
            }
            // Before it has a file, Chromium collects the data elsewhere.
            let wanted = e.stage != Stage::Active;
            if !e.record.path.is_empty() && wanted != (item.is_paused() != 0) {
                hold = Some(wanted);
            }
        }
        if item.is_interrupted() != 0 && item.received_bytes() > 0 {
            e.part = item.received_bytes();
        }
        e.record.bytes = item.received_bytes();
        e.total = item.total_bytes();
        e.speed = item.current_speed();
        if let Some(callback) = &callback {
            e.control = Some((*callback).clone());
        }
        Some((e.record.id, hold))
    }) else {
        return;
    };
    if item.is_complete() != 0 {
        let path = entry(id, |e| {
            e.live = None;
            e.record.path.clone()
        });
        library::run(move |_| {
            // Windows then warns before it opens the file. Chromium would also
            // note the address there, which outlives the download list.
            let marked = path.is_some_and(|path| {
                let mark = "[ZoneTransfer]\r\nZoneId=3\r\n";
                std::fs::write(format!("{path}:Zone.Identifier"), mark).is_ok()
            });
            let problem = if marked { "" } else { UNMARKED };
            ui::later(move || {
                entry(id, |e| e.live = live);
                finish(id, DownloadState::Done, problem);
            });
        });
    } else if item.is_canceled() != 0 {
        finish(id, DownloadState::Cancelled, "");
    } else if item.is_interrupted() != 0 {
        let reason = item.interrupt_reason().get_raw();
        if can_continue(reason) && entry(id, |e| e.control.is_some()) == Some(true) {
            return broke(id, describe(reason));
        }
        // Chromium would keep the part it has.
        if let Some(callback) = callback {
            callback.cancel();
        }
        finish(id, DownloadState::Failed, describe(reason));
    } else {
        match (hold, callback) {
            (Some(true), Some(callback)) => callback.pause(),
            (Some(false), Some(callback)) => callback.resume(),
            _ => (),
        }
        changed();
    }
}

/// The part that arrived stays until the user resumes or cancels. One that
/// waits anyway keeps waiting.
fn broke(id: i64, reason: &'static str) {
    let Some(Some((name, tab))) = entry(id, |e| {
        e.waking = false;
        e.speed = 0;
        e.is(Stage::Active).then(|| {
            e.stage = Stage::Broken;
            e.reason = reason;
            (short(&e.name), e.live.map(|l| l.0))
        })
    }) else {
        return;
    };
    tell(
        tab,
        format!("{name} stopped: {reason}. You can resume it."),
        Some(panel::Act::Downloads),
    );
    advance();
    changed();
}

/// Chromium leaves the part of a file whose connection broke. Another size means
/// that it is not that part. Whether nothing is left to do.
fn discard(path: &Path, size: i64) -> bool {
    match std::fs::metadata(path) {
        Ok(m) if m.is_file() && m.len() as i64 == size => std::fs::remove_file(path).is_ok(),
        Ok(_) => false,
        Err(_) => true,
    }
}

fn finish(id: i64, to: DownloadState, reason: &'static str) {
    let Some(Some((name, path, tab, part))) = entry(id, |e| {
        if e.record.state != DownloadState::Running {
            return None;
        }
        let tab = e.live.take().map(|l| l.0);
        e.record.state = to;
        e.reason = reason;
        e.waiting = None;
        e.control = None;
        let path = PathBuf::from(&e.record.path);
        Some((short(&e.name), path, tab, e.part))
    }) else {
        return;
    };
    if to != DownloadState::Done && part > 0 && !discard(&path, part) {
        let path = path.clone();
        ui::post_after(ui::Cmd::call(move || _ = discard(&path, part)), RELEASE_MS);
    }
    release(path);
    save(id);
    match to {
        DownloadState::Done => tell(
            tab,
            format!("{name} was downloaded{reason}"),
            Some(panel::Act::Reveal(id)),
        ),
        DownloadState::Failed => tell(
            tab,
            format!("{name} was not downloaded: {reason}"),
            Some(panel::Act::Downloads),
        ),
        _ => (),
    }
    advance();
    changed();
}

// ---- Queue ----

fn full() -> bool {
    let limit = state(|s| s.prefs.downloads_at_once);
    count(|e| e.is(Stage::Active)) >= limit.into()
}

/// Start what waited longest while there is room.
fn advance() {
    while !full() {
        let next = downloads(|d| {
            let waiting = d.entries.iter().rev().find(|e| e.is(Stage::Queued));
            waiting.map(|e| e.record.id)
        });
        let Some(id) = next else { return };
        wake(id);
    }
}

fn wake(id: i64) {
    // CEF may report before this returns.
    let control = entry(id, |e| {
        e.stage = Stage::Active;
        e.reason = "";
        e.waking = e.control.is_some();
        e.control.clone()
    });
    let Some(control) = control.flatten() else {
        return;
    };
    control.resume();
    let look = move || {
        if entry(id, |e| e.waking && e.is(Stage::Active)) == Some(true) {
            let control = entry(id, |e| e.control.clone()).flatten();
            finish(id, DownloadState::Failed, "it cannot be continued");
            if let Some(control) = control {
                control.cancel();
            }
        }
    };
    ui::post_after(ui::Cmd::call(look), WAKE_MS);
}

fn pause(id: i64) {
    let control = entry(id, |e| {
        if !e.is(Stage::Active) && !e.is(Stage::Queued) {
            return None;
        }
        e.stage = Stage::Paused;
        e.waking = false;
        e.speed = 0;
        e.control.clone()
    });
    // Without one, the next report pauses it.
    if let Some(control) = control.flatten() {
        control.pause();
    }
}

/// Whether there is something to pause, otherwise whether to resume.
pub fn can_pause() -> Option<bool> {
    let pausable = count(|e| e.step() != Step::Resume);
    (running() > 0).then_some(pausable > 0)
}

pub fn toggle_all() {
    let Some(pausing) = can_pause() else { return };
    let ids: Vec<_> = downloads(|d| {
        let open = d.entries.iter_mut().filter(|e| !e.step().ended());
        open.map(|e| {
            if !pausing {
                e.stage = Stage::Queued;
            }
            e.record.id
        })
        .collect()
    });
    if pausing {
        ids.into_iter().for_each(pause);
    } else {
        advance();
    }
    changed();
}

pub fn choose(at: usize) {
    state(|s| s.prefs.downloads_at_once = commands::AT_ONCE_CHOICES[at].0);
    library::save_preferences();
    advance();
    changed();
}

// ---- Actions ----

pub fn step(id: i64, step: Step) {
    // The list may be older than the download.
    if entry(id, |e| e.step()) != Some(step) {
        return;
    }
    match step {
        Step::Pause => {
            pause(id);
            advance();
            changed();
        }
        // What the user asks for does not wait for others.
        Step::Start | Step::Resume => {
            wake(id);
            changed();
        }
        Step::Reveal => reveal(Some(id)),
        Step::Retry => retry(id),
    }
}

pub fn cancel(id: i64) {
    let control = entry(id, |e| e.control.clone()).flatten();
    // CEF may report the end before this returns, or not at all.
    finish(id, DownloadState::Cancelled, "");
    if let Some(control) = control {
        control.cancel();
    }
}

fn cancel_where(which: impl Fn(&Entry) -> bool) {
    let ids: Vec<_> = downloads(|d| {
        let entries = d.entries.iter();
        let running = entries.filter(|e| e.record.state == DownloadState::Running);
        running.filter(|e| which(e)).map(|e| e.record.id).collect()
    });
    ids.into_iter().for_each(cancel);
}
pub fn cancel_all() {
    cancel_where(|_| true);
}
pub fn cancel_private() {
    cancel_where(|e| e.private);
}
pub fn cancel_in(tab: TabId) {
    cancel_where(|e| e.live.is_some_and(|l| l.0 == tab));
}

pub fn private_ended() {
    cancel_private();
    downloads(|d| d.entries.retain(|e| !e.private));
    changed();
}

fn retry(id: i64) {
    let Some((url, private)) = entry(id, |e| (e.record.url.clone(), e.private)) else {
        return;
    };
    // A tab of the other kind would use the wrong cookies and list.
    let tab = state(|s| {
        let items = s.tabs.items.iter();
        let mut fit = items
            .filter(|t| t.private == private && s.views.contains_key(&t.id) && !t.page.loading);
        let active = s.tabs.active;
        fit.clone()
            .find(|t| Some(t.id) == active)
            .or_else(|| fit.next())
            .map(|t| t.id)
    });
    let host = tab
        .and_then(|t| state(|s| s.views.get(&t).cloned()))
        .and_then(|v| v.browser())
        .and_then(|b| b.host());
    match host {
        Some(host) if WebAddress::parse(&url).is_ok() => {
            remove(id);
            host.start_download(Some(&CefString::from(url.as_str())));
        }
        Some(_) => tell(tab, "Start this download again from its page.".into(), None),
        None => tell(None, "Open a regular tab to try again.".into(), None),
    }
}

/// Show the file in its folder, or the folder alone.
pub fn reveal(id: Option<i64>) {
    let Some(explorer) =
        std::env::var_os("SystemRoot").map(|w| PathBuf::from(w).join("explorer.exe"))
    else {
        return;
    };
    let path = match id {
        Some(id) => entry(id, |e| PathBuf::from(&e.record.path)),
        None => folder(false),
    };
    let Some(path) = path.filter(|p| p.is_absolute()) else {
        return;
    };
    library::run(move |_| {
        if !path.exists() {
            return library::report("The file is no longer there.".into());
        }
        let select = if id.is_some() { "/select," } else { "" };
        // Windows paths cannot contain a quotation mark.
        let _ = Command::new(explorer)
            .raw_arg(format!("{select}\"{}\"", path.display()))
            .spawn();
    });
}

/// Only from the list. The file stays.
pub fn remove(id: i64) {
    let removed = downloads(|d| {
        let gone = |e: &Entry| e.record.id == id && e.record.state != DownloadState::Running;
        let at = d.entries.iter().position(gone)?;
        Some(d.entries.remove(at))
    });
    if removed.is_some_and(|e| !e.private) {
        library::run(move |l| drop(l.remove_download(id)));
    }
    changed();
}

pub fn clear() {
    downloads(|d| {
        d.entries
            .retain(|e| e.record.state == DownloadState::Running)
    });
    library::run(|l| {
        if l.clear_downloads().is_err() {
            library::report("The data could not be deleted.".into());
        }
    });
    changed();
}

// ---- List ----

pub struct Line {
    pub id: i64,
    pub text: String,
    pub step: Step,
    /// How much of it is there, if it has not ended and the size is known.
    pub share: Option<f32>,
    pub tone: Role,
}

fn size(bytes: i64) -> String {
    let bytes = bytes.max(0) as f64;
    match bytes {
        b if b < 1e3 => format!("{b} bytes"),
        b if b < 1e6 => format!("{:.0} KB", b / 1e3),
        b if b < 1e9 => format!("{:.1} MB", b / 1e6),
        b => format!("{:.2} GB", b / 1e9),
    }
}

fn left(seconds: i64) -> String {
    match seconds {
        s if s < 60 => format!("{} s left", s.max(1)),
        s if s < 3600 => format!("{} min left", s / 60),
        s if s < 48 * 3600 => format!("{} h {} min left", s / 3600, s % 3600 / 60),
        s => format!("{} days left", s / 86400),
    }
}

pub fn lines(query: &str, kind: Option<FileKind>) -> Vec<Line> {
    let query = query.to_lowercase();
    downloads(|d| {
        let fits = |e: &&Entry| {
            kind.is_none_or(|k| FileKind::of(&e.name) == k)
                && query.split_whitespace().all(|w| {
                    e.name.to_lowercase().contains(w) || e.record.url.to_lowercase().contains(w)
                })
        };
        let lines = d.entries.iter().filter(fits).map(|e| {
            let bytes = size(e.record.bytes);
            let known = e.record.state == DownloadState::Running && e.total > 0;
            let part = if known {
                format!("{bytes} of {}", size(e.total))
            } else {
                bytes.clone()
            };
            let status = match e.record.state {
                DownloadState::Running => match e.stage {
                    Stage::Active if known && e.speed > 0 => {
                        let rest = left((e.total - e.record.bytes) / e.speed);
                        format!("{part}, {}/s, {rest}", size(e.speed))
                    }
                    Stage::Active => format!("{part}, {}/s", size(e.speed)),
                    Stage::Queued => format!("waiting, {part}"),
                    Stage::Paused => format!("paused at {part}"),
                    Stage::Broken => format!("stopped at {part}: {}", e.reason),
                },
                DownloadState::Done => bytes,
                DownloadState::Cancelled => "cancelled".into(),
                DownloadState::Failed if e.reason.is_empty() => "not finished".into(),
                DownloadState::Failed => format!("failed: {}", e.reason),
            };
            let host = WebAddress::parse(&e.record.url).map_or_else(
                |_| String::new(),
                |u| format!("  \u{2014}  {}", panel::short(u.host())),
            );
            let private = if e.private { "Private: " } else { "" };
            Line {
                id: e.record.id,
                text: format!("{private}{}  \u{2014}  {status}{host}", e.name),
                step: e.step(),
                share: known.then(|| (e.record.bytes as f32 / e.total as f32).clamp(0.0, 1.0)),
                tone: match e.stage {
                    Stage::Active => Role::Accent,
                    Stage::Broken => Role::Warning,
                    _ => Role::Quiet,
                },
            }
        });
        lines.collect()
    })
}
