use crate::{Icon, Rgb, Wash, wash::Field};
use std::{sync::Mutex, thread};

/// A rectangle in device-independent pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Area {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// Smaller by this much on every side, or larger if it is negative.
    pub fn inset(self, by: f32) -> Self {
        Self::new(
            self.x + by,
            self.y + by,
            (self.w - 2.0 * by).max(0.0),
            (self.h - 2.0 * by).max(0.0),
        )
    }

    /// The smallest area around both.
    pub fn with(self, other: Self) -> Self {
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        let right = (self.x + self.w).max(other.x + other.w);
        let bottom = (self.y + self.h).max(other.y + other.h);
        Self::new(x, y, right - x, bottom - y)
    }

    /// Left, top, right and bottom in whole pixels, for sharp edges at every
    /// scale.
    fn snap(self, scale: f32) -> [f32; 4] {
        [self.x, self.y, self.x + self.w, self.y + self.h].map(|v| (v * scale).round())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub color: Rgb,
    pub strength: f32,
    /// How far it reaches.
    pub spread: f32,
}

/// Something with round corners: a pane, a plate on a pane, or a line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub area: Area,
    pub radius: f32,
    /// Shows the light behind it, bent at the edge and stronger in color.
    pub lens: bool,
    /// Flat color and how much it covers.
    pub fill: (Rgb, f32),
    /// How much light the edge catches.
    pub light: f32,
    /// How much the surface shines.
    pub gloss: f32,
    pub shadow: Option<Shadow>,
    /// The mark of the focus.
    pub ring: Option<Rgb>,
}

/// Rows of pixels that one thread draws at a time.
const BAND: usize = 12;

/// How far the edge of a pane bends the light.
const LENS: f32 = 14.0;

fn shade(dark: bool) -> Rgb {
    Rgb::hex(if dark { 0x040408 } else { 0x1b2140 })
}

impl Shape {
    pub fn flat(area: Area, radius: f32, color: Rgb, cover: f32) -> Self {
        Self {
            area,
            radius,
            lens: false,
            fill: (color, cover),
            light: 0.0,
            gloss: 0.0,
            shadow: None,
            ring: None,
        }
    }

    /// A pane of glass, fully round.
    pub fn glass(area: Area, dark: bool) -> Self {
        Self {
            lens: true,
            light: 1.0,
            gloss: 1.0,
            shadow: Some(Shadow {
                color: shade(dark),
                strength: if dark { 0.42 } else { 0.16 },
                spread: 9.0,
            }),
            ..Self::flat(
                area,
                area.h / 2.0,
                Rgb::WHITE,
                if dark { 0.065 } else { 0.6 },
            )
        }
    }

    /// A pane that hides what is behind it, for lists above a page.
    pub fn card(area: Area, radius: f32, color: Rgb, dark: bool) -> Self {
        Self {
            light: 1.0,
            gloss: 0.7,
            shadow: Some(Shadow {
                color: shade(dark),
                strength: if dark { 0.55 } else { 0.24 },
                spread: 16.0,
            }),
            ..Self::flat(area, radius, color, 1.0)
        }
    }

    /// A raised part of a pane, such as the current tab.
    pub fn plate(area: Area, radius: f32, dark: bool, strength: f32) -> Self {
        Self {
            light: 0.7 * strength,
            shadow: Some(Shadow {
                color: shade(dark),
                strength: strength * if dark { 0.3 } else { 0.14 },
                spread: 5.0,
            }),
            ..Self::flat(
                area,
                radius,
                Rgb::WHITE,
                strength * if dark { 0.13 } else { 0.8 },
            )
        }
    }

    /// How many pixels the shadow or the mark reaches beyond the area.
    fn beyond(&self, scale: f32) -> f32 {
        let shadow = self.shadow.map_or(0.0, |shadow| shadow.spread * 1.3);
        let halo = if self.ring.is_some() { 5.0 } else { 0.0 };
        2.0 + scale * shadow.max(halo)
    }

    pub fn tint(self, color: Rgb, cover: f32) -> Self {
        Self {
            fill: (color, cover),
            ..self
        }
    }

    pub fn ring(self, ring: Option<Rgb>) -> Self {
        Self { ring, ..self }
    }
}

