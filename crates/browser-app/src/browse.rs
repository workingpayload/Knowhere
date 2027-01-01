//! The list at the bottom of the window for bookmarks, history, downloads, search
//! engines, profiles, settings, site choices and the privacy report. It is native, so no web
//! page ever sees this data.

use super::{
    commands::{self, THEMES},
    downloads, engine,
    glass::{self, Canvas, lift},
    library, panel, permissions, shield, sleep, state, tabbar,
    theme::{self, Fit, Role},
    ui, update,
};
use browser_core::{Action, Destination, TabId, WebAddress, rank};
use browser_glass::{Area, Icon};
use browser_privacy::{DNS_SERVERS, Feature, Permission};
use browser_storage::{Bookmark, Engine, FileKind, Visit, profile_folder, profiles};
use cef::*;
use std::cell::RefCell;

pub const PANEL: i32 = 300;
const TITLE: i32 = 301;
pub const QUERY: i32 = 302;
pub const FIRST: i32 = 303;
pub const SECOND: i32 = 304;
pub const CLOSE: i32 = 305;
const LIST: i32 = 306;
/// Which types of downloads are shown.
pub const KINDS: i32 = 307;
/// Pauses or resumes all downloads.
pub const ALL: i32 = 308;
/// Each row owns three IDs from here on, all below 1000.
pub const ROWS: i32 = 500;
const MAX_ROWS: usize = 150;
const ROW: i32 = 34;
const REFRESH_MS: i64 = 500;
const RESOURCES_MS: i64 = 2000;
const METER: i32 = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd)]
pub enum Kind {
    Bookmarks,
    History,
    Downloads,
    Engines,
    Profiles,
    Settings,
    Sites,
    Privacy,
    Resources,
}

enum Item {
    Page(String),
    Bookmark(Bookmark),
    Download(downloads::Line),
    Engine(Engine, bool),
    /// The second button runs a command, if that is possible now.
    Command(i32, bool),
    /// A command that chooses one of several, and whether that is the present
    /// one. Its button works even so, because the keyboard may have used it.
    Choice(i32, bool),
    Exception(Feature, String, shield::Exception),
    /// What the user answered to an origin.
    Answer(String, Permission),
    /// A profile, and whether it is the one of this window.
    Profile(Option<String>, bool),
    /// A tab, and whether it can be unloaded.
    Tab(TabId, bool),
    Text,
}

struct Row {
    item: Item,
    text: String,
    second: &'static str,
    remove: &'static str,
}

#[derive(Default)]
struct Browse {
    kind: Option<Kind>,
    items: Vec<Item>,
    rows: Vec<[LabelButton; 3]>,
    /// The place for the progress in each row, only for downloads.
    meters: Vec<LabelButton>,
    /// None shows all.
    files: Option<FileKind>,
    /// Answers to earlier questions are ignored.
    serial: u64,
    /// The row to focus once the list was rebuilt.
    focus: Option<usize>,
    /// A delayed update of the privacy report is on its way.
    waiting: bool,
    /// Chromium measures only while someone holds this.
    meter: Option<TaskManager>,
    /// What all rows need.
    height: i32,
}
thread_local! {
    static BROWSE: RefCell<Browse> = RefCell::default();
}
fn browse<T>(f: impl FnOnce(&mut Browse) -> T) -> T {
    BROWSE.with_borrow_mut(f)
}

pub fn build(w: &Window) -> Option<()> {
    let title = panel::text_view("", Role::Text, Role::Glass, "Segoe UI Semibold, 15px")?;
    title.set_id(TITLE);
    title.set_insets(Some(&Insets {
        top: 0,
        left: 8,
        bottom: 0,
        right: 8,
    }));
    let (entry, _) = theme::field(QUERY, &mut Query::new(), "", 13, 36, Fit::Gap(1))?;
    let controls = [
        View::from(&title),
        View::from(&entry),
        View::from(&panel::action(KINDS, "", "")?),
        View::from(&panel::action(ALL, "", "")?),
        View::from(&panel::action(FIRST, "", "")?),
        View::from(&panel::action(SECOND, "", "")?),
        View::from(&theme::icon(CLOSE, "Close this list", 32, 32)?),
    ];
    let card = panel::card(PANEL, &controls, 1, LIST, draw_head)?;
    w.add_child_view(Some(&mut View::from(&card)));
    Some(())
}

fn draw_head(c: &mut Canvas, w: &Window, holder: &Panel) -> Option<()> {
    panel::draw_card(c, w, holder)?;
    let adds = browse(|b| matches!(b.kind, Some(Kind::Engines | Kind::Profiles)));
    c.text(&ui::label(w, TITLE)?);
    c.entry(&query(w)?, if adds { Icon::Plus } else { Icon::Search });
    c.action(&ui::label(w, KINDS)?, browse(|b| b.files.is_some()));
    c.action(&ui::label(w, ALL)?, false);
    c.action(&ui::label(w, FIRST)?, adds);
    c.action(&ui::label(w, SECOND)?, false);
    c.icon(&ui::label(w, CLOSE)?, Icon::Close, 15.0, Role::Text);
    Some(())
}

/// Shows where the mouse and the focus are, and what is in use.
fn draw_row(c: &mut Canvas, _: &Window, row: &Panel) -> Option<()> {
    let at = (glass::first(row)?.id() - ROWS) as usize / 3;
    let [main, second, remove] = browse(|b| b.rows.get(at).cloned())?;
    let (used, silent) = browse(|b| {
        let item = b.items.get(at);
        (item.is_some_and(tells), matches!(item, Some(Item::Text)))
    });
    c.plain(Role::Raised);
    c.text(&main);
    c.text(&second);
    let mut strength = if silent { 0.0 } else { lift(&main) };
    for b in [&second, &remove] {
        let focus = if b.has_focus() == 1 { 0.6 } else { 0.0 };
        strength = strength.max(lift(b)).max(focus);
    }
    let area = c.whole();
    let apart = c.row(area, used, strength, main.has_focus() == 1);
    c.answer(&second, c.area(&second).inset(2.0));
    c.answer(&remove, c.area(&remove).inset(2.0));
    let progress = browse(|b| match b.items.get(at)? {
        Item::Download(line) => Some((b.meters.get(at)?.clone(), line.share?, line.tone)),
        _ => None,
    });
    if let Some((meter, share, tone)) = progress {
        let area = c.area(&meter);
        let track = Area::new(
            area.x + 6.0,
            area.y + area.h / 2.0 - 3.0,
            area.w - 12.0,
            6.0,
        );
        c.flat(track, 3.0, theme::rgb(Role::Quiet), 0.28);
        // Never narrower than its round ends.
        let done = Area::new(track.x, track.y, (track.w * share).max(track.h), track.h);
        c.flat(done, 3.0, theme::rgb(tone), 1.0);
        return Some(());
    }
    apart
}

