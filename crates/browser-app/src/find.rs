//! Find in page. The bar belongs to one tab and closes when that tab is left.

use super::{
    glass::{self, Canvas},
    panel, state,
    theme::{self, Fit, Role},
    ui,
};
use browser_core::TabId;
use browser_glass::Icon;
use cef::*;
use std::cell::RefCell;

pub const BAR: i32 = 320;
pub const FIELD: i32 = 321;
const COUNT: i32 = 322;
pub const PREVIOUS: i32 = 323;
pub const NEXT: i32 = 324;
pub const CLOSE: i32 = 325;
const SETTLE_MS: i64 = 200;
const SHIFT: u32 = 1 << 1; // EVENTFLAG_SHIFT_DOWN

#[derive(Default)]
struct Find {
    tab: Option<TabId>,
    /// The text that the page is searched for. Moving on needs the same text.
    text: String,
    /// Counts the searches, so that a newer one cancels a waiting selection.
    turn: u64,
}
thread_local! {
    static FIND: RefCell<Find> = RefCell::default();
}
fn find<T>(f: impl FnOnce(&mut Find) -> T) -> T {
    FIND.with_borrow_mut(f)
}

fn host(tab: TabId) -> Option<BrowserHost> {
    state(|s| s.views.get(&tab).cloned())?.browser()?.host()
}
fn field(w: &Window) -> Option<Textfield> {
    w.view_for_id(FIELD)?.as_textfield()
}
fn result(w: &Window, text: &str) {
    if let Some(b) = ui::label(w, COUNT) {
        b.set_text(Some(&CefString::from(text)));
        b.set_accessible_name(Some(&CefString::from(text)));
        glass::touch();
    }
}

pub fn build(w: &Window) -> Option<()> {
    let count = panel::text_view("", Role::Quiet, Role::Glass, "Segoe UI, 13px")?;
    count.set_id(COUNT);
    let name = "Find in this page";
    let (entry, field) = theme::field(FIELD, &mut FindField::new(), name, 14, 36, Fit::Gap(300))?;
    field.set_placeholder_text(Some(&CefString::from(name)));
    let controls = [
        View::from(&theme::panel(Role::Glass, Fit::Gap(1))?),
        View::from(&entry),
        View::from(&count),
        View::from(&theme::icon(PREVIOUS, "Previous match", 32, 32)?),
        View::from(&theme::icon(NEXT, "Next match", 32, 32)?),
        View::from(&theme::icon(CLOSE, "Close the find bar", 32, 32)?),
    ];
    let around = Insets {
        top: 4,
        left: 12,
        bottom: 8,
        right: 12,
    };
    let row = panel::line(&controls, 0, around, 2)?;
    let bar = glass::cover(&row, Role::Bar, Fit::Bar(44), draw)?;
    bar.set_id(BAR);
    bar.set_visible(0);
    w.add_child_view(Some(&mut View::from(&bar)));
    Some(())
}

fn draw(c: &mut Canvas, w: &Window, _: &Panel) -> Option<()> {
    let (field, close) = (field(w)?, ui::label(w, CLOSE)?);
    let pane = c.around(&field, &close);
    c.pane(pane, None, field.has_focus() == 1);
    let middle = pane.y + pane.h / 2.0;
    c.glyph(Icon::Search, pane.x + 21.0, middle, 16.0, Role::Accent, 1.0);
    c.field(&field);
    c.text(&ui::label(w, COUNT)?);
    c.icon(&ui::label(w, PREVIOUS)?, Icon::Up, 17.0, Role::Text);
    c.icon(&ui::label(w, NEXT)?, Icon::Down, 17.0, Role::Text);
    c.icon(&close, Icon::Close, 15.0, Role::Text);
    Some(())
}
pub fn open(w: &Window) {
    let Some(tab) = state(|s| s.tabs.active) else {
        return;
    };
    find(|f| f.tab = Some(tab));
    if let Some(bar) = w.view_for_id(BAR) {
        bar.set_visible(1);
        glass::draw(w);
    }
    if let Some(field) = field(w) {
        field.request_focus();
        field.select_all(0);
    }
}

