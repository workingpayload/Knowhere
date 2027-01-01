//! Suggestions under the address field. They only come from the history and the
//! bookmarks on this computer; nothing typed is sent anywhere before Enter.

use super::{
    commands::{STAR, STATUS},
    engine,
    glass::{self, Canvas},
    library,
    panel::Pair,
    state,
    theme::Role,
    ui,
};
use browser_core::Action;
use browser_glass::Icon;
use browser_storage::Visit;
use cef::*;
use std::cell::RefCell;

/// The buttons use this ID and those after it.
pub const FIRST: i32 = 200;
pub const COUNT: usize = 6;
/// Between the edge of the card and its rows.
const INSIDE: i32 = 8;

#[derive(Default)]
struct List {
    overlay: Option<OverlayController>,
    rows: Vec<Pair>,
    /// The addresses, and whether they are bookmarks.
    found: Vec<(String, bool)>,
    /// What the user typed before choosing with the arrow keys.
    typed: String,
    chosen: Option<usize>,
    /// Answers to earlier keys are ignored.
    serial: u64,
}
thread_local! {
    static LIST: RefCell<List> = RefCell::default();
}
fn list<T>(f: impl FnOnce(&mut List) -> T) -> T {
    LIST.with_borrow_mut(f)
}

pub fn build(w: &Window) -> Option<()> {
    // The address takes the space that the title leaves.
    let rows: Option<Vec<_>> = (FIRST..)
        .take(COUNT)
        .map(|id| Pair::new(id, 1, 38))
        .collect();
    let rows = rows?;
    let views: Vec<_> = rows.iter().map(|row| View::from(&row.line)).collect();
    let overlay = glass::float(w, &views, INSIDE, false, draw)?;
    list(|l| {
        l.overlay = Some(overlay);
        l.rows = rows;
    });
    Some(())
}

fn draw(c: &mut Canvas, _: &Window, _: &Panel) -> Option<()> {
    let (rows, found, chosen) = list(|l| (l.rows.clone(), l.found.clone(), l.chosen));
    if found.is_empty() {
        return None;
    }
    c.afloat(18.0);
    for (at, (row, (_, bookmarked))) in rows.iter().zip(found).enumerate() {
        let Some(area) = row.draw(c, chosen == Some(at)) else {
            continue;
        };
        let (icon, role) = if bookmarked {
            (Icon::Starred, Role::Warning)
        } else {
            (Icon::Globe, Role::Quiet)
        };
        let (x, y) = (area.x + 20.0, area.y + area.h / 2.0);
        c.glyph(icon, x, y, 16.0, role, 1.0);
    }
    Some(())
}
/// Release the views before their window goes away.
pub fn end() {
    drop(list(std::mem::take));
}

pub fn typed(text: &str) {
    let text: String = text.trim().chars().take(200).collect();
    if text.is_empty() {
        close();
        return;
    }
    let serial = list(|l| {
        l.serial += 1;
        l.typed = text.clone();
        l.serial
    });
    library::run(move |library| {
        let found = library.suggest(&text, COUNT);
        ui::later(move || show(serial, found));
    });
}

fn show(serial: u64, found: Vec<Visit>) {
    let Some(w) = state(|s| s.window.clone()) else {
        return;
    };
    let Some((overlay, rows)) = list(|l| {
        if l.serial != serial {
            return None;
        }
        l.chosen = None;
        l.found = found
            .iter()
            .map(|v| (v.url.clone(), v.bookmarked))
            .collect();
        Some((l.overlay.clone()?, l.rows.clone()))
    }) else {
        return;
    };
    if found.is_empty() {
        return overlay.set_visible(0);
    }
    let (Some(from), Some(to)) = (ui::label(&w, STATUS), ui::label(&w, STAR)) else {
        return;
    };
    let (from, to) = (from.bounds_in_screen(), to.bounds_in_screen());
    let client = w.client_area_bounds_in_screen();
    // As wide as the pane with the address, which is a bit larger than its views.
    let card = Rect {
        x: from.x - client.x - 2,
        y: from.y - client.y + from.height + 8,
        width: to.x + to.width - from.x + 4,
        height: 2 * INSIDE + Pair::HEIGHT * found.len() as i32,
    };
    for (at, row) in rows.iter().enumerate() {
        let Some(visit) = found.get(at) else {
            row.show("", "", "");
            continue;
        };
        let address = browser_core::label(&visit.url, 200);
        let title = browser_core::label(&visit.title, 60);
        let mark = if visit.bookmarked { "\u{2605} " } else { "" };
        let name = |text: &str| format!("Suggestion {} of {}: {mark}{text}", at + 1, found.len());
        let most = if title.is_empty() {
            row.show(&address, "", &name(&address));
            card.width
        } else {
            let both = format!("{title}  \u{2014}  {address}");
            row.show(&title, &address, &name(&both));
            // Where a page is matters more than what it says about itself.
            card.width * 3 / 5
        };
        row.first.set_maximum_size(Some(&Size {
            width: most,
            height: Pair::HEIGHT,
        }));
    }
    glass::place(&overlay, &card);
    glass::draw(&w);
    overlay.set_visible(1);
}
/// Also ignores what the worker has not answered yet.
pub fn close() -> bool {
    let overlay = list(|l| {
        l.serial += 1;
        l.found.clear();
        l.chosen = None;
        l.overlay.clone()
    });
    let Some(overlay) = overlay.filter(|o| o.is_visible() != 0) else {
        return false;
    };
    overlay.set_visible(0);
    true
}

/// The arrow keys put a suggestion into the field, or what was typed.
pub fn step(field: &Textfield, down: bool) -> bool {
    let Some(text) = list(|l| {
        let last = l.found.len().checked_sub(1)?;
        l.chosen = match (l.chosen, down) {
            (None, true) => Some(0),
            (None, false) => Some(last),
            (Some(at), true) if at < last => Some(at + 1),
            (Some(at), false) if at > 0 => Some(at - 1),
            _ => None,
        };
        Some(match l.chosen {
            Some(at) => l.found[at].0.clone(),
            None => l.typed.clone(),
        })
    }) else {
        return false;
    };
    field.set_text(Some(&CefString::from(text.as_str())));
    glass::touch();
    true
}

/// Escape closes the list and returns to what was typed.
pub fn cancel(field: &Textfield) -> bool {
    let typed = list(|l| l.chosen.map(|_| l.typed.clone()));
    let closed = close();
    if let Some(typed) = typed.filter(|_| closed) {
        field.set_text(Some(&CefString::from(typed.as_str())));
    }
    closed
}

pub fn open(w: &Window, at: usize) {
    if let Some((url, _)) = list(|l| l.found.get(at).cloned()) {
        close();
        engine::dispatch(w, Action::Submit(&url));
    }
}
