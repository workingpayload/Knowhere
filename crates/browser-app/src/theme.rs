//! Light and dark colors. Views name the role of a color. CEF resets colors when
//! the theme changes, so their delegates set them again.

use super::{browse, commands::THEMES, keys, library, state, tabbar, ui};
use browser_storage::Theme;
use cef::*;
use std::cell::Cell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    // Backgrounds.
    Strip,
    Bar,
    Raised,
    Chosen,
    Notice,
    // Texts.
    Text,
    Quiet,
    Disabled,
    Accent,
    Private,
    Warning,
    Error,
    Neutral,
    Busy,
}

const DARK: [u32; 14] = [
    0xff101720, 0xff18212c, 0xff223040, 0xff33506a, 0xff3a3220, 0xffedf4fa, 0xffa3b2c0, 0xff687686,
    0xff77e5cf, 0xffd3b5ff, 0xffffc08b, 0xffffa393, 0xffb6c7d5, 0xffbadbfa,
];
const LIGHT: [u32; 14] = [
    0xffdde5ec, 0xfff8fafc, 0xffffffff, 0xffc5def3, 0xfffff0c2, 0xff16212b, 0xff43525f, 0xff83909b,
    0xff005f52, 0xff5f34ab, 0xff7d3c00, 0xffa8201a, 0xff43525f, 0xff14528a,
];
/// In the order of `browser_core::GROUP_COLORS`, dark then light.
const GROUPS: [[u32; 6]; 2] = [
    [
        0xff244f86, 0xff7c3038, 0xff6b4c12, 0xff27603a, 0xff583a86, 0xff155b63,
    ],
    [
        0xffb5d3f5, 0xfff7c3c5, 0xfff6d996, 0xffb9e3c3, 0xffdac8f5, 0xffafe2e6,
    ],
];

thread_local! {
    static IS_DARK: Cell<bool> = const { Cell::new(true) };
}

pub fn color(role: Role) -> u32 {
    let palette = if IS_DARK.get() { &DARK } else { &LIGHT };
    palette[role as usize]
}

pub fn group(index: u8) -> u32 {
    GROUPS[usize::from(!IS_DARK.get())][usize::from(index) % 6]
}

/// Halfway from one color to another.
pub fn mix(a: u32, b: u32) -> u32 {
    let part = |shift: u32| (((a >> shift) & 0xff) + ((b >> shift) & 0xff)) / 2;
    0xff00_0000 | part(16) << 16 | part(8) << 8 | part(0)
}

/// Decide between the palettes. Call before the views learn about a change.
pub fn update(w: &Window) {
    let dark = match state(|s| s.prefs.theme) {
        Theme::Light => false,
        Theme::Dark => true,
        Theme::System => {
            let c = w.theme_color(sys::cef_color_id_t::CEF_ColorPrimaryBackground as i32);
            ((c >> 16) & 0xff) + ((c >> 8) & 0xff) + (c & 0xff) < 3 * 128
        }
    };
    IS_DARK.set(dark);
}

/// Pages learn the theme from their context, as do menus and text fields.
pub fn apply(context: &RequestContext) {
    let variant = match state(|s| s.prefs.theme) {
        Theme::System => ColorVariant::SYSTEM,
        Theme::Light => ColorVariant::LIGHT,
        Theme::Dark => ColorVariant::DARK,
    };
    context.set_chrome_color_scheme(variant, 0);
}

pub fn choose(w: &Window, at: usize) {
    let Some((theme, _)) = THEMES.get(at) else {
        return;
    };
    let contexts = state(|s| {
        s.prefs.theme = *theme;
        [s.regular.clone(), s.private.clone()]
    });
    contexts.iter().flatten().for_each(apply);
    library::save_preferences();
    update(w);
    w.theme_changed();
    ui::post(ui::Cmd::Themed);
}

pub fn paint(b: &LabelButton, text: Role, back: Role) {
    b.set_enabled_text_colors(color(text));
    b.set_text_color(ButtonState::DISABLED, color(Role::Disabled));
    b.set_background_color(color(back));
}

