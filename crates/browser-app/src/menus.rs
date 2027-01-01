//! How the menus of the tab strip and the toolbar open and close.
use super::{
    commands::OPENER,
    glass,
    ui::{self, Cmd},
};
use cef::*;
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

thread_local! {
    /// The button whose menu is open.
    static OPEN: Cell<Option<i32>> = const { Cell::new(None) };
    /// The same for the last menu, and when it closed.
    static LAST: Cell<Option<(i32, Instant)>> = const { Cell::new(None) };
    static CLOSED_BY_CLICK: Cell<bool> = const { Cell::new(false) };
}

wrap_menu_model_delegate! {
    struct Entries {}
    impl MenuModelDelegate {
        fn execute_command(&self, _model: Option<&mut MenuModel>, id: i32, _flags: EventFlags) {
            ui::post(Cmd::Button(id));
        }
        fn menu_closed(&self, model: Option<&mut MenuModel>) {
            if model.is_some_and(|m| m.is_sub_menu() == 0) {
                LAST.set(OPEN.take().map(|button| (button, Instant::now())));
                glass::touch();
            }
        }
    }
}

wrap_menu_button_delegate! {
    struct Opener {}
    impl ViewDelegate {}
    impl ButtonDelegate {}
    impl MenuButtonDelegate {}
}

/// Only a menu button can open a menu whose right edge is at a given place. But
/// screen readers cannot press one, so that one is hidden, and the buttons that
/// can be seen are ordinary ones.
pub fn build(w: &Window) -> Option<()> {
    let opener = menu_button_create(Some(&mut Opener::new()), None)?;
    opener.set_id(OPENER);
    opener.set_visible(0);
    w.add_child_view(Some(&mut View::from(&opener)));
    Some(())
}

pub fn model() -> Option<MenuModel> {
    menu_model_create(Some(&mut Entries::new()))
}

/// Below its button, toward the middle of the window.
pub fn open(w: &Window, button: i32, model: &mut MenuModel) -> Option<()> {
    let opener = w.view_for_id(OPENER)?.as_button()?.as_label_button()?;
    let opener = opener.as_menu_button()?;
    let r = w.view_for_id(button)?.bounds_in_screen();
    let all = w.client_area_bounds_in_screen();
    let (x, corner) = if 2 * r.x + r.width < 2 * all.x + all.width {
        (r.x, MenuAnchorPosition::TOPLEFT)
    } else {
        (r.x + r.width, MenuAnchorPosition::TOPRIGHT)
    };
    let y = r.y + r.height;
    w.cancel_menu();
    OPEN.set(Some(button));
    opener.show_menu(Some(model), Some(&Point { x, y }), corner);
    glass::touch();
    Some(())
}

pub fn is_open(button: i32) -> bool {
    OPEN.get() == Some(button)
}

/// The mouse closes a menu when it is pressed outside of it. If this is on its
/// button, the click then goes there too and must not open the menu again.
pub fn pressed(button: i32) {
    let limit = Duration::from_millis(100);
    let last = LAST.take();
    CLOSED_BY_CLICK.set(last.is_some_and(|(id, at)| id == button && at.elapsed() < limit));
}

pub fn closed_by_click() -> bool {
    CLOSED_BY_CLICK.take()
}
