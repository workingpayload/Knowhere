//! Connects the local filter engine to CEF: network decisions on the IO
//! thread, page rules over an in-process DevTools channel, list downloads and
//! the request records behind the shield button.

use super::{
    commands, data, state,
    ui::{self, Cmd},
    upgrade,
};
use browser_core::{TabId, WebAddress};
use browser_privacy::{
    Answers, Feature, Filters, List, MAX_LIST, Notice, Permission, Rejected, Settings, Source,
    Status, WebRequest, Worker, third_party,
};
use cef::*;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError, RwLock},
    time::Duration,
};

const WORLD: &str = "shield";
const BINDING: &str = "shieldSend";
/// What the script sends when the user entered something.
const EDITED: &str = "edited";
const LIMIT_MS: i64 = 2000;
/// The same for a new tab. Its page loads without page rules after this time, so
/// it must be longer than a slow start of a page process.
const OPENING_LIMIT_MS: i64 = 20_000;
const DOWNLOAD_MS: i64 = 3 * 60 * 1000;
const CHECK_MS: i64 = 6 * 60 * 60 * 1000;
/// Without any list the browser blocks almost nothing, so it asks sooner.
const RETRY_MS: i64 = 15 * 60 * 1000;
const MAX_AGE: Duration = Duration::from_secs(4 * 24 * 60 * 60);
const MAX_PAYLOAD: usize = 512 * 1024;
/// Such a payload with every character escaped, and what surrounds it.
const MAX_EVENT: usize = 7 * MAX_PAYLOAD;
const MAX_HOSTS: usize = 500;

/// Read on the IO thread, so nothing here waits for the UI or the disk.
#[derive(Default)]
struct Shared {
    /// In the order of `List::ALL`.
    filters: RwLock<[Option<Arc<Filters>>; 2]>,
    policy: RwLock<Policy>,
    tabs: Mutex<HashMap<TabId, TabNet>>,
}
#[derive(Default)]
struct Policy {
    settings: Settings,
    /// Site exceptions made in private tabs, by feature. Never saved.
    private: [HashSet<String>; 4],
    /// Hosts that the user continued to without encryption, in regular and in
    /// private tabs. Never saved.
    http: [HashSet<String>; 2],
    /// What the user answered in private tabs. Never saved. Answers given in
    /// regular tabs do not count there.
    answers: Answers,
}
#[derive(Default)]
struct TabNet {
    private: bool,
    /// Host of the committed top-level page.
    site: String,
}
static SHARED: LazyLock<Shared> = LazyLock::new(Shared::default);

fn tabs() -> MutexGuard<'static, HashMap<TabId, TabNet>> {
    SHARED.tabs.lock().unwrap_or_else(PoisonError::into_inner)
}
fn filters() -> [Option<Arc<Filters>>; 2] {
    SHARED
        .filters
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}
fn page_filters() -> Option<Arc<Filters>> {
    filters()[List::Ads as usize].clone()
}
fn policy<T>(f: impl FnOnce(&mut Policy) -> T) -> T {
    f(&mut SHARED
        .policy
        .write()
        .unwrap_or_else(PoisonError::into_inner))
}
/// Whether a protection applies to a site.
pub fn active(feature: Feature, site: &str, private: bool) -> bool {
    let p = SHARED.policy.read().unwrap_or_else(PoisonError::into_inner);
    let excepted = p.settings.exceptions(feature).contains(site)
        || (private && p.private[feature as usize].contains(site))
        || (feature == Feature::Https && p.http[usize::from(private)].contains(site));
    p.settings.is_on(feature) && !excepted
}
/// Sites where third-party cookies are allowed, or None when they always are.
pub fn cookie_exceptions(private: bool) -> Option<BTreeSet<String>> {
    policy(|p| {
        p.settings.is_on(Feature::Cookies).then(|| {
            let mut sites = p.settings.exceptions(Feature::Cookies).clone();
            if private {
                sites.extend(p.private[Feature::Cookies as usize].iter().cloned());
            }
            sites
        })
    })
}
pub fn is_on(feature: Feature) -> bool {
    policy(|p| p.settings.is_on(feature))
}

pub fn settings<T>(f: impl FnOnce(&Settings) -> T) -> T {
    policy(|p| f(&p.settings))
}

/// Change and save a choice for all sites.
pub fn choose(f: impl FnOnce(&mut Settings)) {
    store(policy(|p| {
        f(&mut p.settings);
        p.settings.clone()
    }));
    data::apply_choices();
}

/// What the user answered to sites.
pub fn answers(private: bool) -> Answers {
    policy(|p| {
        if private {
            p.answers.clone()
        } else {
            p.settings.answers().clone()
        }
    })
}

/// The answer to a page that asks for all of these, unless it is for the user.
pub fn decided(origin: &str, wanted: &[Permission], private: bool) -> Option<bool> {
    let answers = answers(private);
    let given = answers.get(origin);
    let each: Vec<_> = wanted
        .iter()
        .map(|p| {
            let refused = settings(|s| s.refuses(*p));
            given
                .and_then(|g| g.get(p).copied())
                .or(refused.then_some(false))
        })
        .collect();
    if each.contains(&Some(false)) {
        Some(false)
    } else if each.contains(&None) {
        None
    } else {
        Some(true)
    }
}

