//! The bar with the address and the buttons for the page.

use super::{
    commands::*,
    downloads, engine,
    glass::{self, Canvas, lift},
    shield, state, suggest,
    theme::{self, Fit, Role},
    ui::{self, label, later, refresh, say},
};
use browser_core::{Action, TabId};
use browser_glass::{Area, Icon};
use cef::*;
use std::cell::Cell;

const HIGH: i32 = 34;

/// What the pictures show besides the states of the buttons.
#[derive(Clone, Copy)]
struct Look {
    status: (Icon, Role),
    shield: (Icon, Role),
    starred: bool,
    tab: TabId,
    loading: bool,
    /// How much of the page has arrived.
    progress: f32,
}

thread_local! {
    static LOOK: Cell<Look> = const {
        Cell::new(Look {
            status: (Icon::Home, Role::Accent),
            shield: (Icon::Shield, Role::Accent),
            starred: false,
            tab: 0,
            loading: false,
            progress: 0.0,
        })
    };
}

fn look(change: impl FnOnce(&mut Look)) {
    let mut look = LOOK.get();
    change(&mut look);
    LOOK.set(look);
    glass::touch();
}

pub fn build(w: &Window) -> Option<()> {
    let around = Insets {
        top: 6,
        left: 10,
        bottom: 8,
        right: 10,
    };
    let (row, layout) = theme::row(around, 0)?;
    let add = |view: View| row.add_child_view(Some(&mut view.clone()));
    let gap = || theme::panel(Role::Glass, Fit::Gap(12)).map(|p| View::from(&p));
    for (id, name) in [
        (BACK, "Back"),
        (FORWARD, "Forward"),
        (RELOAD, "Reload"),
        (HOME, "Home"),
    ] {
        add(View::from(&theme::icon(id, name, HIGH, HIGH)?));
    }
    add(gap()?);

    let status = theme::button("Offline", Role::Accent, Role::Glass)?;
    status.set_id(STATUS);
    status.set_tooltip_text(Some(&CefString::from("Connection status")));
    status.set_focusable(0);
    status.set_minimum_size(Some(&Size {
        width: 100,
        height: HIGH,
    }));
    let (entry, field) = theme::field(
        ADDRESS,
        &mut AddressBar::new(),
        "Address and search",
        15,
        10,
        Fit::Gap(1),
    )?;
    field.set_placeholder_text(Some(&CefString::from("Search or enter a web address")));
    add(View::from(&status));
    add(View::from(&entry));
    layout.set_flex_for_view(Some(&mut View::from(&entry)), 1);
    add(View::from(&theme::icon(
        STAR,
        "Bookmark this page",
        HIGH,
        HIGH,
    )?));
    add(gap()?);

    let shield = theme::icon(SHIELD, "Shield", HIGH, HIGH)?;
    add(View::from(&shield));
    add(gap()?);
    let more = theme::icon(MORE, "Menu", HIGH, HIGH)?;
    add(View::from(&more));
    for (b, left) in [(status, 28), (shield, 32), (more, 30)] {
        b.set_horizontal_alignment(HorizontalAlignment::LEFT);
        b.set_font_list(Some(&CefString::from("Segoe UI Semibold, 13px")));
        b.set_insets(Some(&Insets {
            top: 0,
            left,
            bottom: 0,
            right: 0,
        }));
    }
    let bar = glass::cover(&row, Role::Bar, Fit::Bar(48), draw)?;
    bar.set_id(TOOLBAR);
    w.add_child_view(Some(&mut View::from(&bar)));
    show_running(w);
    Some(())
}

/// Four panes: the way through the pages, the address, the shield, the menu.
fn draw(c: &mut Canvas, w: &Window, _: &Panel) -> Option<()> {
    let look = LOOK.get();
    let nav = c.around(&label(w, BACK)?, &label(w, HOME)?);
    c.pane(nav, None, false);
    let reload = if look.loading {
        Icon::Close
    } else {
        Icon::Reload
    };
    for (id, icon) in [
        (BACK, Icon::Back),
        (FORWARD, Icon::Forward),
        (RELOAD, reload),
        (HOME, Icon::Home),
    ] {
        c.icon(&label(w, id)?, icon, 19.0, Role::Text);
    }

    let (status, field, star) = (label(w, STATUS)?, ui::address(w)?, label(w, STAR)?);
    let pill = c.around(&status, &star);
    let middle = pill.y + pill.h / 2.0;
    c.pane(pill, None, field.has_focus() == 1);
    let (icon, role) = look.status;
    c.glyph(icon, pill.x + 20.0, middle, 16.0, role, 1.0);
    let (icon, role) = if look.starred {
        (Icon::Starred, Role::Warning)
    } else {
        (Icon::Star, Role::Quiet)
    };
    c.icon(&star, icon, 18.0, role);
    if look.loading {
        let width = (pill.w - 38.0) * look.progress;
        let line = Area::new(pill.x + 19.0, pill.y + pill.h - 3.5, width, 2.0);
        c.flat(line, 1.0, theme::rgb(Role::Accent), 0.9);
    }
    c.text(&status);
    c.field(&field);

    let b = label(w, SHIELD)?;
    let pane = c.around(&b, &b);
    let (icon, role) = look.shield;
    let cover = if c.dark { 0.28 } else { 0.22 } + 0.15 * lift(&b);
    c.pane(pane, Some((theme::rgb(role), cover)), b.has_focus() == 1);
    c.glyph(icon, pane.x + 20.0, middle, 18.0, role, 1.0);
    c.text(&b);

    let b = label(w, MORE)?;
    let pane = c.around(&b, &b);
    c.pane(pane, None, false);
    if downloads::running() == 0 {
        c.icon(&b, Icon::Menu, 19.0, Role::Text);
    } else {
        c.answer(&b, c.area(&b));
        c.glyph(
            Icon::Download,
            pane.x + 19.0,
            middle,
            17.0,
            Role::Accent,
            1.0,
        );
        c.text(&b);
    }
    Some(())
}