/// A line icon and where to draw it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    pub icon: Icon,
    pub area: Area,
    pub color: Rgb,
    pub cover: f32,
}

/// What is behind the glass, and where in the window the picture begins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Back {
    pub wash: Wash,
    pub origin: (f32, f32),
    /// Width of the window.
    pub window: f32,
}

/// Everything in one picture. Two equal scenes give the same picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub size: (f32, f32),
    pub scale: f32,
    pub dark: bool,
    /// None leaves the picture transparent around its shapes.
    pub back: Option<Back>,
    pub shapes: Vec<Shape>,
    pub glyphs: Vec<Glyph>,
    /// Places of native views with text, which lie below the picture.
    pub texts: Vec<Area>,
}

/// Premultiplied RGBA, and as 0xAARRGGBB the background color for each of the
/// scene's texts. Over these colors the picture looks as if it had no gaps for
/// the texts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
    pub texts: Vec<u32>,
}

impl Picture {
    /// A step on the way to another picture of the same size.
    pub fn toward(&self, other: &Self, share: f32) -> Self {
        if (self.width, self.height, self.texts.len())
            != (other.width, other.height, other.texts.len())
        {
            return other.clone();
        }
        let share = (share.clamp(0.0, 1.0) * 256.0) as u32;
        // Both parts are cut the same way, so no color exceeds its cover.
        let mix = |a: u8, b: u8| ((u32::from(a) * (256 - share) + u32::from(b) * share) >> 8) as u8;
        let texts = self.texts.iter().zip(&other.texts).map(|(a, b)| {
            let (a, b) = (a.to_be_bytes(), b.to_be_bytes());
            u32::from_be_bytes(std::array::from_fn(|i| mix(a[i], b[i])))
        });
        Self {
            width: self.width,
            height: self.height,
            pixels: self
                .pixels
                .iter()
                .zip(&other.pixels)
                .map(|(a, b)| mix(*a, *b))
                .collect(),
            texts: texts.collect(),
        }
    }
}

/// A picture that follows its scene. Only what changed is drawn again.
#[derive(Default)]
pub struct Painting {
    scene: Option<Scene>,
    picture: Picture,
}

impl Painting {
    pub fn picture(&self) -> &Picture {
        &self.picture
    }

    /// Where the picture has gaps for texts.
    pub fn texts(&self) -> &[Area] {
        self.scene.as_ref().map_or(&[], |scene| &scene.texts)
    }

    /// False if the picture shows this already.
    pub fn show(&mut self, scene: Scene) -> bool {
        let (width, height) = scene.pixels();
        let whole = Part {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        let part = match &self.scene {
            Some(before) if *before == scene => return false,
            Some(before) => scene.changed(before).map(|part| part.within(whole)),
            None => None,
        };
        if part.is_none() {
            self.picture.width = width;
            self.picture.height = height;
            self.picture.pixels.clear();
            self.picture.pixels.resize(width * height * 4, 0);
        }
        let texts = scene.draw_part(part.unwrap_or(whole), &mut self.picture.pixels);
        let before = self.scene.iter().flat_map(|s| &s.texts);
        let before: Vec<_> = before.zip(&self.picture.texts).collect();
        self.picture.texts = texts
            .into_iter()
            .zip(&scene.texts)
            .map(|(flat, area)| {
                let old = || Some(*before.iter().find(|(old, _)| *old == area)?.1);
                flat.or_else(old).unwrap_or(0xff00_0000)
            })
            .collect();
        self.scene = Some(scene);
        true
    }
}

/// Columns and rows of a picture.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Part {
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
}

impl Part {
    /// Everything up to this far around an area.
    fn around([left, top, right, bottom]: [f32; 4], beyond: f32) -> Self {
        Self {
            left: (left - beyond).max(0.0) as usize,
            top: (top - beyond).max(0.0) as usize,
            right: (right + beyond).max(0.0).ceil() as usize,
            bottom: (bottom + beyond).max(0.0).ceil() as usize,
        }
    }

    fn width(self) -> usize {
        self.right - self.left
    }

    fn is_empty(self) -> bool {
        self.left >= self.right || self.top >= self.bottom
    }

