//! The tabs, in a strip at the top or in a column at the side.

use super::{
    commands::*,
    glass::{self, Canvas, lift},
    pages, state,
    system::Effects,
    theme::{self, Fit, Role},
    ui,
};
use browser_core::{Destination, Entry, GROUP_COLORS, Group, GroupId, Tab, TabId, fit};
use browser_glass::{Area, Icon, Rgb, Slide};
use cef::*;
use std::{cell::RefCell, collections::HashMap, time::Instant};

const PINNED: i32 = 44;
const NARROW: i32 = 120;
const WIDE: i32 = 220;
const CLOSER: i32 = 28;
const HIGH: i32 = 30;
/// In the column.
const ROW: i32 = 34;
/// Between the edge of the column and its list, which would cover the round
/// corners.
const MARGIN: i32 = 11;
/// What the strip needs for its borders, for the new tab and for some space.
const ENDS: i32 = 68;

/// What the views were built for.
#[derive(Clone, Default, PartialEq)]
struct Built {
    vertical: bool,
    column: i32,
    /// The visible entries with their widths.
    entries: Vec<(Entry, i32)>,
    pinned: Vec<TabId>,
    /// The width of the button that counts the tabs.
    menu: i32,
}
/// What the buttons of a tab show. Pages report often, and setting the same
/// again would still lay out and announce it.
#[derive(Clone)]
struct Painted {
    shown: String,
    described: String,
    name: String,
    /// Holding the image keeps its address from being used for another one.
    icon: Option<Image>,
    color: Role,
    selected: bool,
}
impl PartialEq for Painted {
    fn eq(&self, other: &Self) -> bool {
        let icon = |p: &Self| p.icon.as_ref().map(ImplImage::get_raw);
        self.shown == other.shown
            && self.described == other.described
            && self.name == other.name
            && self.color == other.color
            && self.selected == other.selected
            && icon(self) == icon(other)
    }
}
/// The mark of the selected tab, which slides from one tab to the next. Its
/// place is the one in the strip or in the list of the column.
#[derive(Clone, Copy)]
struct Mark {
    tab: TabId,
    vertical: bool,
    slide: Slide,
    /// None while it rests.
    last: Option<Instant>,
    strength: f32,
    focused: bool,
}
#[derive(Default)]
struct Bar {
    mark: Option<Mark>,
    painted: HashMap<TabId, Painted>,
    built: Built,
    /// The IDs of the buttons that the arrow keys visit.
    order: Vec<i32>,
    chips: Vec<GroupId>,
}
thread_local! {
    static BAR: RefCell<Bar> = RefCell::default();
}
fn bar<T>(f: impl FnOnce(&mut Bar) -> T) -> T {
    BAR.with_borrow_mut(f)
}

/// The buttons lost their looks, so paint all of them again.
pub fn forget() {
    bar(|b| b.painted.clear());
}

pub fn group_name(group: &Group) -> &str {
    if group.name.is_empty() {
        GROUP_COLORS[usize::from(group.color) % GROUP_COLORS.len()]
    } else {
        &group.name
    }
}

/// The group that a button stands for.
pub fn chip(id: i32) -> Option<GroupId> {
    bar(|b| b.chips.get((id - CHIP) as usize).copied())
}

fn chip_of(group: GroupId) -> Option<i32> {
    let at = bar(|b| b.chips.iter().position(|c| *c == group))?;
    Some(CHIP + at as i32)
}

pub fn build(w: &Window) -> Option<()> {
    let around = Insets {
        top: 5,
        left: 10,
        bottom: 5,
        right: 10,
    };
    let (row, _) = theme::row(around, 0)?;
    row.set_id(STRIP_ROW);
    let strip = glass::cover_tabs(&row, Role::Bar, Fit::Bar(40), draw_strip)?;
    strip.set_id(STRIP);
    w.add_child_view(Some(&mut View::from(&strip)));
    Some(())
}

