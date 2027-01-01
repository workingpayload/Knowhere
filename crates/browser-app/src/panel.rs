//! The notice bar under the toolbar and the request inspector.

use super::{
    browse, data, downloads, find,
    glass::{self, Canvas, Draw},
    library, pages, permissions, shield, state,
    theme::{self, Fit, Role},
    ui, update,
};
use browser_core::{TabId, WebAddress};
use browser_glass::{Area, Icon};
use browser_privacy::List;
use cef::*;
use std::{cell::RefCell, collections::HashMap, time::Instant};

pub const NOTICE: i32 = 80;
const TEXT: i32 = 81;
pub const ACT: i32 = 82;
pub const DISMISS: i32 = 83;
pub const INSPECTOR: i32 = 84;
const HEADER: i32 = 85;
pub const CLOSE: i32 = 86;
const LIST: i32 = 87;
pub const REFUSE: i32 = 88;
const ROW: i32 = 24;
/// Around the card with a list.
const MARGIN: i32 = 8;
const MAX_ROWS: usize = 100;
const REFRESH_MS: i64 = 500;
/// A question may appear under a click that was meant for something else.
const TOO_FAST_MS: u128 = 500;
/// Enough for a page to learn that it has the keyboard again.
const FOCUS_MS: i64 = 100;

#[derive(Clone)]
pub enum Act {
    /// Load this address without encryption.
    Http(WebAddress),
    ClearCookies,
    ClearAll,
    ClearHistory,
    ForgetSites,
    /// Dropping it cancels the download.
    Download(downloads::Pending),
    Downloads,
    /// Dropping it leaves the question of the page without an answer.
    Ask(permissions::Request),
    Reveal(i64),
    /// The page crashed.
    Reload,
    /// The page does not answer. Dropping it waits longer.
    Stop,
    CancelAndClose,
    CancelAndQuit,
    /// Download or install a new version of the browser.
    Update,
}
struct Notice {
    text: String,
    act: Option<Act>,
    serial: u64,
}
#[derive(Default)]
struct Panels {
    notices: HashMap<TabId, Notice>,
    serial: u64,
    /// The notice in the window and since when it is there.
    shown: Option<(u64, Instant)>,
    /// Questions with their answers, on the way to the page.
    answers: Vec<(permissions::Request, bool)>,
    inspecting: bool,
    /// A delayed refresh of the inspector is on its way.
    waiting: bool,
    lines: Vec<(String, Role)>,
}
thread_local! {
    static PANELS: RefCell<Panels> = RefCell::default();
}
fn panels<T>(f: impl FnOnce(&mut Panels) -> T) -> T {
    PANELS.with_borrow_mut(f)
}

// ---- Notices ----

pub fn tell(tab: TabId, text: String, act: Option<Act>) {
    if state(|s| s.tabs.get(tab).is_some()) {
        let replaced = panels(|p| {
            p.serial += 1;
            let serial = p.serial;
            p.notices.insert(tab, Notice { text, act, serial })
        });
        drop(replaced);
        ui::post(ui::Cmd::Notices);
    }
}

pub fn dismiss(tab: TabId) {
    if panels(|p| p.notices.remove(&tab)).is_some() {
        ui::post(ui::Cmd::Notices);
    }
}

/// Whether something waits for the user, or would be lost with the page.
pub fn asks(tab: TabId) -> bool {
    panels(|p| {
        let act = p.notices.get(&tab).and_then(|n| n.act.as_ref());
        matches!(
            act,
            Some(Act::Ask(_) | Act::Download(_) | Act::Stop | Act::CancelAndClose)
        )
    })
}

/// Whether the notice of this tab has a button.
pub fn offers(tab: TabId) -> bool {
    panels(|p| p.notices.get(&tab).is_some_and(|n| n.act.is_some()))
}