    fn with(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        } else if other.is_empty() {
            return self;
        }
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    /// Without what lies outside of the other part.
    fn within(self, other: Self) -> Self {
        let left = self.left.clamp(other.left, other.right);
        let top = self.top.clamp(other.top, other.bottom);
        Self {
            left,
            top,
            right: self.right.clamp(left, other.right),
            bottom: self.bottom.clamp(top, other.bottom),
        }
    }

    fn touches(self, other: Self) -> bool {
        !self.within(other).is_empty()
    }
}

/// What is only in one of two lists. None if the rest has another order.
fn differing<'a, T: PartialEq>(now: &'a [T], before: &'a [T]) -> Option<Vec<&'a T>> {
    let split = |a: &'a [T], b: &[T]| a.iter().partition::<Vec<_>, _>(|v| !b.contains(v));
    let (mut only, kept) = split(now, before);
    let (gone, stayed) = split(before, now);
    only.extend(gone);
    (kept == stayed).then_some(only)
}

type Pixel = [f32; 4];

fn over(pixel: &mut Pixel, color: Rgb, cover: f32) {
    let [r, g, b] = color.0;
    for (channel, value) in pixel.iter_mut().zip([r, g, b, 1.0]) {
        *channel += (value - *channel) * cover;
    }
}

/// Values between the given points, which begin at 0 and end at 1.
fn ramp(points: &[(f32, f32)], at: f32) -> f32 {
    let mut from = points[0];
    for to in &points[1..] {
        if at < to.0 {
            return from.1 + (to.1 - from.1) * (at - from.0) / (to.0 - from.0);
        }
        from = *to;
    }
    from.1
}

/// Along the diagonal from the corner that faces the light: gloss on the
/// surface, and light on the rim.
const GLOSS: [(f32, f32); 4] = [(0.0, 0.09), (0.16, 0.03), (0.5, 0.0), (1.0, 0.03)];
const RIM: [(f32, f32); 3] = [(0.0, 0.8), (0.55, 0.26), (1.0, 0.5)];
/// Toward the light, at the top left.
const LIGHT: [f32; 2] = [-0.45, -0.89];

/// The outline of a shape in pixels.
struct Outline {
    middle: [f32; 2],
    half: [f32; 2],
    radius: f32,
}

impl Outline {
    /// How deep a point lies inside, and the direction to the nearest edge.
    fn deep(&self, x: f32, y: f32) -> (f32, [f32; 2]) {
        let from = [x - self.middle[0], y - self.middle[1]];
        let sign = from.map(f32::signum);
        let q = [0, 1].map(|i| from[i].abs() - self.half[i] + self.radius);
        if q[0] > 0.0 && q[1] > 0.0 {
            let far = (q[0] * q[0] + q[1] * q[1]).sqrt().max(0.001);
            let edge = [q[0] / far * sign[0], q[1] / far * sign[1]];
            (self.radius - far, edge)
        } else if q[0] > q[1] {
            (self.radius - q[0], [sign[0], 0.0])
        } else {
            (self.radius - q[1], [0.0, sign[1]])
        }
    }
}

/// What a shape does to a pixel as far as it depends on the distance to the
/// edge. Between the round ends of a pane this is the same for a whole row.
#[derive(Clone, Copy, Default)]
struct Spot {
    shadow: f32,
    halo: f32,
    /// How much of the pixel is inside.
    cover: f32,
    /// From where the lens takes the light.
    bend: [i32; 2],
    white: f32,
    shade: f32,
    glint: [f32; 3],
    ring: f32,
}

/// Less than one step of 8-bit color. Without it dark gradients show bands.
fn noise(x: usize, y: usize) -> f32 {
    let fraction = |v: f32| v - v as i32 as f32;
    fraction(52.982_918 * fraction(0.067_110_56 * x as f32 + 0.005_837_15 * y as f32))
}

impl Scene {
    pub fn draw(&self) -> Picture {
        let mut painting = Painting::default();
        painting.show(self.clone());
        painting.picture
    }

    /// Width and height of the picture.
    fn pixels(&self) -> (usize, usize) {
        let pixels = |length: f32| (length * self.scale).round().max(1.0) as usize;
        (pixels(self.size.0), pixels(self.size.1))
    }