/// Goes into the body of the window, before the pages.
pub fn build_column(body: &Panel) -> Option<()> {
    let around = Insets {
        top: MARGIN - 4,
        left: MARGIN,
        bottom: MARGIN,
        right: MARGIN,
    };
    let (inside, layout) = theme::boxed(Role::Glass, Fit::Content, false, around, 0)?;
    let scroll = theme::scrolling(Role::Raised, COLUMN_LIST)?;
    inside.add_child_view(Some(&mut View::from(&scroll)));
    layout.set_flex_for_view(Some(&mut View::from(&scroll)), 1);
    let column = glass::cover(&inside, Role::Bar, Fit::Column, draw_column)?;
    column.set_id(COLUMN);
    column.set_visible(0);
    body.add_child_view(Some(&mut View::from(&column)));
    Some(())
}

// ---- Pictures ----

/// Moves the mark toward the selected tab. True until it has arrived.
pub fn slide(w: &Window, effects: Effects) -> bool {
    let before = bar(|b| b.mark.take());
    let mark = next(w, effects, before);
    bar(|b| b.mark = mark);
    mark.is_some_and(|m| m.last.is_some())
}

fn next(w: &Window, effects: Effects, before: Option<Mark>) -> Option<Mark> {
    let (tab, color, vertical) = state(|s| {
        let tab = s.tabs.get(s.tabs.active?)?;
        let group = tab.group.and_then(|g| s.tabs.get_group(g));
        Some((tab.id, group.map(|g| g.color), s.prefs.vertical_tabs))
    })?;
    let main = ui::label(w, TAB_BASE + tab * 4)?;
    let holder = w.view_for_id(if vertical { COLUMN_LIST } else { STRIP })?;
    if main.is_drawn() == 0 {
        return None;
    }
    let from = holder.bounds_in_screen();
    let area = |b: &LabelButton| {
        let r = b.bounds_in_screen();
        let (x, y) = ((r.x - from.x) as f32, (r.y - from.y) as f32);
        Area::new(x, y, r.width as f32, r.height as f32)
    };
    let (mut to, mut lifted) = (area(&main), lift(&main));
    if let Some(close) = ui::label(w, TAB_BASE + tab * 4 + 1) {
        to = to.with(area(&close));
        lifted = lifted.max(lift(&close));
    }
    let strength = if vertical && color.is_none() {
        0.8
    } else {
        1.0
    };
    let fill = match color {
        Some(color) => (theme::group(color), 0.8 + 0.2 * lifted),
        None if vertical => Canvas::chosen(lifted),
        None => glass::fill(effects.solid, strength),
    };
    let now = Instant::now();
    let mut mark = Mark {
        tab,
        vertical,
        slide: Slide::new(to, fill),
        last: None,
        strength,
        focused: main.has_focus() == 1,
    };
    // A tab that only gets another place, as in a new size of the window, has
    // its mark at once.
    if let Some(before) = before
        && before.vertical == vertical
        && (before.tab != tab || before.last.is_some())
        && !effects.still
    {
        let time = before.last.map_or(0.0, |last| (now - last).as_secs_f32());
        mark.slide = before.slide;
        mark.last = mark.slide.step(to, fill, time).then_some(now);
    }
    Some(mark)
}

/// Draws the mark and returns its place. `origin` is the place of the picture.
fn draw_mark(c: &mut Canvas, origin: (i32, i32)) -> Option<Area> {
    let mark = bar(|b| b.mark)?;
    let place = mark.slide.area();
    let area = Area {
        x: place.x - origin.0 as f32,
        y: place.y - origin.1 as f32,
        ..place
    };
    // Most rows of the column are elsewhere.
    if area.y >= c.whole().h || area.y + area.h <= 0.0 {
        return None;
    }
    let radius = if mark.vertical { 10.0 } else { area.h / 2.0 };
    let fill = Some(mark.slide.fill());
    c.plate(area, radius, mark.strength, fill, mark.focused);
    Some(area)
}

/// A tab or the head of a group as it is on the screen.
struct Part {
    main: LabelButton,
    close: Option<LabelButton>,
    area: Area,
    lift: f32,
    group: Option<(GroupId, Rgb)>,
    selected: bool,
    head: bool,
}

