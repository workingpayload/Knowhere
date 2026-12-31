//! Suggestions under the address field. They only come from the history and the
//! bookmarks on this computer; nothing typed is sent anywhere before Enter.

use super::{
    engine, library, state,
    theme::{self, Fit, Role},
    ui,
};
use browser_core::Action;
use browser_storage::Visit;
use cef::*;
use std::cell::RefCell;

/// The buttons use this ID and those after it.
pub const FIRST: i32 = 200;
pub const COUNT: usize = 6;
const ROW: i32 = 32;

#[derive(Default)]
struct List {
    overlay: Option<OverlayController>,
    rows: Vec<LabelButton>,
    urls: Vec<String>,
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
    let (panel, _) = theme::stack(Role::Raised, Fit::Content)?;
    let mut rows = Vec::new();
    for id in (FIRST..).take(COUNT) {
        let b = theme::button("", Role::Text, Role::Raised)?;
        b.set_id(id);
        b.set_font_list(Some(&CefString::from("Segoe UI, 14px")));
        // The address field keeps the focus.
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
    let overlay = w.add_overlay_view(Some(&mut View::from(&panel)), DockingMode::CUSTOM, 0)?;
    overlay.set_visible(0);
    list(|l| {
        l.overlay = Some(overlay);
        l.rows = rows;
    });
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
        l.urls = found.iter().map(|v| v.url.clone()).collect();
        Some((l.overlay.clone()?, l.rows.clone()))
    }) else {
        return;
    };
    if found.is_empty() {
        return overlay.set_visible(0);
    }
    for (at, row) in rows.iter().enumerate() {
        row.set_visible(i32::from(at < found.len()));
        let Some(visit) = found.get(at) else { continue };
        let address = browser_core::label(&visit.url, 200);
        let mark = if visit.bookmarked { "\u{2605} " } else { "" };
        let text = if visit.title.is_empty() {
            format!("{mark}{address}")
        } else {
            format!(
                "{mark}{}  \u{2014}  {address}",
                browser_core::label(&visit.title, 60)
            )
        };
        row.set_text(Some(&CefString::from(text.as_str())));
        row.set_accessible_name(Some(&CefString::from(
            format!("Suggestion {} of {}: {text}", at + 1, found.len()).as_str(),
        )));
    }
    if let Some(field) = ui::address(&w) {
        let (r, client) = (field.bounds_in_screen(), w.client_area_bounds_in_screen());
        overlay.set_bounds(Some(&Rect {
            x: r.x - client.x,
            y: r.y - client.y + r.height + 2,
            width: r.width,
            height: ROW * found.len() as i32,
        }));
    }
    paint();
    overlay.set_visible(1);
}

pub fn paint() {
    let (rows, chosen) = list(|l| (l.rows.clone(), l.chosen));
    for (at, row) in rows.iter().enumerate() {
        row.set_background_color(theme::color(if chosen == Some(at) {
            Role::Chosen
        } else {
            Role::Raised
        }));
    }
}

/// Also ignores what the worker has not answered yet.
pub fn close() -> bool {
    let overlay = list(|l| {
        l.serial += 1;
        l.urls.clear();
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
        let last = l.urls.len().checked_sub(1)?;
        l.chosen = match (l.chosen, down) {
            (None, true) => Some(0),
            (None, false) => Some(last),
            (Some(at), true) if at < last => Some(at + 1),
            (Some(at), false) if at > 0 => Some(at - 1),
            _ => None,
        };
        Some(match l.chosen {
            Some(at) => l.urls[at].clone(),
            None => l.typed.clone(),
        })
    }) else {
        return false;
    };
    field.set_text(Some(&CefString::from(text.as_str())));
    paint();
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
    if let Some(url) = list(|l| l.urls.get(at).cloned()) {
        close();
        engine::dispatch(w, Action::Submit(&url));
    }
}