    /// Where the picture differs from the one of another scene. None if this may
    /// be everywhere.
    fn changed(&self, before: &Self) -> Option<Part> {
        let s = self.scale;
        if (self.size, s, self.dark, self.back)
            != (before.size, before.scale, before.dark, before.back)
        {
            return None;
        }
        let text = |area: &Area| Part::around(area.snap(s), 0.0);
        let shapes = differing(&self.shapes, &before.shapes)?;
        let glyphs = differing(&self.glyphs, &before.glyphs)?;
        let texts = differing(&self.texts, &before.texts)?;
        let mut part = (shapes
            .iter()
            .map(|v| Part::around(v.area.snap(s), v.beyond(s))))
        .chain(glyphs.iter().map(|v| Part::around(v.area.snap(s), 1.0)))
        .chain(texts.into_iter().map(text))
        .reduce(Part::with)?;
        // The color below a text depends on all of its area.
        loop {
            let more = (self.texts.iter().map(text))
                .filter(|v| v.touches(part))
                .fold(part, Part::with);
            if more == part {
                return Some(part);
            }
            part = more;
        }
    }

    /// Replaces a part of the picture. For each text that it touches the result
    /// has the color below it.
    fn draw_part(&self, part: Part, pixels: &mut [u8]) -> Vec<Option<u32>> {
        if part.is_empty() {
            return vec![None; self.texts.len()];
        }
        let size = self.pixels();
        let mut canvas = vec![[0.0; 4]; part.width() * (part.bottom - part.top)];
        let field = self
            .back
            .map(|b| Field::new(&b.wash, b.origin, b.window, size, self.scale));
        // Large pictures are shared out, because the window waits for them.
        let hands = canvas.len() / 20_000;
        let bands = Mutex::new(canvas.chunks_mut(BAND * part.width()).enumerate());
        let next = || bands.lock().ok()?.next();
        let work = || {
            while let Some((i, band)) = next() {
                self.band(field.as_ref(), part, part.top + i * BAND, band);
            }
        };
        if hands < 2 {
            work();
        } else {
            thread::scope(|scope| {
                let cores = thread::available_parallelism().map_or(1, |n| n.get());
                for _ in 1..hands.min(cores).min(6) {
                    // Whatever no other thread does is left for this one.
                    let _ = thread::Builder::new().spawn_scoped(scope, work);
                }
                work();
            });
        }
        for glyph in &self.glyphs {
            let [left, top, right, bottom] = glyph.area.snap(self.scale);
            let side = (right - left).min(bottom - top);
            let corner = (
                ((left + right - side) / 2.0).round(),
                ((top + bottom - side) / 2.0).round(),
            );
            glyph.icon.draw(corner, side, self.scale, |x, y, cover| {
                if (part.left..part.right).contains(&x) && (part.top..part.bottom).contains(&y) {
                    let pixel = &mut canvas[(y - part.top) * part.width() + x - part.left];
                    over(pixel, glyph.color, cover * glyph.cover);
                }
            });
        }
        for (y, row) in canvas.chunks_exact(part.width()).enumerate() {
            let y = part.top + y;
            let to = &mut pixels[(y * size.0 + part.left) * 4..][..part.width() * 4];
            for (i, (to, pixel)) in to.chunks_exact_mut(4).zip(row).enumerate() {
                let noise = noise(part.left + i, y);
                for (to, c) in to.iter_mut().zip(pixel) {
                    *to = (c * 255.0 + noise) as u8;
                }
            }
        }
        self.texts
            .iter()
            .map(|area| {
                part.touches(Part::around(area.snap(self.scale), 0.0))
                    .then(|| self.open(area, part, &canvas, size.0, pixels))
            })
            .collect()
    }

    /// Everything but the icons, for the rows from `first` on.
    fn band(&self, field: Option<&Field>, part: Part, first: usize, band: &mut [Pixel]) {
        if let Some(field) = field {
            for (j, row) in band.chunks_exact_mut(part.width()).enumerate() {
                for (i, pixel) in row.iter_mut().enumerate() {
                    let [r, g, b] = field.at((part.left + i) as i32, (first + j) as i32).0;
                    *pixel = [r, g, b, 1.0];
                }
            }
        }
        for shape in &self.shapes {
            self.paint(shape, field, part, first, band);
        }
    }