/// Release the views before their window goes away.
pub fn end() {
    drop(browse(std::mem::take));
}

fn query(w: &Window) -> Option<Textfield> {
    w.view_for_id(QUERY)?.as_textfield()
}

/// Opening the list that is already open closes it.
pub fn toggle(w: &Window, kind: Kind) {
    if browse(|b| b.kind) == Some(kind) {
        close(w);
    } else {
        open(w, kind);
    }
}

pub fn open(w: &Window, kind: Kind) {
    panel::close_inspector(w);
    let meter = (kind == Kind::Resources).then(task_manager_get).flatten();
    drop(browse(|b| {
        b.kind = Some(kind);
        b.focus = None;
        b.files = None;
        std::mem::replace(&mut b.meter, meter)
    }));
    let (title, hint, first, second) = match kind {
        Kind::Bookmarks => ("Bookmarks", "Search bookmarks", "Import...", "Export..."),
        Kind::History => ("History", "Search history", "Delete all...", ""),
        Kind::Downloads => ("Downloads", "Search downloads", "Open folder", "Clear list"),
        Kind::Engines => (
            "Search engines",
            "To add one, enter its address like https://example.org/search?q=%s",
            "Add",
            "",
        ),
        Kind::Profiles => (
            "Profiles",
            "To add one, enter a name of letters, digits and spaces",
            "Add",
            "",
        ),
        Kind::Settings => ("Settings", "Search settings", "", ""),
        Kind::Sites => ("Site settings", "Search sites", "Reset all...", ""),
        Kind::Privacy => ("Privacy report", "Search the report", "Reset counts", ""),
        Kind::Resources => (
            "Memory and processor use",
            "Search tabs and processes",
            "Unload the other tabs",
            "",
        ),
    };
    if let Some(b) = ui::label(w, TITLE) {
        b.set_text(Some(&CefString::from(title)));
        b.set_accessible_name(Some(&CefString::from(title)));
    }
    for (id, text) in [(FIRST, first), (SECOND, second)] {
        if let Some(b) = ui::label(w, id) {
            b.set_visible(i32::from(!text.is_empty()));
            b.set_text(Some(&CefString::from(text)));
            b.set_tooltip_text(Some(&CefString::from(text)));
            b.set_accessible_name(Some(&CefString::from(format!("{title}: {text}").as_str())));
        }
    }
    head(w);
    if let Some(view) = w.view_for_id(PANEL) {
        view.set_visible(1);
    }
    if let Some(field) = query(w) {
        field.set_text(Some(&CefString::from("")));
        field.set_placeholder_text(Some(&CefString::from(hint)));
        field.set_accessible_name(Some(&CefString::from(hint)));
        field.request_focus();
    }
    fill(Vec::new(), "");
    glass::draw(w);
    reload();
}

/// The buttons that only downloads have.
fn head(w: &Window) {
    let (shown, files) = browse(|b| (b.kind == Some(Kind::Downloads), b.files));
    let all = downloads::can_pause().filter(|_| shown);
    if let Some(b) = ui::label(w, ALL) {
        let text = if all == Some(false) {
            "Resume all"
        } else {
            "Pause all"
        };
        b.set_visible(all.is_some().into());
        ui::say(&b, text, &format!("Downloads: {text}"));
    }
    if let Some(b) = ui::label(w, KINDS) {
        let text = commands::KINDS.iter().find(|k| k.0 == files);
        let text = text.map_or("", |k| k.1);
        b.set_visible(shown.into());
        ui::say(&b, text, &format!("Show these downloads: {text}"));
    }
}

pub fn file_kind() -> Option<FileKind> {
    browse(|b| b.files)
}

pub fn choose_kind(w: &Window, at: usize) {
    browse(|b| b.files = commands::KINDS[at].0);
    head(w);
    reload();
}

pub fn close(w: &Window) {
    drop(browse(|b| b.meter.take()));
    if browse(|b| {
        b.serial += 1;
        b.items.clear();
        b.kind.take()
    })
    .is_none()
    {
        return;
    }
    fill(Vec::new(), "");
    if let Some(view) = w.view_for_id(PANEL) {
        view.set_visible(0);
    }
    glass::draw(w);
    if let Some(view) = ui::viewport() {
        view.request_focus();
    }
}

/// Another tab or another page of it is shown now.
pub fn page_changed() {
    if browse(|b| b.kind.is_some_and(|k| k >= Kind::Settings)) {
        ui::later(reload);
    }
}

/// Requests come in bursts, so the report follows them with a delay.
pub fn counted() {
    if browse(|b| b.kind == Some(Kind::Privacy) && !std::mem::replace(&mut b.waiting, true)) {
        let update = || {
            browse(|b| b.waiting = false);
            if browse(|b| b.kind) == Some(Kind::Privacy) {
                reload();
            }
        };
        ui::post_after(ui::Cmd::call(update), REFRESH_MS);
    }
}

pub fn downloads_changed() {
    if browse(|b| b.kind) == Some(Kind::Downloads) {
        if let Some(w) = state(|s| s.window.clone()) {
            head(&w);
        }
        reload();
    }
}

