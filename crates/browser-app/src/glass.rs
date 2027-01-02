//! The glass of the window. CEF's controls cannot draw themselves, so each bar
//! gets one picture. It lies above the colors and the texts of the controls and
//! is clear where a text is. For the keyboard and for screen readers the
//! controls stay what they are.

use super::{
    menus, state,
    system::{self, Effects},
    tabbar,
    theme::{self, Fit, Role},
    ui,
};
use browser_core::{TabId, WebAddress};
use browser_glass::{Area, Back, Glyph, Icon, Painting, Picture, Rgb, Scene, Shape, Tint, Wash};
use cef::*;
use std::{
    cell::RefCell,
    collections::HashMap,
    mem,
    time::{Duration, Instant},
};

/// Describes a bar from the places and the states of its views. None leaves it
/// empty, such as a row that nothing points at.
pub type Draw = fn(&mut Canvas, &Window, &Panel) -> Option<()>;

/// The space for the shadow of a card above the page.
pub const AFLOAT: Insets = Insets {
    top: 8,
    left: 24,
    bottom: 26,
    right: 24,
};

/// From the colors of one page to those of the next.
const FADE: Duration = Duration::from_millis(240);
const STEP: Duration = Duration::from_millis(16);
/// Icons arrive after their page.
const ICON_MS: u64 = 700;

struct Sheet {
    holder: Panel,
    /// Disabled and below all other controls for the mouse, but its picture is
    /// above their texts.
    button: LabelButton,
    draw: Draw,
    painting: Painting,
    /// What was there before the window got other colors.
    before: Option<Picture>,
    /// Shows something that slides. Fading between two pictures would show it
    /// twice, so each step is drawn in the colors of that moment.
    slides: bool,
    filled: bool,
}

/// The color that a tab gives to the window.
#[derive(Clone)]
struct Site {
    host: String,
    icon: Option<Image>,
    tint: Tint,
    /// The page has loaded without an icon.
    bare: Option<Instant>,
}

struct Fade {
    start: Instant,
    /// The color of the title bar at the start.
    top: Rgb,
    wash: Wash,
}

impl Fade {
    /// None after the end.
    fn share(&self) -> Option<f32> {
        let time = self.start.elapsed().as_secs_f32() / FADE.as_secs_f32();
        (time < 1.0).then(|| 1.0 - (1.0 - time).powi(3))
    }
}

#[derive(Default)]
struct Glass {
    sheets: Vec<Sheet>,
    /// The next redraw is on its way.
    waiting: bool,
    /// So is the next step of a movement.
    stepping: bool,
    effects: Effects,
    /// None before the first picture, as are the next three.
    wash: Option<Wash>,
    scale: Option<f32>,
    /// What the title bar shows.
    title: Option<(Rgb, bool)>,
    fade: Option<Fade>,
    sites: HashMap<TabId, Site>,
    /// By icon, size, color, cover and scale.
    icons: HashMap<(Icon, [u32; 4]), Image>,
}

thread_local! {
    static GLASS: RefCell<Glass> = RefCell::default();
}

/// Release the guard before calling CEF, as with the session.
fn glass<T>(f: impl FnOnce(&mut Glass) -> T) -> T {
    GLASS.with_borrow_mut(f)
}

wrap_button_delegate! {
    struct Plain {}
    impl ViewDelegate {
        fn on_theme_changed(&self, view: Option<&mut View>) {
            if let Some(view) = view {
                view.set_background_color(0);
            }
        }
    }
    impl ButtonDelegate {}
}

/// Puts a picture above the controls of a bar.
pub fn cover(content: &Panel, back: Role, fit: Fit, draw: Draw) -> Option<Panel> {
    add(content, back, fit, draw, false)
}

/// The same for the bars with the mark of the selected tab.
pub fn cover_tabs(content: &Panel, back: Role, fit: Fit, draw: Draw) -> Option<Panel> {
    add(content, back, fit, draw, true)
}