fn change_answers(private: bool, f: impl FnOnce(&mut Answers)) {
    let save = policy(|p| {
        if private {
            f(&mut p.answers);
            return None;
        }
        f(p.settings.answers_mut());
        Some(p.settings.clone())
    });
    if let Some(settings) = save {
        store(settings);
    }
}

/// Chromium has to hear of it after its own question was answered.
pub fn answered(origin: &str, wanted: &[Permission], allow: bool, private: bool) {
    change_answers(private, |answers| {
        let given = answers.entry(origin.into()).or_default();
        given.extend(wanted.iter().map(|p| (*p, allow)));
    });
}

pub fn forget_answer(origin: &str, permission: Permission, private: bool) {
    change_answers(private, |answers| {
        if let Some(given) = answers.get_mut(origin) {
            given.remove(&permission);
            if given.is_empty() {
                answers.remove(origin);
            }
        }
    });
    data::apply_choices();
    // A page keeps what it already uses, like a camera.
    let page = commands::active(|t| (t.id, t.page.address.clone()));
    if let Some((tab, address)) = page
        && WebAddress::parse(&address).is_ok_and(|a| a.origin() == origin)
    {
        ui::post(Cmd::Reload(tab));
    }
}

/// Until the browser closes, or the last private tab for private ones.
pub fn allow_http(host: &str, private: bool) {
    policy(|p| p.http[usize::from(private)].insert(host.into()));
}
fn feature(list: List) -> Feature {
    match list {
        List::Ads => Feature::Ads,
        List::Trackers => Feature::Trackers,
    }
}
fn host(url: &str) -> Option<String> {
    WebAddress::parse(url).ok().map(|u| u.host().to_owned())
}

/// What happened to one request. Only the host is kept, never the address.
#[derive(Clone)]
pub struct Seen {
    host: String,
    kind: &'static str,
    third: bool,
    /// The list that names this request.
    list: Option<List>,
    blocked: bool,
    private: bool,
}
#[derive(Clone)]
pub struct Row {
    pub host: String,
    pub third: bool,
    pub kinds: BTreeSet<&'static str>,
    pub allowed: usize,
    pub blocked: usize,
    pub list: Option<List>,
}
/// Requests of all pages since the browser started, in memory only. Regular and
/// private tabs are counted apart.
#[derive(Clone, Default)]
pub struct Counts {
    pub requests: usize,
    /// Blocked requests, by list.
    pub blocked: [usize; 2],
    /// Blocked requests by host, for the first `MAX_HOSTS` hosts.
    pub hosts: HashMap<String, usize>,
}
/// Where a site is without a protection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exception {
    Saved,
    /// Until the last private tab closes.
    Private,
    /// The user continued to it without encryption.
    Unencrypted,
}
/// Requests of the current page of a tab, in memory only.
#[derive(Default)]
struct Page {
    total: usize,
    blocked: [usize; 2],
    index: HashMap<String, usize>,
    rows: Vec<Row>,
}
/// A tab that shows a blank page until its page rules are in place. Without a
/// live renderer Chromium would apply them after the first page has started.
struct Opening {
    url: String,
    script: i64,
    registered: bool,
    blank: bool,
}
struct Channel {
    host: BrowserHost,
    /// The blank page is still in the history.
    fresh: bool,
    /// The message that asked to remove it.
    reset: i64,
    _observer: Option<Registration>,
    /// The registered scriptlet program.
    program: Option<String>,
    /// Unanswered registrations, and the one that is still wanted.
    sent: Vec<i64>,
    wanted: i64,
}
struct Download {
    request: Option<Urlrequest>,
    url: String,
    data: Vec<u8>,
    list: List,
    serial: i64,
}
#[derive(Default)]
struct Shield {
    worker: Option<Worker>,
    /// These two are in the order of `List::ALL`.
    status: [Status; 2],
    message: [Option<&'static str>; 2],
    /// Something else that did not work.
    problem: Option<&'static str>,
    downloads: Vec<Download>,
    channels: HashMap<TabId, Channel>,
    opening: HashMap<TabId, Opening>,
    pages: HashMap<TabId, Page>,
    counts: [Counts; 2],
    serial: i64,
    /// Reload this tab once a message is answered.
    reload: Option<(TabId, i64)>,
    /// Messages whose answers move a deletion of site data forward.
    clearing: Vec<(i64, data::Step)>,
}
thread_local! {
    static SHIELD: RefCell<Shield> = RefCell::default();
}
/// UI thread only. Like `state`, never call CEF while holding it.
fn shield<T>(f: impl FnOnce(&mut Shield) -> T) -> T {
    SHIELD.with_borrow_mut(f)
}
fn serial() -> i64 {
    shield(|s| {
        s.serial += 1;
        s.serial
    })
}

pub fn directory(profile: &Path) -> PathBuf {
    profile.join("Filters")
}

/// `Cmd::Filters` follows once the rules are ready.
pub fn start(profile: &Path, settings: Settings) -> bool {
    policy(|p| p.settings = settings);
    let worker = Worker::start(directory(profile), |notice| {
        let (list, result) = match notice {
            Notice::Ready(list, filters, status) => {
                SHARED
                    .filters
                    .write()
                    .unwrap_or_else(PoisonError::into_inner)[list as usize] = Some(filters);
                (list, Ok(status))
            }
            Notice::Rejected(list, reason) => (
                list,
                Err(match reason {
                    Rejected::TooLarge => "Update refused: too large",
                    Rejected::NotAList => "Update refused: not a filter list",
                    Rejected::TooFewRules => "Update refused: list looks incomplete",
                    Rejected::Unusable => "Update refused: rules do not compile",
                    Rejected::NotSaved => "Update could not be saved",
                }),
            ),
            Notice::SettingsNotSaved => {
                return ui::post(Cmd::Problem("Shield settings could not be saved"));
            }
        };
        ui::post(Cmd::Filters(list, result));
    });
    let started = worker.is_ok();
    shield(|s| s.worker = worker.ok());
    started
}

/// Call after the message loop and before CEF shuts down.
pub fn stop() -> bool {
    let shield = SHIELD.take();
    for request in shield.downloads.into_iter().filter_map(|d| d.request) {
        request.cancel();
    }
    shield.worker.is_none_or(Worker::finish)
}

pub fn problem(text: &'static str) {
    shield(|s| s.problem = Some(text));
    ui::post(Cmd::Shield);
}

pub fn loaded(list: List, result: Result<Status, &'static str>) {
    let ready = result.is_ok();
    shield(|s| match result {
        Ok(status) => {
            s.status[list as usize] = status;
            s.message[list as usize] = None;
        }
        Err(message) => s.message[list as usize] = Some(message),
    });
    // Only the ad list has rules for pages.
    if ready && list == List::Ads {
        renew();
    }
}

pub fn check_age() {
    let mut missing = false;
    for list in List::ALL {
        if !policy(|p| p.settings.is_on(feature(list))) {
            continue;
        }
        let (source, updated) = shield(|s| {
            let status = &s.status[list as usize];
            (status.source, status.updated)
        });
        missing |= source == Source::Missing;
        if source != Source::Current
            || updated.is_none_or(|t| t.elapsed().unwrap_or_default() > MAX_AGE)
        {
            update(list);
        }
    }
    ui::post_after(Cmd::FilterAge, if missing { RETRY_MS } else { CHECK_MS });
}

// ---- Network decisions, on the IO thread ----

pub fn resource_handler(
    tab: Option<TabId>,
    private: bool,
    initiator: Option<&CefString>,
) -> Option<ResourceRequestHandler> {
    let initiator = initiator.map(CefString::to_string).unwrap_or_default();
    Some(Net::new(tab, private, initiator))
}

fn kind(t: ResourceType) -> &'static str {
    match t {
        ResourceType::SUB_FRAME => "subdocument",
        ResourceType::STYLESHEET => "stylesheet",
        ResourceType::SCRIPT | ResourceType::WORKER | ResourceType::SHARED_WORKER => "script",
        ResourceType::IMAGE | ResourceType::FAVICON => "image",
        ResourceType::FONT_RESOURCE => "font",
        ResourceType::OBJECT | ResourceType::PLUGIN_RESOURCE => "object",
        ResourceType::MEDIA => "media",
        ResourceType::XHR => "xmlhttprequest",
        ResourceType::PING => "ping",
        ResourceType::CSP_REPORT => "csp_report",
        _ => "other",
    }
}