/// Ask again for what the open list shows.
pub fn reload() {
    let Some(w) = state(|s| s.window.clone()) else {
        return;
    };
    let Some((kind, serial)) = browse(|b| {
        b.serial += 1;
        Some((b.kind?, b.serial))
    }) else {
        return;
    };
    let text = query(&w)
        .map(|f| CefString::from(&f.text()).to_string())
        .unwrap_or_default();
    let answer = move |rows: Option<Vec<Row>>, none: &'static str| {
        if browse(|b| b.serial == serial) {
            match rows {
                Some(rows) => fill(rows, none),
                None => fill(Vec::new(), "The file with this data could not be read."),
            }
        }
    };
    match kind {
        Kind::Bookmarks => library::run(move |l| {
            let found = l.bookmarks(&text, MAX_ROWS + 1).ok();
            ui::later(move || {
                let rows = found.map(|f| f.into_iter().map(bookmark).collect());
                answer(rows, "No bookmarks");
            });
        }),
        Kind::History => library::run(move |l| {
            let found = l.visits(&text, MAX_ROWS + 1).ok();
            ui::later(move || {
                let now = library::now();
                let rows = found.map(|f| f.into_iter().map(|v| visit(v, now)).collect());
                answer(rows, "No pages");
            });
        }),
        Kind::Downloads => {
            let lines = downloads::lines(&text, file_kind()).into_iter();
            let rows = lines.map(|line| Row {
                text: line.text.clone(),
                second: line.step.text(),
                remove: if line.step.ended() {
                    "Remove from the list. The file stays"
                } else {
                    "Cancel this download"
                },
                item: Item::Download(line),
            });
            answer(Some(rows.collect()), "No downloads");
        }
        Kind::Engines => {
            let engines = state(|s| {
                let added = |e: &Engine| s.prefs.is_added(e);
                let all = s.prefs.engines().into_iter();
                all.map(|(e, used)| (added(&e), e, used))
                    .collect::<Vec<_>>()
            });
            let rows = engines.into_iter().map(|(added, engine, used)| Row {
                text: format!(
                    "{}  \u{2014}  {}?{}=%s",
                    browser_core::label(&engine.name, 60),
                    engine.url,
                    engine.parameter
                ),
                item: Item::Engine(engine, used),
                second: if used { "In use" } else { "Use" },
                remove: if added {
                    "Remove this search engine"
                } else {
                    ""
                },
            });
            answer(Some(rows.collect()), "");
        }
        Kind::Profiles => {
            let (base, used) = state(|s| (s.base.clone(), s.name.clone()));
            let rows = profiles(&base).ok().map(|names| {
                let all = std::iter::once(None).chain(names.into_iter().map(Some));
                all.map(|name| {
                    let here = match (&name, &used) {
                        (Some(a), Some(b)) => a.to_lowercase() == b.to_lowercase(),
                        (a, b) => a == b,
                    };
                    Row {
                        text: name.clone().unwrap_or_else(|| "First profile".into()),
                        item: Item::Profile(name, here),
                        second: if here { "This window" } else { "Open" },
                        remove: "",
                    }
                })
                .collect()
            });
            answer(rows, "");
        }
        Kind::Settings => answer(Some(matching(settings(), &text)), "No such setting"),
        Kind::Sites => answer(
            Some(matching(sites(), &text)),
            "No choices for single sites. All protections that are turned on apply",
        ),
        Kind::Privacy => library::run(move |l| {
            let saved = l.counts();
            ui::later(move || {
                let rows = matching(report(saved), &text);
                answer(Some(rows), "Not in the report");
            });
        }),
        Kind::Resources => {
            answer(Some(matching(resources(), &text)), "Nothing found");
            let again = move || {
                if browse(|b| b.serial == serial) {
                    reload();
                }
            };
            ui::post_after(ui::Cmd::call(again), RESOURCES_MS);
        }
    }
}

fn matching(mut rows: Vec<Row>, query: &str) -> Vec<Row> {
    rows.retain(|r| rank(&r.text, query.trim()).is_some());
    rows
}

fn on_off(on: bool) -> (&'static str, &'static str) {
    if on {
        ("on", "Turn off")
    } else {
        ("off", "Turn on")
    }
}

fn command(id: i32, text: String, button: &'static str) -> Row {
    Row {
        text,
        item: Item::Command(id, commands::available(id)),
        second: button,
        remove: "",
    }
}

fn choice(id: i32, text: String, used: bool) -> Row {
    Row {
        text,
        item: Item::Choice(id, used),
        second: if used { "In use" } else { "Use" },
        remove: "",
    }
}

fn plain(text: String) -> Row {
    Row {
        text,
        item: Item::Text,
        second: "",
        remove: "",
    }
}