fn part(c: &Canvas, w: &Window, entry: Entry) -> Option<Part> {
    let (id, group, selected) = match entry {
        Entry::Group(id) => (chip_of(id)?, Some(id), false),
        Entry::Tab(id) => {
            let (group, active) = state(|s| (s.tabs.get(id).and_then(|t| t.group), s.tabs.active));
            (TAB_BASE + id * 4, group, active == Some(id))
        }
    };
    let main = ui::label(w, id)?;
    let head = matches!(entry, Entry::Group(_));
    let close = ui::label(w, id + 1).filter(|_| !head);
    let (mut area, mut strength) = (c.area(&main), lift(&main));
    if let Some(close) = &close {
        area = area.with(c.area(close));
        strength = strength.max(lift(close));
    }
    let color = |id| state(|s| s.tabs.get_group(id).map(|g| g.color));
    Some(Part {
        main,
        close,
        area,
        lift: strength,
        group: group.and_then(|id| Some((id, theme::group(color(id)?)))),
        selected,
        head,
    })
}

impl Part {
    /// All but the mark of the selected tab. None if nothing sets it apart from
    /// the others.
    fn draw(&self, c: &mut Canvas, column: bool) -> Option<()> {
        c.text(&self.main);
        let focused = self.main.has_focus() == 1;
        let group = self.group.map(|(_, color)| color);
        let shown = if self.selected {
            Some(())
        } else if let Some(color) = group.filter(|_| self.head) {
            let radius = if column { 10.0 } else { self.area.h / 2.0 };
            let tint = Some((color, 0.8 + 0.2 * self.lift));
            c.plate(self.area, radius, 1.0, tint, focused);
            Some(())
        } else if column {
            c.row(self.area, false, self.lift, focused)
        } else {
            (self.lift > 0.0 || focused).then(|| {
                let strength = 0.25 + 0.3 * self.lift;
                c.plate(self.area, self.area.h / 2.0, strength, None, focused);
            })
        };
        if let Some(close) = &self.close
            && (lift(close) > 0.0 || close.has_focus() == 1)
        {
            let area = c.area(close);
            let (x, y) = (area.x + area.w / 2.0, area.y + area.h / 2.0);
            let tint = Some((theme::rgb(Role::Text), 0.08 + 0.1 * lift(close)));
            let area = Area::new(x - 11.0, y - 11.0, 22.0, 22.0);
            c.plate(area, 11.0, 0.3, tint, close.has_focus() == 1);
        }
        shown
    }
}

/// One pane with all tabs and one with their menu.
fn draw_strip(c: &mut Canvas, w: &Window, _: &Panel) -> Option<()> {
    let entries = bar(|b| b.built.entries.clone());
    let parts: Vec<_> = entries
        .iter()
        .filter_map(|(entry, _)| part(c, w, *entry))
        .collect();
    let add = ui::label(w, NEW_TAB)?;
    c.pane(c.around(&parts.first()?.main, &add), None, false);
    let same = |a: &Part, b: &Part| a.group.map(|g| g.0) == b.group.map(|g| g.0);
    for run in parts.chunk_by(same) {
        if let ([first, ..], Some((_, color))) = (run, run[0].group) {
            let area = run.iter().fold(first.area, |sum, p| sum.with(p.area));
            c.flat(area, area.h / 2.0, color, 0.35);
        }
    }
    let mark = draw_mark(c, (0, 0));
    let mut calm = false;
    for part in &parts {
        let shown = part.draw(c, false).is_some();
        let x = part.area.x;
        let covered = mark.is_some_and(|m| (m.x..=m.x + m.w).contains(&x));
        if calm && !shown && !covered {
            let line = Area::new(part.area.x, part.area.y + 8.0, 1.0, part.area.h - 16.0);
            c.flat(line, 0.0, theme::rgb(Role::Quiet), 0.35);
        }
        calm = !shown;
    }
    c.icon(&add, Icon::Plus, 17.0, Role::Text);
    let menu = ui::label(w, MENU)?;
    c.pane(c.around(&menu, &menu), None, false);
    draw_menu(c, &menu);
    Some(())
}

