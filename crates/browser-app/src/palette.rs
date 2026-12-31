//! The command palette: a field that finds commands and open tabs. The same
//! field also asks for the name of a group.

use super::{
    checkpoint, commands, state, tabbar,
    theme::{self, Fit, Role},
    ui,
};
use browser_core::{GroupId, TabId, label, rank};
use cef::*;
use std::cell::RefCell;

/// The rows use this ID and those after it.
pub const FIRST: i32 = 210;
pub const COUNT: usize = 8;
const FIELD: i32 = 218;
const ROW: i32 = 32;
const TOP: i32 = 44;

#[derive(Clone, Copy)]
enum What {
    Command(i32),
    Tab(TabId),
    Split(TabId),
}

#[derive(Default)]
struct Palette {
    overlay: Option<OverlayController>,
    field: Option<Textfield>,
    rows: Vec<LabelButton>,
    found: Vec<(What, String)>,
    chosen: usize,
    /// The first entry on the screen.
    first: usize,
    naming: Option<GroupId>,
}
thread_local! {
    static PALETTE: RefCell<Palette> = RefCell::default();
}
fn palette<T>(f: impl FnOnce(&mut Palette) -> T) -> T {
    PALETTE.with_borrow_mut(f)
}

pub fn build(w: &Window) -> Option<()> {
    let (panel, _) = theme::stack(Role::Raised, Fit::Content)?;
    let field = textfield_create(Some(&mut Query::new()))?;
    field.set_id(FIELD);
    field.set_font_list(Some(&CefString::from("Segoe UI, 15px")));
    panel.add_child_view(Some(&mut View::from(&field)));
    let mut rows = Vec::new();
    for id in (FIRST..).take(COUNT) {
        let b = theme::button("", Role::Text, Role::Raised)?;
        b.set_id(id);
        b.set_font_list(Some(&CefString::from("Segoe UI, 14px")));
        // The field keeps the focus.
        b.set_focusable(0);
        b.set_minimum_size(Some(&Size {
            width: 1,
            height: ROW,
        }));
        b.set_maximum_size(Some(&Size {
            width: 8000,
            height: ROW,
        }));
        panel.add_child_view(Some(&mut View::from(&b)));
        rows.push(b);
    }
    let overlay = w.add_overlay_view(Some(&mut View::from(&panel)), DockingMode::CUSTOM, 1)?;
    overlay.set_visible(0);
    palette(|p| {
        p.overlay = Some(overlay);
        p.field = Some(field);
        p.rows = rows;
    });
    Some(())
}

/// Release the views before their window goes away.
pub fn end() {
    drop(palette(std::mem::take));
}

pub fn toggle() {
    if close() {
        leave();
    } else {
        open(None, "");
    }
}

/// Ask for the name of the group of the selected tab.
pub fn name_group() {
    let group = state(|s| {
        let group = s.tabs.get(s.tabs.active?)?.group?;
        Some((group, s.tabs.get_group(group)?.name.clone()))
    });
    if let Some((group, name)) = group {
        open(Some(group), &name);
    }
}

fn open(naming: Option<GroupId>, text: &str) {
    let Some((overlay, field)) = palette(|p| {
        p.naming = naming;
        p.overlay.clone().zip(p.field.clone())
    }) else {
        return;
    };
    let hint = if naming.is_some() {
        "Name of this group, or nothing for its color"
    } else {
        "Search commands and open tabs"
    };
    field.set_text(Some(&CefString::from(text)));
    field.set_placeholder_text(Some(&CefString::from(hint)));
    field.set_accessible_name(Some(&CefString::from(hint)));
    search();
    overlay.set_visible(1);
    field.request_focus();
    field.select_all(0);
}

/// Returns whether it was open.
pub fn close() -> bool {
    let overlay = palette(|p| {
        p.found.clear();
        p.overlay.clone()
    });
    let Some(overlay) = overlay.filter(|o| o.is_visible() != 0) else {
        return false;
    };
    overlay.set_visible(0);
    true
}

fn leave() {
    if let Some(view) = ui::viewport() {
        view.request_focus();
    }
}

fn search() {
    let Some((field, naming)) = palette(|p| Some((p.field.clone()?, p.naming))) else {
        return;
    };
    let mut found = Vec::new();
    if naming.is_none() {
        let query = CefString::from(&field.text()).to_string();
        let query = query.trim();
        for id in commands::list() {
            let name = commands::name(id);
            if let Some(rank) = rank(&name, query) {
                let text = match commands::keys(id) {
                    Some(keys) => format!("{name}   ({keys})"),
                    None => name,
                };
                found.push((rank, What::Command(id), text));
            }
        }
        let tabs: Vec<_> = state(|s| {
            let others = s.tabs.items.iter().filter(|t| Some(t.id) != s.tabs.active);
            others
                .map(|t| (t.id, label(&tabbar::title(t, &s.start), 70)))
                .collect()
        });
        for (id, title) in tabs {
            let by_title = rank(&title, query);
            for (what, text) in [
                (What::Tab(id), format!("Go to tab: {title}")),
                (What::Split(id), format!("Split screen with: {title}")),
            ] {
                if let Some(rank) = by_title.or_else(|| rank(&text, query)) {
                    found.push((rank, what, text));
                }
            }
        }
        // Entries of the same rank stay in their order.
        found.sort_by_key(|f| f.0);
    }
    palette(|p| {
        p.found = found.into_iter().map(|f| (f.1, f.2)).collect();
        p.chosen = 0;
        p.first = 0;
    });
    place();
    paint();
}

