//! Tabs in the background rest: first they are paused, later they can be
//! unloaded. Tabs in use never are.

use super::{commands, downloads, library, panel, shield, state, ui};
use browser_core::{Keep, Rest, TabId, WebAddress, rest};
use browser_privacy::Permission;
use browser_storage::Sleep;
use cef::*;
use serde_json::json;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

const PAUSE: Duration = Duration::from_secs(5 * 60);
const UNLOAD: Duration = Duration::from_secs(60 * 60);
const CHECK: Duration = Duration::from_secs(30);

#[derive(Default)]
struct Tab {
    /// The last time it was seen on the screen.
    seen: Option<Instant>,
    paused: bool,
    /// Its page is asked to leave, to unload it.
    leaving: bool,
    capture: bool,
    // About the current document.
    sound: bool,
    edited: bool,
    stays: bool,
}
#[derive(Default)]
struct Sleeping {
    tabs: HashMap<TabId, Tab>,
    shown: Vec<TabId>,
}
thread_local! {
    static SLEEPING: RefCell<Sleeping> = RefCell::default();
}
fn sleeping<T>(f: impl FnOnce(&mut Sleeping) -> T) -> T {
    SLEEPING.with_borrow_mut(f)
}
fn tab<T>(id: TabId, f: impl FnOnce(&mut Tab) -> T) -> T {
    sleeping(|s| f(s.tabs.entry(id).or_default()))
}

/// When to pause and when to unload.
fn limits() -> (Duration, Duration) {
    // Test with seconds instead of minutes, as in "3,8".
    if cfg!(debug_assertions)
        && let Ok(text) = std::env::var("KNOWHERE_TEST_SLEEP")
        && let Some((pause, unload)) = text.split_once(',')
        && let (Ok(pause), Ok(unload)) = (pause.parse(), unload.parse())
    {
        return (Duration::from_secs(pause), Duration::from_secs(unload));
    }
    (PAUSE, UNLOAD)
}

fn host(id: TabId) -> Option<String> {
    let address = state(|s| s.tabs.get(id).map(|t| t.page.address.clone()))?;
    WebAddress::parse(&address)
        .ok()
        .map(|a| a.host().to_owned())
}

fn browser(id: TabId) -> Option<Browser> {
    state(|s| s.views.get(&id).cloned())?.browser()
}

/// Why this tab has to stay as it is, with the strongest reason first.
pub fn keeps(id: TabId) -> Vec<Keep> {
    let (shown, page) = state(|s| {
        let page = s.tabs.get(id).map(|t| {
            let history = t.page.can_go_back || t.page.can_go_forward;
            (t.page.loading, t.pinned, t.private, history)
        });
        (s.tabs.shown(), page)
    });
    let Some((loading, pinned, private, history)) = page else {
        return Vec::new();
    };
    let (capture, sound, edited, stays) = tab(id, |t| (t.capture, t.sound, t.edited, t.stays));
    let notifies = || {
        let address = state(|s| s.tabs.get(id).map(|t| t.page.address.clone()));
        let origin = address.and_then(|a| Some(WebAddress::parse(&a).ok()?.origin()));
        origin.is_some_and(|origin| {
            shield::decided(&origin, &[Permission::Notifications], private) == Some(true)
        })
    };
    let posted = || {
        let entry = browser(id).and_then(|b| b.host()?.visible_navigation_entry());
        entry.is_some_and(|e| e.has_post_data() != 0)
    };
    let same_site =
        || host(id).is_some_and(|h| shown.iter().any(|t| host(*t).as_ref() == Some(&h)));
    [
        (Keep::Shown, shown.contains(&id)),
        (Keep::Loading, loading || shield::opening(id)),
        (Keep::Question, panel::asks(id)),
        (Keep::Download, downloads::running_in(id) > 0),
        (Keep::Capture, capture),
        (Keep::Sound, sound),
        (Keep::Edited, edited),
        (Keep::Pinned, pinned),
        (Keep::Notifications, notifies()),
        (Keep::SameSite, same_site()),
        (Keep::Leave, stays),
        (Keep::Posted, posted()),
        (Keep::History, history),
    ]
    .into_iter()
    .filter_map(|(reason, applies)| applies.then_some(reason))
    .collect()
}

pub fn is_paused(id: TabId) -> bool {
    sleeping(|s| s.tabs.get(&id).is_some_and(|t| t.paused))
}

fn set(id: TabId, paused: bool) {
    if tab(id, |t| std::mem::replace(&mut t.paused, paused)) != paused {
        let state = if paused { "frozen" } else { "active" };
        shield::command(id, "Page.setWebLifecycleState", json!({"state": state}));
    }
}

pub fn wake(id: TabId) {
    set(id, false);
}