wrap_button_delegate! {
    struct Controls { text: Role, back: Role }
    impl ViewDelegate {
        fn on_theme_changed(&self, view: Option<&mut View>) {
            if let Some(b) = view.and_then(|v| v.as_button()).and_then(|b| b.as_label_button()) {
                paint(&b, self.text, self.back);
            }
        }
        fn on_focus(&self, view: Option<&mut View>) {
            if let Some(view) = view {
                keys::focused(view.id());
            }
        }
        fn on_blur(&self, view: Option<&mut View>) {
            if let Some(view) = view {
                keys::blurred(view.id());
            }
        }
    }
    impl ButtonDelegate {
        fn on_button_pressed(&self, button: Option<&mut Button>) {
            if let Some(b) = button {
                ui::post(ui::Cmd::Button(b.id()));
            }
        }
    }
}

pub fn button(text: &str, color: Role, back: Role) -> Option<LabelButton> {
    let text = CefString::from(text);
    let b = label_button_create(Some(&mut Controls::new(color, back)), Some(&text))?;
    paint(&b, color, back);
    Some(b)
}

/// How a panel measures itself.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    Content,
    /// The lists at the bottom of the window.
    Bottom,
    /// Pages share the space evenly, whatever they contain.
    Cell,
    Column,
}

wrap_panel_delegate! {
    struct Surface { back: Role, fit: Fit }
    impl ViewDelegate {
        fn on_theme_changed(&self, view: Option<&mut View>) {
            if let Some(view) = view {
                view.set_background_color(color(self.back));
            }
        }
        fn preferred_size(&self, _view: Option<&mut View>) -> Size {
            match self.fit {
                Fit::Content => Size::default(),
                Fit::Cell => Size { width: 1, height: 1 },
                Fit::Bottom => Size {
                    width: 1,
                    height: (ui::client().height * 42 / 100).clamp(140, 320),
                },
                Fit::Column => Size { width: ui::column_width(), height: 1 },
            }
        }
    }
    impl PanelDelegate {}
}

wrap_view_delegate! {
    struct Backdrop { back: Role }
    impl ViewDelegate {
        fn on_theme_changed(&self, view: Option<&mut View>) {
            if let Some(view) = view {
                view.set_background_color(color(self.back));
            }
        }
        // The content does not follow by itself.
        fn on_layout_changed(&self, _view: Option<&mut View>, _bounds: Option<&Rect>) {
            ui::later(|| {
                if let Some(w) = state(|s| s.window.clone()) {
                    tabbar::size_column(&w);
                    browse::resized(&w);
                }
            });
        }
    }
}

pub fn panel(back: Role, fit: Fit) -> Option<Panel> {
    let panel = panel_create(Some(&mut Surface::new(back, fit)))?;
    panel.set_background_color(color(back));
    Some(panel)
}

/// Children one below the other, as wide as the panel.
pub fn stack(back: Role, fit: Fit) -> Option<(Panel, BoxLayout)> {
    let panel = panel(back, fit)?;
    let layout = panel.set_to_box_layout(Some(&BoxLayoutSettings {
        horizontal: 0,
        cross_axis_alignment: AxisAlignment::STRETCH,
        ..Default::default()
    }))?;
    Some((panel, layout))
}

/// Cover at least the visible part, so that the background has our color.
pub fn size_list(list: &Panel, width: i32, height: i32) {
    let mut scroll = list.parent_view();
    while let Some(v) = scroll.take_if(|v| v.as_scroll_view().is_none()) {
        scroll = v.parent_view();
    }
    let space = scroll.as_ref().map(|v| v.size()).unwrap_or_default();
    // A list that is too wide has a scrollbar below it.
    let room = space.height - if width > space.width { 18 } else { 0 };
    let scrollbar = if height > room { 18 } else { 0 };
    let (before, width, height) = (list.size(), width - scrollbar, height.max(room));
    list.set_size(Some(&Size { width, height }));
    list.layout();
    // The scrollbars would keep the size of the content before.
    if (before.width, before.height) != (width, height)
        && let Some(scroll) = scroll
    {
        scroll.invalidate_layout();
        if let Some(w) = scroll.window() {
            w.layout();
        }
    }
}

/// A list that scrolls. Its size has to be set, as the scroll view does not.
pub fn scrolling(back: Role, id: i32) -> Option<ScrollView> {
    let scroll = scroll_view_create(Some(&mut Backdrop::new(back)))?;
    scroll.set_background_color(color(back));
    let (list, _) = stack(back, Fit::Content)?;
    list.set_id(id);
    scroll.set_content_view(Some(&mut View::from(&list)));
    Some(scroll)
}
