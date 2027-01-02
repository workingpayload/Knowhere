//! Light and dark colors. Views name the role of a color. CEF resets colors when
//! the theme changes, so their delegates set them again.

use super::{browse, commands::THEMES, glass, keys, library, menus, state, system, tabbar, ui};
use browser_glass::Rgb;
use browser_storage::Theme;
use cef::*;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    // Backgrounds.
    /// Whatever is behind it.
    Glass,
    /// Behind the glass, and instead of it if the user wants plain colors.
    Bar,
    /// Lists and menus.
    Raised,
    Chosen,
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

const DARK: [u32; 13] = [
    0, 0xff14141a, 0xff1c1d26, 0xff264446, 0xfff6f5fb, 0xffc3c2ce, 0xff7f7e8a, 0xff4fe0c6,
    0xffd3b5ff, 0xffffc08b, 0xffffa393, 0xffb6c7d5, 0xffbadbfa,
];
const LIGHT: [u32; 13] = [
    0, 0xfff0eff5, 0xfffbfbfe, 0xffc9dedd, 0xff1a1c26, 0xff454a59, 0xff8b8f9c, 0xff00695b,
    0xff5f34ab, 0xff7d3c00, 0xffa8201a, 0xff454a59, 0xff14528a,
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

pub fn dark() -> bool {
    IS_DARK.get()
}

pub fn color(role: Role) -> u32 {
    let palette = if dark() { &DARK } else { &LIGHT };
    palette[role as usize]
}

pub fn rgb(role: Role) -> Rgb {
    Rgb::hex(color(role))
}

pub fn group(index: u8) -> Rgb {
    Rgb::hex(GROUPS[usize::from(!dark())][usize::from(index) % 6])
}

/// Decide between the palettes. Call before the views learn about a change.
pub fn update(w: &Window) {
    let chosen = match state(|s| s.prefs.theme) {
        Theme::Light => Some(false),
        Theme::Dark => Some(true),
        Theme::System => None,
    };
    IS_DARK.set(chosen.unwrap_or_else(|| {
        let c = w.theme_color(sys::cef_color_id_t::CEF_ColorPrimaryBackground as i32);
        ((c >> 16) & 0xff) + ((c >> 8) & 0xff) + (c & 0xff) < 3 * 128
    }));
    system::app_mode(chosen);
}

/// Colors of the parts that Chromium draws. It forgets them with each change of
/// the theme.
pub fn dress(w: &Window) {
    use sys::cef_color_id_t as Id;
    let (text, quiet, off) = (Role::Text, Role::Quiet, Role::Disabled);
    let (accent, raised) = (Role::Accent, Role::Raised);
    // The glass answers to the mouse.
    w.set_theme_color(Id::CEF_ColorTextfieldHover as i32, 0);
    // It shows the focus too. The ring of Chromium cannot be turned off. Its
    // color is the first one, changed until it stands out from the second one.
    // White on nothing does, even if almost nothing of it is left.
    w.set_theme_color(Id::CEF_ColorFocusableBorderFocused as i32, 0x01ff_ffff);
    w.set_theme_color(Id::CEF_ColorWindowBackground as i32, 0);
    for (id, role) in [
        (Id::CEF_ColorMenuBackground, raised),
        (Id::CEF_ColorMenuItemForeground, text),
        (Id::CEF_ColorMenuItemForegroundSecondary, quiet),
        (Id::CEF_ColorMenuItemForegroundDisabled, off),
        (Id::CEF_ColorMenuSeparator, Role::Chosen),
        // The line where a list goes on.
        (Id::CEF_ColorSeparator, Role::Chosen),
        (Id::CEF_ColorTooltipBackground, raised),
        (Id::CEF_ColorTooltipForeground, text),
        (Id::CEF_ColorTextfieldBackground, Role::Glass),
        (Id::CEF_ColorTextfieldForeground, text),
        (Id::CEF_ColorTextfieldForegroundPlaceholder, quiet),
        (Id::CEF_ColorTextfieldSelectionBackground, accent),
        (Id::CEF_ColorTextfieldSelectionForeground, raised),
    ] {
        w.set_theme_color(id as i32, color(role));
    }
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
    dress(w);
    w.theme_changed();
    ui::post(ui::Cmd::Themed);
}

pub fn paint(b: &LabelButton, text: Role, back: Role) {
    b.set_enabled_text_colors(color(text));
    b.set_text_color(ButtonState::DISABLED, color(Role::Disabled));
    // On glass, the picture decides about the color below the text.
    if back != Role::Glass {
        b.set_background_color(color(back));
    }
}

thread_local! {
    /// The colors of texts that changed since their buttons were made, by ID.
    static TEXTS: RefCell<HashMap<i32, Role>> = RefCell::default();
}

/// Another color for the text of a button with an ID. CEF reports a new theme
/// also when only the title bar gets another color, and a button that did not
/// know this one would return to the color that it began with.
pub fn recolor(b: &LabelButton, text: Role) {
    TEXTS.with_borrow_mut(|t| t.insert(b.id(), text));
    b.set_enabled_text_colors(color(text));
}

wrap_button_delegate! {
    struct Controls { text: Role, back: Role }
    impl ViewDelegate {
        fn on_theme_changed(&self, view: Option<&mut View>) {
            if let Some(b) = view.and_then(|v| v.as_button()).and_then(|b| b.as_label_button()) {
                b.set_background_color(color(self.back));
                let text = TEXTS.with_borrow(|t| t.get(&b.id()).copied());
                paint(&b, text.unwrap_or(self.text), self.back);
            }
        }
        fn on_focus(&self, view: Option<&mut View>) {
            if let Some(view) = view {
                keys::focused(view.id());
            }
            glass::touch();
        }
        fn on_blur(&self, view: Option<&mut View>) {
            if let Some(view) = view {
                keys::blurred(view.id());
            }
            glass::touch();
        }
    }
    impl ButtonDelegate {
        fn on_button_pressed(&self, button: Option<&mut Button>) {
            if let Some(b) = button
                && !menus::closed_by_click()
            {
                ui::post(ui::Cmd::Button(b.id()));
            }
        }
        fn on_button_state_changed(&self, button: Option<&mut Button>) {
            if let Some(b) = button
                && b.state() == ButtonState::PRESSED
            {
                menus::pressed(b.id());
            }
            glass::touch();
        }
    }
}

pub fn button(text: &str, color: Role, back: Role) -> Option<LabelButton> {
    let text = CefString::from(text);
    let b = label_button_create(Some(&mut Controls::new(color, back)), Some(&text))?;
    b.set_background_color(self::color(back));
    paint(&b, color, back);
    // The glass answers to the mouse.
    b.set_ink_drop_enabled(0);
    Some(b)
}

/// Exactly this large.
pub fn fix(b: &LabelButton, width: i32, height: i32) {
    let size = Size { width, height };
    b.set_minimum_size(Some(&size));
    b.set_maximum_size(Some(&size));
}

/// A button on glass whose icon is in the picture.
pub fn icon(id: i32, name: &str, width: i32, height: i32) -> Option<LabelButton> {
    let b = button("", Role::Text, Role::Glass)?;
    b.set_id(id);
    b.set_focusable(1);
    fix(&b, width, height);
    ui::say(&b, "", name);
    Some(b)
}

/// A text field without an edge, which the glass around it has. The text begins
/// at `left`. The panel is there because Chromium lifts a field above the glass
/// while the mouse is over it. Whatever has a color must stay below.
pub fn field(
    id: i32,
    delegate: &mut TextfieldDelegate,
    name: &str,
    size: i32,
    left: i32,
    fit: Fit,
) -> Option<(Panel, Textfield)> {
    let field = textfield_create(Some(delegate))?;
    field.set_id(id);
    field.set_accessible_name(Some(&CefString::from(name)));
    field.set_font_list(Some(&CefString::from(
        format!("Segoe UI, {size}px").as_str(),
    )));
    // Chromium then draws neither its border nor its ring for the focus.
    field.set_insets(Some(&Insets {
        top: 0,
        left,
        bottom: 0,
        right: 10,
    }));
    let behind = panel(Role::Glass, fit)?;
    behind.set_to_fill_layout();
    behind.add_child_view(Some(&mut View::from(&field)));
    Some((behind, field))
}

/// How a panel measures itself.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    Content,
    /// As high as this, whatever it contains.
    Bar(i32),
    /// Free space between groups of controls.
    Gap(i32),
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
                Fit::Bar(height) => Size { width: 1, height },
                Fit::Gap(width) => Size { width, height: 1 },
                Fit::Cell => Size { width: 1, height: 1 },
                Fit::Bottom => Size {
                    width: 1,
                    height: (ui::client().height * 45 / 100).clamp(170, 360),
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
    boxed(back, fit, false, Insets::default(), 0)
}

/// Children side by side on glass, as high as the panel.
pub fn row(around: Insets, between: i32) -> Option<(Panel, BoxLayout)> {
    boxed(Role::Glass, Fit::Content, true, around, between)
}

pub fn boxed(
    back: Role,
    fit: Fit,
    horizontal: bool,
    around: Insets,
    between: i32,
) -> Option<(Panel, BoxLayout)> {
    let panel = panel(back, fit)?;
    let layout = panel.set_to_box_layout(Some(&BoxLayoutSettings {
        horizontal: i32::from(horizontal),
        inside_border_insets: around,
        between_child_spacing: between,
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