wrap_resource_request_handler! {
    struct Net { tab: Option<TabId>, private: bool, initiator: String }
    impl ResourceRequestHandler {
        // Also runs again for every redirect target.
        fn on_before_resource_load(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            _callback: Option<&mut Callback>,
        ) -> ReturnValue {
            let Some(request) = request else {
                return ReturnValue::CONTINUE;
            };
            let resource = request.resource_type();
            if resource == ResourceType::MAIN_FRAME {
                let known = self
                    .tab
                    .and_then(|id| tabs().get(&id).map(|t| (id, t.private)));
                return known.map_or(ReturnValue::CONTINUE, |(tab, private)| {
                    upgrade::check(tab, private, request)
                });
            }
            let main = frame.is_some_and(|f| f.is_main() != 0);
            let url = CefString::from(&request.url()).to_string();
            let method = CefString::from(&request.method()).to_string();
            let Some(seen) = self.judge(&url, kind(resource), &method, main) else {
                return ReturnValue::CONTINUE;
            };
            let blocked = seen.blocked;
            ui::post(Cmd::Seen(self.tab, seen));
            if blocked {
                ReturnValue::CANCEL
            } else {
                ReturnValue::CONTINUE
            }
        }
        fn cookie_access_filter(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            request: Option<&mut Request>,
        ) -> Option<CookieAccessFilter> {
            let resource = request?.resource_type();
            if resource == ResourceType::MAIN_FRAME {
                return None;
            }
            let main = frame.is_some_and(|f| f.is_main() != 0);
            let (_, site, private) = self.page(main);
            (!site.is_empty() && active(Feature::Cookies, &site, private))
                .then(|| FirstParty::new(site))
        }
    }
}

// Cookies only for the site of the page. Chromium applies the same rule to
// scripts, but not to requests that this client looks at.
wrap_cookie_access_filter! {
    struct FirstParty { site: String }
    impl CookieAccessFilter {
        fn can_send_cookie(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            _cookie: Option<&Cookie>,
        ) -> i32 {
            self.allows(request)
        }
        fn can_save_cookie(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            _response: Option<&mut Response>,
            _cookie: Option<&Cookie>,
        ) -> i32 {
            self.allows(request)
        }
    }
}
impl FirstParty {
    fn allows(&self, request: Option<&mut Request>) -> i32 {
        let url = request.map(|r| CefString::from(&r.url()).to_string());
        let source = format!("https://{}/", self.site);
        i32::from(url.is_some_and(|url| !third_party(&url, &source)))
    }
}