fn draw_menu(c: &mut Canvas, menu: &LabelButton) {
    let area = c.area(menu);
    c.answer(menu, area);
    c.text(menu);
    let (x, y) = (area.x + area.w - 14.0, area.y + area.h / 2.0 + 0.5);
    c.glyph(Icon::Down, x, y, 14.0, Role::Quiet, 1.0);
}

/// A card, on which the list scrolls.
fn draw_column(c: &mut Canvas, _: &Window, _: &Panel) -> Option<()> {
    let all = c.whole();
    c.card(
        Area::new(all.x + 6.0, all.y + 2.0, all.w - 12.0, all.h - 8.0),
        14.0,
    );
    Some(())
}

fn draw_row(c: &mut Canvas, w: &Window, row: &Panel) -> Option<()> {
    c.plain(Role::Raised);
    let entry = match glass::first(row)?.id() {
        NEW_TAB => {
            let (add, menu) = (ui::label(w, NEW_TAB)?, ui::label(w, MENU)?);
            let area = c.area(&add);
            c.row(area, false, lift(&add), add.has_focus() == 1);
            c.glyph(
                Icon::Plus,
                area.x + 18.0,
                area.y + area.h / 2.0,
                17.0,
                Role::Accent,
                1.0,
            );
            c.text(&add);
            draw_menu(c, &menu);
            return Some(());
        }
        id if id >= TAB_BASE => Entry::Tab((id - TAB_BASE) / 4),
        id => Entry::Group(chip(id)?),
    };
    let part = part(c, w, entry)?;
    if let Some((_, color)) = part.group {
        c.flat(part.area, 10.0, color, 0.35);
    }
    let place = row.bounds();
    let mark = draw_mark(c, (place.x, place.y));
    let shown = part.draw(c, true);
    shown.or(mark.or(part.group.map(|_| part.area)).map(|_| ()))
}
pub fn title(tab: &Tab, start: &[String]) -> String {
    let page = &tab.page;
    let title = if page.error_code.is_some() {
        "Load failed".into()
    } else if start.contains(&page.address) {
        "New tab".into()
    } else if !page.title.is_empty() && !page.title.starts_with("data:") {
        page.title.clone()
    } else {
        match tab.current_destination() {
            Destination::StartPage => "New tab".into(),
            Destination::Web(url) => url.host().to_owned(),
        }
    };
    // Page titles are untrusted. Keep native labels short and on one line.
    browser_core::label(&title, 120)
}

fn chip_text(group: &Group, count: usize) -> String {
    let name = browser_core::label(group_name(group), 18);
    if group.collapsed {
        format!("\u{25b8} {name} ({count})")
    } else {
        format!("\u{25be} {name}")
    }
}

/// The entries that fit, with their widths.
fn plan(space: i32, vertical: bool) -> Vec<(Entry, i32)> {
    let (entries, widths, at) = state(|s| {
        let entries = s.tabs.entries();
        let width = |entry: &Entry| match entry {
            Entry::Group(id) => s.tabs.get_group(*id).map_or(0, |g| {
                let text = chip_text(g, s.tabs.count(*id));
                (24 + 8 * text.chars().count() as i32).min(190)
            }),
            Entry::Tab(id) if s.tabs.get(*id).is_some_and(|t| t.pinned) => PINNED,
            Entry::Tab(_) => NARROW,
        };
        let widths: Vec<_> = entries.iter().map(width).collect();
        let active = s.tabs.active.map(Entry::Tab);
        let at = entries.iter().position(|e| Some(*e) == active);
        (entries, widths, at.unwrap_or(0))
    });
    if vertical {
        return entries.into_iter().map(|e| (e, 0)).collect();
    }
    let range = fit(&widths, at, space);
    let shown = &widths[range.clone()];
    let wide = |i: usize| matches!(entries[i], Entry::Tab(_)) && widths[i] == NARROW;
    let count = range.clone().filter(|i| wide(*i)).count() as i32;
    let extra = ((space - shown.iter().sum::<i32>()) / count.max(1)).clamp(0, WIDE - NARROW);
    range
        .map(|i| (entries[i], widths[i] + if wide(i) { extra } else { 0 }))
        .collect()
}