fn settings() -> Vec<Row> {
    let (theme, vertical, saving, engine) = state(|s| {
        let used = s.prefs.engines().into_iter().find(|e| e.1);
        (
            s.prefs.theme,
            s.prefs.vertical_tabs,
            s.prefs.save_history,
            used.map(|e| browser_core::label(&e.0.name, 60)),
        )
    });
    let mut rows = Vec::new();
    for (id, (value, name)) in (commands::THEME..).zip(THEMES) {
        rows.push(choice(id, format!("Theme: {name}"), theme == value));
    }
    let mut switch = |id: i32, text: &str, on: bool| {
        let (state, button) = on_off(on);
        rows.push(command(id, format!("{text}: {state}"), button));
    };
    switch(commands::VERTICAL, "Tabs at the side", vertical);
    for ((id, name), feature) in (commands::ALL..)
        .zip(commands::PROTECTIONS)
        .zip(Feature::ALL)
    {
        switch(id, &format!("{name}, on all sites"), shield::is_on(feature));
    }
    switch(commands::SAVE_HISTORY, "Save history and downloads", saving);
    if update::supported() {
        let daily = state(|s| s.prefs.check_updates);
        let text = "Look for a new version of the browser every day";
        switch(commands::CHECK_UPDATES, text, daily);
    }
    let (limit, limited) = limits();
    switch(
        commands::LIMIT,
        &format!(
            "Block reading canvases and 3D graphics, breaks some pages{}",
            if limit == limited {
                ""
            } else {
                ", after a restart"
            }
        ),
        limit,
    );
    let (webrtc, dns, server) = shield::settings(|s| (s.webrtc, s.dns, s.dns_server.clone()));
    let mut choose = |id: i32, used: bool| rows.push(choice(id, commands::name(id), used));
    let resting = state(|s| s.prefs.sleep);
    for (id, (value, _)) in (commands::SLEEP..).zip(commands::SLEEP_CHOICES) {
        choose(id, resting == value);
    }
    let at_once = state(|s| s.prefs.downloads_at_once);
    for (id, (value, _)) in (commands::AT_ONCE..).zip(commands::AT_ONCE_CHOICES) {
        choose(id, at_once == value);
    }
    for (id, (value, _)) in (commands::WEBRTC..).zip(commands::WEBRTC_CHOICES) {
        choose(id, webrtc == value);
    }
    for (id, (value, _)) in (commands::DNS..).zip(commands::DNS_CHOICES) {
        choose(id, dns == value);
    }
    for (id, (_, url)) in (commands::DNS_SERVER..).zip(DNS_SERVERS) {
        choose(id, server == url);
    }
    if DNS_SERVERS.iter().all(|s| s.1 != server) {
        let server = browser_core::label(&server, 200);
        rows.push(plain(format!(
            "Secure DNS server from the settings file: {server}"
        )));
    }
    for ((id, name), permission) in (commands::PERMISSION..)
        .zip(commands::PERMISSIONS)
        .zip(Permission::ALL)
    {
        let refused = shield::settings(|s| s.refuses(permission));
        let (state, button) = match (refused, permission) {
            (true, Permission::Sensors) => ("blocked for all sites", "Allow"),
            (false, Permission::Sensors) => ("allowed for all sites", "Block"),
            (true, _) => ("blocked, except where you allowed it", "Let sites ask"),
            (false, _) => ("sites have to ask", "Block"),
        };
        rows.push(command(id, format!("{name}: {state}"), button));
    }
    for (id, text, button) in [
        (
            commands::ENGINES,
            format!("Search engine: {}", engine.unwrap_or_default()),
            "Change...",
        ),
        (commands::PROFILES, "Profiles".into(), "Show"),
        (commands::SITES, "Site settings".into(), "Show"),
        (commands::PRIVACY, "Privacy report".into(), "Show"),
        (
            commands::RESOURCES,
            "Memory and processor use".into(),
            "Show",
        ),
        (commands::UPDATE, "Filter lists".into(), "Update now"),
        (commands::EDIT, "Custom filter rules".into(), "Edit"),
        (
            commands::RELOAD_RULES,
            "Custom filter rules, after editing".into(),
            "Reload",
        ),
        (
            commands::IMPORT,
            "Bookmarks from a file".into(),
            "Import...",
        ),
        (commands::EXPORT, "Bookmarks to a file".into(), "Export..."),
        (commands::CLEAR_CACHE, "Cached files".into(), "Delete"),
        (
            commands::CLEAR_COOKIES,
            "Cookies of all sites".into(),
            "Delete...",
        ),
        (
            commands::CLEAR_HOUR,
            "History of the last hour".into(),
            "Delete",
        ),
        (commands::CLEAR_HISTORY, "Whole history".into(), "Delete..."),
        (commands::CLEAR_DOWNLOADS, "Download list".into(), "Clear"),
        (commands::FORGET_CLOSED, "Closed tabs".into(), "Forget"),
        (
            commands::CLEAR_ALL,
            "Delete all browsing data, then close the browser".into(),
            "Delete...",
        ),
    ] {
        rows.push(command(id, text, button));
    }
    let (text, button) = update::describe();
    rows.push(if button.is_empty() {
        plain(text)
    } else {
        command(commands::VERSION, text, button)
    });
    rows
}

/// Whether pages will be limited after a restart, and whether they are now.
fn limits() -> (bool, bool) {
    let limit = shield::settings(|s| s.limit_fingerprinting);
    (limit, state(|s| s.limited))
}

fn is_private() -> bool {
    commands::active(|t| t.private) == Some(true)
}

fn sites() -> Vec<Row> {
    let private = is_private();
    let mut rows = Vec::new();
    if let Some(site) = commands::site() {
        for ((id, name), feature) in (commands::SITE..)
            .zip(commands::PROTECTIONS)
            .zip(Feature::ALL)
        {
            let (state, button) = on_off(shield::active(feature, &site, private));
            let everywhere = shield::is_on(feature);
            let state = if everywhere {
                state
            } else {
                "off on all sites"
            };
            rows.push(command(
                id,
                format!(
                    "This site, {}  \u{2014}  {name}: {state}",
                    panel::short(&site)
                ),
                if everywhere { button } else { "" },
            ));
        }
    }
    rows.extend(
        shield::exceptions(private)
            .into_iter()
            .map(|(feature, site, kind)| {
                let until = match kind {
                    shield::Exception::Saved => "",
                    shield::Exception::Private => ", until the last private tab closes",
                    shield::Exception::Unencrypted => ", until the browser closes",
                };
                let name = commands::PROTECTIONS[feature as usize];
                Row {
                    text: format!("{}  \u{2014}  {name}: off{until}", panel::short(&site)),
                    item: Item::Exception(feature, site, kind),
                    second: "Turn on again",
                    remove: "",
                }
            }),
    );
    let until = if private {
        ", until the last private tab closes"
    } else {
        ""
    };
    for (origin, given) in shield::answers(private) {
        for (permission, allow) in given {
            let name = commands::PERMISSIONS[permission as usize];
            let answer = if allow { "allowed" } else { "blocked" };
            rows.push(Row {
                text: format!(
                    "{}  \u{2014}  {name}: {answer}{until}",
                    permissions::place(&origin)
                ),
                item: Item::Answer(origin.clone(), permission),
                second: "Forget",
                remove: "",
            });
        }
    }
    rows
}