/// The button of a notice about a new version always does the next step, so a
/// notice about the step before must not stay, in any tab.
pub fn forget_updates() {
    let old: Vec<Notice> = panels(|p| {
        let is_old = |_: &TabId, n: &mut Notice| matches!(n.act, Some(Act::Update));
        p.notices.extract_if(is_old).map(|(_, n)| n).collect()
    });
    if !old.is_empty() {
        ui::post(ui::Cmd::Notices);
    }
}

/// The page answers again.
pub fn responsive(tab: TabId) {
    if panels(|p| {
        let act = p.notices.get(&tab).and_then(|n| n.act.as_ref());
        matches!(act, Some(Act::Stop))
    }) {
        dismiss(tab);
    }
}

/// Take back what a page asked: a certain question, or any.
pub fn withdraw(tab: TabId, question: Option<u64>) {
    let asked = panels(|p| match p.notices.get(&tab).map(|n| &n.act) {
        Some(Some(Act::Ask(request))) => question.is_none_or(|id| request.is(id)),
        _ => false,
    });
    if asked {
        dismiss(tab);
    }
}

/// Pages may only read the clipboard while they have the keyboard, so it goes
/// back to the page first.
fn answer(tab: TabId, request: permissions::Request, allow: bool) {
    if let Some(view) = state(|s| s.views.get(&tab).cloned()) {
        view.request_focus();
    }
    panels(|p| p.answers.push((request, allow)));
    let send = || {
        for (request, allow) in panels(|p| std::mem::take(&mut p.answers)) {
            request.answer(allow);
        }
    };
    ui::post_after(ui::Cmd::call(send), FOCUS_MS);
}

pub fn refuse(tab: TabId) {
    let asked = panels(|p| {
        matches!(
            p.notices.get(&tab),
            Some(Notice {
                act: Some(Act::Ask(_)),
                ..
            })
        )
        .then(|| p.notices.remove(&tab))
    });
    if let Some(Some(Notice {
        act: Some(Act::Ask(request)),
        ..
    })) = asked
    {
        ui::post(ui::Cmd::Notices);
        answer(tab, request, false);
    }
}

/// Another page loads, so what was said about the last one goes away. Downloads
/// do not depend on the page. Questions wait for the new page, because this also
/// runs when only a frame loads.
pub fn loading(tab: TabId) {
    if !panels(|p| {
        let act = p.notices.get(&tab).and_then(|n| n.act.as_ref());
        matches!(
            act,
            Some(Act::Download(_) | Act::Downloads | Act::Reveal(_) | Act::Ask(_) | Act::Update)
        )
    }) {
        dismiss(tab);
    }
}

/// The end of a long host name tells who owns it.
pub fn short(host: &str) -> String {
    ending(host, 40)
}

pub fn ending(host: &str, limit: usize) -> String {
    let skip = host.chars().count().saturating_sub(limit);
    let end: String = host.chars().skip(skip).collect();
    if skip > 0 {
        format!("\u{2026}{end}")
    } else {
        end
    }
}

/// Explain why there is no encrypted page and offer the alternative.
pub fn offer(tab: TabId, url: WebAddress, reason: &str) {
    let host = short(url.host());
    tell(
        tab,
        format!("{host} {reason} Others could read or change an unencrypted page."),
        Some(Act::Http(url)),
    );
}