fn add(content: &Panel, back: Role, fit: Fit, draw: Draw, slides: bool) -> Option<Panel> {
    let holder = theme::panel(back, fit)?;
    holder.set_to_fill_layout();
    let empty = CefString::from("");
    let button = label_button_create(Some(&mut Plain::new()), Some(&empty))?;
    button.set_accessible_name(Some(&CefString::from("Background")));
    button.set_enabled(0);
    button.set_focusable(0);
    button.set_insets(Some(&Insets::default()));
    // The picture must not decide how large the bar is.
    button.set_minimum_size(Some(&Size {
        width: 1,
        height: 1,
    }));
    button.set_background_color(0);
    holder.add_child_view(Some(&mut View::from(&button)));
    holder.add_child_view(Some(&mut View::from(content)));
    let sheet = Sheet {
        holder: holder.clone(),
        button,
        draw,
        painting: Painting::default(),
        before: None,
        slides,
        filled: false,
    };
    glass(|g| g.sheets.push(sheet));
    Some(holder)
}

/// Puts a card above the page. `inside` is the space between its edge and the
/// views.
pub fn float(
    w: &Window,
    views: &[View],
    inside: i32,
    active: bool,
    draw: Draw,
) -> Option<OverlayController> {
    let around = Insets {
        top: AFLOAT.top + inside,
        left: AFLOAT.left + inside,
        bottom: AFLOAT.bottom + inside,
        right: AFLOAT.right + inside,
    };
    let (content, _) = theme::boxed(Role::Glass, Fit::Content, false, around, 0)?;
    for view in views {
        content.add_child_view(Some(&mut view.clone()));
    }
    let holder = cover(&content, Role::Glass, Fit::Content, draw)?;
    let overlay = w.add_overlay_view(
        Some(&mut View::from(&holder)),
        DockingMode::CUSTOM,
        active.into(),
    )?;
    overlay.set_visible(0);
    Some(overlay)
}

/// Moves a card, whose place is given without its shadow.
pub fn place(overlay: &OverlayController, card: &Rect) {
    overlay.set_bounds(Some(&Rect {
        x: card.x - AFLOAT.left,
        y: card.y - AFLOAT.top,
        width: card.width + AFLOAT.left + AFLOAT.right,
        height: card.height + AFLOAT.top + AFLOAT.bottom,
    }));
}

/// The first control of a covered row.
pub fn first(holder: &Panel) -> Option<View> {
    holder.child_view_at(1)?.as_panel()?.child_view_at(0)
}

/// Look again at what the user set in Windows.
pub fn settings() {
    let effects = system::effects();
    if glass(|g| mem::replace(&mut g.effects, effects)) != effects {
        touch();
    }
}

/// Something that the pictures show may have changed.
pub fn touch() {
    if !glass(|g| mem::replace(&mut g.waiting, true)) {
        ui::later(redraw);
    }
}

fn step() {
    glass(|g| g.stepping = false);
    redraw();
}

fn redraw() {
    match state(|s| s.window.clone()) {
        Some(w) => draw(&w),
        None => glass(|g| g.waiting = false),
    }
}

/// Free the pictures before CEF shuts down.
pub fn end() {
    drop(GLASS.take());
}