/// Only what was counted or is stored, nothing estimated.
fn report(saved: [Option<i64>; 3]) -> Vec<Row> {
    let private = is_private();
    let counts = shield::counts(private);
    let shield = commands::active(|t| t.id).map(shield::panel);
    let kind = if private { "private" } else { "regular" };
    let mut rows = vec![
        plain(format!(
            "Counted in {kind} tabs since the browser started. The counts stay in memory and are \
             never sent"
        )),
        plain(format!("Requests made by pages: {}", counts.requests)),
        plain(format!("Blocked by the ad list: {}", counts.blocked[0])),
        plain(format!(
            "Blocked by the tracker list: {}",
            counts.blocked[1]
        )),
    ];
    if let Some(problem) = shield.as_ref().and_then(|p| p.problem) {
        rows.push(plain(format!("Problem: {problem}")));
    }
    let exceptions = shield::exceptions(private);
    for (name, feature) in commands::PROTECTIONS.into_iter().zip(Feature::ALL) {
        let off = exceptions.iter().filter(|e| e.0 == feature).count();
        let mut text = format!("{name}: {}", on_off(shield::is_on(feature)).0);
        if off > 0 && shield::is_on(feature) {
            text.push_str(&format!(", exceptions: {off}"));
        }
        if feature == Feature::Cookies {
            text.push_str(". Blocked cookies are not counted");
        }
        rows.push(command(commands::SITES, text, "Site settings"));
    }
    let (webrtc, dns, server) = shield::settings(|s| (s.webrtc, s.dns, s.dns_server.clone()));
    let used = commands::WEBRTC_CHOICES.iter().find(|c| c.0 == webrtc);
    let resolver = commands::DNS_CHOICES.iter().find(|c| c.0 == dns);
    let server = if dns == Default::default() {
        String::new()
    } else {
        format!(". Secure server: {}", browser_core::label(&server, 200))
    };
    let (limit, limited) = limits();
    for text in [
        format!("WebRTC: {}", used.map_or("", |c| c.1)),
        format!("DNS: {}{server}", resolver.map_or("", |c| c.1)),
        format!(
            "Reading canvases and 3D graphics: {}{}",
            if limited { "blocked" } else { "allowed" },
            if limit == limited {
                ""
            } else {
                ", changes after a restart"
            }
        ),
    ] {
        rows.push(command(commands::SETTINGS, text, "Settings"));
    }
    let answers: usize = shield::answers(private).values().map(|a| a.len()).sum();
    rows.push(command(
        commands::SITES,
        format!("Answers to sites that asked for a permission: {answers}"),
        "Site settings",
    ));
    for line in shield.map(|p| p.lines).unwrap_or_default() {
        rows.push(plain(line.trim().into()));
    }
    for (id, name, count) in [
        (commands::HISTORY, "Pages in the history", saved[0]),
        (
            commands::DOWNLOADS,
            "Entries in the download list",
            saved[1],
        ),
        (commands::BOOKMARKS, "Bookmarks", saved[2]),
    ] {
        let count = count.map_or("could not be read".into(), |n| n.to_string());
        rows.push(command(id, format!("{name}: {count}"), "Show"));
    }
    let mut hosts: Vec<_> = counts.hosts.into_iter().collect();
    hosts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let blocked = hosts.into_iter().take(50);
    rows.extend(
        blocked.map(|(host, n)| plain(format!("Blocked requests to {}: {n}", panel::short(&host)))),
    );
    rows
}

struct Used {
    title: String,
    memory: i64,
    cpu: f64,
}

/// The wrapper of the crate passes a copy and loses what CEF writes into it.
fn measure(meter: &TaskManager, task: i64) -> Option<Used> {
    let object = meter.get_raw();
    // SAFETY: `meter` keeps the object alive during the call, and a call does
    // not take a reference of the object it is made on. CEF fills the zeroed
    // structure, whose size it checks, and the title in it belongs to the caller.
    unsafe {
        let mut info = sys::_cef_task_info_t {
            size: size_of::<sys::_cef_task_info_t>(),
            ..std::mem::zeroed()
        };
        let found = (*object).get_task_info?(object, task, &mut info) != 0;
        let title = CefString::from(std::ptr::from_ref(&info.title)).to_string();
        sys::cef_string_utf16_clear(&mut info.title);
        found.then_some(Used {
            title,
            memory: info.memory,
            cpu: info.cpu_usage,
        })
    }
}

/// All tabs in their order, then the other processes.
fn resources() -> Vec<Row> {
    let Some(meter) = browse(|b| b.meter.clone()) else {
        return vec![plain("The use could not be measured".into())];
    };
    let usage = |info: &Used| {
        // Chromium reports nothing before its first measurement.
        let memory = match info.memory {
            n if n > 0 => format!("{} MB", n / 1_048_576),
            _ => "\u{2026}".into(),
        };
        let cpu = if info.cpu.is_finite() {
            info.cpu.max(0.0)
        } else {
            0.0
        };
        format!("{memory}, processor {cpu:.1}%")
    };
    let tabs: Vec<_> = state(|s| {
        let tabs = s.tabs.items.iter();
        tabs.map(|t| {
            let title = browser_core::label(&tabbar::title(t, &s.start), 60);
            (t.id, title, s.views.get(&t.id).cloned())
        })
        .collect()
    });
    let mut known = Vec::new();
    let mut rows: Vec<_> = tabs
        .into_iter()
        .map(|(id, title, view)| {
            let Some(browser) = view.and_then(|v| v.browser()) else {
                return Row {
                    text: format!("{title}  \u{2014}  not loaded"),
                    item: Item::Tab(id, false),
                    second: "",
                    remove: "",
                };
            };
            let task = meter.task_id_for_browser_id(browser.identifier());
            known.push(task);
            let used = measure(&meter, task).map_or("\u{2026}".into(), |info| usage(&info));
            let doing = match sleep::keeps(id).first() {
                _ if sleep::is_paused(id) => "paused".into(),
                Some(reason) => format!("stays: {}", reason.text()),
                None => "in the background".into(),
            };
            Row {
                text: format!("{title}  \u{2014}  {used}, {doing}"),
                item: Item::Tab(id, sleep::may_unload(id)),
                second: "Unload",
                remove: "",
            }
        })
        .collect();
    let mut tasks = vec![0; meter.tasks_count()];
    meter.task_ids_list(Some(&mut tasks));
    let others = tasks.into_iter().filter(|task| !known.contains(task));
    rows.extend(others.filter_map(|task| measure(&meter, task)).map(|info| {
        let title = browser_core::label(&info.title, 80);
        plain(format!("{title}  \u{2014}  {}", usage(&info)))
    }));
    rows
}