fn place() {
    let Some((overlay, rows)) = palette(|p| {
        let rows = match (p.naming.is_some(), p.found.len()) {
            (true, _) => 0,
            // One row says that nothing was found.
            (false, n) => n.clamp(1, COUNT),
        };
        Some((p.overlay.clone()?, rows as i32))
    }) else {
        return;
    };
    let client = ui::client();
    let width = (client.width - 24).min(620);
    overlay.set_bounds(Some(&Rect {
        x: (client.width - width) / 2,
        y: 40,
        width,
        height: TOP + ROW * rows,
    }));
}

pub fn paint() {
    let (rows, found, chosen, first, naming, field) = palette(|p| {
        let shown = p.found.iter().skip(p.first).take(COUNT);
        let shown: Vec<_> = shown.map(|f| f.1.clone()).collect();
        (
            p.rows.clone(),
            shown,
            p.chosen,
            p.first,
            p.naming.is_some(),
            p.field.clone(),
        )
    });
    let total = palette(|p| p.found.len());
    for (at, row) in rows.iter().enumerate() {
        let text = match found.get(at) {
            Some(text) => text.as_str(),
            None if at == 0 && !naming => "Nothing found",
            None => "",
        };
        row.set_visible(i32::from(!text.is_empty()));
        row.set_text(Some(&CefString::from(text)));
        row.set_accessible_name(Some(&CefString::from(text)));
        let back = if at + first == chosen && total > 0 {
            Role::Chosen
        } else {
            Role::Raised
        };
        theme::paint(row, Role::Text, back);
    }
    // The focus stays in the field, so its name tells what Enter would do.
    if let Some(field) = field.filter(|_| !naming) {
        let name = match found.get(chosen - first) {
            Some(text) => format!(
                "Search commands and open tabs. {} of {total}: {text}",
                chosen + 1
            ),
            None => "Search commands and open tabs. Nothing found".into(),
        };
        field.set_accessible_name(Some(&CefString::from(name.as_str())));
    }
}

fn step(delta: isize) {
    palette(|p| {
        let count = p.found.len() as isize;
        if count == 0 {
            return;
        }
        p.chosen = if delta.abs() == 1 {
            (p.chosen as isize + delta).rem_euclid(count)
        } else {
            (p.chosen as isize + delta).clamp(0, count - 1)
        } as usize;
        p.first = p
            .first
            .clamp((p.chosen + 1).saturating_sub(COUNT), p.chosen);
    });
    paint();
}

/// Use a row on the screen.
pub fn pick(w: &Window, row: usize) {
    use_entry(w, palette(|p| p.first) + row);
}

fn use_entry(w: &Window, at: usize) {
    let Some(what) = palette(|p| p.found.get(at).map(|f| f.0)) else {
        return;
    };
    close();
    // The command may then move the focus elsewhere.
    leave();
    match what {
        What::Command(id) => ui::post(ui::Cmd::Button(id)),
        What::Tab(id) => ui::post(ui::Cmd::Button(commands::TAB_BASE + id * 4)),
        What::Split(id) => ui::split(w, Some(id)),
    }
}

fn enter() {
    let Some(w) = state(|s| s.window.clone()) else {
        return;
    };
    let Some(group) = palette(|p| p.naming) else {
        return use_entry(&w, palette(|p| p.chosen));
    };
    let text = palette(|p| p.field.clone()).map(|f| CefString::from(&f.text()).to_string());
    state(|s| {
        s.tabs
            .change_group(group, |g| g.name = text.unwrap_or_default())
    });
    checkpoint();
    close();
    leave();
    ui::refresh_tabs(&w);
}

wrap_textfield_delegate! {
    struct Query {}
    impl ViewDelegate {
        fn on_blur(&self, _view: Option<&mut View>) {
            ui::later(|| {
                close();
            });
        }
    }
    impl TextfieldDelegate {
        fn on_after_user_action(&self, _field: Option<&mut Textfield>) {
            ui::later(search);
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
                13 => ui::later(enter),
                27 => ui::later(toggle),
                38 => step(-1),
                40 => step(1),
                33 => step(-(COUNT as isize)),
                34 => step(COUNT as isize),
                _ => return 0,
            }
            1
        }
    }
}