/// Bring the pictures up to date at once. Only what changed is drawn again.
pub fn draw(w: &Window) {
    let start = Instant::now();
    w.layout();
    let (dark, scale) = (
        theme::dark(),
        w.display().map_or(1.0, |d| d.device_scale_factor()),
    );
    let effects = glass(|g| {
        g.waiting = false;
        g.effects
    });
    let sliding = tabbar::slide(w, effects);
    let wash = if effects.solid {
        Wash::plain(theme::rgb(Role::Bar), dark)
    } else {
        Wash::new(tint(), dark)
    };
    let (mut sheets, turned, running, rescaled) = glass(|g| {
        let running = g.fade.as_ref().and_then(Fade::share);
        let before = g.wash.replace(wash);
        let turned = before.is_some_and(|before| before != wash);
        if turned {
            let smooth = !effects.still && before.is_some_and(|before| before.dark == dark);
            let shown = before.map(|before| match (&g.fade, running) {
                (Some(fade), Some(share)) => fade.wash.mix(&before, share),
                _ => before,
            });
            let from = g.title.zip(shown).filter(|_| smooth);
            g.fade = from.map(|((top, _), wash)| Fade {
                start: Instant::now(),
                top,
                wash,
            });
        }
        let rescaled = g.scale.replace(scale).is_some_and(|before| before != scale);
        (mem::take(&mut g.sheets), turned, running, rescaled)
    });
    // Rows come and go. Those of a page in the background wait with it.
    sheets.retain(|s| {
        let h = &s.holder;
        h.is_valid() == 1 && (h.is_attached() == 1 || h.parent_view().is_some())
    });
    let (share, from) = glass(|g| match &g.fade {
        Some(fade) => (fade.share(), Some((fade.top, fade.wash))),
        None => (None, None),
    });
    let between = match (&from, share) {
        (Some((_, from)), Some(share)) => from.mix(&wash, share),
        _ => wash,
    };
    let window = w.client_area_bounds_in_screen();
    for sheet in &mut sheets {
        if turned {
            let fades = share.filter(|_| !sheet.slides);
            sheet.before = fades.map(|_| sheet.shown(running));
        }
        let place = sheet.holder.bounds_in_screen();
        if sheet.holder.is_drawn() == 0 || place.width < 1 || place.height < 1 {
            sheet.before = None;
            continue;
        }
        let mut canvas = Canvas {
            dark,
            solid: effects.solid,
            scene: Scene {
                size: (place.width as f32, place.height as f32),
                scale,
                dark,
                back: Some(Back {
                    wash: if sheet.slides { between } else { wash },
                    origin: ((place.x - window.x) as f32, (place.y - window.y) as f32),
                    window: window.width as f32,
                }),
                shapes: Vec::new(),
                glyphs: Vec::new(),
                texts: Vec::new(),
            },
            place,
            texts: Vec::new(),
        };
        if (sheet.draw)(&mut canvas, w, &sheet.holder).is_some() {
            sheet.fill(canvas, share);
        } else {
            sheet.clear(&canvas.texts);
        }
    }
    let top = match (from, share) {
        (Some((from, _)), Some(share)) => from.mix(wash.top(), share),
        _ => wash.top(),
    };
    if glass(|g| g.title.replace((top, dark))) != Some((top, dark)) {
        let border = top.mix(theme::rgb(Role::Text), 0.12);
        system::title_bar(w, dark, top, border, theme::rgb(Role::Text));
    }
    let next = glass(|g| {
        // CEF may have called for more meanwhile.
        sheets.append(&mut g.sheets);
        g.sheets = sheets;
        if share.is_none() {
            g.fade = None;
        }
        (share.is_some() || sliding) && !mem::replace(&mut g.stepping, true)
    });
    if next {
        let rest = STEP.saturating_sub(start.elapsed());
        ui::post_after(ui::Cmd::call(step), rest.as_millis() as i64);
    }
    if rescaled {
        // Some controls have pictures of their own.
        ui::post(ui::Cmd::Themed);
    }
}

impl Sheet {
    /// The picture that is on the screen now.
    fn shown(&self, share: Option<f32>) -> Picture {
        let picture = self.painting.picture();
        match (&self.before, share) {
            (Some(before), Some(share)) => before.toward(picture, share),
            _ => picture.clone(),
        }
    }

    fn fill(&mut self, canvas: Canvas, share: Option<f32>) {
        let Canvas { scene, texts, .. } = canvas;
        let scale = scene.scale;
        let faded = self.before.is_some();
        // The gaps of the picture before are at the places of its texts.
        if share.is_none() || self.painting.texts() != scene.texts {
            self.before = None;
        }
        let changed = self.painting.show(scene);
        let picture = self.shown(share);
        if changed || faded || !self.filled {
            self.filled = true;
            self.set(native(&picture, scale));
        }
        for (view, flat) in texts.iter().zip(picture.texts) {
            // CEF forgets it when the theme changes.
            if view.background_color() != flat {
                view.set_background_color(flat);
            }
        }
    }

    fn clear(&mut self, texts: &[View]) {
        self.before = None;
        if mem::take(&mut self.filled) {
            self.painting = Painting::default();
            self.set(None);
        }
        for view in texts {
            if view.background_color() != 0 {
                view.set_background_color(0);
            }
        }
    }