pub fn act(tab: TabId) {
    let early = panels(|p| {
        let notice = p.notices.get(&tab);
        notice.is_some_and(|n| {
            !p.shown
                .is_some_and(|(s, at)| s == n.serial && at.elapsed().as_millis() > TOO_FAST_MS)
        })
    });
    if early {
        return;
    }
    let Some(act) = panels(|p| p.notices.remove(&tab)).and_then(|n| n.act) else {
        return;
    };
    ui::post(ui::Cmd::Notices);
    match act {
        Act::Http(url) => {
            let (private, view) = state(|s| {
                let private = s.tabs.get(tab).is_some_and(|t| t.private);
                (private, s.views.get(&tab).cloned())
            });
            shield::allow_http(url.host(), private);
            if let Some(frame) = view.and_then(|v| v.browser()).and_then(|b| b.main_frame()) {
                frame.load_url(Some(&CefString::from(url.as_str())));
            }
        }
        Act::ClearCookies => data::clear_cookies(tab),
        Act::ClearAll => ui::post(ui::Cmd::Wipe(tab)),
        Act::ClearHistory => {
            data::forget_zoom();
            library::forget_all();
        }
        Act::ForgetSites => {
            let private = state(|s| s.tabs.get(tab).is_some_and(|t| t.private));
            shield::reset_sites(private);
            browse::reload();
        }
        Act::Download(pending) => downloads::begin(pending),
        Act::Ask(request) => answer(tab, request, true),
        Act::Downloads => {
            if let Some(w) = state(|s| s.window.clone()) {
                browse::open(&w, browse::Kind::Downloads);
            }
        }
        Act::Reveal(id) => downloads::reveal(Some(id)),
        Act::Reload => ui::post(ui::Cmd::Reload(tab)),
        Act::Stop => super::hang::stop(tab),
        Act::Update => update::proceed(),
        Act::CancelAndClose => {
            downloads::cancel_in(tab);
            if let Some(w) = state(|s| s.window.clone()) {
                ui::close(&w, tab);
            }
        }
        Act::CancelAndQuit => {
            downloads::cancel_all();
            if let Some(w) = state(|s| s.window.clone()) {
                w.close();
            }
        }
    }
}

pub fn show_notice(w: &Window) {
    let Some(bar) = w.view_for_id(NOTICE) else {
        return;
    };
    let active = state(|s| s.tabs.active);
    let notice = panels(|p| {
        let notice = active.and_then(|tab| p.notices.get(&tab));
        let serial = notice.map(|n| n.serial);
        if p.shown.map(|s| s.0) != serial {
            p.shown = serial.map(|s| (s, Instant::now()));
        }
        let notice = notice?;
        let act = notice.act.as_ref().map(|a| match a {
            Act::Http(_) => "Continue without encryption",
            Act::ClearCookies => "Delete",
            Act::ClearAll => "Delete and close",
            Act::ClearHistory => "Delete",
            Act::ForgetSites => "Reset",
            Act::Download(_) => "Download anyway",
            Act::Ask(_) => "Allow",
            Act::Downloads => "Show downloads",
            Act::Reveal(_) => "Show in folder",
            Act::Reload => "Reload",
            Act::Stop => "Stop the page",
            Act::CancelAndClose => "Cancel and close",
            Act::CancelAndQuit => "Cancel and close",
            Act::Update => "Continue",
        });
        let ask = matches!(notice.act, Some(Act::Ask(_)));
        Some((notice.text.clone(), act, ask))
    });
    let shown = i32::from(notice.is_some());
    if let Some((text, act, ask)) = notice {
        if let Some(b) = ui::label(w, TEXT) {
            let text = CefString::from(text.as_str());
            b.set_text(Some(&text));
            b.set_accessible_name(Some(&text));
            b.set_tooltip_text(Some(&text));
        }
        if let Some(b) = ui::label(w, ACT) {
            b.set_visible(i32::from(act.is_some()));
            let name = act.unwrap_or_default();
            b.set_text(Some(&CefString::from(name)));
            b.set_accessible_name(Some(&CefString::from(format!("{name}. {text}").as_str())));
        }
        if let Some(b) = ui::label(w, REFUSE) {
            b.set_visible(ask.into());
            b.set_accessible_name(Some(&CefString::from(format!("Block. {text}").as_str())));
        }
    }
    if bar.is_visible() != shown {
        bar.set_visible(shown);
    }
    if shown == 1 || bar.size().height > 0 {
        glass::draw(w);
    }
}