impl Net {
    /// The origin of a request, the site of its page and the kind of session.
    fn page(&self, main: bool) -> (Option<String>, String, bool) {
        let origin = host(&self.initiator);
        let (committed, private) = self
            .tab
            .and_then(|id| tabs().get(&id).map(|t| (t.site.clone(), t.private)))
            .unwrap_or((String::new(), self.private));
        // A request by the top-level page names its own site. Requests from
        // frames belong to the page that contains them.
        let site = match &origin {
            Some(origin) if main || self.tab.is_none() => origin.clone(),
            _ => committed,
        };
        (origin, site, private)
    }
    /// None for anything but a web request.
    fn judge(&self, url: &str, kind: &'static str, method: &str, main: bool) -> Option<Seen> {
        let mut seen = Seen {
            host: host(url)?,
            kind,
            third: false,
            list: None,
            blocked: false,
            private: false,
        };
        let (origin, site, private) = self.page(main);
        seen.private = private;
        let source = match &origin {
            Some(_) => self.initiator.clone(),
            None if site.is_empty() => String::new(),
            None => format!("https://{site}/"),
        };
        let Some(request) = WebRequest::new(url, &source, kind, method) else {
            return Some(seen);
        };
        seen.third = !site.is_empty()
            && if origin.is_none_or(|origin| origin == site) {
                request.third_party()
            } else {
                third_party(url, &format!("https://{site}/"))
            };
        // A match is recorded even where that protection is off.
        for (list, filters) in List::ALL.into_iter().zip(filters()) {
            if filters.is_some_and(|f| f.blocks(&request)) {
                seen.blocked = active(feature(list), &site, private);
                if seen.blocked || seen.list.is_none() {
                    seen.list = Some(list);
                }
                if seen.blocked {
                    break;
                }
            }
        }
        Some(seen)
    }
}

// ---- Page rules, on the UI thread ----

/// Send a message to a tab. Its answer continues the deletion with `step`.
pub fn clear_step(tab: TabId, method: &str, params: Value, step: Option<data::Step>) {
    let id = serial();
    if let Some(step) = step {
        shield(|s| s.clearing.push((id, step)));
    }
    transmit(tab, id, None, method, params);
}

/// Send a message whose answer does not matter.
pub fn command(tab: TabId, method: &str, params: Value) {
    send(tab, None, method, params);
}

/// Ask for an answer that every working page can give.
pub fn ping(tab: TabId) -> i64 {
    send(tab, None, "Runtime.evaluate", json!({"expression": "0"}))
}

fn send(tab: TabId, session: Option<&str>, method: &str, params: Value) -> i64 {
    let id = serial();
    transmit(tab, id, session, method, params);
    id
}

fn transmit(tab: TabId, id: i64, session: Option<&str>, method: &str, params: Value) {
    let mut message = json!({"id": id, "method": method, "params": params});
    if let Some(session) = session {
        message["sessionId"] = session.into();
    }
    if let Some(host) = shield(|s| s.channels.get(&tab).map(|c| c.host.clone())) {
        host.send_dev_tools_message(Some(message.to_string().as_bytes()));
    }
}

/// Returns the last message, whose answer means that all scripts are in place.
fn prepare(tab: TabId, session: Option<&str>) -> Option<i64> {
    send(tab, session, "Page.enable", json!({}));
    // Chromium adds the binding to new documents only while this is on.
    send(tab, session, "Runtime.enable", json!({}));
    send(
        tab,
        session,
        "Runtime.addBinding",
        json!({"name": BINDING, "executionContextName": WORLD}),
    );
    send(
        tab,
        session,
        "Target.setAutoAttach",
        json!({
            "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true,
            "filter": [{"type": "iframe"}, {"type": "worker"}],
        }),
    );
    let source = include_str!("shield.js").replace("BINDING", BINDING);
    let last = send(
        tab,
        session,
        "Page.addScriptToEvaluateOnNewDocument",
        json!({"source": source, "worldName": WORLD}),
    );
    program(tab, session).or(Some(last))
}

/// Register the scriptlets that the current rules and choices ask for.
fn program(tab: TabId, session: Option<&str>) -> Option<i64> {
    let private = tabs().get(&tab)?.private;
    let code = policy(|p| {
        let sites = p.settings.exceptions(Feature::Ads);
        let mut allowed: Vec<_> = sites.iter().map(String::as_str).collect();
        if private {
            let sites = &p.private[Feature::Ads as usize];
            allowed.extend(sites.iter().map(String::as_str));
        }
        page_filters()
            .filter(|_| p.settings.is_on(Feature::Ads))?
            .scriptlets(&allowed)
    })?;
    let id = send(
        tab,
        session,
        "Page.addScriptToEvaluateOnNewDocument",
        json!({"source": code}),
    );
    if session.is_none() {
        shield(|s| {
            if let Some(c) = s.channels.get_mut(&tab) {
                c.sent.push(id);
                c.wanted = id;
            }
        });
    }
    Some(id)
}

fn unregister(tab: TabId, script: &str) -> i64 {
    send(
        tab,
        None,
        "Page.removeScriptToEvaluateOnNewDocument",
        json!({"identifier": script}),
    )
}