fn page_text(title: &str, url: &str, rest: &str) -> String {
    let url = browser_core::label(url, 300);
    if title.is_empty() {
        format!("{url}{rest}")
    } else {
        format!("{}{rest}  \u{2014}  {url}", browser_core::label(title, 80))
    }
}

fn bookmark(b: Bookmark) -> Row {
    let folder = if b.folder.is_empty() {
        String::new()
    } else {
        format!("  [{}]", browser_core::label(&b.folder.join(" / "), 80))
    };
    Row {
        text: page_text(&b.title, &b.url, &folder),
        item: Item::Bookmark(b),
        second: "New tab",
        remove: "Remove this bookmark",
    }
}

fn visit(v: Visit, now: i64) -> Row {
    let age = match (now - v.last).max(0) / 60 {
        0 => "now".into(),
        m if m < 60 => format!("{m} min ago"),
        m if m < 48 * 60 => format!("{} h ago", m / 60),
        m => format!("{} days ago", m / (24 * 60)),
    };
    Row {
        text: page_text(&v.title, &v.url, &format!("  ({age})")),
        item: Item::Page(v.url),
        second: "New tab",
        remove: "Delete this page from the history",
    }
}

/// Rows are reused, so that progress does not take the focus away.
fn fill(mut rows: Vec<Row>, none: &str) {
    let Some(w) = state(|s| s.window.clone()) else {
        return;
    };
    let Some(list) = w.view_for_id(LIST).and_then(|v| v.as_panel()) else {
        return;
    };
    let more = rows.len() > MAX_ROWS;
    rows.truncate(MAX_ROWS);
    let note = if more {
        "Search to find older entries"
    } else if rows.is_empty() {
        none
    } else {
        ""
    };
    let views = browse(|b| b.rows.clone());
    // Only the rows of downloads have a place for the progress.
    let measured = browse(|b| (b.kind == Some(Kind::Downloads)) != b.meters.is_empty());
    let same = views.len() == rows.len() && !rows.is_empty() && !more && measured;
    let views = if same {
        views
    } else {
        let focused = w.focused_view().map_or(0, |v| v.id());
        browse(|b| {
            b.rows.clear();
            b.meters.clear();
            if (ROWS..commands::TAB_BASE).contains(&focused) && b.focus.is_none() {
                b.focus = Some((focused - ROWS) as usize / 3);
            }
        });
        list.remove_all_child_views();
        let Some(views) = make(&list, rows.len(), note) else {
            return;
        };
        browse(|b| b.rows = views.clone());
        views
    };
    for (row, [main, second, remove]) in rows.iter().zip(&views) {
        let set = |b: &LabelButton, text: &str, name: &str| {
            if CefString::from(&b.text()).to_string() != text {
                b.set_text(Some(&CefString::from(text)));
            }
            b.set_accessible_name(Some(&CefString::from(name)));
            b.set_tooltip_text(Some(&CefString::from(name)));
        };
        let reached = !matches!(
            row.item,
            Item::Download(..)
                | Item::Command(..)
                | Item::Choice(..)
                | Item::Exception(..)
                | Item::Answer(..)
                | Item::Profile(..)
        );
        // Rows of text too, to read and to scroll them with the keyboard.
        main.set_focusable(reached.into());
        set(main, &row.text, &row.text);
        let name = if row.second.is_empty() {
            String::new()
        } else {
            format!("{}: {}", row.second, row.text)
        };
        set(second, row.second, &name);
        let usable = !matches!(
            row.item,
            Item::Engine(_, true)
                | Item::Profile(_, true)
                | Item::Command(_, false)
                | Item::Tab(_, false)
                | Item::Text
        );
        second.set_enabled(i32::from(usable && !row.second.is_empty()));
        tone(second, tells(&row.item));
        let name = if row.remove.is_empty() {
            String::new()
        } else {
            format!("{}: {}", row.remove, row.text)
        };
        set(remove, "", &name);
        remove.set_enabled(i32::from(!name.is_empty()));
    }
    let count = views.len() + usize::from(!note.is_empty());
    browse(|b| b.items = rows.into_iter().map(|r| r.item).collect());
    browse(|b| b.height = ROW * count as i32);
    resized(&w);
    glass::touch();
    if let Some(at) = browse(|b| b.focus.take())
        && let Some([main, second, _]) = views.get(at.min(views.len().saturating_sub(1)))
    {
        if main.is_focusable() != 0 {
            main.request_focus();
        } else {
            second.request_focus();
        }
    }
}

fn make(list: &Panel, count: usize, note: &str) -> Option<Vec<[LabelButton; 3]>> {
    let part = |id, color, width| {
        let b = theme::button("", color, Role::Glass)?;
        b.set_id(id);
        b.set_focusable(1);
        b.set_font_list(Some(&CefString::from("Segoe UI, 13px")));
        let most = if width == 1 { 8000 } else { width };
        b.set_minimum_size(Some(&Size { width, height: ROW }));
        b.set_maximum_size(Some(&Size {
            width: most,
            height: ROW,
        }));
        Some(b)
    };
    let measured = browse(|b| b.kind) == Some(Kind::Downloads);
    let (mut rows, mut meters) = (Vec::new(), Vec::new());
    for at in 0..count as i32 {
        let id = ROWS + at * 3;
        let main = part(id, Role::Text, 1)?;
        main.set_insets(Some(&Insets {
            top: 0,
            left: 12,
            bottom: 0,
            right: 8,
        }));
        let second = part(id + 1, Role::Accent, 116)?;
        let remove = part(id + 2, Role::Quiet, 36)?;
        for b in [&second, &remove] {
            b.set_horizontal_alignment(HorizontalAlignment::CENTER);
            b.set_insets(Some(&Insets::default()));
        }
        dress(&remove);
        let mut views = vec![View::from(&main)];
        if measured {
            let meter = part(0, Role::Quiet, METER)?;
            meter.set_focusable(0);
            meter.set_enabled(0);
            views.push(View::from(&meter));
            meters.push(meter);
        }
        views.extend([View::from(&second), View::from(&remove)]);
        let line = panel::line(&views, 0, Insets::default(), 0)?;
        let line = glass::cover(&line, Role::Raised, Fit::Bar(ROW), draw_row)?;
        list.add_child_view(Some(&mut View::from(&line)));
        rows.push([main, second, remove]);
    }
    if !note.is_empty() {
        let b = panel::text_view(note, Role::Quiet, Role::Raised, "Segoe UI, 13px")?;
        b.set_insets(Some(&Insets {
            top: 0,
            left: 12,
            bottom: 0,
            right: 8,
        }));
        list.add_child_view(Some(&mut View::from(&b)));
    }
    browse(|b| b.meters = meters);
    Some(rows)
}

