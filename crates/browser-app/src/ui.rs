use super::{
    browse, checkpoint,
    commands::*,
    context, data, destination, downloads, engine, find, hang, keys, library, pages, palette,
    panel, shield, sleep, state, suggest, tabbar,
    theme::{self, Fit, Role},
    update, upgrade,
};
use browser_core::{Action, Destination, GROUP_COLORS, GroupId, Security, TabId, WebAddress};
use browser_privacy::{DNS_SERVERS, Feature, List, Permission};
use cef::*;
use std::{
    cell::RefCell,
    sync::{Arc, Mutex, PoisonError},
};

thread_local! {
    /// What the entries of the open tab menu stand for.
    static TARGETS: RefCell<(Vec<GroupId>, Vec<TabId>)> = RefCell::default();
    static WAITING: RefCell<Waiting> = RefCell::default();
}

/// Repaints that are already on their way. Pages report in bursts, and one
/// repaint shows all of it.
#[derive(Default)]
struct Waiting {
    tabs: bool,
    /// The shown tab reported it, so the toolbar follows too.
    toolbar: bool,
    /// The address of this tab changed.
    address: Option<TabId>,
    counts: bool,
}
const COUNT_MS: i64 = 100;

pub fn client() -> Size {
    let bounds = state(|s| s.window.clone()).map(|w| w.client_area_bounds_in_screen());
    bounds.map_or(Size::default(), |r| Size {
        width: r.width,
        height: r.height,
    })
}

/// The width of the tabs at the side.
pub fn column_width() -> i32 {
    if client().width < 900 { 160 } else { 230 }
}

pub fn viewport() -> Option<BrowserView> {
    state(|s| s.views.get(&s.tabs.active?).cloned())
}

