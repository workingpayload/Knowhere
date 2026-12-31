//! Moving between the parts of the window with the keyboard.

use super::{browse, commands::*, find, panel, state, tabbar, ui};
use cef::*;

const CTRL_OR_ALT: u32 = 1 << 2 | 1 << 3; // EVENTFLAG_CONTROL_DOWN, EVENTFLAG_ALT_DOWN

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Area {
    Tabs,
    Toolbar,
    Notice,
    Find,
    /// From left to right.
    Page(usize),
    List,
    Inspector,
}

/// The part of the window with the focus.
fn current(w: &Window) -> Option<Area> {
    let mut view = w.focused_view();
    while let Some(v) = view {
        match v.id() {
            STRIP | COLUMN => return Some(Area::Tabs),
            TOOLBAR => return Some(Area::Toolbar),
            panel::NOTICE => return Some(Area::Notice),
            find::BAR => return Some(Area::Find),
            browse::PANEL => return Some(Area::List),
            panel::INSPECTOR => return Some(Area::Inspector),
            PAGES => {
                let at = state(|s| {
                    s.tabs
                        .shown()
                        .iter()
                        .position(|t| Some(*t) == s.tabs.active)
                });
                return Some(Area::Page(at.unwrap_or(0)));
            }
            _ => view = v.parent_view(),
        }
    }
    None
}

pub fn next_area(w: &Window, forward: bool) {
    let shown = |id: i32| w.view_for_id(id).is_some_and(|v| v.is_visible() != 0);
    let mut areas = vec![Area::Tabs, Area::Toolbar];
    for (area, id) in [(Area::Notice, panel::NOTICE), (Area::Find, find::BAR)] {
        if shown(id) {
            areas.push(area);
        }
    }
    areas.extend((0..state(|s| s.tabs.shown().len())).map(Area::Page));
    for (area, id) in [
        (Area::Inspector, panel::INSPECTOR),
        (Area::List, browse::PANEL),
    ] {
        if shown(id) {
            areas.push(area);
        }
    }
    let at = current(w).and_then(|area| areas.iter().position(|a| *a == area));
    let count = areas.len();
    let next = match (at, forward) {
        (Some(at), true) => (at + 1) % count,
        (Some(at), false) => (at + count - 1) % count,
        (None, _) => 1,
    };
    let to = |id: i32| {
        if let Some(view) = w.view_for_id(id) {
            view.request_focus();
        }
    };
    match areas[next] {
        Area::Tabs => {
            tabbar::focus(w);
        }
        Area::Toolbar => ui::focus(w),
        Area::Notice if shown(panel::ACT) => to(panel::ACT),
        Area::Notice => to(panel::DISMISS),
        Area::Find => to(find::FIELD),
        Area::Page(at) => {
            let view = state(|s| s.views.get(s.tabs.shown().get(at)?).cloned());
            if let Some(view) = view {
                // The page tells when it has the focus, which selects its tab.
                view.request_focus();
            }
        }
        Area::Inspector => to(panel::CLOSE),
        Area::List => to(browse::QUERY),
    }
}

/// Scroll views use the arrow keys to scroll, so these commands come first while
/// a button among the tabs or in a list has the focus. End, Home and the arrows.
pub const ARROWS: std::ops::Range<i32> = 230..236;
const END: i32 = 35;

fn among_others(id: i32) -> bool {
    id >= browse::ROWS || (CHIP..SPLIT_WITH).contains(&id) || id == NEW_TAB || id == MENU
}
pub fn focused(id: i32) {
    if among_others(id)
        && let Some(w) = state(|s| s.window.clone())
    {
        for id in ARROWS {
            w.set_accelerator(id, id - ARROWS.start + END, 0, 0, 0, 1);
        }
    }
}
pub fn blurred(id: i32) {
    if among_others(id)
        && let Some(w) = state(|s| s.window.clone())
    {
        ARROWS.for_each(|id| w.remove_accelerator(id));
    }
}
pub fn arrow(w: &Window, command: i32) {
    let key = command - ARROWS.start + END;
    if let Some(id) = w.focused_view().map(|v| v.id()) {
        match current(w) {
            Some(Area::Tabs) => tabbar::arrow(w, id, key),
            Some(Area::List) => browse::arrow(id, key),
            _ => false,
        };
    }
}

/// A key that the focused view did not use.
pub fn pressed(w: &Window, event: &KeyboardInputEvent) -> bool {
    if event.type_ != KeyEventType::RAWKEYDOWN && event.type_ != KeyEventType::KEYDOWN
        || event.modifiers & CTRL_OR_ALT != 0
    {
        return false;
    }
    let (Some(area), Some(id)) = (current(w), w.focused_view().map(|v| v.id())) else {
        return false;
    };
    let key = event.windows_key_code;
    match (area, key) {
        (Area::Page(_), _) => false,
        (_, 27) => {
            if let Some(view) = ui::viewport() {
                view.request_focus();
            }
            true
        }
        // Delete closes the tab. The focus goes to the next one.
        (Area::Tabs, 46) if id >= TAB_BASE => {
            ui::post(ui::Cmd::Button(id - id % 4 + 1));
            true
        }
        // From the field into the rows.
        (Area::List, 40) => browse::arrow(id, key),
        _ => false,
    }
}