pub fn refresh(w: &Window) {
    let (vertical, total) = state(|s| (s.prefs.vertical_tabs, s.tabs.items.len()));
    let menu = 34 + 8 * total.to_string().len() as i32;
    let space = ui::client().width - ENDS - menu;
    let entries = plan(space.max(NARROW), vertical);
    if entries.is_empty() {
        return;
    }
    let built = Built {
        vertical,
        column: if vertical { ui::column_width() } else { 0 },
        entries,
        pinned: state(|s| {
            let pinned = s.tabs.items.iter().filter(|t| t.pinned);
            pinned.map(|t| t.id).collect()
        }),
        menu,
    };
    let rebuilt = bar(|b| b.built != built);
    if rebuilt {
        // The buttons are new, so the focus has to return to the same one.
        let focused = w
            .focused_view()
            .map(|v| v.id())
            .filter(|id| *id >= TAB_BASE || bar(|b| b.order.contains(id)));
        if make(w, &built).is_none() {
            return;
        }
        bar(|b| b.built = built.clone());
        for (id, shown) in [(STRIP, !vertical), (COLUMN, vertical)] {
            if let Some(view) = w.view_for_id(id)
                && view.is_visible() != i32::from(shown)
            {
                view.set_visible(shown.into());
            }
        }
        for id in [COLUMN, BODY] {
            if let Some(view) = w.view_for_id(id) {
                view.invalidate_layout();
            }
        }
        w.layout();
        size_column(w);
        if let Some(id) = focused {
            match w.view_for_id(id) {
                Some(view) => view.request_focus(),
                None => {
                    focus(w);
                }
            }
        }
    }
    for (entry, _) in built.entries {
        match entry {
            Entry::Tab(id) => paint_tab(w, id, vertical),
            Entry::Group(id) => paint_group(w, id),
        }
    }
    pages::titles(w);
    if let Some(b) = ui::label(w, MENU) {
        ui::say(&b, &total.to_string(), &format!("Tab menu, tabs: {total}"));
    }
    if rebuilt {
        glass::draw(w);
    } else {
        glass::touch();
    }
}

/// The scroll view does not size its content.
pub fn size_column(w: &Window) {
    if !state(|s| s.prefs.vertical_tabs) {
        return;
    }
    let Some(list) = w.view_for_id(COLUMN_LIST).and_then(|v| v.as_panel()) else {
        return;
    };
    let height = ROW * list.child_view_count().max(1) as i32;
    theme::size_list(&list, ui::column_width() - 2 * MARGIN, height);
}

/// The text begins right of the icon.
fn new(id: i32, name: &str, width: i32, fixed: bool) -> Option<LabelButton> {
    let b = theme::icon(id, name, width, HIGH)?;
    if !fixed {
        b.set_minimum_size(Some(&Size {
            width: 1,
            height: HIGH,
        }));
        b.set_maximum_size(Some(&Size {
            width: 4000,
            height: HIGH,
        }));
    }
    b.set_font_list(Some(&CefString::from("Segoe UI, 13px")));
    indent(&b, 8);
    Some(b)
}

fn indent(b: &LabelButton, left: i32) {
    b.set_horizontal_alignment(HorizontalAlignment::LEFT);
    b.set_insets(Some(&Insets {
        top: 0,
        left,
        bottom: 0,
        right: 2,
    }));
}

fn centered(b: LabelButton) -> LabelButton {
    b.set_horizontal_alignment(HorizontalAlignment::CENTER);
    b.set_insets(Some(&Insets::default()));
    b
}