/// Replace the scriptlets of open tabs. New documents use the new ones.
fn renew() {
    let old: Vec<_> = shield(|s| {
        s.channels
            .iter_mut()
            .map(|(tab, c)| {
                c.wanted = 0;
                (*tab, c.program.take())
            })
            .collect()
    });
    for (tab, script) in old {
        let removed = script.map(|script| unregister(tab, &script));
        let last = program(tab, None).or(removed);
        shield(|s| {
            if let Some((_, id)) = s.reload.as_mut().filter(|(t, _)| *t == tab) {
                *id = last.unwrap_or(0);
            }
        });
    }
}

/// Apply changed choices, then reload the tab where they were made.
fn renew_and_reload(tab: TabId) {
    shield(|s| s.reload = Some((tab, 0)));
    renew();
    match shield(|s| s.reload) {
        Some((_, id)) if id != 0 => ui::post_after(Cmd::Release(tab, id), LIMIT_MS),
        _ => release(tab, 0, true),
    }
}

pub const BLANK: &str = "about:blank";

/// Call before the view exists. Returns the address to create it with.
pub fn opened(tab: TabId, private: bool, url: String, web: bool) -> String {
    tabs().insert(
        tab,
        TabNet {
            private,
            ..Default::default()
        },
    );
    if !web {
        return url;
    }
    shield(|s| {
        s.opening.insert(
            tab,
            Opening {
                url,
                script: 0,
                registered: false,
                blank: false,
            },
        )
    });
    BLANK.into()
}

pub fn opening(tab: TabId) -> bool {
    shield(|s| s.opening.contains_key(&tab))
}

/// Replace the address that an opening tab will load.
pub fn retarget(tab: TabId, url: &str) {
    shield(|s| {
        if let Some(o) = s.opening.get_mut(&tab) {
            o.url = url.into();
        }
    });
}

/// The blank page finished loading.
pub fn blank_ready(tab: TabId) {
    advance(tab, |o| o.blank = true);
}

fn advance(tab: TabId, f: impl FnOnce(&mut Opening)) {
    let next = shield(|s| {
        let o = s.opening.get_mut(&tab)?;
        f(o);
        if !(o.registered && o.blank) {
            return None;
        }
        let host = s.channels.get(&tab)?.host.clone();
        s.opening.remove(&tab).map(|o| (host, o.url))
    });
    if let Some((host, url)) = next
        && let Some(frame) = host.browser().and_then(|b| b.main_frame())
    {
        frame.load_url(Some(&CefString::from(url.as_str())));
    }
}

pub fn attach(tab: TabId, browser: &Browser) {
    let Some(host) = browser.host() else { return };
    let observer = host.add_dev_tools_message_observer(Some(&mut Messages::new(tab)));
    shield(|s| {
        s.channels.insert(
            tab,
            Channel {
                host,
                fresh: s.opening.contains_key(&tab),
                reset: 0,
                _observer: observer,
                program: None,
                sent: Vec::new(),
                wanted: 0,
            },
        )
    });
    if let Some(script) = prepare(tab, None) {
        advance(tab, |o| o.script = script);
        // A tab must never stay blank because of a missing answer.
        ui::post_after(Cmd::Release(tab, script), OPENING_LIMIT_MS);
    }
}

pub fn closed(tab: TabId) {
    let channel = shield(|s| {
        s.pages.remove(&tab);
        s.opening.remove(&tab);
        s.channels.remove(&tab)
    });
    drop(channel);
    tabs().remove(&tab);
}

pub fn private_ended() {
    policy(|p| {
        p.private = Default::default();
        p.http[1].clear();
        p.answers.clear();
    });
    reset_counts(true);
}

pub fn counts(private: bool) -> Counts {
    shield(|s| s.counts[usize::from(private)].clone())
}

pub fn reset_counts(private: bool) {
    shield(|s| s.counts[usize::from(private)] = Counts::default());
}

/// A script is registered, or took too long.
pub fn release(tab: TabId, id: i64, late: bool) {
    advance(tab, |o| {
        if o.script == id {
            o.registered = true;
            o.blank |= late;
        }
    });
    if shield(|s| s.reload.take_if(|r| *r == (tab, id))).is_some() {
        ui::post(Cmd::Reload(tab));
    }
}

/// The address of the top-level page, also when it comes from history.
pub fn moved(tab: TabId, url: &str) {
    if let Some(t) = tabs().get_mut(&tab) {
        t.site = host(url).unwrap_or_default();
    }
    forget_blank(tab);
}

/// Chromium can refuse this while a failed load is still settling, so it is
/// tried again when loading ends.
pub fn forget_blank(tab: TabId) {
    let id = serial();
    if shield(|s| {
        let fresh = s.channels.get_mut(&tab).filter(|c| c.fresh);
        fresh.map(|c| (c.fresh, c.reset) = (false, id)).is_some()
    }) {
        transmit(tab, id, None, "Page.resetNavigationHistory", json!({}));
    }
}

/// A new top-level document replaced the previous one.
pub fn committed(tab: TabId, url: &str) {
    moved(tab, url);
    shield(|s| s.pages.remove(&tab));
}

#[derive(Deserialize)]
struct Ask {
    url: String,
    top: bool,
    first: bool,
    except: HashSet<String>,
    classes: Vec<String>,
    ids: Vec<String>,
}

wrap_dev_tools_message_observer! {
    struct Messages { tab: TabId }
    impl DevToolsMessageObserver {
        fn on_dev_tools_message(
            &self,
            _browser: Option<&mut Browser>,
            message: Option<&[u8]>,
        ) -> i32 {
            // Pages decide how long some events are. Answers to our own messages,
            // such as all cookies, may be longer.
            let message = message.filter(|m| m.len() <= MAX_EVENT || m.starts_with(b"{\"id\":"));
            if let Some(message) = message.and_then(|m| serde_json::from_slice(m).ok()) {
                receive(self.tab, &message);
            }
            1
        }
    }
}

