//! The pages: one cell for each tab that was shown, with one or two in the window.

use super::{
    commands::*,
    glass::{self, Canvas},
    panel, sleep, state, tabbar,
    theme::{self, Fit, Role},
    ui,
};
use browser_core::TabId;
use browser_glass::Icon;
use cef::*;
use std::{cell::RefCell, collections::HashMap};

/// With less space, the pages of a split screen are one below the other.
const SIDE_BY_SIDE: i32 = 700;

struct Page {
    cell: Panel,
    header: Panel,
}
#[derive(Default)]
struct Pages {
    pages: HashMap<TabId, Page>,
    stacked: bool,
}
thread_local! {
    static CELLS: RefCell<Pages> = RefCell::default();
}
fn pages<T>(f: impl FnOnce(&mut Pages) -> T) -> T {
    CELLS.with_borrow_mut(f)
}

pub fn build(w: &Window) -> Option<()> {
    let body = theme::panel(Role::Bar, Fit::Cell)?;
    let row = body.set_to_box_layout(Some(&BoxLayoutSettings {
        horizontal: 1,
        cross_axis_alignment: AxisAlignment::STRETCH,
        ..Default::default()
    }))?;
    body.set_id(BODY);
    tabbar::build_column(&body)?;
    let area = theme::panel(Role::Bar, Fit::Cell)?;
    area.set_id(PAGES);
    body.add_child_view(Some(&mut View::from(&area)));
    row.set_flex_for_view(Some(&mut View::from(&area)), 1);
    w.add_child_view(Some(&mut View::from(&body)));
    w.get_layout()?
        .as_box_layout()?
        .set_flex_for_view(Some(&mut View::from(&body)), 1);
    direct(w, false)
}

/// Release the views before their window goes away.
pub fn end() {
    drop(pages(std::mem::take));
}

fn area(w: &Window) -> Option<Panel> {
    w.view_for_id(PAGES)?.as_panel()
}

fn direct(w: &Window, stacked: bool) -> Option<()> {
    let layout = area(w)?.set_to_box_layout(Some(&BoxLayoutSettings {
        horizontal: i32::from(!stacked),
        between_child_spacing: 2,
        cross_axis_alignment: AxisAlignment::STRETCH,
        ..Default::default()
    }))?;
    let cells: Vec<_> = pages(|p| {
        p.stacked = stacked;
        let cells = p.pages.values().map(|p| p.cell.clone());
        cells.filter(|c| c.parent_view().is_some()).collect()
    });
    for cell in cells {
        layout.set_flex_for_view(Some(&mut View::from(&cell)), 1);
    }
    Some(())
}

/// A page stays in its cell until the tab closes.
pub fn add(w: &Window, id: TabId, view: &BrowserView) -> Option<()> {
    let area = area(w)?;
    let (cell, layout) = theme::stack(Role::Bar, Fit::Cell)?;
    let base = TAB_BASE + id * 4;
    let title = panel::action(base + 2, "", "")?;
    title.set_horizontal_alignment(HorizontalAlignment::LEFT);
    title.set_minimum_size(Some(&Size {
        width: 1,
        height: 26,
    }));
    let end = theme::icon(base + 3, "End split screen", 28, 26)?;
    let around = Insets {
        top: 3,
        left: 10,
        bottom: 5,
        right: 10,
    };
    let row = panel::line(&[View::from(&title), View::from(&end)], 0, around, 2)?;
    let header = glass::cover(&row, Role::Bar, Fit::Bar(34), draw_header)?;
    header.set_visible(0);
    cell.add_child_view(Some(&mut View::from(&header)));
    cell.add_child_view(Some(&mut View::from(view)));
    layout.set_flex_for_view(Some(&mut View::from(view)), 1);
    cell.set_visible(0);
    area.add_child_view(Some(&mut View::from(&cell)));
    area.get_layout()?
        .as_box_layout()?
        .set_flex_for_view(Some(&mut View::from(&cell)), 1);
    pages(|p| p.pages.insert(id, Page { cell, header }));
    Some(())
}

