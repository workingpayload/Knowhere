//! The tabs, in a strip at the top or in a column at the side.

use super::{
    commands::*,
    pages, panel, state,
    theme::{self, Fit, Role},
    ui,
};
use browser_core::{Destination, Entry, GROUP_COLORS, Group, GroupId, Tab, TabId, fit};
use cef::*;
use std::{cell::RefCell, collections::HashMap};

const PINNED: i32 = 44;
const NARROW: i32 = 120;
const WIDE: i32 = 220;
const CLOSER: i32 = 28;
const ROW: i32 = 34;

/// What the views were built for.
#[derive(Clone, Default, PartialEq)]
struct Built {
    vertical: bool,
    column: i32,
    /// The visible entries with their widths.
    entries: Vec<(Entry, i32)>,
    pinned: Vec<TabId>,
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
    colors: (u32, u32),
}
impl PartialEq for Painted {
    fn eq(&self, other: &Self) -> bool {
        let icon = |p: &Self| p.icon.as_ref().map(ImplImage::get_raw);
        self.shown == other.shown
            && self.described == other.described
            && self.name == other.name
            && self.colors == other.colors
            && icon(self) == icon(other)
    }
}
#[derive(Default)]
struct Bar {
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

pub fn build(w: &Window) -> Option<()> {
    let strip = theme::panel(Role::Strip, Fit::Content)?;
    strip.set_to_box_layout(Some(&BoxLayoutSettings {
        horizontal: 1,
        minimum_cross_axis_size: ROW,
        cross_axis_alignment: AxisAlignment::STRETCH,
        ..Default::default()
    }))?;
    strip.set_id(STRIP);
    w.add_child_view(Some(&mut View::from(&strip)));
    Some(())
}

/// Goes into the body of the window, before the pages.
pub fn build_column(body: &Panel) -> Option<()> {
    let (column, layout) = theme::stack(Role::Strip, Fit::Column)?;
    column.set_id(COLUMN);
    column.set_visible(0);
    let scroll = theme::scrolling(Role::Strip, COLUMN_LIST)?;
    column.add_child_view(Some(&mut View::from(&scroll)));
    layout.set_flex_for_view(Some(&mut View::from(&scroll)), 1);
    body.add_child_view(Some(&mut View::from(&column)));
    Some(())
}

pub fn title(tab: &Tab, start: &str) -> String {
    let page = &tab.page;
    let title = if page.error_code.is_some() {
        "Load failed".into()
    } else if page.address == start {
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
    let vertical = state(|s| s.prefs.vertical_tabs);
    let entries = plan((ui::client().width - 100).max(NARROW), vertical);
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
    };
    if bar(|b| b.built != built) {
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
    let total = state(|s| s.tabs.items.len());
    if let Some(b) = ui::label(w, MENU) {
        b.set_text(Some(&CefString::from(format!("{total} \u{25be}").as_str())));
        let name = format!("Tab menu, tabs: {total}");
        b.set_accessible_name(Some(&CefString::from(name.as_str())));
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
    theme::size_list(&list, ui::column_width(), height);
}

fn new(id: i32, text: &str, name: &str, width: i32, fixed: bool) -> Option<LabelButton> {
    let b = theme::button(text, Role::Text, Role::Strip)?;
    b.set_id(id);
    b.set_minimum_size(Some(&Size {
        width: if fixed { width } else { 1 },
        height: 32,
    }));
    b.set_maximum_size(Some(&Size {
        width: if fixed { width } else { 4000 },
        height: 32,
    }));
    b.set_font_list(Some(&CefString::from("Segoe UI, 13px")));
    b.set_ink_drop_enabled(1);
    b.set_focusable(1);
    b.set_accessible_name(Some(&CefString::from(name)));
    b.set_tooltip_text(Some(&CefString::from(name)));
    Some(b)
}

fn centered(b: LabelButton) -> LabelButton {
    b.set_horizontal_alignment(HorizontalAlignment::CENTER);
    b
}

fn make(w: &Window, built: &Built) -> Option<()> {
    let strip = w.view_for_id(STRIP)?.as_panel()?;
    let list = w.view_for_id(COLUMN_LIST)?.as_panel()?;
    forget();
    strip.remove_all_child_views();
    list.remove_all_child_views();
    let vertical = built.vertical;
    let place = |buttons: &[LabelButton]| {
        let views: Vec<_> = buttons.iter().map(View::from).collect();
        if vertical {
            let row = panel::line(&views, Role::Strip, ROW, 0, 0)?;
            list.add_child_view(Some(&mut View::from(&row)));
        } else {
            for mut view in views {
                strip.add_child_view(Some(&mut view));
            }
        }
        Some(())
    };
    let ends = || {
        let menu = centered(new(MENU, "", "Tab menu", 56, true)?);
        let add = if vertical {
            new(NEW_TAB, "+  New tab", "New tab", 0, false)?
        } else {
            centered(new(NEW_TAB, "+", "New tab", 36, true)?)
        };
        place(&[add, menu])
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
                place(&[new(chip, "", "", *width, !vertical)?])?;
            }
            Entry::Tab(id) => {
                let base = TAB_BASE + id * 4;
                order.push(base);
                if built.pinned.contains(id) {
                    let b = new(base, "", "", *width, !vertical)?;
                    place(&[if vertical { b } else { centered(b) }])?;
                } else {
                    place(&[
                        new(base, "", "", width - CLOSER, !vertical)?,
                        centered(new(base + 1, "\u{d7}", "Close tab", CLOSER, true)?),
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
    let at = bar(|b| b.chips.iter().position(|c| *c == id));
    let group = state(|s| Some((s.tabs.get_group(id)?.clone(), s.tabs.count(id))));
    if let (Some(at), Some((group, count))) = (at, group)
        && let Some(b) = ui::label(w, CHIP + at as i32)
    {
        b.set_text(Some(&CefString::from(chip_text(&group, count).as_str())));
        b.set_background_color(theme::group(group.color));
        let name = format!(
            "Group {}, tabs: {count}, {}",
            group_name(&group),
            if group.collapsed {
                "collapsed"
            } else {
                "expanded"
            }
        );
        b.set_accessible_name(Some(&CefString::from(name.as_str())));
        b.set_tooltip_text(Some(&CefString::from(name.as_str())));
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
    let base = theme::color(if selected { Role::Bar } else { Role::Strip });
    let back = match &group {
        Some(g) if selected => theme::group(g.color),
        Some(g) => theme::mix(theme::group(g.color), base),
        None => base,
    };
    let text = theme::color(match (&group, private, selected) {
        // The colors of groups are too strong for the quieter texts.
        (Some(_), ..) | (None, false, true) => Role::Text,
        (None, true, _) => Role::Private,
        (None, false, false) => Role::Quiet,
    });
    let name = if private {
        format!("Private: {title}")
    } else {
        title.clone()
    };
    let shown = match (pinned, vertical) {
        // An icon says enough, and without one the first letter has to.
        (true, false) if icon.is_some() => String::new(),
        (true, false) => title.chars().take(1).collect::<String>().to_uppercase(),
        _ => format!(
            "{}{}{name}",
            if loading { "\u{21bb} " } else { "" },
            if pinned { "\u{2022} " } else { "" }
        ),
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
        colors: (text, back),
    };
    if bar(|b| b.painted.get(&id) == Some(&painted)) {
        return;
    }
    let Painted {
        shown,
        described,
        name,
        icon,
        ..
    } = painted.clone();
    if let Some(b) = ui::label(w, TAB_BASE + id * 4) {
        b.set_text(Some(&CefString::from(shown.as_str())));
        b.set_image(ButtonState::NORMAL, icon.clone().as_mut());
        b.set_enabled_text_colors(text);
        b.set_background_color(back);
        b.set_accessible_name(Some(&CefString::from(described.as_str())));
        b.set_tooltip_text(Some(&CefString::from(name.as_str())));
    }
    if let Some(b) = ui::label(w, TAB_BASE + id * 4 + 1) {
        b.set_enabled_text_colors(text);
        b.set_background_color(back);
        b.set_accessible_name(Some(&CefString::from(format!("Close {name}").as_str())));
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
        if b.y < c.y || b.y + b.height > c.y + c.height {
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