/// Set up a cross-site frame. It and any worker wait until told to run.
pub fn child(tab: TabId, child: String, frame: bool) {
    if frame {
        prepare(tab, Some(&child));
    }
    send(
        tab,
        Some(&child),
        "Runtime.runIfWaitingForDebugger",
        json!({}),
    );
}

fn receive(tab: TabId, message: &Value) {
    let session = message["sessionId"].as_str();
    if let Some(id) = message["id"].as_i64() {
        super::hang::answered(tab, id);
        if let Some((_, step)) = shield(|s| {
            let at = s.clearing.iter().position(|c| c.0 == id)?;
            Some(s.clearing.remove(at))
        }) {
            data::advance(tab, step, message);
        }
        if message.get("error").is_some() {
            shield(|s| {
                if let Some(c) = s.channels.get_mut(&tab).filter(|c| c.reset == id) {
                    c.fresh = true;
                }
            });
        }
        if let Some(script) = message["result"]["identifier"].as_str() {
            let unwanted = shield(|s| {
                let c = s.channels.get_mut(&tab)?;
                let at = c.sent.iter().position(|sent| *sent == id)?;
                c.sent.remove(at);
                if c.wanted == id {
                    c.program = Some(script.into());
                }
                (c.wanted != id).then_some(())
            });
            if unwanted.is_some() {
                unregister(tab, script);
            }
        }
        return release(tab, id, false);
    }
    let params = &message["params"];
    match message["method"].as_str() {
        Some("Target.attachedToTarget") => {
            let Some(child) = params["sessionId"].as_str() else {
                return;
            };
            // Chromium cannot resume the target until this callback returns.
            let frame = params["targetInfo"]["type"] == "iframe";
            ui::post(Cmd::Child(tab, child.into(), frame));
        }
        Some("Page.javascriptDialogOpening") => super::hang::dialog(tab, true),
        Some("Page.javascriptDialogClosed") => super::hang::dialog(tab, false),
        Some("Runtime.bindingCalled") if params["name"] == BINDING => {
            let payload = params["payload"].as_str().unwrap_or_default();
            if payload.len() > MAX_PAYLOAD {
                return;
            }
            if payload == EDITED {
                return super::sleep::edited(tab);
            }
            let Ok(ask) = serde_json::from_str::<Ask>(payload) else {
                return;
            };
            if let Some(reply) = answer(tab, &ask) {
                send(
                    tab,
                    session,
                    "Runtime.evaluate",
                    json!({
                        "contextId": params["executionContextId"],
                        "expression": format!("shieldApply({reply})"),
                    }),
                );
            }
        }
        _ => (),
    }
}

fn answer(tab: TabId, ask: &Ask) -> Option<Value> {
    let (site, private) = tabs().get(&tab).map(|t| (t.site.clone(), t.private))?;
    let site = if ask.top { host(&ask.url)? } else { site };
    if !active(Feature::Ads, &site, private) {
        return None;
    }
    let filters = page_filters()?;
    if !ask.first {
        let rules = filters.generic(&ask.classes, &ask.ids, &ask.except);
        return (!rules.is_empty()).then(|| json!({"rules": rules}));
    }
    let page = filters.page(&ask.url);
    let procedural: Vec<Value> = page
        .procedural
        .iter()
        .filter_map(|rule| serde_json::from_str(rule).ok())
        .collect();
    Some(json!({
        "css": page.css, "procedural": procedural, "generic": page.generic,
        "except": page.exceptions, "rules": [],
    }))
}

// ---- Filter list download ----

wrap_urlrequest_client! {
    struct Fetch { serial: i64 }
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
            let full = shield(|s| {
                let Some(d) = s.downloads.iter_mut().find(|d| d.serial == self.serial) else {
                    return true;
                };
                let room = (MAX_LIST + 1).saturating_sub(d.data.len());
                d.data.extend_from_slice(&bytes[..bytes.len().min(room)]);
                d.data.len() > MAX_LIST
            });
            if full && let Some(request) = request {
                request.cancel();
            }
        }
        fn on_request_complete(&self, request: Option<&mut Urlrequest>) {
            let Some(d) = shield(|s| {
                let at = s.downloads.iter().position(|d| d.serial == self.serial)?;
                Some(s.downloads.remove(at))
            }) else {
                return;
            };
            let complete = request.is_some_and(|r| {
                r.request_status() == UrlrequestStatus::SUCCESS
                    && r.response().is_some_and(|r| r.status() == 200)
            });
            shield(|s| match &s.worker {
                // The store reports an oversized list with the right reason.
                Some(worker) if complete || d.data.len() > MAX_LIST => {
                    worker.install(d.list, d.url, d.data);
                }
                _ => s.message[d.list as usize] = Some("Update failed: list not reachable"),
            });
        }
    }
}