    fn set(&self, mut image: Option<Image>) {
        for state in [ButtonState::NORMAL, ButtonState::DISABLED] {
            self.button.set_image(state, image.as_mut());
        }
    }
}

fn native(picture: &Picture, scale: f32) -> Option<Image> {
    let image = image_create()?;
    let added = image.add_bitmap(
        scale,
        picture.width as i32,
        picture.height as i32,
        ColorType::RGBA_8888,
        AlphaType::PREMULTIPLIED,
        Some(&picture.pixels),
    );
    (added == 1).then_some(image)
}

/// An icon as a picture of its own, for tabs, which also show those of sites.
pub fn image(icon: Icon, size: f32, role: Role, cover: f32) -> Option<Image> {
    let scale = state(|s| s.window.clone())?
        .display()?
        .device_scale_factor();
    let color = theme::rgb(role);
    let key = (
        icon,
        [
            size.to_bits(),
            color.argb(),
            cover.to_bits(),
            scale.to_bits(),
        ],
    );
    if let Some(image) = glass(|g| g.icons.get(&key).cloned()) {
        return Some(image);
    }
    let picture = Scene {
        size: (size, size),
        scale,
        dark: true,
        back: None,
        shapes: Vec::new(),
        glyphs: vec![Glyph {
            icon,
            area: Area::new(0.0, 0.0, size, size),
            color,
            cover,
        }],
        texts: Vec::new(),
    }
    .draw();
    let image = native(&picture, scale)?;
    glass(|g| g.icons.insert(key, image.clone()));
    Some(image)
}

/// Private tabs have a color of their own. Others give the window the color of
/// their site's icon. What says something about security never follows it.
fn tint() -> Tint {
    let tab = state(|s| {
        let id = s.tabs.active?;
        let tab = s.tabs.get(id)?;
        let address = WebAddress::parse(&tab.page.address).ok();
        let host = address.filter(|_| !s.start.contains(&tab.page.address));
        let host = host.map(|address| address.host().to_owned());
        let icon = s.icons.get(&id).cloned();
        Some((id, tab.private, host, icon, tab.page.loading))
    });
    let Some((id, private, host, icon, loading)) = tab else {
        return Tint::Nebula;
    };
    if private {
        return Tint::Private;
    }
    let before = glass(|g| g.sites.remove(&id));
    let Some(host) = host else {
        return Tint::Nebula;
    };
    let same = |a: &Image, b: &Image| a.get_raw() == b.get_raw();
    let site = match (icon, before) {
        (Some(icon), Some(before)) if before.icon.as_ref().is_some_and(|i| same(i, &icon)) => {
            Site { host, ..before }
        }
        (Some(icon), _) => Site {
            host,
            tint: strongest(&icon),
            icon: Some(icon),
            bare: None,
        },
        (None, Some(before)) if loading || before.host == host => Site {
            bare: None,
            ..before
        },
        (None, Some(before)) if before.bare.is_none() => {
            let look = ui::Cmd::call(touch);
            ui::post_after(look, ICON_MS as i64);
            Site {
                bare: Some(Instant::now()),
                ..before
            }
        }
        (None, Some(before))
            if before
                .bare
                .is_some_and(|since| since.elapsed() < Duration::from_millis(ICON_MS)) =>
        {
            before
        }
        (None, _) => Site {
            host,
            icon: None,
            tint: Tint::Nebula,
            bare: None,
        },
    };
    let tint = site.tint;
    let open: Vec<_> = state(|s| s.tabs.items.iter().map(|tab| tab.id).collect());
    let closed: Vec<_> = glass(|g| {
        g.sites.insert(id, site);
        g.sites.extract_if(|id, _| !open.contains(id)).collect()
    });
    drop(closed);
    tint
}