    fn paint(
        &self,
        shape: &Shape,
        field: Option<&Field>,
        part: Part,
        first: usize,
        band: &mut [Pixel],
    ) {
        let s = self.scale;
        let [left, top, right, bottom] = shape.area.snap(s);
        let (w, h) = (right - left, bottom - top);
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let outline = Outline {
            middle: [left + w / 2.0, top + h / 2.0],
            half: [w / 2.0, h / 2.0],
            radius: (shape.radius * s).min(w / 2.0).min(h / 2.0),
        };
        let field = field.filter(|_| shape.lens);
        let reach = Part::around([left, top, right, bottom], shape.beyond(s)).within(Part {
            top: first,
            bottom: first + band.len() / part.width(),
            ..part
        });
        // Nothing reaches further inside than the lens.
        let end = outline.radius.max(LENS * s).ceil();
        let straight = (left + end).max(0.0) as usize..(right - end).max(0.0) as usize;
        let shine = if self.dark { shape.gloss } else { 0.0 };
        // Whatever is next to this picture does not go on with its shadows.
        let fade = |at: f32, from: f32, to: f32, end: usize| {
            let end = end as f32;
            if self.back.is_none() {
                1.0
            } else if at < from {
                at / from
            } else if at > to {
                (end - at) / (end - to)
            } else {
                1.0
            }
        };
        let (width, height) = self.pixels();
        for j in reach.top..reach.bottom {
            let y = j as f32 + 0.5;
            let row = self.spot(shape, &outline, outline.middle[0], y);
            let down = fade(y, top, bottom, height);
            for i in reach.left..reach.right {
                let x = i as f32 + 0.5;
                let spot = if straight.contains(&i) {
                    row
                } else {
                    self.spot(shape, &outline, x, y)
                };
                let pixel = &mut band[(j - first) * part.width() + i - part.left];
                if let Some(shadow) = shape.shadow {
                    let across = fade(x, left, right, width);
                    over(pixel, shadow.color, spot.shadow * down * across);
                }
                if let Some(ring) = shape.ring {
                    over(pixel, ring, spot.halo);
                }
                if spot.cover == 0.0 {
                    continue;
                }
                let mut color = *pixel;
                if let Some(field) = field {
                    let [r, g, b] = field.at(i as i32 + spot.bend[0], j as i32 + spot.bend[1]).0;
                    let grey = 0.3 * r + 0.59 * g + 0.11 * b;
                    let vivid = |c: f32| (grey + (c - grey) * 1.2).max(0.0);
                    color = [vivid(r), vivid(g), vivid(b), 1.0];
                }
                over(&mut color, shape.fill.0, shape.fill.1);
                if shape.light > 0.0 {
                    let along = ((x - left) * w + (y - top) * h) / (w * w + h * h);
                    let gloss = shine * ramp(&GLOSS, along);
                    over(&mut color, Rgb::WHITE, spot.white + gloss);
                    if spot.shade > 0.0 {
                        over(&mut color, shade(false), spot.shade);
                    }
                    if spot.glint != [0.0; 3] {
                        let glint = if self.dark { ramp(&RIM, along) } else { 0.9 };
                        for (channel, line) in color[..3].iter_mut().zip(spot.glint) {
                            *channel += (1.0 - *channel) * line * glint;
                        }
                    }
                }
                if let Some(ring) = shape.ring {
                    over(&mut color, ring, spot.ring);
                }
                for (channel, value) in pixel.iter_mut().zip(color) {
                    *channel += (value - *channel) * spot.cover;
                }
            }
        }
    }