/// Fetch without cookies, cache or redirects. The list in use stays active
/// until the worker has accepted the new one.
pub fn update(list: List) {
    if shield(|s| s.downloads.iter().any(|d| d.list == list)) {
        return;
    }
    let url = policy(|p| match list {
        List::Ads => p.settings.list_url.clone(),
        List::Trackers => p.settings.tracker_url.clone(),
    });
    let Some(request) = request_create() else {
        return;
    };
    request.set_url(Some(&CefString::from(url.as_str())));
    request.set_method(Some(&CefString::from("GET")));
    let flags = sys::cef_urlrequest_flags_t::UR_FLAG_DISABLE_CACHE
        | sys::cef_urlrequest_flags_t::UR_FLAG_STOP_ON_REDIRECT;
    request.set_flags(flags.0);
    let serial = serial();
    shield(|s| {
        s.message[list as usize] = Some("Updating...");
        s.downloads.push(Download {
            request: None,
            url,
            data: Vec::new(),
            list,
            serial,
        });
    });
    // No context: the browser's own profile, never that of a tab.
    let started = urlrequest_create(
        Some(&mut request.clone()),
        Some(&mut Fetch::new(serial)),
        None,
    );
    shield(|s| match started {
        Some(r) => {
            if let Some(d) = s.downloads.iter_mut().find(|d| d.serial == serial) {
                d.request = Some(r);
            }
        }
        None => {
            s.downloads.retain(|d| d.serial != serial);
            s.message[list as usize] = Some("Update failed: could not start");
        }
    });
    ui::post_after(Cmd::DownloadLimit(serial), DOWNLOAD_MS);
}

pub fn download_limit(serial: i64) {
    let request = shield(|s| {
        let d = s.downloads.iter().find(|d| d.serial == serial)?;
        d.request.clone()
    });
    if let Some(request) = request {
        request.cancel();
    }
}

pub fn reload_rules() {
    shield(|s| {
        if let Some(worker) = &s.worker {
            worker.reload();
        }
    });
}

// ---- Request records and choices ----

pub fn seen(tab: Option<TabId>, seen: Seen) {
    // A late report must not outlive the private tabs.
    if seen.private && !state(|s| s.tabs.items.iter().any(|t| t.private)) {
        return;
    }
    shield(|s| {
        let counts = &mut s.counts[usize::from(seen.private)];
        counts.requests += 1;
        if let Some(list) = seen.list.filter(|_| seen.blocked) {
            counts.blocked[list as usize] += 1;
            if let Some(count) = counts.hosts.get_mut(&seen.host) {
                *count += 1;
            } else if counts.hosts.len() < MAX_HOSTS {
                counts.hosts.insert(seen.host.clone(), 1);
            }
        }
        let Some(tab) = tab.filter(|id| s.channels.contains_key(id)) else {
            return;
        };
        let page = s.pages.entry(tab).or_default();
        page.total += 1;
        if let Some(list) = seen.list.filter(|_| seen.blocked) {
            page.blocked[list as usize] += 1;
        }
        let at = match page.index.get(&seen.host) {
            Some(at) => *at,
            None if page.rows.len() == MAX_HOSTS => return,
            None => {
                page.index.insert(seen.host.clone(), page.rows.len());
                page.rows.push(Row {
                    host: seen.host,
                    third: seen.third,
                    kinds: BTreeSet::new(),
                    allowed: 0,
                    blocked: 0,
                    list: None,
                });
                page.rows.len() - 1
            }
        };
        let row = &mut page.rows[at];
        row.kinds.insert(seen.kind);
        if seen.blocked {
            row.blocked += 1;
        } else {
            row.allowed += 1;
        }
        if seen.blocked || row.list.is_none() {
            row.list = seen.list.or(row.list);
        }
    });
}

/// The number of requests of the current page, and its hosts in order.
pub fn requests(tab: TabId) -> (usize, Vec<Row>) {
    shield(|s| {
        s.pages
            .get(&tab)
            .map(|p| (p.total, p.rows.clone()))
            .unwrap_or_default()
    })
}

pub struct Panel {
    /// The site of the current page, if it is a web page.
    pub site: Option<String>,
    pub private: bool,
    /// For each feature: on for all sites, and on for this one.
    pub features: [(bool, bool); 4],
    /// Blocked requests of the current page, by list.
    pub blocked: [usize; 2],
    pub hosts: Vec<(String, usize)>,
    pub total: usize,
    pub lines: Vec<String>,
    /// A protection or setting that does not work.
    pub problem: Option<&'static str>,
}

/// What the shield button shows: a problem, whether requests are filtered on
/// this page, and how many were blocked.
pub fn summary(tab: TabId) -> (Option<&'static str>, bool, usize) {
    let (site, private) = tabs()
        .get(&tab)
        .map(|t| (t.site.clone(), t.private))
        .unwrap_or_default();
    let on = active(Feature::Ads, &site, private) || active(Feature::Trackers, &site, private);
    shield(|s| {
        let blocked = s.pages.get(&tab).map_or(0, |p| p.blocked.iter().sum());
        (s.problem, on, blocked)
    })
}