fn make(w: &Window, built: &Built) -> Option<()> {
    let strip = w.view_for_id(STRIP_ROW)?.as_panel()?;
    let list = w.view_for_id(COLUMN_LIST)?.as_panel()?;
    forget();
    strip.remove_all_child_views();
    list.remove_all_child_views();
    let vertical = built.vertical;
    let place = |buttons: &[LabelButton]| {
        if !vertical {
            for b in buttons {
                strip.add_child_view(Some(&mut View::from(b)));
            }
            return Some(());
        }
        let around = Insets {
            top: 1,
            bottom: 1,
            ..Default::default()
        };
        let (row, layout) = theme::row(around, 0)?;
        for b in buttons {
            row.add_child_view(Some(&mut View::from(b)));
        }
        layout.set_flex_for_view(Some(&mut View::from(buttons.first()?)), 1);
        let row = glass::cover_tabs(&row, Role::Raised, Fit::Bar(ROW), draw_row)?;
        list.add_child_view(Some(&mut View::from(&row)));
        Some(())
    };
    let ends = || {
        let menu = new(MENU, "Tab menu", built.menu, true)?;
        indent(&menu, 12);
        let add = new(NEW_TAB, "New tab", 34, !vertical)?;
        if vertical {
            add.set_text(Some(&CefString::from("New tab")));
            indent(&add, 36);
            return place(&[add, menu]);
        }
        place(&[add])?;
        let mut space = View::from(&theme::panel(Role::Glass, Fit::Gap(1))?);
        strip.add_child_view(Some(&mut space));
        let layout = strip.get_layout()?.as_box_layout()?;
        layout.set_flex_for_view(Some(&mut space), 1);
        place(&[menu])
    };
    let (mut order, mut chips) = (Vec::new(), Vec::new());
    if vertical {
        ends()?;
        order.extend([NEW_TAB, MENU]);
    }
    for (entry, width) in &built.entries {
        match entry {
            Entry::Group(id) => {
                let chip = CHIP + chips.len() as i32;
                chips.push(*id);
                order.push(chip);
                let b = new(chip, "", *width, !vertical)?;
                indent(&b, 12);
                place(&[if vertical { b } else { centered(b) }])?;
            }
            Entry::Tab(id) => {
                let base = TAB_BASE + id * 4;
                order.push(base);
                if built.pinned.contains(id) {
                    let b = new(base, "", *width, !vertical)?;
                    place(&[if vertical { b } else { centered(b) }])?;
                } else {
                    place(&[
                        new(base, "", width - CLOSER, !vertical)?,
                        centered(new(base + 1, "Close tab", CLOSER, true)?),
                    ])?;
                }
            }
        }
    }
    if !vertical {
        ends()?;
        order.extend([NEW_TAB, MENU]);
    }
    bar(|b| (b.order, b.chips) = (order, chips));
    Some(())
}

fn paint_group(w: &Window, id: GroupId) {
    let group = state(|s| Some((s.tabs.get_group(id)?.clone(), s.tabs.count(id))));
    if let (Some(at), Some((group, count))) = (chip_of(id), group)
        && let Some(b) = ui::label(w, at)
    {
        let name = format!(
            "Group {}, tabs: {count}, {}",
            group_name(&group),
            if group.collapsed {
                "collapsed"
            } else {
                "expanded"
            }
        );
        ui::say(&b, &chip_text(&group, count), &name);
    }
}