/// A row without anything to remove keeps the place for its icon.
fn dress(remove: &LabelButton) {
    for (state, color, cover) in [
        (ButtonState::NORMAL, Role::Quiet, 0.8),
        (ButtonState::HOVERED, Role::Text, 1.0),
        (ButtonState::PRESSED, Role::Text, 1.0),
        (ButtonState::DISABLED, Role::Quiet, 0.0),
    ] {
        remove.set_image(
            state,
            glass::image(Icon::Close, 12.0, color, cover).as_mut(),
        );
    }
}

/// The second part says which entry is the present one.
fn tells(item: &Item) -> bool {
    matches!(
        item,
        Item::Engine(_, true) | Item::Profile(_, true) | Item::Choice(_, true)
    )
}

/// That is no action, and none that is turned off either.
fn tone(second: &LabelButton, tells: bool) {
    let (on, off) = if tells {
        (Role::Quiet, Role::Quiet)
    } else {
        (Role::Accent, Role::Disabled)
    };
    second.set_enabled_text_colors(theme::color(on));
    second.set_text_color(ButtonState::DISABLED, theme::color(off));
}

/// These parts do not follow the colors of the window by themselves.
pub fn paint() {
    let rows: Vec<_> = browse(|b| {
        let items = b.items.iter().map(tells);
        b.rows.iter().cloned().zip(items).collect()
    });
    for ([_, second, remove], tells) in rows {
        tone(&second, tells);
        dress(&remove);
    }
}

/// The window has another width.
pub fn resized(w: &Window) {
    if browse(|b| b.kind).is_some()
        && let Some(list) = w.view_for_id(LIST).and_then(|v| v.as_panel())
    {
        theme::size_list(&list, panel::room().max(560), browse(|b| b.height));
    }
}

/// Move the focus between the buttons of the rows.
pub fn arrow(id: i32, key: i32) -> bool {
    let rows = browse(|b| b.rows.clone());
    let Some(last) = rows.len().checked_sub(1) else {
        return false;
    };
    let usable = |b: &LabelButton| b.is_enabled() != 0 && b.is_focusable() != 0;
    let within = (ROWS..=ROWS + 3 * last as i32 + 2).contains(&id);
    let (at, part) = (((id - ROWS) / 3) as usize, ((id - ROWS) % 3) as usize);
    let target = match key {
        // From the top row into the list.
        40 if !within => rows.iter().flatten().find(|b| usable(b)),
        _ if !within => None,
        37 => rows[at][..part].iter().rev().find(|b| usable(b)),
        39 => rows[at][part + 1..].iter().find(|b| usable(b)),
        _ => {
            // Stay in the column where possible, and skip rows without buttons.
            let button = |row: usize| {
                let row = &rows[row];
                Some(&row[part])
                    .filter(|b| usable(b))
                    .or_else(|| row.iter().find(|b| usable(b)))
            };
            match key {
                38 => (0..at).rev().find_map(button),
                40 => (at + 1..=last).find_map(button),
                36 => (0..=last).find_map(button),
                35 => (0..=last).rev().find_map(button),
                _ => None,
            }
        }
    };
    if let Some(b) = target {
        b.request_focus();
    } else if within && key == 38 {
        // Above the first row is the field.
        if let Some(field) = state(|s| s.window.clone()).and_then(|w| query(&w)) {
            field.request_focus();
        }
    }
    within || target.is_some()
}

// ---- Actions ----

pub fn top(w: &Window, id: i32) {
    let Some(kind) = browse(|b| b.kind) else {
        return;
    };
    match (kind, id) {
        (Kind::Bookmarks, _) => library::choose_file(id == FIRST),
        (Kind::History, _) => {
            if let Some(tab) = state(|s| s.tabs.active) {
                panel::tell(
                    tab,
                    "Delete the whole history?".into(),
                    Some(panel::Act::ClearHistory),
                );
            }
        }
        (Kind::Downloads, FIRST) => downloads::reveal(None),
        (Kind::Downloads, _) => downloads::clear(),
        (Kind::Engines, _) => add_engine(w),
        (Kind::Profiles, _) => add_profile(w),
        (Kind::Sites, _) => {
            if let Some((tab, private)) = commands::active(|t| (t.id, t.private)) {
                let text = if private {
                    "Turn all protections on again where they were turned off in private tabs, and \
                     forget what private tabs were allowed?"
                } else {
                    "Turn all protections on again for all sites, and forget all permissions?"
                };
                panel::tell(tab, text.into(), Some(panel::Act::ForgetSites));
            }
        }
        (Kind::Privacy, _) => {
            shield::reset_counts(is_private());
            reload();
        }
        (Kind::Resources, _) => {
            sleep::unload_others();
            reload();
        }
        (Kind::Settings, _) => (),
    }
}

fn add_engine(w: &Window) {
    let Some(field) = query(w) else { return };
    let text = CefString::from(&field.text()).to_string();
    if state(|s| s.prefs.add_engine(&text)).is_err() {
        library::report(
            "Enter a secure address that ends with a parameter for the words, like ?q=%s".into(),
        );
        return field.request_focus();
    }
    field.set_text(Some(&CefString::from("")));
    library::save_preferences();
    reload();
}

fn add_profile(w: &Window) {
    let Some(field) = query(w) else { return };
    let name = CefString::from(&field.text()).to_string();
    let name = name.trim().to_owned();
    let made = profile_folder(&state(|s| s.base.clone()), Some(&name))
        .is_some_and(|folder| std::fs::create_dir_all(folder).is_ok());
    if !made {
        library::report("Use up to 32 letters, digits, spaces, - or _ for the name".into());
        return field.request_focus();
    }
    field.set_text(Some(&CefString::from("")));
    open_profile(Some(name));
    reload();
}