fn draw_header(c: &mut Canvas, w: &Window, holder: &Panel) -> Option<()> {
    let id = glass::first(holder)?.id();
    let (title, end) = (ui::label(w, id)?, ui::label(w, id + 1)?);
    let active = state(|s| s.tabs.active) == Some((id - TAB_BASE) / 4);
    let tint = active.then(|| (theme::rgb(Role::Accent), if c.dark { 0.24 } else { 0.28 }));
    c.pane(c.around(&title, &end), tint, false);
    c.answer(&title, c.area(&title));
    c.text(&title);
    c.icon(&end, Icon::Close, 14.0, Role::Text);
    Some(())
}

pub fn remove(w: &Window, id: TabId, view: &BrowserView) {
    let Some(page) = pages(|p| p.pages.remove(&id)) else {
        return;
    };
    page.cell.remove_child_view(Some(&mut View::from(view)));
    if let Some(area) = area(w)
        && page.cell.parent_view().is_some()
    {
        area.remove_child_view(Some(&mut View::from(&page.cell)));
    }
}

/// Show the selected tab, or both tabs of the split screen.
pub fn arrange(w: &Window) {
    sleep::shown();
    let shown = state(|s| s.tabs.shown());
    let split = shown.len() == 2;
    let column = if state(|s| s.prefs.vertical_tabs) {
        ui::column_width()
    } else {
        0
    };
    let stacked = split && ui::client().width - column < SIDE_BY_SIDE;
    if pages(|p| p.stacked != stacked) {
        direct(w, stacked);
    }
    let cells: Vec<_> = pages(|p| {
        let all = p.pages.iter();
        all.map(|(id, p)| (*id, p.cell.clone(), p.header.clone()))
            .collect()
    });
    let area = area(w);
    // Only the shown pages are in the window. Screen readers would also find
    // those that are just not visible.
    for (id, cell, _) in &cells {
        let Some(area) = &area else { break };
        let mut view = View::from(cell);
        match (shown.contains(id), cell.parent_view().is_some()) {
            (true, false) => {
                area.add_child_view(Some(&mut view));
                if let Some(layout) = area.get_layout().and_then(|l| l.as_box_layout()) {
                    layout.set_flex_for_view(Some(&mut view), 1);
                }
            }
            (false, true) => {
                cell.set_visible(0);
                area.remove_child_view(Some(&mut view));
            }
            _ => {}
        }
    }
    // From left to right, so that each one ends up at its own index.
    for (at, id) in shown.iter().enumerate() {
        if let (Some((_, cell, _)), Some(area)) = (cells.iter().find(|c| c.0 == *id), &area) {
            area.reorder_child_view(Some(&mut View::from(cell)), at as i32);
        }
    }
    for (id, cell, header) in &cells {
        if header.is_visible() != i32::from(split) {
            header.set_visible(split.into());
        }
        let visible = i32::from(shown.contains(id));
        if cell.is_visible() != visible {
            cell.set_visible(visible);
        }
    }
    if let Some(area) = area {
        area.invalidate_layout();
    }
    w.layout();
    titles(w);
}

/// The window has another size.
pub fn resized(w: &Window) {
    if state(|s| s.tabs.partner().is_some()) {
        arrange(w);
    }
}

/// Name the pages of the split screen and mark the active one.
pub fn titles(w: &Window) {
    let shown: Vec<_> = state(|s| {
        let shown = s.tabs.shown();
        if shown.len() < 2 {
            return Vec::new();
        }
        let tabs = shown.iter().filter_map(|id| s.tabs.get(*id));
        tabs.map(|t| {
            let active = s.tabs.active == Some(t.id);
            (t.id, tabbar::title(t, &s.start), active)
        })
        .collect()
    });
    for (id, title, active) in shown {
        if let Some(b) = ui::label(w, TAB_BASE + id * 4 + 2) {
            let text = if active { Role::Text } else { Role::Quiet };
            let name = format!("Page {title}{}", if active { ", active" } else { "" });
            b.set_text(Some(&CefString::from(title.as_str())));
            b.set_accessible_name(Some(&CefString::from(name.as_str())));
            b.set_tooltip_text(Some(&CefString::from(title.as_str())));
            b.set_enabled_text_colors(theme::color(text));
        }
    }
}