fn paint_tab(w: &Window, id: TabId, vertical: bool) {
    let Some((title, loading, private, pinned, selected, beside, group, icon)) = state(|s| {
        let tab = s.tabs.get(id)?;
        let group = tab.group.and_then(|g| s.tabs.get_group(g)).cloned();
        Some((
            title(tab, &s.start),
            tab.page.loading,
            tab.private,
            tab.pinned,
            s.tabs.active == Some(id),
            s.tabs.partner() == Some(id),
            group,
            s.icons.get(&id).cloned(),
        ))
    }) else {
        return;
    };
    let color = match (&group, private, selected) {
        // The colors of groups are too strong for the quieter texts.
        (Some(_), ..) | (None, false, true) => Role::Text,
        (None, true, _) => Role::Private,
        (None, false, false) => Role::Quiet,
    };
    let small = pinned && !vertical;
    let icon = if small {
        icon
    } else if loading {
        glass::image(Icon::Reload, 16.0, Role::Busy, 1.0)
    } else {
        let globe = if selected { Role::Accent } else { Role::Quiet };
        icon.or_else(|| glass::image(Icon::Globe, 16.0, globe, 1.0))
    };
    let name = if private {
        format!("Private: {title}")
    } else {
        title.clone()
    };
    let shown = if !small {
        format!("{}{name}", if pinned { "\u{2022} " } else { "" })
    } else if icon.is_some() {
        String::new()
    } else {
        // Without an icon the first letter has to say enough.
        title.chars().take(1).collect::<String>().to_uppercase()
    };
    let mut described = format!("Tab {name}");
    if pinned {
        described.push_str(", pinned");
    }
    if let Some(group) = &group {
        described.push_str(&format!(", group {}", group_name(group)));
    }
    if selected {
        described.push_str(", selected");
    } else if beside {
        described.push_str(", also shown");
    }
    let painted = Painted {
        shown,
        described,
        name,
        icon,
        color,
        selected,
    };
    if bar(|b| b.painted.get(&id) == Some(&painted)) {
        return;
    }
    let base = TAB_BASE + id * 4;
    if let Some(b) = ui::label(w, base) {
        b.set_font_list(Some(&CefString::from(if selected {
            "Segoe UI Semibold, 13px"
        } else {
            "Segoe UI, 13px"
        })));
        b.set_image(ButtonState::NORMAL, painted.icon.clone().as_mut());
        theme::recolor(&b, color);
        ui::say(&b, &painted.shown, &painted.name);
        b.set_accessible_name(Some(&CefString::from(painted.described.as_str())));
    }
    if let Some(b) = ui::label(w, base + 1) {
        let calm = if selected { 1.0 } else { 0.65 };
        for (state, color, cover) in [
            (ButtonState::NORMAL, color, calm),
            (ButtonState::HOVERED, Role::Text, 1.0),
            (ButtonState::PRESSED, Role::Text, 1.0),
        ] {
            b.set_image(
                state,
                glass::image(Icon::Close, 13.0, color, cover).as_mut(),
            );
        }
        b.set_accessible_name(Some(&CefString::from(
            format!("Close {}", painted.name).as_str(),
        )));
    }
    bar(|b| b.painted.insert(id, painted));
}
fn button(w: &Window) -> Option<View> {
    w.view_for_id(TAB_BASE + state(|s| s.tabs.active)? * 4)
}

/// Bring the selected tab into view. Views scroll to what gets the focus.
pub fn reveal(w: &Window) {
    if !state(|s| s.prefs.vertical_tabs) {
        return;
    }
    if let (Some(button), Some(column)) = (button(w), w.view_for_id(COLUMN)) {
        let (b, c) = (button.bounds_in_screen(), column.bounds_in_screen());
        if b.y < c.y + MARGIN || b.y + b.height > c.y + c.height - MARGIN {
            button.request_focus();
        }
    }
}

/// Focus the button of the selected tab.
pub fn focus(w: &Window) -> bool {
    let button = button(w);
    if let Some(button) = &button {
        button.request_focus();
    }
    button.is_some()
}

/// Move the focus with the arrow keys, Home and End.
pub fn arrow(w: &Window, id: i32, key: i32) -> bool {
    // A close button counts as its tab.
    let id = if id >= TAB_BASE {
        id - (id - TAB_BASE) % 4
    } else {
        id
    };
    let next = bar(|b| {
        let at = b.order.iter().position(|i| *i == id)?;
        let last = b.order.len() - 1;
        let next = match key {
            37 | 38 => at.checked_sub(1).unwrap_or(last),
            39 | 40 => (at + 1) % (last + 1),
            36 => 0,
            35 => last,
            _ => return None,
        };
        Some(b.order[next])
    });
    let view = next.and_then(|id| w.view_for_id(id));
    if let Some(view) = &view {
        view.request_focus();
    }
    view.is_some()
}