/// Each profile has its own process, so nothing in memory is shared either. If
/// it already runs, its window comes to the front.
fn open_profile(name: Option<String>) {
    let started = std::env::current_exe().and_then(|program| {
        let mut command = std::process::Command::new(program);
        if let Some(name) = name {
            command.arg(format!("{}{name}", super::PROFILE));
        }
        command.spawn()
    });
    if started.is_err() {
        library::report("The profile could not be opened".into());
    }
}

pub fn use_engine(engine: &Engine) {
    state(|s| {
        if let Ok(navigation) = s.prefs.use_engine(engine) {
            s.navigation = navigation;
        }
    });
    library::save_preferences();
    reload();
}

enum Do {
    Open(String),
    NewTab(String),
    Forget(String),
    Unmark(Bookmark),
    /// The button of a download, and the one that removes it.
    Step(i64, downloads::Step),
    Unlist(i64, downloads::Step),
    Use(Engine),
    Drop(Engine),
    Run(i32),
    Protect(Feature, String, shield::Exception),
    ForgetAnswer(String, Permission),
    Profile(Option<String>),
    Show(TabId),
    Unload(TabId),
}

pub fn press(w: &Window, id: i32) {
    let (at, part) = ((id - ROWS) as usize / 3, (id - ROWS) % 3);
    let Some(action) = browse(|b| {
        let url = match b.items.get(at)? {
            Item::Page(url) => url,
            Item::Bookmark(b) => &b.url,
            _ => "",
        };
        Some(match (b.items.get(at)?, part) {
            (Item::Page(_) | Item::Bookmark(_), 0) => Do::Open(url.to_owned()),
            (Item::Page(_) | Item::Bookmark(_), 1) => Do::NewTab(url.to_owned()),
            (Item::Page(url), _) => Do::Forget(url.clone()),
            (Item::Bookmark(b), _) => Do::Unmark(b.clone()),
            (Item::Download(line), 1) => Do::Step(line.id, line.step),
            (Item::Download(line), 2) => Do::Unlist(line.id, line.step),
            (Item::Download(..), _) => return None,
            (Item::Engine(e, _), 0 | 1) => Do::Use(e.clone()),
            (Item::Engine(e, _), _) => Do::Drop(e.clone()),
            (Item::Command(id, _) | Item::Choice(id, _), 1) => Do::Run(*id),
            (Item::Exception(f, site, kind), 1) => Do::Protect(*f, site.clone(), *kind),
            (Item::Answer(origin, p), 1) => Do::ForgetAnswer(origin.clone(), *p),
            (Item::Profile(name, _), 1) => Do::Profile(name.clone()),
            (Item::Tab(id, _), 0) => Do::Show(*id),
            (Item::Tab(id, true), 1) => Do::Unload(*id),
            (
                Item::Command(..)
                | Item::Choice(..)
                | Item::Exception(..)
                | Item::Answer(..)
                | Item::Profile(..)
                | Item::Tab(..)
                | Item::Text,
                _,
            ) => return None,
        })
    }) else {
        return;
    };
    if part == 2 || matches!(action, Do::Protect(..) | Do::ForgetAnswer(..) | Do::Run(_)) {
        browse(|b| b.focus = Some(at));
    }
    match action {
        Do::Open(url) => engine::dispatch(w, Action::Submit(&url)),
        Do::NewTab(url) => {
            if let Ok(url) = WebAddress::parse(&url) {
                let private =
                    state(|s| s.tabs.active.and_then(|t| s.tabs.get(t)).map(|t| t.private));
                ui::open(w, Destination::Web(url), private == Some(true), None, true);
            }
        }
        Do::Forget(url) => library::forget_page(url),
        Do::Unmark(bookmark) => library::remove_bookmark(bookmark),
        Do::Step(id, step) => downloads::step(id, step),
        Do::Unlist(id, step) if step.ended() => downloads::remove(id),
        Do::Unlist(id, _) => downloads::cancel(id),
        Do::Use(engine) => use_engine(&engine),
        Do::Run(id) => {
            ui::post(ui::Cmd::Button(id));
        }
        Do::Protect(feature, site, kind) => {
            shield::restore(feature, &site, kind, is_private());
            reload();
        }
        Do::ForgetAnswer(origin, permission) => {
            shield::forget_answer(&origin, permission, is_private());
            reload();
        }
        Do::Profile(name) => open_profile(name),
        Do::Show(id) => ui::select(w, |tabs| tabs.switch(id)),
        Do::Unload(id) => {
            sleep::unload(id);
            reload();
        }
        Do::Drop(engine) => {
            state(|s| {
                if let Ok(navigation) = s.prefs.remove_engine(&engine) {
                    s.navigation = navigation;
                }
            });
            library::save_preferences();
            reload();
        }
    }
}

wrap_textfield_delegate! {
    struct Query {}
    impl ViewDelegate {
        fn on_focus(&self, _view: Option<&mut View>) {
            glass::touch();
        }
        fn on_blur(&self, _view: Option<&mut View>) {
            glass::touch();
        }
    }
    impl TextfieldDelegate {
        fn on_after_user_action(&self, _field: Option<&mut Textfield>) {
            // The field of these lists is for adding something.
            if browse(|b| {
                b.kind
                    .is_some_and(|k| !matches!(k, Kind::Engines | Kind::Profiles))
            }) {
                ui::later(reload);
            }
        }
        fn on_keyboard_event(
            &self,
            _field: Option<&mut Textfield>,
            event: Option<&KeyboardInputEvent>,
        ) -> i32 {
            let Some(key) = event else { return 0 };
            if key.type_ != KeyEventType::RAWKEYDOWN && key.type_ != KeyEventType::KEYDOWN {
                return 0;
            }
            match key.windows_key_code {
                13 if browse(|b| matches!(b.kind, Some(Kind::Engines | Kind::Profiles))) => {
                    ui::post(ui::Cmd::Button(FIRST));
                }
                27 => ui::post(ui::Cmd::Button(CLOSE)),
                _ => return 0,
            }
            1
        }
    }
}