pub fn panel(tab: TabId) -> Panel {
    let (site, private) = tabs()
        .get(&tab)
        .map(|t| (t.site.clone(), t.private))
        .unwrap_or_default();
    let features =
        Feature::ALL.map(|f| (policy(|p| p.settings.is_on(f)), active(f, &site, private)));
    shield(|s| {
        let page = s.pages.get(&tab);
        let mut hosts: Vec<_> = page
            .into_iter()
            .flat_map(|p| &p.rows)
            .filter(|r| r.blocked > 0)
            .map(|r| (r.host.clone(), r.blocked))
            .collect();
        hosts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        hosts.truncate(6);
        let mut lines = Vec::new();
        for (name, list) in ["Ad list", "Tracker list"].into_iter().zip(List::ALL) {
            let status = &s.status[list as usize];
            let text = match status.source {
                Source::Missing => "missing".into(),
                Source::Current => format!("{} rules, {}", status.rules, age(status)),
                Source::Previous => {
                    format!("damaged, using the last good one ({} rules)", status.rules)
                }
            };
            lines.push(format!("{name}: {text}"));
            lines.extend(s.message[list as usize].map(|m| format!("    {m}")));
        }
        // Both lists are compiled with the same custom rules.
        let status = &s.status[0];
        lines.push(if status.custom_failed {
            "Custom rules could not be read".into()
        } else {
            format!("Custom rules: {}", status.custom_rules)
        });
        Panel {
            site: (!site.is_empty()).then_some(site),
            private,
            features,
            blocked: page.map_or([0; 2], |p| p.blocked),
            hosts,
            total: s.counts[usize::from(private)].blocked.iter().sum(),
            lines,
            problem: s.problem,
        }
    })
}

fn age(status: &Status) -> String {
    let days = status
        .updated
        .map_or(0, |t| t.elapsed().unwrap_or_default().as_secs() / 86_400);
    match days {
        0 => "updated today".into(),
        1 => "updated yesterday".into(),
        n => format!("updated {n} days ago"),
    }
}

pub fn toggle_site(tab: TabId, feature: Feature) {
    let Some((site, private)) = tabs()
        .get(&tab)
        .map(|t| (t.site.clone(), t.private))
        .filter(|(site, _)| !site.is_empty())
    else {
        return;
    };
    let save = policy(|p| {
        // Continuing without encryption turned HTTPS-first off for the host.
        if feature == Feature::Https && p.http[usize::from(private)].remove(&site) {
            return None;
        }
        if private {
            // A saved choice keeps applying; only the private one changes.
            let sites = &mut p.private[feature as usize];
            if !sites.remove(&site) {
                sites.insert(site);
            }
            return None;
        }
        p.settings.toggle_site(feature, site);
        Some(p.settings.clone())
    });
    if let Some(settings) = save {
        store(settings);
    }
    apply(tab, feature);
}

pub fn toggle_all(tab: TabId, feature: Feature) {
    let settings = policy(|p| {
        p.settings.toggle(feature);
        p.settings.clone()
    });
    store(settings);
    apply(tab, feature);
}

fn apply(tab: TabId, feature: Feature) {
    if feature == Feature::Cookies {
        data::apply_choices();
    }
    if feature == Feature::Ads {
        renew_and_reload(tab);
    } else {
        ui::post(Cmd::Reload(tab));
    }
}

/// All sites without some protection, as far as a kind of tab is concerned.
pub fn exceptions(private: bool) -> Vec<(Feature, String, Exception)> {
    policy(|p| {
        let mut all = Vec::new();
        for feature in Feature::ALL {
            let saved = p.settings.exceptions(feature).iter();
            all.extend(saved.map(|s| (feature, s.clone(), Exception::Saved)));
            if private {
                let sites = p.private[feature as usize].iter();
                all.extend(sites.map(|s| (feature, s.clone(), Exception::Private)));
            }
        }
        let hosts = p.http[usize::from(private)].iter();
        all.extend(hosts.map(|s| (Feature::Https, s.clone(), Exception::Unencrypted)));
        all.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| (a.0 as u8).cmp(&(b.0 as u8))));
        all
    })
}

/// Protect a site again.
pub fn restore(feature: Feature, site: &str, kind: Exception, private: bool) {
    let save = policy(|p| {
        match kind {
            Exception::Saved if p.settings.exceptions(feature).contains(site) => {
                p.settings.toggle_site(feature, site.into());
                return Some(p.settings.clone());
            }
            Exception::Saved => (),
            Exception::Private => {
                p.private[feature as usize].remove(site);
            }
            Exception::Unencrypted => {
                p.http[usize::from(private)].remove(site);
            }
        }
        None
    });
    if let Some(settings) = save {
        store(settings);
    }
    follow(feature, |s| s == site);
}

/// Protect all sites again. From a private tab this only ends private choices.
pub fn reset_sites(private: bool) {
    if private {
        policy(|p| {
            p.private = Default::default();
            p.http[1].clear();
            p.answers.clear();
        });
    } else {
        policy(|p| p.http[0].clear());
        forget_sites();
    }
    data::apply_choices();
    match here(|_| true) {
        Some(tab) => renew_and_reload(tab),
        None => renew(),
    }
}

/// The active tab, if the choice concerns its site.
fn here(concerns: impl FnOnce(&str) -> bool) -> Option<TabId> {
    let id = state(|s| s.tabs.active)?;
    let site = tabs().get(&id)?.site.clone();
    (!site.is_empty() && concerns(&site)).then_some(id)
}

/// Use changed exceptions, and load the active page again if it is concerned.
fn follow(feature: Feature, concerns: impl FnOnce(&str) -> bool) {
    match here(concerns) {
        Some(tab) => apply(tab, feature),
        None if feature == Feature::Cookies => data::apply_choices(),
        None if feature == Feature::Ads => renew(),
        None => (),
    }
}

pub fn forget_sites() {
    store(policy(|p| {
        p.settings.forget_sites();
        p.settings.clone()
    }));
}

fn store(settings: Settings) {
    shield(|s| {
        if let Some(worker) = &s.worker {
            worker.save(settings);
        }
    });
}