#[derive(Clone)]
pub enum Cmd {
    Start,
    Show,
    Raise,
    Quit,
    Refresh,
    Button(i32),
    Open {
        url: WebAddress,
        opener: TabId,
        activate: bool,
    },
    Remove(TabId),
    /// The page agreed to leave, but its tab stays.
    Unloaded(TabId),
    /// The filter worker finished a load, or could not do its work.
    Filters(List, Result<browser_privacy::Status, &'static str>),
    Problem(&'static str),
    FilterAge,
    Seen(Option<TabId>, shield::Seen),
    Counted,
    /// A page reported something that the tabs or the toolbar show.
    Changed,
    /// This top-level load may still have no answer.
    Slow(TabId, u64),
    Tell(TabId, &'static str),
    Notices,
    Inspect,
    /// Close the browser and delete all browsing data.
    Wipe(TabId),
    Shield,
    Release(TabId, i64),
    Child(TabId, String, bool),
    BlankReady(TabId),
    Reload(TabId),
    DownloadLimit(i64),
    /// The colors of the views were reset.
    Themed,
    /// The page of this tab got the keyboard.
    Focused(TabId),
    Call(Call),
}

type Call = Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>;

/// Run something on the UI thread, from any thread.
pub fn later(f: impl FnOnce() + Send + 'static) {
    post(Cmd::call(f));
}

impl Cmd {
    pub fn call(f: impl FnOnce() + Send + 'static) -> Self {
        Self::Call(Arc::new(Mutex::new(Some(Box::new(f)))))
    }
}

wrap_task! {
    struct Later { cmd: Cmd }
    impl Task {
        fn execute(&self) {
            // CEF still runs waiting tasks while it shuts down.
            if super::running() {
                run(self.cmd.clone());
            }
        }
    }
}

/// Show soon what a page reported.
pub fn changed(tab: TabId, address: bool) {
    let waiting = WAITING.with_borrow_mut(|p| {
        if state(|s| s.tabs.active) == Some(tab) {
            p.toolbar = true;
            if address {
                p.address = Some(tab);
            }
        }
        std::mem::replace(&mut p.tabs, true)
    });
    if !waiting {
        post(Cmd::Changed);
    }
}

/// Commands change the view tree, so they never run inside the CEF callback
/// that requested them.
pub fn post(cmd: Cmd) {
    post_task(ThreadId::UI, Some(&mut Later::new(cmd)));
}

pub fn post_after(cmd: Cmd, delay_ms: i64) {
    post_delayed_task(ThreadId::UI, Some(&mut Later::new(cmd)), delay_ms);
}

fn run(cmd: Cmd) {
    match cmd {
        Cmd::Quit => return quit_message_loop(),
        Cmd::Start => {
            state(|s| s.context_ready = true);
            return start();
        }
        Cmd::Filters(list, result) => {
            shield::loaded(list, result);
            // The tracker list is always the last one to arrive.
            if list == List::Trackers && !state(|s| std::mem::replace(&mut s.filters_ready, true)) {
                start();
                shield::check_age();
            }
            return;
        }
        Cmd::FilterAge => return shield::check_age(),
        Cmd::Release(tab, id) => return shield::release(tab, id, true),
        Cmd::Child(tab, session, frame) => return shield::child(tab, session, frame),
        Cmd::Reload(tab) => {
            sleep::wake(tab);
            if let Some(b) = state(|s| s.views.get(&tab).cloned()).and_then(|v| v.browser()) {
                b.reload();
            }
            return;
        }
        Cmd::BlankReady(tab) => return shield::blank_ready(tab),
        Cmd::DownloadLimit(id) => return shield::download_limit(id),
        Cmd::Problem(text) => return shield::problem(text),
        Cmd::Seen(tab, seen) => {
            shield::seen(tab, seen);
            if !WAITING.with_borrow_mut(|p| std::mem::replace(&mut p.counts, true)) {
                post_after(Cmd::Counted, COUNT_MS);
            }
            return;
        }
        Cmd::Counted => {
            WAITING.with_borrow_mut(|p| p.counts = false);
            browse::counted();
            panel::requested();
            return refresh_shield();
        }
        Cmd::Slow(tab, id) => {
            if state(|s| s.tabs.get(tab).is_some_and(|t| t.page.loading))
                && let Some(url) = upgrade::waiting(tab, id)
            {
                panel::offer(tab, url, "does not answer over an encrypted connection.");
            }
            return;
        }
        Cmd::Tell(tab, text) => return panel::tell(tab, text.into(), None),
        Cmd::Shield => return refresh_shield(),
        Cmd::Call(call) => {
            let f = call.lock().unwrap_or_else(PoisonError::into_inner).take();
            if let Some(f) = f {
                f();
            }
            return;
        }
        _ => (),
    }
    let Some(w) = state(|s| s.window.clone()) else {
        return;
    };
    match cmd {
        Cmd::Start
        | Cmd::Quit
        | Cmd::Filters(..)
        | Cmd::Problem(_)
        | Cmd::FilterAge
        | Cmd::Seen(..)
        | Cmd::Counted
        | Cmd::Slow(..)
        | Cmd::Tell(..)
        | Cmd::Shield
        | Cmd::Release(..)
        | Cmd::Child(..)
        | Cmd::BlankReady(_)
        | Cmd::Reload(_)
        | Cmd::DownloadLimit(_)
        | Cmd::Call(_) => (),
        Cmd::Show => show(&w),
        Cmd::Refresh => refresh_tabs(&w),
        Cmd::Changed => {
            let waiting = WAITING.take();
            WAITING.with_borrow_mut(|p| p.counts = waiting.counts);
            refresh_tabs(&w);
            if waiting.toolbar {
                let address = waiting.address;
                refresh(&w, address.is_some() && address == state(|s| s.tabs.active));
            }
        }
        Cmd::Themed => {
            tabbar::forget();
            refresh_tabs(&w);
            refresh(&w, false);
            suggest::paint();
            palette::paint();
        }
        Cmd::Focused(tab) => {
            if state(|s| s.tabs.partner()) == Some(tab) {
                state(|s| s.tabs.switch(tab));
                checkpoint();
                present(&w);
            }
        }
        Cmd::Raise => {
            if w.is_minimized() != 0 {
                w.restore();
            }
            w.activate();
        }
        Cmd::Button(id) if keys::ARROWS.contains(&id) => keys::arrow(&w, id),
        Cmd::Button(id) => {
            button(&w, id);
            // The command may have changed what a list shows.
            browse::page_changed();
        }
        Cmd::Open {
            url,
            opener,
            activate,
        } => {
            // The opener may have closed. Never fall back to a regular context.
            if let Some(private) = state(|s| s.tabs.get(opener).map(|t| t.private)) {
                open(&w, Destination::Web(url), private, Some(opener), activate);
            }
        }
        Cmd::Remove(id) => remove(&w, id),
        Cmd::Unloaded(id) => unloaded(&w, id),
        Cmd::Notices => panel::show_notice(&w),
        Cmd::Inspect => panel::inspect(&w),
        Cmd::Wipe(tab) => wipe(&w, tab),
    }
}

fn start() {
    if state(|s| s.context_ready && s.filters_ready)
        && window_create_top_level(Some(&mut Shell::new())).is_none()
    {
        quit_message_loop();
    }
}

fn button(w: &Window, id: i32) {
    if state(|s| s.prompted) {
        checkpoint();
    }
    if (browse::ROWS..TAB_BASE).contains(&id) {
        return browse::press(w, id);
    }
    if (suggest::FIRST..).take(suggest::COUNT).any(|i| i == id) {
        return suggest::open(w, (id - suggest::FIRST) as usize);
    }
    if (palette::FIRST..).take(palette::COUNT).any(|i| i == id) {
        return palette::pick(w, (id - palette::FIRST) as usize);
    }
    if id >= TAB_BASE {
        let tab = (id - TAB_BASE) / 4;
        match (id - TAB_BASE) % 4 {
            0 => select(w, |s| s.switch(tab)),
            1 => close(w, tab),
            2 => {
                select(w, |s| s.switch(tab));
                if let Some(view) = viewport() {
                    view.request_focus();
                }
            }
            _ => end_split(w),
        }
        return;
    }
    let action = match id {
        BACK => Action::Back,
        FORWARD => Action::Forward,
        HOME => Action::Home,
        RELOAD if active(|t| t.page.loading) == Some(true) => Action::Stop,
        RELOAD | RELOAD_ALT => Action::Reload,
        ADDRESS => return focus(w),
        MENU => return menu(w),
        SHIELD => return shield_menu(w),
        MORE => return more_menu(w),
        STAR | BOOKMARK => return library::toggle_bookmark(),
        BOOKMARKS => return browse::toggle(w, browse::Kind::Bookmarks),
        HISTORY => return browse::toggle(w, browse::Kind::History),
        DOWNLOADS => return browse::toggle(w, browse::Kind::Downloads),
        ENGINES => return browse::toggle(w, browse::Kind::Engines),
        PROFILES => return browse::toggle(w, browse::Kind::Profiles),
        SETTINGS => return browse::toggle(w, browse::Kind::Settings),
        SITES => return browse::toggle(w, browse::Kind::Sites),
        PRIVACY => return browse::toggle(w, browse::Kind::Privacy),
        RESOURCES => return browse::toggle(w, browse::Kind::Resources),
        UNLOAD => return sleep::unload_others(),
        SLEEP..=258 => return sleep::choose((id - SLEEP) as usize),
        PALETTE => return palette::toggle(),
        GROUP_RENAME => return palette::name_group(),
        NEXT_AREA | PREVIOUS_AREA => return keys::next_area(w, id == NEXT_AREA),
        browse::FIRST | browse::SECOND => return browse::top(w, id),
        browse::CLOSE => return browse::close(w),
        FIND => return find::open(w),
        FIND_NEXT | find::NEXT => return find::step(w, true),
        FIND_PREVIOUS | find::PREVIOUS => return find::step(w, false),
        find::CLOSE => {
            if find::close(w)
                && let Some(view) = viewport()
            {
                view.request_focus();
            }
            return;
        }
        ZOOM_IN | ZOOM_IN_SHIFT | ZOOM_IN_PAD => return zoom(ZoomCommand::IN),
        ZOOM_OUT | ZOOM_OUT_PAD => return zoom(ZoomCommand::OUT),
        ZOOM_RESET | ZOOM_RESET_PAD => return zoom(ZoomCommand::RESET),
        PRINT => {
            if let Some(host) = host() {
                host.print();
            }
            return;
        }
        SAVE_HISTORY => return library::toggle_saving(),
        VERSION => return update::proceed(),
        CHECK_UPDATES => {
            state(|s| s.prefs.check_updates = !s.prefs.check_updates);
            return library::save_preferences();
        }
        IMPORT | EXPORT => return library::choose_file(id == IMPORT),
        ENGINE..=179 => {
            let engine = state(|s| s.prefs.engines().into_iter().nth((id - ENGINE) as usize));
            if let Some((engine, _)) = engine {
                browse::use_engine(&engine);
            }
            return;
        }
        SITE..=34 | ALL..=38 => {
            if let Some(tab) = active(|t| t.id) {
                if id < ALL {
                    shield::toggle_site(tab, Feature::ALL[(id - SITE) as usize]);
                } else {
                    shield::toggle_all(tab, Feature::ALL[(id - ALL) as usize]);
                }
            }
            return refresh_shield();
        }
        WEBRTC..=238 => {
            let choice = WEBRTC_CHOICES[(id - WEBRTC) as usize].0;
            return shield::choose(|s| s.webrtc = choice);
        }
        DNS..=241 => {
            shield::choose(|s| s.dns = DNS_CHOICES[(id - DNS) as usize].0);
            return data::apply_dns();
        }
        DNS_SERVER..=244 => {
            let url = DNS_SERVERS[(id - DNS_SERVER) as usize].1;
            shield::choose(|s| s.dns_server = url.into());
            return data::apply_dns();
        }
        LIMIT => return shield::choose(|s| s.limit_fingerprinting = !s.limit_fingerprinting),
        PERMISSION..=254 => {
            let permission = Permission::ALL[(id - PERMISSION) as usize];
            return shield::choose(|s| s.toggle_permission(permission));
        }
        INSPECT | panel::CLOSE => return panel::toggle_inspector(w),
        panel::ACT | panel::DISMISS | panel::REFUSE => {
            if let Some(tab) = active(|t| t.id) {
                match id {
                    panel::ACT => panel::act(tab),
                    panel::REFUSE => panel::refuse(tab),
                    _ => panel::dismiss(tab),
                }
            }
            return;
        }
        CLEAR_SITE..=CLEAR_ALL | CLEAR_HOUR..=CLEAR_DOWNLOADS => return clear(id),
        CLOSE_PRIVATE => return close_private(w),
        UPDATE => return List::ALL.into_iter().for_each(shield::update),
        RELOAD_RULES => return shield::reload_rules(),
        EDIT => {
            if !edit_rules() {
                status(w, "Cannot open", Role::Error);
            }
            return;
        }
        NEW_TAB => return open(w, Destination::StartPage, false, None, true),
        NEW_PRIVATE => return open(w, Destination::StartPage, true, None, true),
        DUPLICATE => {
            if let Some((id, dest, private)) =
                active(|t| (t.id, t.current_destination(), t.private))
            {
                open(w, dest, private, Some(id), true);
            }
            return;
        }
        CLOSE | CLOSE_ALT => {
            if let Some(id) = active(|t| t.id) {
                close(w, id);
            }
            return;
        }
        REOPEN => {
            if state(|s| s.tabs.reopen()).is_some() {
                checkpoint();
                show(w);
            }
            return;
        }
        NEXT => return select(w, |s| s.cycle(1)),
        PREVIOUS => return select(w, |s| s.cycle(-1)),
        MOVE_LEFT | MOVE_RIGHT => {
            return change(w, |s, tab| s.reorder(tab, id == MOVE_RIGHT));
        }
        PIN => {
            return change(w, |s, tab| {
                let pinned = s.get(tab).is_some_and(|t| t.pinned);
                s.pin(tab, !pinned);
            });
        }
        GROUP_NEW => {
            return change(w, |s, tab| {
                s.group(tab);
            });
        }
        GROUP_LEAVE => return change(w, |s, tab| s.leave(tab)),
        GROUP_END => return change_group(w, |s, group| s.ungroup(group)),
        GROUP_TOGGLE => {
            return change_group(w, |s, group| {
                s.change_group(group, |g| g.collapsed = !g.collapsed);
            });
        }
        GROUP_COLOR..=195 => {
            return change_group(w, |s, group| {
                s.change_group(group, |g| g.color = (id - GROUP_COLOR) as u8);
            });
        }
        CHIP..=463 => {
            if let Some(group) = tabbar::chip(id) {
                state(|s| {
                    s.tabs.change_group(group, |g| g.collapsed = !g.collapsed);
                });
                checkpoint();
                refresh_tabs(w);
            }
            return;
        }
        JOIN..=393 => {
            let group = TARGETS.with_borrow(|t| t.0.get((id - JOIN) as usize).copied());
            if let Some(group) = group {
                change(w, |s, tab| s.join(tab, group));
            }
            return;
        }
        SPLIT => return split(w, None),
        SPLIT_WITH..=499 => {
            let tab = TARGETS.with_borrow(|t| t.1.get((id - SPLIT_WITH) as usize).copied());
            if tab.is_some() {
                split(w, tab);
            }
            return;
        }
        SPLIT_END => return end_split(w),
        OTHER_PANE => {
            if let Some(tab) = state(|s| s.tabs.partner()) {
                select(w, |s| s.switch(tab));
                if let Some(view) = viewport() {
                    view.request_focus();
                }
            }
            return;
        }
        VERTICAL => {
            state(|s| s.prefs.vertical_tabs = !s.prefs.vertical_tabs);
            library::save_preferences();
            refresh_tabs(w);
            pages::arrange(w);
            return tabbar::reveal(w);
        }
        THEME..=183 => return theme::choose(w, (id - THEME) as usize),
        SELECT..=28 => {
            // Ctrl+9 is the last tab, as in other browsers.
            return select(w, |s| {
                let index = (id - SELECT) as usize;
                let tab = if index == 8 {
                    s.items.last()
                } else {
                    s.items.get(index)
                };
                if let Some(id) = tab.map(|t| t.id) {
                    s.switch(id);
                }
            });
        }
        _ => return,
    };
    engine::dispatch(w, action);
}

fn host() -> Option<BrowserHost> {
    viewport()?.browser()?.host()
}

fn zoom(command: ZoomCommand) {
    if let Some(host) = host() {
        host.zoom(command);
    }
}

/// Change the selected tab, then save and show the result.
fn change(w: &Window, f: impl FnOnce(&mut browser_core::Tabs, TabId)) {
    state(|s| {
        if let Some(id) = s.tabs.active {
            f(&mut s.tabs, id);
        }
    });
    checkpoint();
    refresh_tabs(w);
    tabbar::reveal(w);
}

fn change_group(w: &Window, f: impl FnOnce(&mut browser_core::Tabs, GroupId)) {
    change(w, |s, tab| {
        if let Some(group) = s.get(tab).and_then(|t| t.group) {
            f(s, group);
        }
    });
}

/// Show another tab next to the selected one: the given one, the next one, or a
/// new one if there is no other.
pub fn split(w: &Window, with: Option<TabId>) {
    let other = state(|s| {
        let active = s.tabs.active?;
        let items = &s.tabs.items;
        let at = items.iter().position(|t| t.id == active)?;
        with.or_else(|| Some(items.get((at + 1) % items.len())?.id))
            .filter(|id| *id != active)
    });
    let other = other.or_else(|| {
        let (active, private) = active(|t| (t.id, t.private))?;
        state(|s| {
            let id = s.tabs.create(Destination::StartPage, private)?;
            s.tabs.move_after(id, active);
            s.tabs.switch(active);
            Some(id)
        })
    });
    let Some(other) = other else {
        return status(w, "Tab limit", Role::Warning);
    };
    state(|s| s.tabs.split_with(other));
    checkpoint();
    show(w);
}

fn end_split(w: &Window) {
    state(|s| s.tabs.end_split());
    show(w);
}

pub fn select(w: &Window, f: impl FnOnce(&mut browser_core::Tabs)) {
    let changed = state(|s| {
        let before = s.tabs.active;
        f(&mut s.tabs);
        before != s.tabs.active
    });
    if changed {
        checkpoint();
        show(w);
    }
}

pub fn open(w: &Window, dest: Destination, private: bool, opener: Option<TabId>, activate: bool) {
    let created = state(|s| {
        let before = s.tabs.active;
        let id = s.tabs.create(dest, private)?;
        if let Some(opener) = opener {
            s.tabs.move_after(id, opener);
        }
        if !activate && let Some(before) = before {
            s.tabs.switch(before);
        }
        Some(id)
    });
    let Some(id) = created else {
        return status(w, "Tab limit", Role::Warning);
    };
    checkpoint();
    if activate {
        show(w);
    } else {
        ensure_view(w, id);
        pages::arrange(w);
        refresh_tabs(w);
    }
}

/// Views are created on first use, so restored tabs load when selected.
fn ensure_view(w: &Window, id: TabId) -> Option<BrowserView> {
    if let Some(view) = state(|s| s.views.get(&id).cloned()) {
        return Some(view);
    }
    let (dest, private) = state(|s| s.tabs.get(id).map(|t| (t.destination.clone(), t.private)))?;
    let mut context = context(private)?;
    let web = matches!(dest, Destination::Web(_));
    let url = shield::opened(id, private, destination(&dest), web);
    let view = browser_view_create(
        Some(&mut engine::Callbacks::new(id, private)),
        Some(&CefString::from(url.as_str())),
        Some(&BrowserSettings::default()),
        None,
        Some(&mut context),
        Some(&mut Content::new()),
    )?;
    view.set_prefer_accelerators(1);
    state(|s| s.views.insert(id, view.clone()));
    pages::add(w, id, &view)?;
    Some(view)
}

/// Everything around the pages follows the selected tab.
fn present(w: &Window) {
    suggest::close();
    find::left(w);
    refresh_tabs(w);
    refresh(w, true);
    panel::show_notice(w);
    panel::inspect(w);
}

/// Present the active tab after any selection or structure change.
fn show(w: &Window) {
    let Some(id) = state(|s| s.tabs.active) else {
        return;
    };
    let current = ensure_view(w, id);
    if let Some(other) = state(|s| s.tabs.partner()) {
        ensure_view(w, other);
    }
    pages::arrange(w);
    present(w);
    tabbar::reveal(w);
    let blank = state(|s| {
        s.tabs
            .get(id)
            .is_some_and(|t| t.current_destination() == Destination::StartPage)
    });
    match current {
        Some(view) if !blank => view.request_focus(),
        _ => focus(w),
    }
}

/// Ask the page first. A beforeunload handler may keep the tab open.
pub fn close(w: &Window, id: TabId) {
    sleep::wake(id);
    sleep::stay(id, false);
    let host = state(|s| s.views.get(&id).cloned())
        .and_then(|v| v.browser())
        .and_then(|b| b.host());
    match host {
        // Someone who deletes everything is not asked by pages again.
        Some(host) => host.close_browser(i32::from(state(|s| s.wiping))),
        None => remove(w, id),
    }
}

/// The tab stays in the strip and loads its page again when it is selected.
fn unloaded(w: &Window, id: TabId) {
    // The user closed it meanwhile.
    if !sleep::is_leaving(id) {
        if state(|s| s.tabs.get(id).is_some()) {
            remove(w, id);
        }
        return;
    }
    let view = state(|s| {
        if let Some(tab) = s.tabs.get_mut(id) {
            tab.destination = tab.current_destination();
            tab.page.loading = false;
            tab.page.can_go_back = false;
            tab.page.can_go_forward = false;
        }
        s.views.remove(&id)
    });
    shield::closed(id);
    upgrade::closed(id);
    sleep::closed(id);
    if let Some(view) = view {
        pages::remove(w, id, &view);
    }
    if state(|s| s.tabs.shown().contains(&id)) {
        show(w);
    } else {
        refresh_tabs(w);
    }
}

fn remove(w: &Window, id: TabId) {
    let (view, was_shown) = state(|s| {
        let was_shown = s.tabs.shown().contains(&id);
        s.tabs.close(id, true);
        s.icons.remove(&id);
        s.past_icons.remove(&id);
        (s.views.remove(&id), was_shown)
    });
    shield::closed(id);
    upgrade::closed(id);
    downloads::cancel_in(id);
    library::closed(id);
    sleep::closed(id);
    panel::dismiss(id);
    if let Some(view) = view {
        pages::remove(w, id, &view);
    }
    // Private data lives only as long as its last tab.
    let ended = state(|s| {
        if s.tabs.items.iter().any(|t| t.private) {
            None
        } else {
            s.private.take()
        }
    });
    if ended.is_some() {
        shield::private_ended();
        downloads::private_ended();
    }
    drop(ended);
    // While the window closes, keep the session saved when closing began.
    if state(|s| {
        s.prompted = false;
        !s.closing
    }) {
        checkpoint();
    }
    let next = state(|s| s.tabs.active);
    match next {
        None => w.close(),
        Some(next) => {
            if was_shown {
                show(w);
            } else {
                refresh_tabs(w);
            }
            if state(|s| s.closing) {
                close(w, next);
            }
        }
    }
}

/// Private pages are closed without a question.
fn close_private(w: &Window) {
    let (tabs, regular) = state(|s| {
        let ids: Vec<_> = s.tabs.items.iter().map(|t| (t.id, t.private)).collect();
        let regular = ids.iter().any(|t| !t.1);
        (ids.into_iter().filter(|t| t.1).map(|t| t.0), regular)
    });
    if !regular {
        open(w, Destination::StartPage, false, None, true);
    }
    downloads::cancel_private();
    for id in tabs {
        let host = state(|s| s.views.get(&id).cloned())
            .and_then(|v| v.browser())
            .and_then(|b| b.host());
        match host {
            Some(host) => host.close_browser(1),
            None => remove(w, id),
        }
    }
}

fn clear(id: i32) {
    let Some((tab, false, address)) = active(|t| (t.id, t.private, t.page.address.clone())) else {
        return;
    };
    match id {
        CLEAR_SITE => {
            if let Ok(page) = WebAddress::parse(&address) {
                data::clear_site(tab, page);
            }
        }
        CLEAR_CACHE => data::clear_cache(tab),
        FORGET_CLOSED => {
            state(|s| {
                s.tabs.forget_closed();
                s.past_icons.clear();
            });
            checkpoint();
            panel::tell(tab, "Closed tabs were forgotten.".into(), None);
        }
        CLEAR_COOKIES => panel::tell(
            tab,
            "Delete the cookies of all sites? You will be signed out.".into(),
            Some(panel::Act::ClearCookies),
        ),
        CLEAR_HOUR => library::forget_hour(),
        CLEAR_HISTORY => panel::tell(
            tab,
            "Delete the whole history?".into(),
            Some(panel::Act::ClearHistory),
        ),
        CLEAR_DOWNLOADS => downloads::clear(),
        _ => panel::tell(
            tab,
            "Delete the history, all other browsing data, tabs and site choices, then close the \
             browser? Bookmarks stay."
                .into(),
            Some(panel::Act::ClearAll),
        ),
    }
}

fn wipe(w: &Window, tab: TabId) {
    if browser_storage::request_clear(&state(|s| s.profile.clone())).is_err() {
        return panel::tell(tab, "The data could not be deleted.".into(), None);
    }
    shield::forget_sites();
    state(|s| s.wiping = true);
    downloads::cancel_all();
    w.close();
}

fn item(model: &MenuModel, id: i32, text: &str) {
    // A single & would mark a keyboard mnemonic.
    let text = text.replace('&', "&&");
    model.add_item(id, Some(&CefString::from(text.as_str())));
    model.set_enabled(id, i32::from(available(id)));
    if let Some((_, key, shift, ctrl, alt)) = SHORTCUTS.iter().find(|s| s.0 == id) {
        model.set_accelerator(id, *key, *shift, *ctrl, *alt);
    }
}
fn check(model: &MenuModel, id: i32, text: &str, on: bool) {
    let text = text.replace('&', "&&");
    model.add_check_item(id, Some(&CefString::from(text.as_str())));
    model.set_checked(id, i32::from(on));
}
fn submenu(model: &MenuModel, id: i32, text: &str) -> Option<MenuModel> {
    model.add_sub_menu(id, Some(&CefString::from(text)))
}

fn menu(w: &Window) {
    let Some(mut model) = menu_model_create(Some(&mut Menu::new())) else {
        return;
    };
    let commands = |ids: &[i32]| ids.iter().for_each(|id| item(&model, *id, &name(*id)));
    commands(&[NEW_TAB, NEW_PRIVATE, DUPLICATE, REOPEN]);
    model.add_separator();
    commands(&[PIN, MOVE_LEFT, MOVE_RIGHT]);
    let (group, joins, tabs) = state(|s| {
        let id = s.tabs.active;
        let group = id
            .and_then(|id| s.tabs.get(id)?.group)
            .and_then(|g| s.tabs.get_group(g))
            .cloned();
        let joins = id.map(|id| s.tabs.groups_for(id)).unwrap_or_default();
        // The nearest tabs in the order of the strip.
        let tabs: Vec<_> = s
            .tabs
            .items
            .iter()
            .filter(|t| Some(t.id) != id)
            .take(35)
            .map(|t| (t.id, tabbar::title(t, &s.start)))
            .collect();
        (group, joins, tabs)
    });
    commands(&[GROUP_NEW]);
    if !joins.is_empty()
        && let Some(menu) = submenu(&model, JOINS, "Move to group")
    {
        for (id, group) in (JOIN..=393).zip(&joins) {
            item(&menu, id, tabbar::group_name(group));
        }
    }
    if let Some(group) = &group
        && let Some(menu) = submenu(&model, GROUP, "This group")
    {
        item(&menu, GROUP_RENAME, "Name...");
        if let Some(colors) = submenu(&menu, COLORS, "Color") {
            for (at, name) in GROUP_COLORS.iter().enumerate() {
                let on = usize::from(group.color) == at;
                check(&colors, GROUP_COLOR + at as i32, name, on);
            }
        }
        let toggle = if group.collapsed {
            "Expand"
        } else {
            "Collapse"
        };
        item(&menu, GROUP_TOGGLE, toggle);
        item(&menu, GROUP_LEAVE, "Remove this tab");
        item(&menu, GROUP_END, "Ungroup");
    }
    model.add_separator();
    commands(&[SPLIT]);
    if !tabs.is_empty()
        && let Some(menu) = submenu(&model, SPLITS, "Split screen with")
    {
        for (id, (_, title)) in (SPLIT_WITH..=499).zip(&tabs) {
            item(&menu, id, &browser_core::label(title, 60));
        }
    }
    if available(SPLIT_END) {
        commands(&[OTHER_PANE, SPLIT_END]);
    }
    model.add_separator();
    commands(&[VERTICAL]);
    model.add_separator();
    commands(&[CLOSE, CLOSE_PRIVATE]);
    TARGETS.set((
        joins.iter().map(|g| g.id).collect(),
        tabs.iter().map(|t| t.0).collect(),
    ));
    popup(w, MENU, &mut model);
}

fn more_menu(w: &Window) {
    let Some(mut model) = menu_model_create(Some(&mut Menu::new())) else {
        return;
    };
    item(&model, PALETTE, "All commands...");
    model.add_separator();
    item(&model, BOOKMARK, "Bookmark this page");
    item(&model, BOOKMARKS, "Bookmarks");
    item(&model, HISTORY, "History");
    item(&model, DOWNLOADS, "Downloads");
    model.add_separator();
    item(&model, FIND, "Find in page");
    if let Some(menu) = submenu(&model, ZOOM, "Zoom") {
        // A level is a power of 1.2.
        let level = host().map_or(0.0, |h| h.zoom_level());
        item(&menu, ZOOM_IN, "Larger");
        item(&menu, ZOOM_OUT, "Smaller");
        let text = format!("Reset ({:.0}%)", 100.0 * 1.2f64.powf(level));
        item(&menu, ZOOM_RESET, &text);
    }
    item(&model, PRINT, "Print...");
    model.add_separator();
    if let Some(menu) = submenu(&model, APPEARANCE, "Appearance") {
        let (theme, vertical) = state(|s| (s.prefs.theme, s.prefs.vertical_tabs));
        for (id, (value, text)) in (THEME..).zip(THEMES) {
            check(&menu, id, &format!("Theme: {text}"), theme == value);
        }
        menu.add_separator();
        check(&menu, VERTICAL, "Tabs at the side", vertical);
    }
    if let Some(menu) = submenu(&model, SEARCH, "Search engine") {
        let engines = state(|s| s.prefs.engines());
        for (id, (engine, used)) in (ENGINE..180).zip(engines) {
            check(&menu, id, &browser_core::label(&engine.name, 60), used);
        }
        menu.add_separator();
        item(&menu, ENGINES, "Add or remove...");
    }
    item(&model, IMPORT, "Import bookmarks...");
    item(&model, EXPORT, "Export bookmarks...");
    model.add_separator();
    item(&model, PROFILES, "Profiles");
    item(&model, SETTINGS, "Settings");
    item(&model, SITES, "Site settings");
    item(&model, PRIVACY, "Privacy report");
    item(&model, RESOURCES, "Memory and processor use");
    if update::supported() {
        item(&model, VERSION, &name(VERSION));
    }
    popup(w, MORE, &mut model);
}

/// The menu button counts running downloads.
pub fn show_running(w: &Window) {
    let Some(b) = label(w, MORE) else { return };
    let (text, name) = match downloads::running() {
        0 => ("\u{2261}".into(), "Menu".into()),
        n => (
            format!("\u{2193}{n}"),
            format!("Menu, downloads running: {n}"),
        ),
    };
    b.set_text(Some(&CefString::from(text.as_str())));
    b.set_tooltip_text(Some(&CefString::from(name.as_str())));
    b.set_accessible_name(Some(&CefString::from(name.as_str())));
}

fn popup(w: &Window, anchor: i32, model: &mut MenuModel) {
    if let Some(anchor) = w.view_for_id(anchor) {
        let r = anchor.bounds_in_screen();
        let point = Point {
            x: r.x + r.width,
            y: r.y + r.height,
        };
        w.show_menu(Some(model), Some(&point), MenuAnchorPosition::TOPRIGHT);
    }
}

fn shield_menu(w: &Window) {
    let Some(panel) = active(|t| t.id).map(shield::panel) else {
        return;
    };
    let Some(mut model) = menu_model_create(Some(&mut Menu::new())) else {
        return;
    };
    let mut info = SHIELD_INFO;
    let mut line = |model: &MenuModel, text: &str| {
        // A single & would mark a keyboard mnemonic.
        let text = text.replace('&', "&&");
        model.add_item(info, Some(&CefString::from(text.as_str())));
        model.set_enabled(info, 0);
        info += 1;
    };
    let item = |model: &MenuModel, id: i32, text: &str, enabled: bool| {
        model.add_item(id, Some(&CefString::from(text)));
        model.set_enabled(id, i32::from(enabled));
    };
    let check = |model: &MenuModel, id: i32, text: &str, on: bool| {
        model.add_check_item(id, Some(&CefString::from(text)));
        model.set_checked(id, i32::from(on));
    };
    let submenu = |id: i32, text: &str| model.add_sub_menu(id, Some(&CefString::from(text)));
    if let Some(problem) = panel.problem {
        line(&model, problem);
        model.add_separator();
    }
    line(&model, panel.site.as_deref().unwrap_or("No website"));
    for ((id, text), (all, here)) in (SITE..).zip(PROTECTIONS).zip(panel.features) {
        check(&model, id, text, here);
        model.set_enabled(id, i32::from(all && panel.site.is_some()));
    }
    if let Some(all) = submenu(ALL_SITES, "On all sites") {
        for ((id, text), (on, _)) in (ALL..).zip(PROTECTIONS).zip(panel.features) {
            check(&all, id, text, on);
        }
    }
    model.add_separator();
    line(
        &model,
        &format!(
            "Blocked on this page: {} by the ad list, {} by the tracker list",
            panel.blocked[0], panel.blocked[1]
        ),
    );
    for (host, count) in &panel.hosts {
        line(&model, &format!("    {host}: {count}"));
    }
    line(
        &model,
        &format!("Since the browser started: {}", panel.total),
    );
    item(&model, INSPECT, "Inspect requests", true);
    item(&model, PRIVACY, "Privacy report", true);
    item(&model, SITES, "Site settings", true);
    model.add_separator();
    let regular = !panel.private;
    if let Some(clear) = submenu(CLEARING, "Delete browsing data") {
        if panel.private {
            line(&clear, "Private data is deleted with the last private tab");
        }
        let site = regular && panel.site.is_some();
        item(&clear, CLEAR_SITE, "Data of this site", site);
        item(&clear, CLEAR_COOKIES, "Cookies of all sites...", regular);
        item(&clear, CLEAR_CACHE, "Cached files", regular);
        item(&clear, CLEAR_HOUR, "History of the last hour", regular);
        item(&clear, CLEAR_HISTORY, "Whole history...", regular);
        item(&clear, CLEAR_DOWNLOADS, "Download list", regular);
        item(&clear, FORGET_CLOSED, "Closed tabs", regular);
        item(&clear, CLEAR_ALL, "Everything, then close...", regular);
    }
    if let Some(lists) = submenu(LISTS, "Filter lists") {
        for text in &panel.lines {
            line(&lists, text);
        }
        lists.add_separator();
        item(&lists, UPDATE, "Update filter lists now", true);
        item(&lists, EDIT, "Edit custom rules", true);
        item(&lists, RELOAD_RULES, "Reload custom rules", true);
    }
    popup(w, SHIELD, &mut model);
}

/// The full path keeps Windows from finding another notepad.exe first.
fn edit_rules() -> bool {
    let dir = shield::directory(&state(|s| s.profile.clone()));
    let Some(windows) = std::env::var_os("SystemRoot") else {
        return false;
    };
    let editor = std::path::PathBuf::from(windows).join("System32\\notepad.exe");
    browser_privacy::custom_rules(&dir)
        .and_then(|file| std::process::Command::new(editor).arg(file).spawn())
        .is_ok()
}

fn refresh_shield() {
    let Some(w) = state(|s| s.window.clone()) else {
        return;
    };
    let (Some(b), Some((problem, on, count))) =
        (label(&w, SHIELD), active(|t| t.id).map(shield::summary))
    else {
        return;
    };
    let (text, name, color) = if let Some(problem) = problem {
        (format!("Shield {count} !"), problem.into(), Role::Warning)
    } else if on {
        (
            format!("Shield {count}"),
            format!("Shield on, {count} requests blocked on this page"),
            Role::Accent,
        )
    } else {
        ("Shield off".into(), "Shield off".into(), Role::Neutral)
    };
    b.set_text(Some(&CefString::from(text.as_str())));
    b.set_enabled_text_colors(theme::color(color));
    b.set_tooltip_text(Some(&CefString::from(name.as_str())));
    b.set_accessible_name(Some(&CefString::from(name.as_str())));
}

wrap_menu_model_delegate! {
    struct Menu {}
    impl MenuModelDelegate {
        fn execute_command(&self, _model: Option<&mut MenuModel>, id: i32, _flags: EventFlags) {
            post(Cmd::Button(id));
        }
    }
}

pub fn refresh_tabs(w: &Window) {
    tabbar::refresh(w);
}

pub fn address(w: &Window) -> Option<Textfield> {
    w.view_for_id(ADDRESS)?.as_textfield()
}
pub fn label(w: &Window, id: i32) -> Option<LabelButton> {
    w.view_for_id(id)?.as_button()?.as_label_button()
}
pub fn focus(w: &Window) {
    if let Some(field) = address(w) {
        field.request_focus();
        // Backwards, so that the start of the address stays visible.
        field.select_all(1);
    }
}
fn status(w: &Window, text: &str, color: Role) {
    if let Some(btn) = label(w, STATUS) {
        btn.set_text(Some(&CefString::from(text)));
        btn.set_enabled_text_colors(theme::color(color));
    }
}
/// The end of an address can look like the address of another site.
fn show_start(field: &Textfield) {
    field.select_range(Some(&Range { from: 0, to: 0 }));
}
pub fn invalid(w: &Window) {
    focus(w);
    status(w, "Invalid URL", Role::Error);
}
pub fn refresh(w: &Window, changed: bool) {
    let Some((title, url, back, forward, loading, message, color)) = state(|s| {
        let tab = s.tabs.get(s.tabs.active?)?;
        let page = &tab.page;
        // Until a restored tab commits, show where it is going.
        let pending = match (page.address.is_empty(), &tab.destination) {
            (true, Destination::Web(url)) => Some(url.as_str().to_owned()),
            _ => None,
        };
        let local = pending.is_none() && (page.address.is_empty() || page.address == s.start);
        let (message, color) = if page.error_code.is_some() {
            ("Load failed", Role::Error)
        } else if page.loading {
            ("Loading...", Role::Busy)
        } else if local {
            ("Offline", Role::Accent)
        } else {
            match page.security {
                Security::Verified => ("Secure", Role::Accent),
                Security::Insecure => ("Not secure", Role::Warning),
                Security::Unknown => ("Unverified", Role::Neutral),
            }
        };
        // The start of a long name can look like another site.
        let host = WebAddress::parse(&page.address).ok();
        let host = host.map(|u| u.host().to_owned()).filter(|h| h.len() > 30);
        let message = host.map_or(message.to_owned(), |h| {
            format!("{message}: {}", panel::ending(&h, 20))
        });
        let title = if let Some(code) = page.error_code {
            format!("Page could not load ({code})")
        } else if local {
            "New tab".into()
        } else if page.title.starts_with("data:") {
            String::new()
        } else {
            browser_core::label(&page.title, 200)
        };
        let mut suffix = String::from("Knowhere");
        if let Some(name) = &s.name {
            suffix.push_str(&format!(" [{name}]"));
        }
        if tab.private {
            suffix.push_str(" (Private)");
        }
        if s.recovered {
            suffix.push_str(" (Session recovered)");
        }
        if s.save_failed {
            suffix.push_str(" (Session not saved)");
        }
        let title = if title.is_empty() {
            suffix
        } else {
            format!("{title} - {suffix}")
        };
        Some((
            title,
            if local {
                String::new()
            } else {
                pending.unwrap_or_else(|| page.address.clone())
            },
            page.can_go_back,
            page.can_go_forward,
            page.loading,
            message,
            color,
        ))
    }) else {
        return;
    };
    refresh_shield();
    library::show_star(w);
    panel::requested();
    w.set_title(Some(&CefString::from(title.as_str())));
    if changed {
        browse::page_changed();
    }
    if changed && let Some(field) = address(w) {
        field.set_text(Some(&CefString::from(url.as_str())));
        show_start(&field);
    }
    if let Some(b) = label(w, BACK) {
        b.set_enabled(back.into());
    }
    if let Some(b) = label(w, FORWARD) {
        b.set_enabled(forward.into());
    }
    if let Some(b) = label(w, RELOAD) {
        let name = CefString::from(if loading { "Stop" } else { "Reload" });
        b.set_text(Some(&CefString::from(if loading {
            "\u{d7}"
        } else {
            "\u{21bb}"
        })));
        b.set_tooltip_text(Some(&name));
        b.set_accessible_name(Some(&name));
    }
    if let Some(field) = address(w)
        && CefString::from(&field.text()).to_string() != url
    {
        status(w, "Editing", Role::Neutral);
    } else {
        status(w, &message, color);
    }
}

wrap_textfield_delegate! {
    struct AddressBar {}
    impl ViewDelegate {
        fn on_blur(&self, _view: Option<&mut View>) {
            later(|| {
                if let Some(field) = state(|s| s.window.clone()).and_then(|w| address(&w))
                    && field.has_focus() == 0
                {
                    show_start(&field);
                }
                suggest::close();
            });
        }
    }
    impl TextfieldDelegate {
        fn on_after_user_action(&self, field: Option<&mut Textfield>) {
            let Some(field) = field else { return };
            let text = CefString::from(&field.text()).to_string();
            if let Some(w) = field.window() {
                refresh(&w, false);
            }
            // Moving the cursor or selecting is not typing.
            if active(|t| t.page.address != text) == Some(true) {
                suggest::typed(&text);
            } else {
                suggest::close();
            }
        }
        fn on_keyboard_event(
            &self,
            field: Option<&mut Textfield>,
            event: Option<&KeyboardInputEvent>,
        ) -> i32 {
            let (Some(field), Some(key)) = (field, event) else {
                return 0;
            };
            let Some(w) = field.window() else { return 0 };
            if key.type_ != KeyEventType::RAWKEYDOWN && key.type_ != KeyEventType::KEYDOWN {
                return 0;
            }
            match key.windows_key_code {
                13 => {
                    suggest::close();
                    engine::dispatch(
                        &w,
                        Action::Submit(&CefString::from(&field.text()).to_string()),
                    );
                }
                code @ (38 | 40) => {
                    if !suggest::step(field, code == 40) {
                        return 0;
                    }
                    refresh(&w, false);
                }
                27 if suggest::cancel(field) => refresh(&w, false),
                27 => {
                    refresh(&w, true);
                    if let Some(view) = viewport() {
                        view.request_focus();
                    }
                }
                _ => return 0,
            }
            1
        }
    }
}

wrap_browser_view_delegate! {
    struct Content {}
    impl ViewDelegate {}
    impl BrowserViewDelegate {
        fn browser_runtime_style(&self) -> RuntimeStyle {
            RuntimeStyle::ALLOY
        }
    }
}

fn populate(w: &Window) -> Option<()> {
    theme::update(w);
    w.set_to_box_layout(Some(&BoxLayoutSettings {
        horizontal: 0,
        cross_axis_alignment: AxisAlignment::STRETCH,
        ..Default::default()
    }))?;
    tabbar::build(w)?;
    let bar = theme::panel(Role::Bar, Fit::Content)?;
    bar.set_id(TOOLBAR);
    let row = bar.set_to_box_layout(Some(&BoxLayoutSettings {
        horizontal: 1,
        inside_border_horizontal_spacing: 12,
        inside_border_vertical_spacing: 9,
        between_child_spacing: 4,
        minimum_cross_axis_size: 36,
        cross_axis_alignment: AxisAlignment::STRETCH,
        ..Default::default()
    }))?;
    w.add_child_view(Some(&mut View::from(&bar)));
    for (id, icon, name) in [
        (BACK, "\u{2190}", "Back"),
        (FORWARD, "\u{2192}", "Forward"),
        (RELOAD, "\u{21bb}", "Reload"),
        (HOME, "\u{2302}", "Home"),
        (STATUS, "Offline", "Connection status"),
    ] {
        let b = theme::button(icon, Role::Text, Role::Bar)?;
        b.set_id(id);
        bar.add_child_view(Some(&mut View::from(&b)));
        b.set_tooltip_text(Some(&CefString::from(name)));
        b.set_accessible_name(Some(&CefString::from(name)));
        b.set_horizontal_alignment(HorizontalAlignment::CENTER);
        b.set_minimum_size(Some(&Size {
            width: if id == STATUS { 98 } else { 38 },
            height: 36,
        }));
        b.set_font_list(Some(&CefString::from(if id == STATUS {
            "Segoe UI, 13px"
        } else {
            "Segoe UI Symbol, 22px"
        })));
        b.set_ink_drop_enabled(1);
        b.set_focusable(i32::from(id != STATUS));
    }
    let field = textfield_create(Some(&mut AddressBar::new()))?;
    field.set_id(ADDRESS);
    field.set_placeholder_text(Some(&CefString::from("Search or enter a web address")));
    field.set_accessible_name(Some(&CefString::from("Address and search")));
    field.set_font_list(Some(&CefString::from("Segoe UI, 15px")));
    bar.add_child_view(Some(&mut View::from(&field)));
    row.set_flex_for_view(Some(&mut View::from(&field)), 1);
    for (id, text, width, font) in [
        (STAR, "\u{2606}", 38, "Segoe UI Symbol, 20px"),
        (SHIELD, "Shield", 98, "Segoe UI, 13px"),
        (MORE, "\u{2261}", 42, "Segoe UI Symbol, 18px"),
    ] {
        let b = theme::button(text, Role::Text, Role::Bar)?;
        b.set_id(id);
        b.set_horizontal_alignment(HorizontalAlignment::CENTER);
        let size = Size { width, height: 36 };
        b.set_minimum_size(Some(&size));
        b.set_maximum_size(Some(&size));
        b.set_font_list(Some(&CefString::from(font)));
        b.set_ink_drop_enabled(1);
        b.set_focusable(1);
        bar.add_child_view(Some(&mut View::from(&b)));
    }
    show_running(w);
    panel::build(w)?;
    browse::build(w)?;
    suggest::build(w)?;
    palette::build(w)?;
    for (id, key, shift, ctrl, alt) in SHORTCUTS {
        w.set_accelerator(id, key, shift, ctrl, alt, 1);
    }
    for index in 2..8 {
        w.set_accelerator(SELECT + index, 49 + index, 0, 1, 0, 1);
    }
    w.show();
    show(w);
    Some(())
}

wrap_window_delegate! {
    pub struct Shell {}
    impl ViewDelegate {
        fn minimum_size(&self, _view: Option<&mut View>) -> Size {
            Size {
                width: 640,
                height: 400,
            }
        }
    }
    impl PanelDelegate {}
    impl WindowDelegate {
        fn window_runtime_style(&self) -> RuntimeStyle {
            RuntimeStyle::ALLOY
        }
        fn can_resize(&self, _w: Option<&mut Window>) -> i32 {
            1
        }
        fn can_minimize(&self, _w: Option<&mut Window>) -> i32 {
            1
        }
        fn can_maximize(&self, _w: Option<&mut Window>) -> i32 {
            1
        }
        fn initial_show_state(&self, _w: Option<&mut Window>) -> ShowState {
            if state(|s| s.prefs.maximized) {
                ShowState::MAXIMIZED
            } else {
                ShowState::NORMAL
            }
        }
        fn on_window_created(&self, window: Option<&mut Window>) {
            let Some(w) = window else { return };
            let size = state(|s| Size {
                width: s.prefs.width,
                height: s.prefs.height,
            });
            w.center_window(Some(&size));
            state(|s| s.window = Some(w.clone()));
            if populate(w).is_some() {
                state(|s| s.opened = true);
                sleep::check();
                hang::check();
                update::start();
            } else {
                w.close();
            }
        }
        // The views get their new colors directly after this.
        fn on_theme_colors_changed(&self, window: Option<&mut Window>, _chrome_theme: i32) {
            if let Some(w) = window {
                theme::update(w);
                post(Cmd::Themed);
            }
        }
        fn on_keyboard_event(
            &self,
            window: Option<&mut Window>,
            event: Option<&KeyboardInputEvent>,
        ) -> i32 {
            let used = window.zip(event).is_some_and(|(w, e)| keys::pressed(w, e));
            used.into()
        }
        fn on_accelerator(&self, window: Option<&mut Window>, id: i32) -> i32 {
            if window.is_some() {
                post(Cmd::Button(id));
            }
            1
        }
        fn can_close(&self, window: Option<&mut Window>) -> i32 {
            let (opened, active) = state(|s| (s.opened, s.tabs.active));
            let (true, Some(id), Some(w)) = (opened, active, window) else {
                return 1;
            };
            let running = downloads::running();
            if running > 0 && !state(|s| s.wiping) {
                panel::tell(
                    id,
                    if running == 1 {
                        "A download is not finished. Closing cancels it.".into()
                    } else {
                        format!("{running} downloads are not finished. Closing cancels them.")
                    },
                    Some(panel::Act::CancelAndQuit),
                );
                return 0;
            }
            // Save every tab before closing them one by one. If a page declines
            // to close, normal checkpoints resume.
            checkpoint();
            state(|s| s.closing = true);
            close(w, id);
            0
        }
        fn on_window_bounds_changed(&self, window: Option<&mut Window>, bounds: Option<&Rect>) {
            if let (Some(w), Some(rect)) = (window, bounds)
                && w.is_minimized() == 0
            {
                let maximized = w.is_maximized() != 0;
                state(|s| {
                    if !s.opened {
                        return;
                    }
                    s.prefs.maximized = maximized;
                    if !maximized && rect.width >= 640 && rect.height >= 400 {
                        s.prefs.width = rect.width;
                        s.prefs.height = rect.height;
                    }
                });
                post(Cmd::Refresh);
                later(|| {
                    suggest::close();
                    palette::close();
                    if let Some(w) = state(|s| s.window.clone()) {
                        pages::resized(&w);
                        // The lists have a part of the height of the window.
                        w.invalidate_layout();
                        w.layout();
                        tabbar::size_column(&w);
                        browse::resized(&w);
                    }
                });
            }
        }
        fn on_window_destroyed(&self, _window: Option<&mut Window>) {
            suggest::end();
            palette::end();
            browse::end();
            pages::end();
            let (window, live) = state(|s| (s.window.take(), s.live));
            drop(window);
            if live == 0 {
                quit_message_loop();
            }
        }
    }
}