    fn spot(&self, shape: &Shape, outline: &Outline, x: f32, y: f32) -> Spot {
        let s = self.scale;
        let (deep, edge) = outline.deep(x, y);
        let mut spot = Spot {
            cover: (deep + 0.5).clamp(0.0, 1.0),
            ..Spot::default()
        };
        if spot.cover < 1.0 {
            if let Some(shadow) = shape.shadow {
                let spread = shadow.spread * s;
                let below = outline.deep(x, y - 0.3 * spread).0;
                let t = (below / spread * 0.5 + 0.5).clamp(0.0, 1.0);
                let soft = t * t * (3.0 - 2.0 * t);
                // The thin line keeps the edge on a light background.
                let line = (1.5 + deep).clamp(0.0, 1.0) * 0.6;
                spot.shadow = shadow.strength * soft.max(line);
            }
            let near = (1.0 + deep / (5.0 * s)).max(0.0);
            spot.halo = 0.4 * near * near;
        }
        if spot.cover == 0.0 {
            return spot;
        }
        let square = |reach: f32| {
            let near = (1.0 - deep / (reach * s)).max(0.0);
            near * near
        };
        spot.bend = edge.map(|e| (e * square(LENS) * 30.0 * s) as i32);
        spot.ring = (1.8 * s - deep + 0.5)
            .clamp(0.0, 1.0)
            .max(0.28 * square(8.0));
        // Light on the surface, in the thickness of the edge and on its rim.
        let toward = edge[0] * LIGHT[0] + edge[1] * LIGHT[1];
        let facing = if toward > 0.0 { toward } else { -0.6 * toward };
        let down = (y - outline.middle[1]) / outline.half[1] * 0.5 + 0.5;
        let near = square(9.0);
        if self.dark {
            spot.white = shape.light * (0.045 * (1.0 - down) + near * (0.02 + 0.13 * facing));
        } else {
            spot.white = shape.light * (0.3 * (1.0 - down) + 0.5 * near);
            spot.shade = shape.light * 0.07 * near * (-toward).max(0.0);
        }
        if deep < 2.0 * s + 1.0 {
            let facing = if self.dark { 0.25 + 0.75 * facing } else { 1.0 };
            // Glass bends each color a little differently.
            spot.glint = [-0.2, 0.0, 0.2].map(|shift| {
                let deep = deep + shift * s;
                let line = (deep + 0.5).clamp(0.0, 1.0) * (s.max(1.0) - deep + 0.5).clamp(0.0, 1.0);
                shape.light * facing * line
            });
        }
        spot
    }

