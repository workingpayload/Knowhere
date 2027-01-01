//! The command palette: a field that finds commands and open tabs. The same
//! field also asks for the name of a group.

use super::{
    checkpoint, commands,
    glass::{self, Canvas},
    panel::Pair,
    state, tabbar,
    theme::{self, Fit, Role},
    ui,
};
use browser_core::{GroupId, TabId, label, rank};
use browser_glass::Icon;
use cef::*;
use std::cell::RefCell;

/// The rows use this ID and those after it.
pub const FIRST: i32 = 210;
pub const COUNT: usize = 8;
const FIELD: i32 = 218;
/// The place of the card, the space inside its edge, and its field.
const TOP: i32 = 46;
const INSIDE: i32 = 10;
const ENTRY: i32 = 40;
const GAP: i32 = 8;

#[derive(Clone, Copy)]
enum What {
    Command(i32),
    Tab(TabId),
    Split(TabId),
}

#[derive(Clone)]
struct Entry {
    what: What,
    text: String,
    keys: String,
}

impl Entry {
    fn name(&self) -> String {
        if self.keys.is_empty() {
            self.text.clone()
        } else {
            format!("{}   ({})", self.text, self.keys)
        }
    }
}

#[derive(Default)]
struct Palette {
    overlay: Option<OverlayController>,
    open: bool,
    field: Option<Textfield>,
    rows: Vec<Pair>,
    found: Vec<Entry>,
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
    let (entry, field) = theme::field(FIELD, &mut Query::new(), "", 15, 40, Fit::Bar(ENTRY))?;
    let gap = theme::panel(Role::Glass, Fit::Bar(GAP))?;
    let rows: Option<Vec<_>> = (FIRST..)
        .take(COUNT)
        .map(|id| Pair::new(id, 0, 14))
        .collect();
    let rows = rows?;
    let mut views = vec![View::from(&entry), View::from(&gap)];
    views.extend(rows.iter().map(|row| View::from(&row.line)));
    let overlay = glass::float(w, &views, INSIDE, true, draw)?;
    palette(|p| {
        p.overlay = Some(overlay);
        p.field = Some(field);
        p.rows = rows;
    });
    Some(())
}

fn draw(c: &mut Canvas, _: &Window, _: &Panel) -> Option<()> {
    let (field, rows, chosen) = palette(|p| {
        let chosen = p
            .chosen
            .checked_sub(p.first)
            .filter(|_| !p.found.is_empty());
        let field = p.field.clone().filter(|_| p.open)?;
        Some((field, p.rows.clone(), chosen))
    })?;
    c.afloat(20.0);
    c.entry(&field, Icon::Search);
    for (at, row) in rows.iter().enumerate() {
        row.draw(c, chosen == Some(at));
    }
    Some(())
}

/// As many rows as the window has space for.
fn space() -> usize {
    let around = TOP + 2 * INSIDE + ENTRY + GAP + glass::AFLOAT.bottom;
    let rows = (ui::client().height - around) / Pair::HEIGHT;
    rows.clamp(1, COUNT as i32) as usize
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
        p.open = true;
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
    if let Some(w) = state(|s| s.window.clone()) {
        glass::draw(&w);
    }
    overlay.set_visible(1);
    field.request_focus();
    field.select_all(0);
}

/// Returns whether it was open.
pub fn close() -> bool {
    let overlay = palette(|p| {
        p.found.clear();
        p.open = false;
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
                let entry = Entry {
                    what: What::Command(id),
                    text: name,
                    keys: commands::keys(id).unwrap_or_default(),
                };
                found.push((rank, entry));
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
                    let keys = String::new();
                    found.push((rank, Entry { what, text, keys }));
                }
            }
        }
        // Entries of the same rank stay in their order.
        found.sort_by_key(|f| f.0);
    }
    palette(|p| {
        p.found = found.into_iter().map(|f| f.1).collect();
        p.chosen = 0;
        p.first = 0;
    });
    paint();
    place();
    glass::touch();
}

fn place() {
    let most = space();
    let Some((overlay, rows)) = palette(|p| {
        let rows = match (p.naming.is_some(), p.found.len()) {
            (true, _) => 0,
            // One row says that nothing was found.
            (false, n) => n.clamp(1, most) as i32,
        };
        Some((p.overlay.clone()?, rows))
    }) else {
        return;
    };
    let client = ui::client();
    let width = (client.width - 2 * glass::AFLOAT.left).min(560);
    let list = if rows > 0 {
        GAP + rows * Pair::HEIGHT
    } else {
        0
    };
    glass::place(
        &overlay,
        &Rect {
            x: (client.width - width) / 2,
            y: TOP,
            width,
            height: 2 * INSIDE + ENTRY + list,
        },
    );
}

fn paint() {
    let most = space();
    let (rows, found, at, total, naming, field) = palette(|p| {
        let shown = p.found.iter().skip(p.first).take(most);
        (
            p.rows.clone(),
            shown.cloned().collect::<Vec<_>>(),
            p.chosen - p.first,
            p.found.len(),
            p.naming.is_some(),
            p.field.clone(),
        )
    });
    for (at, row) in rows.iter().enumerate() {
        match found.get(at) {
            Some(entry) => row.show(&entry.text, &entry.keys, &entry.name()),
            None if at == 0 && !naming => row.show("Nothing found", "", "Nothing found"),
            None => row.show("", "", ""),
        }
    }
    // The focus stays in the field, so its name tells what Enter would do.
    if let Some(field) = field.filter(|_| !naming) {
        let name = match found.get(at) {
            Some(entry) => format!(
                "Search commands and open tabs. {} of {total}: {}",
                palette(|p| p.chosen) + 1,
                entry.name()
            ),
            None => "Search commands and open tabs. Nothing found".into(),
        };
        field.set_accessible_name(Some(&CefString::from(name.as_str())));
    }
}
fn step(delta: isize) {
    let most = space();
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
        p.first = p.first.clamp((p.chosen + 1).saturating_sub(most), p.chosen);
    });
    paint();
    glass::touch();
}

/// Use a row on the screen.
pub fn pick(w: &Window, row: usize) {
    use_entry(w, palette(|p| p.first) + row);
}

fn use_entry(w: &Window, at: usize) {
    let Some(what) = palette(|p| p.found.get(at).map(|f| f.what)) else {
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
        fn on_focus(&self, _view: Option<&mut View>) {
            glass::touch();
        }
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
                33 => step(-(space() as isize)),
                34 => step(space() as isize),
                _ => return 0,
            }
            1
        }
    }
}