/// One pane with what happened and what to do about it.
fn draw_notice(c: &mut Canvas, w: &Window, _: &Panel) -> Option<()> {
    let active = state(|s| s.tabs.active)?;
    let (icon, role) = panels(|p| match p.notices.get(&active)?.act {
        Some(Act::Downloads | Act::Reveal(_) | Act::Update) => Some((Icon::Download, Role::Accent)),
        Some(Act::Ask(_)) => Some((Icon::Shield, Role::Accent)),
        _ => Some((Icon::Warning, Role::Warning)),
    })?;
    let (text, close) = (ui::label(w, TEXT)?, ui::label(w, DISMISS)?);
    let pane = c.around(&text, &close);
    let cover = if c.dark { 0.24 } else { 0.3 };
    c.pane(pane, Some((theme::rgb(role), cover)), false);
    let middle = pane.y + pane.h / 2.0;
    c.glyph(icon, pane.x + 20.0, middle, 17.0, role, 1.0);
    c.text(&text);
    c.action(&ui::label(w, ACT)?, true);
    c.action(&ui::label(w, REFUSE)?, false);
    c.icon(&close, Icon::Close, 15.0, Role::Text);
    Some(())
}

// ---- Inspector ----

pub fn close_inspector(w: &Window) {
    if panels(|p| p.inspecting) {
        toggle_inspector(w);
    }
}

pub fn toggle_inspector(w: &Window) {
    browse::close(w);
    let shown = panels(|p| {
        p.inspecting = !p.inspecting;
        p.inspecting
    });
    if let Some(view) = w.view_for_id(INSPECTOR) {
        view.set_visible(i32::from(shown));
    }
    glass::draw(w);
    inspect(w);
}

fn draw_inspector(c: &mut Canvas, w: &Window, holder: &Panel) -> Option<()> {
    draw_card(c, w, holder)?;
    c.text(&ui::label(w, HEADER)?);
    c.icon(&ui::label(w, CLOSE)?, Icon::Close, 15.0, Role::Text);
    Some(())
}

/// Requests come in bursts, so the list follows them with a delay.
pub fn requested() {
    if panels(|p| p.inspecting && !std::mem::replace(&mut p.waiting, true)) {
        ui::post_after(ui::Cmd::Inspect, REFRESH_MS);
    }
}

fn describe(row: &shield::Row) -> (String, Role) {
    let kinds: Vec<_> = row.kinds.iter().copied().collect();
    let party = if row.third { "third" } else { "first" };
    let name = match row.list {
        Some(List::Ads) => "ad list",
        Some(List::Trackers) => "tracker list",
        None => "",
    };
    let result = match (row.blocked, row.allowed) {
        (0, n) if name.is_empty() => format!("{n} allowed"),
        (0, n) => format!("{n} allowed, on {name}"),
        (n, 0) => format!("{n} blocked, {name}"),
        (n, m) => format!("{n} blocked, {name}, {m} allowed"),
    };
    let host = short(&row.host);
    (
        format!("{host:<42} {party}  {result:<36} {}", kinds.join(", ")),
        if row.blocked > 0 {
            Role::Warning
        } else {
            Role::Text
        },
    )
}