    /// Makes the picture over a text as transparent as possible without
    /// changing what is seen. The background below the text gets the darkest
    /// color around the text, or the lightest in the light theme, so that hardly
    /// anything of the picture is needed there.
    fn open(
        &self,
        area: &Area,
        part: Part,
        canvas: &[Pixel],
        width: usize,
        pixels: &mut [u8],
    ) -> u32 {
        let s = self.scale;
        let [left, top, right, bottom] = area.snap(s);
        let clip = |left: f32, top: f32, right: f32, bottom: f32| {
            let v = Part {
                left: left.max(0.0) as usize,
                top: top.max(0.0) as usize,
                right: right.max(0.0) as usize,
                bottom: bottom.max(0.0) as usize,
            };
            v.within(part)
        };
        let side = (8.0 * s).min((right - left) / 4.0);
        let middle = (top + bottom) / 2.0;
        let high = (9.0 * s).min((bottom - top) / 2.0 - 1.0).max(0.5);
        let mut flat = [if self.dark { 1.0 } else { 0.0f32 }; 3];
        let inner = clip(left + side, middle - high, right - side, middle + high);
        for y in inner.top..inner.bottom {
            for x in inner.left..inner.right {
                let pixel = canvas[(y - part.top) * part.width() + x - part.left];
                for (flat, value) in flat.iter_mut().zip(pixel) {
                    *flat = if self.dark {
                        flat.min(value)
                    } else {
                        flat.max(value)
                    };
                }
            }
        }
        let flat = flat.map(|c| {
            let c = c * 255.0;
            if self.dark { c.floor() } else { c.ceil() }.clamp(0.0, 255.0)
        });
        // One pixel less, because the engine may round differently.
        let gap = clip(left + 1.0, top + 1.0, right - 1.0, bottom - 1.0);
        for y in gap.top..gap.bottom {
            for x in gap.left..gap.right {
                let pixel = &mut pixels[(y * width + x) * 4..][..4];
                if pixel[3] < 255 {
                    continue;
                }
                let seen = [0, 1, 2].map(|k| f32::from(pixel[k]));
                let needed = [0, 1, 2].map(|k| {
                    if seen[k] > flat[k] {
                        (seen[k] - flat[k]) / (255.0 - flat[k])
                    } else {
                        (flat[k] - seen[k]) / flat[k].max(1.0)
                    }
                });
                let needed = needed.into_iter().fold(0.0, f32::max);
                let cover = (needed * 255.0 - 0.001).ceil().clamp(0.0, 255.0);
                for k in 0..3 {
                    let rest = flat[k] * (255.0 - cover) / 255.0;
                    pixel[k] = (seen[k] - rest).round().clamp(0.0, cover) as u8;
                }
                pixel[3] = cover as u8;
            }
        }
        flat.iter().fold(0xff, |sum, c| sum << 8 | *c as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Tint;

    const WIDTH: f32 = 600.0;

    /// A bar with a pane, a raised plate, a tinted pane and a text on each.
    fn bar(tint: Tint, dark: bool, scale: f32) -> Scene {
        let pane = Area::new(10.0, 5.0, 420.0, 38.0);
        let plate = Area::new(14.0, 9.0, 180.0, 30.0);
        let button = Area::new(450.0, 5.0, 100.0, 38.0);
        let accent = Rgb::oklch(if dark { 0.75 } else { 0.55 }, 0.1, 175.0);
        Scene {
            size: (WIDTH, 48.0),
            scale,
            dark,
            back: Some(Back {
                wash: Wash::new(tint, dark),
                origin: (0.0, 40.0),
                window: WIDTH,
            }),
            shapes: vec![
                Shape::glass(pane, dark),
                Shape::plate(plate, 15.0, dark, 1.0),
                Shape::glass(button, dark).tint(accent, 0.28),
            ],
            glyphs: Vec::new(),
            texts: vec![plate, Area::new(200.0, 8.0, 220.0, 32.0), button],
        }
    }

    fn tints() -> Vec<Tint> {
        let sites = (0..360).step_by(20).map(|hue| Tint::Site {
            hue: hue as f32,
            chroma: 0.13,
        });
        [Tint::Nebula, Tint::Private]
            .into_iter()
            .chain(sites)
            .collect()
    }

    /// The colors of a pixel of the picture above a color, from 0 to 255.
    fn above(picture: &Picture, x: usize, y: usize, below: Rgb) -> [f32; 3] {
        let pixel = &picture.pixels[(y * picture.width + x) * 4..][..4];
        let rest = 255.0 - f32::from(pixel[3]);
        [0, 1, 2].map(|k| f32::from(pixel[k]) + below.0[k] * rest)
    }

    #[test]
    fn gaps_for_texts_cannot_be_seen() {
        let site = Tint::Site {
            hue: 140.0,
            chroma: 0.13,
        };
        // Halfway from the colors of one page to those of the next it only has
        // to look right for a moment.
        for (dark, scale, share, limit) in [
            (true, 1.0, 0.0, 1.0),
            (true, 1.5, 0.5, 4.0),
            (false, 1.25, 0.0, 1.0),
            (false, 1.0, 0.5, 4.0),
        ] {
            let (scene, next) = (bar(Tint::Nebula, dark, scale), bar(site, dark, scale));
            let without = |scene: &Scene| Scene {
                texts: Vec::new(),
                ..scene.clone()
            };
            let whole = without(&scene).draw();
            let whole = whole.toward(&without(&next).draw(), share);
            let picture = scene.draw().toward(&next.draw(), share);
            assert_eq!(picture.width, (WIDTH * scale) as usize);
            assert_eq!(picture.height, (48.0 * scale) as usize);
            let areas: Vec<_> = scene.texts.iter().map(|area| area.snap(scale)).collect();
            for y in 0..picture.height {
                for x in 0..picture.width {
                    let below = areas.iter().position(|[left, top, right, bottom]| {
                        (*left..*right).contains(&(x as f32))
                            && (*top..*bottom).contains(&(y as f32))
                    });
                    let below = below.map_or(Rgb::BLACK, |i| Rgb::hex(picture.texts[i]));
                    let (a, b) = (
                        above(&picture, x, y, below),
                        above(&whole, x, y, Rgb::BLACK),
                    );
                    for k in 0..3 {
                        assert!((a[k] - b[k]).abs() < limit, "{x} {y}: {a:?} and {b:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn shadows_end_before_the_next_picture() {
        for dark in [true, false] {
            let scene = Scene {
                texts: Vec::new(),
                ..bar(Tint::Nebula, dark, 1.0)
            };
            let (picture, row) = (scene.draw(), WIDTH as usize * 4);
            let light = Scene {
                shapes: Vec::new(),
                ..scene
            };
            let light = light.draw();
            for edge in [0..row, picture.pixels.len() - row..picture.pixels.len()] {
                let pairs = picture.pixels[edge.clone()].iter().zip(&light.pixels[edge]);
                let most = pairs.map(|(a, b)| a.abs_diff(*b)).max();
                assert!(most <= Some(3), "{most:?}, dark {dark}");
            }
        }
    }

    #[test]
    fn a_part_drawn_again_fits_into_the_picture() {
        for (dark, scale) in [(true, 1.5), (false, 1.25)] {
            let mark = |x: f32| Shape::plate(Area::new(x, 10.0, 28.0, 28.0), 14.0, dark, 0.6);
            let icon = |x: f32| Glyph {
                icon: Icon::Reload,
                area: Area::new(x + 6.0, 16.0, 16.0, 16.0),
                color: Rgb::WHITE,
                cover: 0.9,
            };
            let first = bar(Tint::Nebula, dark, scale);
            let mut steps = vec![first.clone(); 8];
            // Appears above a text, moves, and disappears.
            steps[1].shapes.push(mark(300.0));
            steps[1].glyphs.push(icon(300.0));
            steps[2].shapes.insert(1, mark(560.0));
            steps[3].shapes[0] = first.shapes[0].ring(Some(Rgb::WHITE));
            steps[4].shapes.swap(0, 1);
            steps[5].texts[0].w -= 40.0;
            steps[6].back.as_mut().unwrap().wash = Wash::new(Tint::Private, dark);
            steps[7].size.0 += 30.0;
            let part = steps[1].changed(&first).unwrap();
            assert!(part.width() * 2 < first.pixels().0, "{part:?}");
            let mut painting = Painting::default();
            for (i, scene) in steps.iter().enumerate() {
                assert!(painting.show(scene.clone()));
                assert!(!painting.show(scene.clone()));
                assert!(*painting.picture() == scene.draw(), "step {i}, {dark}");
            }
        }
    }

    #[test]
    fn texts_stay_readable_in_every_color() {
        for dark in [true, false] {
            // Current and tinted parts have the strong text color, the rest has
            // the quiet one.
            let (strong, quiet) = if dark {
                (Rgb::hex(0xf6f5fb), Rgb::hex(0xc3c2ce))
            } else {
                (Rgb::hex(0x1a1c26), Rgb::hex(0x454a59))
            };
            for tint in tints() {
                let scene = bar(tint, dark, 1.0);
                let picture = scene.draw();
                for (i, text) in [strong, quiet, strong].into_iter().enumerate() {
                    let (area, flat) = (scene.texts[i], Rgb::hex(picture.texts[i]));
                    let middle = (area.y + area.h / 2.0) as usize;
                    // No text begins nearer to a round end.
                    let ends = (area.x as usize + 13, (area.x + area.w) as usize - 13);
                    let weakest = (ends.0..ends.1)
                        .flat_map(|x| [middle - 6, middle, middle + 6].map(|y| (x, y)))
                        .map(|(x, y)| {
                            // The picture lies above the text and dims it, too.
                            let [text, back] = [text, flat]
                                .map(|c| Rgb(above(&picture, x, y, c).map(|c| c / 255.0)));
                            text.contrast(back)
                        })
                        .fold(f32::MAX, f32::min);
                    assert!(weakest >= 4.5, "{tint:?}, dark {dark}, text {i}: {weakest}");
                }
            }
        }
    }

    #[test]
    fn edges_are_sharp_at_every_scale() {
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            let area = Area::new(3.3, 3.3, 20.0, 10.0);
            let picture = Scene {
                size: (30.0, 20.0),
                scale,
                dark: true,
                back: None,
                shapes: vec![Shape::flat(area, 0.0, Rgb::WHITE, 1.0)],
                glyphs: Vec::new(),
                texts: Vec::new(),
            }
            .draw();
            assert!(picture.pixels.contains(&255));
            let halves = picture.pixels.iter().filter(|v| (1..255).contains(*v));
            assert_eq!(halves.count(), 0, "at {scale}");
        }
    }
}