/// The connection, or why an entry led nowhere.
pub fn show_status(w: &Window, text: &str, color: Role, icon: Icon) {
    if let Some(b) = label(w, STATUS) {
        b.set_text(Some(&CefString::from(text)));
        b.set_enabled_text_colors(theme::color(color));
        look(|l| l.status = (icon, color));
    }
}

pub fn show_page(w: &Window, tab: TabId, back: bool, forward: bool, loading: bool) {
    for (id, on) in [(BACK, back), (FORWARD, forward)] {
        if let Some(b) = label(w, id) {
            b.set_enabled(on.into());
        }
    }
    if let Some(b) = label(w, RELOAD) {
        say(&b, "", if loading { "Stop" } else { "Reload" });
    }
    look(|l| {
        if l.tab != tab || !loading {
            l.progress = 0.0;
        }
        (l.tab, l.loading) = (tab, loading);
    });
}

pub fn show_progress(tab: TabId, share: f32) {
    if LOOK.get().tab == tab {
        look(|l| l.progress = share.clamp(0.0, 1.0));
    }
}

pub fn show_star(w: &Window, enabled: bool, on: bool) {
    let Some(b) = label(w, STAR) else { return };
    b.set_enabled(enabled.into());
    say(
        &b,
        "",
        if on {
            "Remove this bookmark"
        } else {
            "Bookmark this page"
        },
    );
    look(|l| l.starred = on);
}

/// The menu button counts the downloads that are not finished.
pub fn show_running(w: &Window) {
    let Some(b) = label(w, MORE) else { return };
    let (text, name) = match downloads::running() {
        0 => (String::new(), "Menu".into()),
        n => (n.to_string(), format!("Menu, downloads not finished: {n}")),
    };
    theme::fix(&b, if text.is_empty() { HIGH } else { 56 }, HIGH);
    say(&b, &text, &name);
    glass::touch();
}

pub fn show_shield() {
    let Some(w) = state(|s| s.window.clone()) else {
        return;
    };
    let (Some(b), Some((problem, on, count))) =
        (label(&w, SHIELD), active(|t| t.id).map(shield::summary))
    else {
        return;
    };
    let number = if count > 999 {
        "999+".into()
    } else {
        count.to_string()
    };
    let (text, name, shown) = if let Some(problem) = problem {
        (number, problem.into(), (Icon::Warning, Role::Warning))
    } else if on {
        (
            number,
            format!("Shield on, {count} requests blocked on this page"),
            (Icon::Shield, Role::Accent),
        )
    } else {
        (
            "Off".into(),
            "Shield off".into(),
            (Icon::ShieldOff, Role::Neutral),
        )
    };
    // Counting must not push the address around all the time.
    theme::fix(&b, if text.len() > 2 { 72 } else { 58 }, HIGH);
    say(&b, &text, &name);
    look(|l| l.shield = shown);
}

/// The end of an address can look like the address of another site.
pub fn show_start(field: &Textfield) {
    field.select_range(Some(&Range { from: 0, to: 0 }));
}
wrap_textfield_delegate! {
    struct AddressBar {}
    impl ViewDelegate {
        fn on_focus(&self, _view: Option<&mut View>) {
            glass::touch();
        }
        fn on_blur(&self, _view: Option<&mut View>) {
            glass::touch();
            later(|| {
                if let Some(field) = state(|s| s.window.clone()).and_then(|w| ui::address(&w))
                    && field.has_focus() == 0
                {
                    show_start(&field);
                }
                suggest::close();
            });
        }
    }
    impl TextfieldDelegate {
        fn on_after_user_action(&self, field: Option<&mut Textfield>) {
            let Some(field) = field else { return };
            let text = CefString::from(&field.text()).to_string();
            if let Some(w) = field.window() {
                refresh(&w, false);
            }
            // Moving the cursor or selecting is not typing.
            if active(|t| t.page.address != text) == Some(true) {
                suggest::typed(&text);
            } else {
                suggest::close();
            }
        }
        fn on_keyboard_event(
            &self,
            field: Option<&mut Textfield>,
            event: Option<&KeyboardInputEvent>,
        ) -> i32 {
            let (Some(field), Some(key)) = (field, event) else {
                return 0;
            };
            let Some(w) = field.window() else { return 0 };
            if key.type_ != KeyEventType::RAWKEYDOWN && key.type_ != KeyEventType::KEYDOWN {
                return 0;
            }
            match key.windows_key_code {
                13 => {
                    suggest::close();
                    engine::dispatch(
                        &w,
                        Action::Submit(&CefString::from(&field.text()).to_string()),
                    );
                }
                code @ (38 | 40) => {
                    if !suggest::step(field, code == 40) {
                        return 0;
                    }
                    refresh(&w, false);
                }
                27 if suggest::cancel(field) => refresh(&w, false),
                27 => {
                    refresh(&w, true);
                    if let Some(view) = ui::viewport() {
                        view.request_focus();
                    }
                }
                _ => return 0,
            }
            1
        }
    }
}