pub fn inspect(w: &Window) {
    if !panels(|p| {
        p.waiting = false;
        p.inspecting
    }) {
        return;
    }
    let Some(tab) = state(|s| s.tabs.active) else {
        return;
    };
    let (total, mut rows) = shield::requests(tab);
    let sum = |f: fn(&shield::Row) -> usize| rows.iter().map(f).sum::<usize>();
    let blocked = shield::panel(tab).blocked;
    let more = total - sum(|r| r.allowed + r.blocked);
    let mut text = format!(
        "Requests of this page: {total}. Blocked: {} by the ad list, {} by the tracker list.",
        blocked[0], blocked[1]
    );
    if more > 0 {
        text.push_str(&format!(" {more} to other hosts are not listed."));
    }
    // What was blocked first, otherwise in the order of appearance.
    rows.sort_by_key(|r| r.blocked == 0);
    let hidden = rows.len().saturating_sub(MAX_ROWS);
    let mut lines: Vec<_> = rows.iter().take(MAX_ROWS).map(describe).collect();
    if hidden > 0 {
        lines.push((format!("{hidden} more hosts"), Role::Quiet));
    }
    if let Some(b) = ui::label(w, HEADER) {
        b.set_text(Some(&CefString::from(text.as_str())));
        b.set_accessible_name(Some(&CefString::from(text.as_str())));
    }
    let Some(list) = w.view_for_id(LIST).and_then(|v| v.as_panel()) else {
        return;
    };
    if panels(|p| p.lines != lines) {
        list.remove_all_child_views();
        for (text, color) in &lines {
            let Some(b) = text_view(text, *color, Role::Raised, "Consolas, 13px") else {
                return;
            };
            list.add_child_view(Some(&mut View::from(&b)));
        }
        panels(|p| p.lines = lines.clone());
    }
    // The scroll view does not size its content.
    let height = ROW * lines.len().max(1) as i32;
    theme::size_list(&list, room().max(900), height);
}

// ---- Views ----

pub fn text_view(text: &str, color: Role, back: Role, font: &str) -> Option<LabelButton> {
    let b = theme::button(text, color, back)?;
    b.set_font_list(Some(&CefString::from(font)));
    b.set_focusable(0);
    b.set_minimum_size(Some(&Size {
        width: 1,
        height: ROW,
    }));
    b.set_maximum_size(Some(&Size {
        width: 4000,
        height: ROW,
    }));
    b.set_accessible_name(Some(&CefString::from(text)));
    Some(b)
}

/// A button with a text on a plate of glass.
pub fn action(id: i32, text: &str, name: &str) -> Option<LabelButton> {
    let b = theme::button(text, Role::Text, Role::Glass)?;
    b.set_id(id);
    b.set_font_list(Some(&CefString::from("Segoe UI Semibold, 13px")));
    b.set_focusable(1);
    b.set_insets(Some(&Insets {
        top: 0,
        left: 14,
        bottom: 0,
        right: 14,
    }));
    ui::say(&b, text, name);
    Some(b)
}

/// The child at `wide` takes the space that the others leave.
pub fn line(children: &[View], wide: usize, around: Insets, between: i32) -> Option<Panel> {
    let (row, layout) = theme::row(around, between)?;
    for child in children {
        row.add_child_view(Some(&mut child.clone()));
    }
    layout.set_flex_for_view(Some(&mut children.get(wide)?.clone()), 1);
    Some(row)
}

/// A line of a card above the page: a text and something quieter behind it. The
/// field that belongs to the card keeps the focus.
#[derive(Clone)]
pub struct Pair {
    pub line: Panel,
    pub first: LabelButton,
    pub second: LabelButton,
}

impl Pair {
    pub const HEIGHT: i32 = 34;

    pub fn new(id: i32, wide: usize, left: i32) -> Option<Self> {
        let part = |color, font, left| {
            let b = theme::button("", color, Role::Glass)?;
            b.set_id(id);
            b.set_font_list(Some(&CefString::from(font)));
            b.set_focusable(0);
            b.set_minimum_size(Some(&Size {
                width: 1,
                height: Self::HEIGHT,
            }));
            b.set_maximum_size(Some(&Size {
                width: 8000,
                height: Self::HEIGHT,
            }));
            b.set_insets(Some(&Insets {
                top: 0,
                left,
                bottom: 0,
                right: 14,
            }));
            Some(b)
        };
        let first = part(Role::Text, "Segoe UI, 14px", left)?;
        let second = part(Role::Quiet, "Segoe UI, 12px", 0)?;
        let views = [View::from(&first), View::from(&second)];
        Some(Self {
            line: line(&views, wide, Insets::default(), 0)?,
            first,
            second,
        })
    }

    /// Nothing hides the line.
    pub fn show(&self, text: &str, more: &str, name: &str) {
        self.line.set_visible(i32::from(!text.is_empty()));
        self.second.set_visible(i32::from(!more.is_empty()));
        ui::say(&self.first, text, name);
        ui::say(&self.second, more, more);
    }