/// Returns whether the bar was open.
pub fn close(w: &Window) -> bool {
    let Some(tab) = find(|f| {
        f.text.clear();
        f.tab.take()
    }) else {
        return false;
    };
    if let Some(host) = host(tab) {
        host.stop_finding(1);
    }
    result(w, "");
    if let Some(bar) = w.view_for_id(BAR) {
        bar.set_visible(0);
        glass::draw(w);
    }
    true
}

/// Another tab was selected.
pub fn left(w: &Window) {
    if find(|f| f.tab).is_some_and(|tab| state(|s| s.tabs.active != Some(tab))) {
        close(w);
    }
}

/// Another page arrived, so the next search starts from its beginning.
pub fn committed(tab: TabId) {
    if find(|f| {
        let here = f.tab == Some(tab);
        if here {
            f.text.clear();
        }
        here
    }) && let Some(w) = state(|s| s.window.clone())
    {
        result(&w, "");
    }
}

pub fn step(w: &Window, forward: bool) {
    let Some(tab) = find(|f| f.tab) else {
        return open(w);
    };
    let text = field(w)
        .map(|f| CefString::from(&f.text()).to_string())
        .unwrap_or_default();
    let Some(host) = host(tab) else { return };
    if text.is_empty() {
        find(|f| f.text.clear());
        host.stop_finding(1);
        return result(w, "");
    }
    let (again, turn) = find(|f| {
        f.turn += 1;
        (std::mem::replace(&mut f.text, text.clone()) == text, f.turn)
    });
    if !again {
        // Without this the search goes on from the match for the shorter text.
        host.stop_finding(1);
    }
    host.find(
        Some(&CefString::from(text.as_str())),
        forward.into(),
        0,
        again.into(),
    );
    // A new search only marks the matches. Moving on selects the first, but
    // not while the user is still typing.
    if !again {
        let w = w.clone();
        let select = move || {
            if find(|f| f.turn == turn && !f.text.is_empty()) {
                step(&w, true);
            }
        };
        ui::post_after(ui::Cmd::call(select), SETTLE_MS);
    }
}

wrap_textfield_delegate! {
    struct FindField {}
    impl ViewDelegate {
        fn on_focus(&self, _view: Option<&mut View>) {
            glass::touch();
        }
        fn on_blur(&self, _view: Option<&mut View>) {
            glass::touch();
        }
    }
    impl TextfieldDelegate {
        fn on_after_user_action(&self, field: Option<&mut Textfield>) {
            let Some(field) = field else { return };
            let text = CefString::from(&field.text()).to_string();
            if let Some(w) = field.window()
                && find(|f| f.text != text)
            {
                step(&w, true);
            }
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
                13 if key.modifiers & SHIFT != 0 => ui::post(ui::Cmd::Button(PREVIOUS)),
                13 => ui::post(ui::Cmd::Button(NEXT)),
                27 => ui::post(ui::Cmd::Button(CLOSE)),
                _ => return 0,
            }
            1
        }
    }
}

wrap_find_handler! {
    pub struct Found { id: TabId }
    impl FindHandler {
        fn on_find_result(
            &self,
            _browser: Option<&mut Browser>,
            _identifier: i32,
            count: i32,
            _rect: Option<&Rect>,
            active: i32,
            _last: i32,
        ) {
            if find(|f| f.tab == Some(self.id) && !f.text.is_empty())
                && let Some(w) = state(|s| s.window.clone())
            {
                result(&w, &if count == 0 {
                    "Not found".into()
                } else if active == 0 {
                    format!("{count} found")
                } else {
                    format!("{active} of {count}")
                });
                w.layout();
            }
        }
    }
}