fn strongest(icon: &Image) -> Tint {
    let (mut width, mut height) = (0, 0);
    let bitmap = icon.as_bitmap(
        1.0,
        ColorType::RGBA_8888,
        AlphaType::POSTMULTIPLIED,
        Some(&mut width),
        Some(&mut height),
    );
    let mut pixels = vec![0; bitmap.as_ref().map_or(0, |b| b.size())];
    if let Some(bitmap) = bitmap {
        bitmap.data(Some(&mut pixels), 0);
    }
    Tint::of(&pixels).unwrap_or(Tint::Nebula)
}

/// One bar while it is described.
pub struct Canvas {
    pub dark: bool,
    solid: bool,
    place: Rect,
    scene: Scene,
    texts: Vec<View>,
}

/// The color of a raised part without a tint.
pub fn fill(solid: bool, strength: f32) -> (Rgb, f32) {
    if solid {
        (theme::rgb(Role::Text), 0.18 * strength)
    } else {
        Shape::plate(Area::default(), 0.0, theme::dark(), strength).fill
    }
}

/// How strongly a control answers to the mouse.
pub fn lift(b: &LabelButton) -> f32 {
    if menus::is_open(b.id()) {
        return 1.0;
    }
    match b.state() {
        ButtonState::HOVERED => 0.6,
        ButtonState::PRESSED => 1.0,
        _ => 0.0,
    }
}

impl Canvas {
    pub fn area(&self, view: &impl ImplView) -> Area {
        let r = view.bounds_in_screen();
        Area::new(
            (r.x - self.place.x) as f32,
            (r.y - self.place.y) as f32,
            r.width as f32,
            r.height as f32,
        )
    }

    /// The pane for the controls from one to the other.
    pub fn around(&self, from: &impl ImplView, to: &impl ImplView) -> Area {
        self.area(from).with(self.area(to)).inset(-2.0)
    }

    /// The whole picture.
    pub fn whole(&self) -> Area {
        Area::new(0.0, 0.0, self.scene.size.0, self.scene.size.1)
    }

    /// Something in a list, which has one color.
    pub fn plain(&mut self, role: Role) {
        self.scene.back = Some(Back {
            wash: Wash::plain(theme::rgb(role), self.dark),
            origin: (0.0, 0.0),
            window: 1.0,
        });
    }

    /// A card above the page, which stays visible around it.
    pub fn afloat(&mut self, radius: f32) {
        self.scene.back = None;
        let (all, around) = (self.whole(), AFLOAT);
        let area = Area::new(
            around.left as f32,
            around.top as f32,
            all.w - (around.left + around.right) as f32,
            all.h - (around.top + around.bottom) as f32,
        );
        self.card(area, radius);
    }

    pub fn flat(&mut self, area: Area, radius: f32, color: Rgb, cover: f32) {
        self.scene
            .shapes
            .push(Shape::flat(area, radius, color, cover));
    }

    fn outlined(&mut self, area: Area, radius: f32, color: Rgb) {
        self.flat(area, radius, theme::rgb(Role::Quiet), 0.55);
        self.flat(area.inset(1.0), radius - 1.0, color, 1.0);
    }

    fn mark(&self, focused: bool) -> Option<Rgb> {
        focused.then(|| theme::rgb(Role::Accent))
    }

    /// A pane of glass with round ends.
    pub fn pane(&mut self, area: Area, tint: Option<(Rgb, f32)>, focused: bool) {
        let ring = self.mark(focused);
        let shape = if self.solid {
            let back = self.scene.back.map_or(Role::Raised, |_| Role::Bar);
            self.outlined(area, area.h / 2.0, theme::rgb(back));
            let (color, cover) = tint.unwrap_or((Rgb::WHITE, 0.0));
            Shape::flat(area, area.h / 2.0, color, cover)
        } else {
            let shape = Shape::glass(area, self.dark);
            tint.map_or(shape, |(color, cover)| shape.tint(color, cover))
        };
        self.scene.shapes.push(shape.ring(ring));
    }

    /// A raised part of a pane or of a list.
    pub fn plate(
        &mut self,
        area: Area,
        radius: f32,
        strength: f32,
        tint: Option<(Rgb, f32)>,
        focused: bool,
    ) {
        let ring = self.mark(focused);
        let shape = if self.solid {
            let (color, cover) = tint.unwrap_or_else(|| fill(true, strength));
            Shape::flat(area, radius, color, cover)
        } else {
            let shape = Shape::plate(area, radius, self.dark, strength);
            tint.map_or(shape, |(color, cover)| shape.tint(color, cover))
        };
        self.scene.shapes.push(shape.ring(ring));
    }