    /// Returns its place if it is shown.
    pub fn draw(&self, c: &mut Canvas, chosen: bool) -> Option<Area> {
        if self.line.is_visible() == 0 {
            return None;
        }
        let area = c.area(&self.line);
        let lift = glass::lift(&self.first).max(glass::lift(&self.second));
        c.row(area, chosen, lift, false);
        c.text(&self.first);
        c.text(&self.second);
        Some(area)
    }
}

/// How wide the lists are.
pub fn room() -> i32 {
    ui::client().width - 4 * MARGIN
}

/// A card at the bottom of the window, with controls above a list. The picture
/// of the controls is one of its own, because it changes often.
pub fn card(id: i32, controls: &[View], wide: usize, list: i32, draw: Draw) -> Option<Panel> {
    let (panel, layout) = theme::stack(Role::Bar, Fit::Bottom)?;
    panel.set_id(id);
    panel.set_visible(0);
    let around = Insets {
        top: MARGIN + 8,
        left: MARGIN + 8,
        bottom: 6,
        right: MARGIN + 8,
    };
    let head = line(controls, wide, around, 6)?;
    let head = glass::cover(&head, Role::Bar, Fit::Bar(54), draw)?;
    panel.add_child_view(Some(&mut View::from(&head)));
    let around = Insets {
        top: 0,
        left: MARGIN + 8,
        bottom: MARGIN + 8,
        right: MARGIN + 8,
    };
    let (inside, inner) = theme::boxed(Role::Glass, Fit::Content, false, around, 0)?;
    let scroll = theme::scrolling(Role::Raised, list)?;
    inside.add_child_view(Some(&mut View::from(&scroll)));
    inner.set_flex_for_view(Some(&mut View::from(&scroll)), 1);
    let body = glass::cover(&inside, Role::Bar, Fit::Content, draw_card)?;
    panel.add_child_view(Some(&mut View::from(&body)));
    layout.set_flex_for_view(Some(&mut View::from(&body)), 1);
    Some(panel)
}

/// The part of the card that a picture covers.
pub fn draw_card(c: &mut Canvas, _: &Window, holder: &Panel) -> Option<()> {
    let all = c.area(&holder.parent_view()?);
    c.card(all.inset(MARGIN as f32), 18.0);
    Some(())
}

/// The notice bar and the find bar go above the pages and the inspector below them.
pub fn build(w: &Window) -> Option<()> {
    let text = text_view("", Role::Text, Role::Glass, "Segoe UI, 13px")?;
    text.set_id(TEXT);
    let start = |left| Insets {
        left,
        ..Default::default()
    };
    text.set_insets(Some(&start(34)));
    let controls = [
        View::from(&text),
        View::from(&action(ACT, "", "")?),
        View::from(&action(REFUSE, "Block", "Block")?),
        View::from(&theme::icon(DISMISS, "Dismiss", 30, 30)?),
    ];
    let around = Insets {
        top: 4,
        left: 12,
        bottom: 8,
        right: 12,
    };
    let row = line(&controls, 0, around, 6)?;
    let bar = glass::cover(&row, Role::Bar, Fit::Bar(42), draw_notice)?;
    bar.set_id(NOTICE);
    bar.set_visible(0);
    w.add_child_view(Some(&mut View::from(&bar)));
    find::build(w)?;
    pages::build(w)?;

    let header = text_view("", Role::Quiet, Role::Glass, "Segoe UI, 13px")?;
    header.set_id(HEADER);
    header.set_insets(Some(&start(8)));
    let close = theme::icon(CLOSE, "Close the request inspector", 32, 32)?;
    let controls = [View::from(&header), View::from(&close)];
    let inspector = card(INSPECTOR, &controls, 0, LIST, draw_inspector)?;
    w.add_child_view(Some(&mut View::from(&inspector)));
    Some(())
}
