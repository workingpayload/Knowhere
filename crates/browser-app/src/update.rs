//! Looks for a new version of the browser, fetches it and starts its installer.
//! What may be installed is decided in the browser-update crate.

use super::{browse, downloads, panel, state, ui};
use browser_update::{MAX_ANNOUNCEMENT, Problem, Release, Store, Version, from_hex};
use cef::*;
use std::{
    cell::RefCell,
    path::PathBuf,
    sync::{
        OnceLock,
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const ANNOUNCEMENT: &str = "update.txt";
const HOUR_MS: i64 = 60 * 60 * 1000;
/// The first pages of the user come first.
const FIRST_MS: i64 = if cfg!(debug_assertions) { 3000 } else { 60_000 };
const CHECK_MS: i64 = 60_000;
const DAY: u64 = 24 * 60 * 60;

struct Source {
    /// Ends with a slash.
    url: String,
    key: Vec<u8>,
}

/// Where updates come from, or None if this copy cannot update itself.
fn source() -> Option<&'static Source> {
    static SOURCE: OnceLock<Option<Source>> = OnceLock::new();
    SOURCE.get_or_init(find_source).as_ref()
}

fn find_source() -> Option<Source> {
    let mut url = option_env!("KNOWHERE_UPDATE_URL").map(String::from);
    let mut key = option_env!("KNOWHERE_UPDATE_KEY").map(String::from);
    if cfg!(debug_assertions) {
        url = std::env::var("KNOWHERE_TEST_UPDATE_URL").ok();
        key = std::env::var("KNOWHERE_TEST_UPDATE_KEY").ok();
    } else if !std::env::current_exe()
        .ok()?
        .with_file_name("unins000.exe")
        .exists()
    {
        // A copy without the installer has nothing that could replace it.
        return None;
    }
    let (url, key) = (url?, from_hex(key?.as_bytes())?);
    // This computer is only for tests. The signature protects both.
    let known = url.starts_with("https://") || url.starts_with("http://127.0.0.1:");
    (known && url.ends_with('/') && key.len() == 32).then_some(Source { url, key })
}

#[derive(Clone, Default)]
enum Status {
    #[default]
    Unknown,
    Checking,
    Current,
    Found(Release),
    Loading(Release),
    Ready(Release),
    Failed(&'static str),
}

enum Part {
    Data(Vec<u8>),
    End,
}

/// Where the running request puts what it receives.
enum Target {
    Announcement(Vec<u8>),
    Installer(Sender<Part>),
}

#[derive(Default)]
struct Update {
    status: Status,
    /// The user asked, so the result is shown in any case.
    manual: bool,
    serial: u64,
    running: Option<(Option<Urlrequest>, Target)>,
}
thread_local! {
    static UPDATE: RefCell<Update> = RefCell::default();
}
fn update<T>(f: impl FnOnce(&mut Update) -> T) -> T {
    UPDATE.with_borrow_mut(f)
}

fn store() -> Store {
    Store::new(state(|s| s.base.join("Updates")))
}
fn current() -> Version {
    VERSION.parse().expect("a version of three numbers")
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |t| t.as_secs())
}

fn set(status: Status) {
    update(|u| u.status = status);
    panel::forget_updates();
    browse::reload();
}

// ---- What the user sees ----

/// Whether the command can do something now.
pub fn available() -> bool {
    source().is_some() && !update(|u| matches!(u.status, Status::Checking | Status::Loading(_)))
}

pub fn supported() -> bool {
    source().is_some()
}

/// The state for the settings, and the text of the button.
pub fn describe() -> (String, &'static str) {
    let engine = sys::CHROME_VERSION_MAJOR;
    let (text, button) = if supported() {
        update(|u| match &u.status {
            Status::Unknown => (String::new(), "Check now"),
            Status::Checking => ("checking for a new version".into(), ""),
            Status::Current => ("this is the newest version".into(), "Check now"),
            Status::Found(r) => (format!("version {} is available", r.version), "Download"),
            Status::Loading(r) => (format!("downloading version {}", r.version), ""),
            Status::Ready(r) => (format!("version {} is ready", r.version), "Restart now"),
            Status::Failed(why) => ((*why).into(), "Check now"),
        })
    } else {
        ("this copy does not look for new versions".into(), "")
    };
    let colon = if text.is_empty() { "" } else { ": " };
    (
        format!("Knowhere {VERSION} with Chromium {engine}{colon}{text}"),
        button,
    )
}

pub fn name() -> String {
    update(|u| match &u.status {
        Status::Found(r) => format!("Download version {} of the browser", r.version),
        Status::Ready(r) => format!("Restart and install version {}", r.version),
        _ => "Look for a new version of the browser".into(),
    })
}

/// Do the next step.
pub fn proceed() {
    match update(|u| u.status.clone()) {
        Status::Checking | Status::Loading(_) => (),
        Status::Found(release) => download(release),
        Status::Ready(release) => restart(release),
        _ => check(true),
    }
}

/// Show news on the page in front, but never in place of a question.
fn announce() {
    let Some(tab) = state(|s| s.tabs.active) else {
        return;
    };
    let text = update(|u| match &u.status {
        Status::Found(r) => Some(format!(
            "Version {} of the browser is available. Download it?",
            r.version
        )),
        Status::Ready(r) => Some(format!(
            "Version {} is ready. The browser closes, installs it and opens again with your tabs.",
            r.version
        )),
        _ => None,
    });
    let Some(text) = text else {
        return;
    };
    if panel::offers(tab) {
        return ui::post_after(ui::Cmd::call(announce), CHECK_MS);
    }
    panel::tell(tab, text, Some(panel::Act::Update));
}

fn fail(why: &'static str, show: bool) {
    set(Status::Failed(why));
    if show && let Some(tab) = state(|s| s.tabs.active).filter(|tab| !panel::offers(*tab)) {
        panel::tell(tab, why.into(), None);
    }
}

// ---- Looking for a version ----

pub fn start() {
    if supported() {
        let store = store();
        thread::spawn(move || store.tidy(current()));
        ui::post_after(ui::Cmd::call(tick), FIRST_MS);
    }
}

fn tick() {
    ui::post_after(ui::Cmd::call(tick), HOUR_MS);
    let idle = update(|u| {
        matches!(
            u.status,
            Status::Unknown | Status::Current | Status::Failed(_)
        )
    });
    if idle && state(|s| s.prefs.check_updates) {
        let store = store();
        thread::spawn(move || {
            if store.is_due(now(), DAY) {
                ui::later(|| check(false));
            }
        });
    }
}

fn check(manual: bool) {
    let Some(source) = source().filter(|_| available()) else {
        return;
    };
    update(|u| u.manual = manual);
    set(Status::Checking);
    let url = format!("{}{ANNOUNCEMENT}", source.url);
    fetch(&url, Target::Announcement(Vec::new()), CHECK_MS);
}

fn checked(announcement: Option<Vec<u8>>) {
    let (Some(source), Some(text)) = (source(), announcement) else {
        return fail(
            "The server for new versions cannot be reached.",
            update(|u| u.manual),
        );
    };
    let store = store();
    thread::spawn(move || {
        let now = now();
        store.asked(now);
        let result = store.judge(&text, &source.key, current(), now);
        let ready = matches!(&result, Ok(Some(release)) if store.is_ready(release));
        ui::later(move || judged(result, ready));
    });
}

fn judged(result: Result<Option<Release>, Problem>, ready: bool) {
    match result {
        Ok(None) => set(Status::Current),
        Ok(Some(release)) => {
            set(if ready {
                Status::Ready(release)
            } else {
                Status::Found(release)
            });
            announce();
        }
        // Somebody may keep updates away, so this is never silent.
        Err(problem) => fail(problem.text(), true),
    }
}

// ---- Fetching and installing ----

fn download(release: Release) {
    let Some(source) = source() else {
        return;
    };
    let url = format!("{}{}", source.url, release.file_name());
    let (sender, parts) = channel();
    let (store, wanted) = (store(), release.clone());
    thread::spawn(move || {
        let done = receive(&store, &wanted, &parts).is_ok();
        ui::later(move || {
            if done {
                set(Status::Ready(wanted));
                announce();
            } else {
                fail("The new version could not be downloaded.", true);
            }
        });
    });
    set(Status::Loading(release));
    fetch(&url, Target::Installer(sender), HOUR_MS);
}

fn receive(store: &Store, release: &Release, parts: &Receiver<Part>) -> std::io::Result<()> {
    let mut incoming = store.receive(release)?;
    loop {
        match parts.recv() {
            Ok(Part::Data(data)) => incoming.write(&data)?,
            Ok(Part::End) => return incoming.finish(),
            // The request failed.
            Err(_) => return Err(std::io::ErrorKind::UnexpectedEof.into()),
        }
    }
}

fn restart(release: Release) {
    let Some(w) = state(|s| s.window.clone()) else {
        return;
    };
    if downloads::running() > 0 {
        if let Some(tab) = state(|s| s.tabs.active) {
            let text = "A download is not finished. Install the new version after it.";
            panel::tell(tab, text.into(), Some(panel::Act::Update));
        }
        return;
    }
    state(|s| s.updating = Some(release));
    w.close();
}

/// The last thing that the browser does. The installer waits for its end.
pub fn install(base: PathBuf, release: &Release, profile: Option<&str>) -> bool {
    let mut arguments: Vec<String> = ["/SILENT", "/NORESTART", "/UPDATE=1"]
        .map(Into::into)
        .into();
    if let Some(name) = profile {
        arguments.push(format!("/PROFILE={name}"));
    }
    Store::new(base.join("Updates"))
        .install(release, &arguments)
        .is_ok()
}

// ---- Requests ----

wrap_urlrequest_client! {
    struct Fetch { serial: u64 }
    impl UrlrequestClient {
        fn on_download_data(
            &self,
            request: Option<&mut Urlrequest>,
            data: *const u8,
            data_length: usize,
        ) {
            if data.is_null() {
                return;
            }
            // SAFETY: CEF passes a buffer of this length that stays valid for
            // the duration of the callback.
            let bytes = unsafe { std::slice::from_raw_parts(data, data_length) };
            let useful = update(|u| match &mut u.running {
                Some((_, target)) if u.serial == self.serial => match target {
                    Target::Announcement(text) => {
                        text.extend_from_slice(bytes);
                        text.len() <= MAX_ANNOUNCEMENT
                    }
                    // The other side ends if the installer is too large.
                    Target::Installer(sender) => sender.send(Part::Data(bytes.into())).is_ok(),
                },
                _ => false,
            });
            if !useful && let Some(request) = request {
                request.cancel();
            }
        }
        fn on_request_complete(&self, request: Option<&mut Urlrequest>) {
            let complete = request.is_some_and(|r| {
                r.request_status() == UrlrequestStatus::SUCCESS
                    && r.response().is_some_and(|r| r.status() == 200)
            });
            finished(self.serial, complete);
        }
    }
}

fn finished(serial: u64, complete: bool) {
    let running = update(|u| (u.serial == serial).then(|| u.running.take()).flatten());
    match running.map(|r| r.1) {
        Some(Target::Announcement(text)) => checked(complete.then_some(text)),
        Some(Target::Installer(sender)) if complete => {
            let _ = sender.send(Part::End);
        }
        _ => (),
    }
}

/// Without cookies and cache. The server may point to another one, because the
/// content is signed.
fn fetch(url: &str, target: Target, limit_ms: i64) {
    let serial = update(|u| {
        u.serial += 1;
        u.running = Some((None, target));
        u.serial
    });
    let Some(mut request) = request_create() else {
        return finished(serial, false);
    };
    request.set_url(Some(&CefString::from(url)));
    request.set_method(Some(&CefString::from("GET")));
    request.set_flags(sys::cef_urlrequest_flags_t::UR_FLAG_DISABLE_CACHE.0);
    // No context: the browser's own profile, never that of a tab.
    let started = urlrequest_create(Some(&mut request), Some(&mut Fetch::new(serial)), None);
    if started.is_none() {
        return finished(serial, false);
    }
    update(|u| {
        if u.serial == serial
            && let Some((request, _)) = &mut u.running
        {
            *request = started;
        }
    });
    let stop = move || {
        let request = update(|u| (u.serial == serial).then(|| u.running.as_ref()?.0.clone()));
        if let Some(request) = request.flatten() {
            request.cancel();
        }
    };
    ui::post_after(ui::Cmd::call(stop), limit_ms);
}

/// Before CEF shuts down.
pub fn stop() {
    let running = update(|u| u.running.take());
    if let Some((Some(request), _)) = running {
        request.cancel();
    }
}