/// Other tabs are shown now.
pub fn shown() {
    let now = Instant::now();
    let shown = state(|s| s.tabs.shown());
    let hidden = sleeping(|s| std::mem::replace(&mut s.shown, shown.clone()));
    for id in hidden.into_iter().chain(shown.iter().copied()) {
        if state(|s| s.tabs.get(id).is_some()) {
            tab(id, |t| t.seen = Some(now));
        }
    }
    let sites: HashSet<_> = shown.iter().filter_map(|id| host(*id)).collect();
    let paused: Vec<_> = sleeping(|s| {
        let paused = s.tabs.iter().filter(|(_, t)| t.paused);
        paused.map(|(id, _)| *id).collect()
    });
    for id in paused {
        if shown.contains(&id) || host(id).is_some_and(|h| sites.contains(&h)) {
            wake(id);
        }
    }
}

/// Look at all tabs from time to time.
pub fn check() {
    check_now();
    let next = CHECK.min(limits().0 / 3).as_millis() as i64;
    ui::post_after(ui::Cmd::call(check), next.max(500));
}

fn check_now() {
    let (pause, unload) = limits();
    let (mode, closing) = state(|s| (s.prefs.sleep, s.closing));
    if !closing {
        let now = Instant::now();
        let loaded: Vec<_> = state(|s| s.views.keys().copied().collect());
        for id in loaded {
            let keeps = keeps(id);
            let hidden = tab(id, |t| {
                if keeps.contains(&Keep::Shown) {
                    t.seen = Some(now);
                }
                now - *t.seen.get_or_insert(now)
            });
            let pause = (mode != Sleep::Off).then_some(pause);
            let unload = (mode == Sleep::Unload).then_some(unload);
            match rest(hidden, &keeps, pause, unload) {
                Rest::Run => wake(id),
                Rest::Pause => set(id, true),
                Rest::Unload => leave(id),
            }
        }
    }
}

/// Ask the page to leave, as if its tab closed.
fn leave(id: TabId) {
    let Some(host) = browser(id).and_then(|b| b.host()) else {
        return;
    };
    // A paused page could not answer.
    wake(id);
    tab(id, |t| t.leaving = true);
    host.close_browser(0);
}

pub fn may_unload(id: TabId) -> bool {
    let loaded = state(|s| s.views.contains_key(&id));
    loaded && keeps(id).into_iter().all(Keep::may_unload_on_request)
}

/// The user wants the memory of this tab.
pub fn unload(id: TabId) -> bool {
    let free = may_unload(id);
    if free {
        leave(id);
    }
    free
}

pub fn unload_others() {
    let loaded: Vec<_> = state(|s| {
        let shown = s.tabs.shown();
        let loaded = s.views.keys().filter(|id| !shown.contains(id));
        loaded.copied().collect()
    });
    let count = loaded.len();
    let unloaded = loaded.into_iter().filter(|id| unload(*id)).count();
    let stay = match count - unloaded {
        0 => String::new(),
        n => format!(" Still in use and kept: {n}. The list of resources tells why."),
    };
    if let Some(active) = commands::active(|t| t.id) {
        panel::tell(active, format!("Unloading tabs: {unloaded}.{stay}"), None);
    }
}

pub fn choose(at: usize) {
    state(|s| s.prefs.sleep = commands::SLEEP_CHOICES[at].0);
    library::save_preferences();
    check_now();
}

/// Whether the page leaves because it is unloaded, and not closed by the user.
pub fn is_leaving(id: TabId) -> bool {
    sleeping(|s| s.tabs.get(&id).is_some_and(|t| t.leaving))
}

/// The page wants to stay, or something else needs it now.
pub fn stay(id: TabId, asked: bool) {
    tab(id, |t| {
        t.leaving = false;
        t.stays |= asked;
    });
}

/// A new document replaced the last one. It is not paused.
pub fn committed(id: TabId) {
    tab(id, |t| {
        (t.paused, t.sound, t.edited, t.stays) = Default::default();
    });
}

/// The page is gone, and its tab may be too.
pub fn closed(id: TabId) {
    sleeping(|s| s.tabs.remove(&id));
}

pub fn edited(id: TabId) {
    tab(id, |t| t.edited = true);
}

pub fn capturing(id: TabId, on: bool) {
    tab(id, |t| t.capture = on);
}

wrap_audio_handler! {
    pub struct Sound { id: TabId }
    impl AudioHandler {
        // Asked whenever a page starts to play. Refusing the samples leaves the
        // sound as it is.
        fn audio_parameters(
            &self,
            _browser: Option<&mut Browser>,
            _params: Option<&mut AudioParameters>,
        ) -> i32 {
            tab(self.id, |t| t.sound = true);
            0
        }
    }
}