    /// How a button shows the mouse and the focus.
    pub fn answer(&mut self, b: &LabelButton, area: Area) {
        let (lift, focused) = (lift(b), b.has_focus() == 1);
        if lift > 0.0 || focused {
            self.plate(area, area.h / 2.0, lift.max(0.4), None, focused);
        }
    }

    /// The color of the chosen line of a list.
    pub fn chosen(lift: f32) -> (Rgb, f32) {
        (theme::rgb(Role::Accent), 0.2 + 0.06 * lift)
    }

    /// A line of a list. None if nothing sets it apart from the others.
    pub fn row(&mut self, area: Area, chosen: bool, lift: f32, focused: bool) -> Option<()> {
        let tint = if chosen {
            Self::chosen(lift)
        } else {
            (theme::rgb(Role::Text), 0.05 + 0.06 * lift)
        };
        (chosen || lift > 0.0 || focused).then(|| {
            let strength = if chosen { 0.8 } else { 0.3 };
            self.plate(area, 10.0, strength, Some(tint), focused);
        })
    }

    /// Something that lies above everything else and hides it.
    pub fn card(&mut self, area: Area, radius: f32) {
        let color = theme::rgb(Role::Raised);
        if self.solid {
            self.outlined(area, radius, color);
        } else {
            self.scene
                .shapes
                .push(Shape::card(area, radius, color, self.dark));
        }
    }

    /// An icon around this point.
    pub fn glyph(&mut self, icon: Icon, x: f32, y: f32, size: f32, role: Role, cover: f32) {
        self.scene.glyphs.push(Glyph {
            icon,
            area: Area::new(x - size / 2.0, y - size / 2.0, size, size),
            color: theme::rgb(role),
            cover,
        });
    }

    /// A button that shows only an icon.
    pub fn icon(&mut self, b: &LabelButton, icon: Icon, size: f32, role: Role) {
        if b.is_visible() == 0 {
            return;
        }
        let area = self.area(b);
        let (x, y) = (area.x + area.w / 2.0, area.y + area.h / 2.0);
        let side = area.w.min(area.h) - 2.0;
        self.answer(b, Area::new(x - side / 2.0, y - side / 2.0, side, side));
        let (size, cover) = match b.state() {
            ButtonState::DISABLED => (size, 0.32),
            ButtonState::PRESSED => (size * 0.9, 1.0),
            _ => (size, 0.92),
        };
        self.glyph(icon, x, y, size, role, cover);
    }

    /// A button with a text. A strong one is what most people want to press.
    pub fn action(&mut self, b: &LabelButton, strong: bool) {
        if b.is_visible() == 0 {
            return;
        }
        let area = self.area(b);
        let strength = 0.5 + 0.5 * lift(b);
        let tint = strong.then(|| (theme::rgb(Role::Accent), 0.16 + 0.24 * strength));
        self.plate(area, area.h / 2.0, strength, tint, b.has_focus() == 1);
        self.text(b);
    }

    /// Keeps the picture clear above the text of a button.
    pub fn text(&mut self, b: &LabelButton) {
        self.clear(View::from(b), self.area(b));
    }

    /// A field on a card.
    pub fn entry(&mut self, field: &Textfield, icon: Icon) {
        let area = self.area(field);
        let (round, focused) = (area.h / 2.0, field.has_focus() == 1);
        self.plate(area, round, 0.45, None, focused);
        self.glyph(icon, area.x + 20.0, area.y + round, 16.0, Role::Accent, 1.0);
        self.field(field);
    }

    pub fn field(&mut self, field: &Textfield) {
        if let Some(behind) = field.parent_view() {
            self.clear(behind, self.area(field).inset(4.0));
        }
    }

    fn clear(&mut self, view: View, area: Area) {
        if view.is_visible() == 1 {
            self.scene.texts.push(area);
            self.texts.push(view);
        }
    }
}
